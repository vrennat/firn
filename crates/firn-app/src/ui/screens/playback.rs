//! The replay transport. What is on screen and Save run come first, then the
//! whole run on one line, then the shortcuts.
use super::*;
use crate::{
    game::playback::Moment,
    replay::ReplayPlayer,
    ui::prompts::{ActionRow, PadStyle},
};

#[cfg(not(target_arch = "wasm32"))]
mod clip;

/// Fixed for a given window, so nothing moves when the camera, the input
/// device, the play state or an export changes.
struct Layout {
    s: f32,
    panel: Rect,
    header: Rect,
    track: Rect,
    actions: Rect,
}

impl Layout {
    fn new(screen: Rect, scale: f32) -> Self {
        let s = scale.min(screen.width() / 810.);
        // Native puts the clock and the clip destination on a second line.
        let header = if cfg!(target_arch = "wasm32") {
            28.
        } else {
            43.
        };
        let height = header + 51.;
        let size = vec2((1030. * s).min(screen.width() - 28. * s), height * s);
        // Keep the skier's boots and the transport clear at close range.
        let panel = Rect::from_center_size(
            screen.center_bottom() - vec2(0., 7. * s + size.y * 0.5),
            size,
        );
        let row = |top: f32, bottom: f32, inset: f32| {
            Rect::from_min_max(
                panel.left_top() + vec2(inset, top) * s,
                pos2(panel.right() - inset * s, panel.top() + bottom * s),
            )
        };
        Self {
            s,
            panel,
            header: row(0., header, 18.),
            track: row(header, header + 20., 20.),
            actions: row(header + 20., height, 0.),
        }
    }

    fn header_y(&self) -> f32 {
        self.header.top() + 15. * self.s
    }
}

pub(super) fn draw_replay(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    if ctx.input(|i| {
        i.pointer.any_down()
            || i.events
                .iter()
                .any(|e| matches!(e, egui::Event::PointerMoved(_)))
    }) {
        session.replay.playback.wake();
    }
    let at = Layout::new(ctx.content_rect(), scale);
    #[cfg(not(target_arch = "wasm32"))]
    if session.replay.playback.exporting() {
        return clip::draw_export(ctx, theme, session, device, &at);
    }
    let opacity = session
        .replay
        .playback
        .opacity(session.settings.ui.reduced_motion);
    let (command, seeking) = if opacity > 0. {
        draw_transport(ctx, theme, session, device, &at, opacity)
    } else {
        (UiCommand::None, false)
    };
    #[cfg(not(target_arch = "wasm32"))]
    if clip::draw_notice(ctx, theme, session, &at, seeking) {
        return UiCommand::ReplayShowClip;
    }
    #[cfg(target_arch = "wasm32")]
    let _ = seeking;
    command
}

/// Also returns whether the pointer is choosing a time.
fn draw_transport(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    at: &Layout,
    opacity: f32,
) -> (UiCommand, bool) {
    let Some(player) = &session.replay.player else {
        return (UiCommand::None, false);
    };
    let s = at.s;
    let orbit = player.is_free_orbit();
    let paused = player.is_paused();
    let slow = player.manual_slow_motion();
    let mut actions = vec![
        (
            PromptGlyph::Confirm,
            if paused { "Play" } else { "Pause" },
            UiCommand::ReplayTogglePause,
        ),
        (
            PromptGlyph::SlowMo,
            if slow { "Auto speed" } else { "Slow" },
            UiCommand::ReplayToggleSlowMo,
        ),
        (PromptGlyph::PrevShot, "Previous", UiCommand::ReplayPrevShot),
        (PromptGlyph::NextShot, "Next", UiCommand::ReplayNextShot),
        (
            PromptGlyph::ReplayView,
            session.replay_view_action(),
            UiCommand::ReplayNextView,
        ),
        (
            PromptGlyph::FreeOrbit,
            if orbit { "Follow" } else { "Free orbit" },
            UiCommand::ReplayToggleOrbit,
        ),
    ];
    if !orbit {
        actions.push((PromptGlyph::Scrub, "Scrub", UiCommand::None));
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::game::playback::Trim;
            let (glyph, label) = match session.replay.playback.trim {
                Trim::Off => (PromptGlyph::PrevOutfit, "Start trim"),
                Trim::From(_) => (PromptGlyph::NextOutfit, "End trim"),
                Trim::Selected { .. } => (PromptGlyph::PrevOutfit, "Clear trim"),
            };
            actions.push((glyph, label, UiCommand::ReplayTrim));
        }
    }
    if paused {
        actions.push((PromptGlyph::ReplayStep, "Frame", UiCommand::None));
    }
    #[cfg(not(target_arch = "wasm32"))]
    actions.push((PromptGlyph::Feedback, "Note", UiCommand::ReplayNote));
    actions.push((
        PromptGlyph::PhotoMode,
        "Photo",
        UiCommand::Photo(crate::game::photo::Command::Open),
    ));
    actions.push((PromptGlyph::Back, "Exit", UiCommand::ExitReplay));
    let pad = session.pad_style();
    let mut command = UiCommand::None;
    // Manual hints fade with the rest of the replay tools.
    if orbit {
        // The centered volume banner would cover Zoom and Center at 800 px.
        let top = if session.status_banner.is_some() {
            56. * UiTheme::scale_for(ctx.content_rect(), session.settings.ui.ui_size)
        } else {
            10. * s
        };
        command = orbit_tools(ctx, theme, device, pad, s, opacity, top);
    }
    let row = ActionRow::new(ctx, theme, device, pad, &actions, s).compact();
    egui::Area::new(egui::Id::unique("replay_transport"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(at.panel.min)
        .default_size(at.panel.size())
        .show(ctx, |ui| {
            ui.set_min_size(at.panel.size());
            ui.set_opacity(opacity);
            ui.painter().rect_filled(at.panel, 8., theme.bar_bg());
            #[cfg(target_arch = "wasm32")]
            let right = at.header.right();
            #[cfg(not(target_arch = "wasm32"))]
            let right = {
                let (left, highlight, full) = clip::save_buttons(ui, theme, at, device, session);
                if full {
                    command = UiCommand::ReplaySaveFullReplay;
                } else if highlight {
                    command = session.highlight_command();
                }
                left
            };
            let start = player.clip().start_time();
            let duration = (player.clip().end_time() - start).max(0.01);
            let now = player.replay_time();
            let p = ui.painter();
            let time = p.layout_job(clock(theme, now - start, duration, paused || slow, s));
            let y = at.header_y();
            let (clock_at, title_end) = if cfg!(target_arch = "wasm32") {
                let left = right - time.size().x;
                (pos2(left, y), left)
            } else {
                (pos2(at.header.left(), y + 18. * s), right)
            };
            p.galley(
                clock_at - vec2(0., time.size().y * 0.5),
                time,
                theme.text_primary(),
            );
            let mut title = status(theme, session, player, s);
            title.wrap.max_width = (title_end - at.header.left() - 16. * s).max(1.);
            title.wrap.max_rows = 1;
            title.wrap.break_anywhere = true;
            let title = p.layout_job(title);
            p.galley(
                pos2(at.header.left(), y - title.size().y * 0.5),
                title,
                theme.text_primary(),
            );
            let (seek, seeking) = timeline(ui, theme, at, session, (start, duration, now));
            let action = row.draw(ui, at.actions);
            for next in [action, seek] {
                if command == UiCommand::None {
                    command = next;
                }
            }
            (command, seeking)
        })
        .inner
}

fn orbit_tools(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    pad: PadStyle,
    s: f32,
    opacity: f32,
    top: f32,
) -> UiCommand {
    let controls = [
        (PromptGlyph::Fly, "Pan", UiCommand::None),
        (PromptGlyph::Orbit, "Orbit", UiCommand::None),
        (PromptGlyph::Zoom, "Zoom", UiCommand::None),
        (PromptGlyph::PhotoReset, "Center", UiCommand::ReplayRecenter),
    ];
    let tools = Rect::from_min_size(
        ctx.content_rect().min + vec2(10. * s, top),
        vec2(510., 38.) * s,
    );
    let row = ActionRow::new(ctx, theme, device, pad, &controls, s);
    egui::Area::new(egui::Id::unique("replay_orbit"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(tools.min)
        .default_size(tools.size())
        .show(ctx, |ui| {
            ui.set_min_size(tools.size());
            ui.set_opacity(opacity);
            ui.painter().rect_filled(tools, 8., theme.bar_bg());
            row.draw(ui, tools)
        })
        .inner
}

/// The moment, the camera and the speed. A pause keeps naming the slow
/// motion that Play goes back to.
fn status(
    theme: &UiTheme,
    session: &GameSession,
    player: &ReplayPlayer,
    s: f32,
) -> egui::text::LayoutJob {
    let shot = if player.is_free_orbit() {
        "Free orbit"
    } else if let Some(camera) = &session.replay.camera {
        camera.mode.label()
    } else {
        session
            .replay
            .frame
            .as_ref()
            .map_or("Director", |f| shot_kind_name(f.shot_kind))
    };
    let rate = session.replay_rate().map(|speed| {
        if speed < 0.85 {
            format!("{speed:.2}×")
        } else {
            format!("{speed:.1}×")
        }
    });
    let speed = match (player.is_paused(), rate) {
        (true, Some(rate)) => format!("Paused  {rate}"),
        (true, None) => "Paused".into(),
        (false, rate) => rate.unwrap_or_default(),
    };
    let ink = |color| egui::TextFormat::simple(FontId::proportional(15. * s), color);
    let mut job = egui::text::LayoutJob::default();
    let caption = session.replay.playback.caption(player.replay_time());
    #[cfg(not(target_arch = "wasm32"))]
    let (caption, shot) = session.friend_status().unwrap_or((caption, shot));
    job.append(caption, 0., ink(theme.text_primary()));
    job.append("   /   ", 0., ink(theme.text_muted()));
    job.append(shot, 0., ink(theme.text_primary()));
    job.append("   /   ", 0., ink(theme.text_muted()));
    job.append(&speed, 0., ink(theme.accent()));
    job
}

/// Milliseconds only help on a held or slowed frame. They blur at full speed.
fn clock(theme: &UiTheme, t: f64, duration: f64, exact: bool, s: f32) -> egui::text::LayoutJob {
    let ink = |size: f32, color| egui::TextFormat::simple(FontId::monospace(size * s), color);
    let mut job = egui::text::LayoutJob::default();
    let elapsed = if exact {
        format!("{t:.3}")
    } else {
        format!("{t:.1}")
    };
    job.append(&elapsed, 0., ink(15., theme.text_primary()));
    let total = format!(" / {duration:.1} s");
    job.append(&total, 0., ink(13., theme.text_muted()));
    job
}

/// The recorded event within reach of a tap. A crash also ends its jump, and
/// then the fall is what the player is looking for.
fn nearest(moments: &[Moment], at: f64, reach: f64) -> Option<(f64, &'static str)> {
    let mut best: Option<(f64, &'static str)> = None;
    for moment in moments {
        let ends = match *moment {
            Moment::Jump { takeoff, landing } => [(takeoff, "Takeoff"), (landing, "Landing")],
            Moment::Fall(t) => [(t, "Fall"); 2],
        };
        for (t, name) in ends {
            let off = (t - at).abs();
            if off <= reach && best.is_none_or(|(b, _)| off <= (b - at).abs()) {
                best = Some((t, name));
            }
        }
    }
    best
}

/// A jump occupies time. A fall happens at an instant. Use different
/// shapes so the two can be read without relying on colour. A tap close to
/// either goes to the recorded moment, and a drag follows the pointer.
fn timeline(
    ui: &Ui,
    theme: &UiTheme,
    at: &Layout,
    session: &GameSession,
    (start, duration, now): (f64, f64, f64),
) -> (UiCommand, bool) {
    #[cfg(not(target_arch = "wasm32"))]
    let moments = session.timeline_moments();
    #[cfg(target_arch = "wasm32")]
    let moments = &session.replay.playback.moments;
    let (s, track) = (at.s, at.track);
    if track.width() < 1. || duration <= 0. {
        return (UiCommand::None, false);
    }
    let response = ui
        .interact(
            track.expand2(vec2(8. * s, 0.)),
            ui.scope_id().with("time"),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let y = track.center().y + 3. * s;
    let x = |t: f64| track.left() + track.width() * ((t - start) / duration).clamp(0., 1.) as f32;
    let seconds = |px: f32| duration * f64::from(px / track.width());
    let rail = |from: f32, to: f32, half: f32, color: Color32| {
        let bar = Rect::from_min_max(pos2(from, y - half * s), pos2(to, y + half * s));
        p.rect_filled(bar, half * s, color);
    };
    let head = x(now);
    let press = response.interact_pointer_pos();
    let target = press.or_else(|| response.hover_pos()).map(|pointer| {
        let raw = start + seconds(pointer.x - track.left()).clamp(0., duration);
        let dragging = press.is_some() && ui.input(|i| i.pointer.is_decidedly_dragging());
        let snapped = if dragging {
            None
        } else {
            nearest(moments, raw, seconds(6. * s))
        };
        let inside = moments.iter().any(|m| {
            matches!(*m, Moment::Jump { takeoff, landing } if (takeoff..landing).contains(&raw))
        });
        match snapped {
            Some((t, name)) => (t, Some(name)),
            None => (raw, inside.then_some("Jump")),
        }
    });
    let active = target.is_some();
    let half = if active { 2.5 } else { 2. };
    rail(track.left(), track.right(), half, theme.outline());
    rail(track.left(), head, half, theme.accent());
    for moment in moments {
        match *moment {
            Moment::Jump { takeoff, landing } => {
                let (a, b, top) = (x(takeoff), x(landing), y - 9. * s);
                p.add(Shape::line(
                    vec![
                        pos2(a, top + 4. * s),
                        pos2(a, top),
                        pos2(b, top),
                        pos2(b, top + 4. * s),
                    ],
                    Stroke::new(1.8 * s, theme.accent()),
                ));
            }
            Moment::Fall(time) => {
                let tip = pos2(x(time), y - 4. * s);
                p.add(Shape::convex_polygon(
                    vec![tip, tip + vec2(-5., -8.) * s, tip + vec2(5., -8.) * s],
                    theme.accent_alert(),
                    Stroke::NONE,
                ));
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use crate::game::playback::Trim;
        let (from, to) = match session.replay.playback.trim {
            Trim::Off => (None, None),
            Trim::From(t) => (Some(t), None),
            Trim::Selected { start, end } => (Some(start), Some(end)),
        };
        if let Some(first) = from {
            let (a, b) = (x(first), x(to.unwrap_or(now)));
            let ink = theme.text_primary();
            rail(a.min(b), a.max(b), 3., ink);
            for mark in [from, to].into_iter().flatten() {
                rail(x(mark) - 1.8 * s, x(mark) + 1.8 * s, 6., ink);
            }
        }
    }
    // The stem finds the playhead under a marker or a hand.
    p.line_segment(
        [pos2(head, track.top() + s), pos2(head, y)],
        Stroke::new(2. * s, theme.text_primary()),
    );
    p.circle(
        pos2(head, y),
        if active { 6.5 } else { 5.5 } * s,
        theme.text_primary(),
        Stroke::new(1.5 * s, theme.panel_solid()),
    );
    let Some((time, name)) = target else {
        return (UiCommand::None, false);
    };
    p.line_segment(
        [pos2(x(time), y - 7. * s), pos2(x(time), y + 7. * s)],
        Stroke::new(1.5 * s, theme.text_primary()),
    );
    let label = match name {
        Some(name) => format!("{name}   {:.2} s", time - start),
        None => format!("{:.2} s", time - start),
    };
    let text = p.layout_no_wrap(label, FontId::proportional(14. * s), theme.text_primary());
    // Stay beside the pointer, but inside the panel at both ends.
    let half = text.size().x * 0.5 + 10. * s;
    if at.panel.left() + half > at.panel.right() - half {
        return (UiCommand::None, false);
    }
    let center = pos2(
        x(time).clamp(at.panel.left() + half, at.panel.right() - half),
        at.panel.top() - 19. * s,
    );
    let r = Rect::from_center_size(center, text.size());
    p.rect_filled(r.expand2(vec2(10., 5.) * s), 5., theme.panel_solid());
    p.galley(r.min, text, theme.text_primary());
    let seek = if press.is_some() {
        UiCommand::ReplayScrub(time)
    } else {
        UiCommand::None
    };
    (seek, true)
}

fn shot_kind_name(kind: ShotKind) -> &'static str {
    match kind {
        ShotKind::LongLensFollow => "Long lens follow",
        ShotKind::LowTracksidePan => "Low trackside pan",
        ShotKind::HelicopterOrbit => "Helicopter orbit",
        ShotKind::SprayInLens => "Spray in lens",
        ShotKind::LandingFromBelow => "Landing from below",
        ShotKind::SkiTip => "Ski tip",
        ShotKind::Helmet => "Helmet cam",
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
