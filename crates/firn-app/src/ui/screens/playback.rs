use super::*;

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
        session.playback.wake();
    }
    let opacity = session.playback.opacity(session.settings.reduced_motion);
    if opacity <= 0. {
        return UiCommand::None;
    }
    let Some(player) = &session.replay_player else {
        return UiCommand::None;
    };
    let orbit = player.is_free_orbit();
    let shot = if orbit {
        "Free orbit"
    } else if let Some(camera) = &session.replay_camera {
        camera.mode.label()
    } else {
        session
            .last_replay_frame
            .as_ref()
            .map_or("Director", |f| shot_kind_name(f.shot_kind))
    };
    let speed = session
        .last_replay_frame
        .as_ref()
        .map_or(1., |f| f.playback_speed);
    let paused = player.is_paused();
    let rate = if paused {
        "Paused".to_owned()
    } else if speed < 0.85 {
        format!("{speed:.2}×")
    } else {
        format!("{speed:.1}×")
    };
    let mut actions = vec![
        (
            PromptGlyph::Confirm,
            if paused { "Play" } else { "Pause" },
            UiCommand::ReplayTogglePause,
        ),
        (
            PromptGlyph::SlowMo,
            if player.manual_slow_motion() {
                "Auto speed"
            } else {
                "Slow"
            },
            UiCommand::ReplayToggleSlowMo,
        ),
        (PromptGlyph::PrevShot, "Previous", UiCommand::ReplayPrevShot),
        (PromptGlyph::NextShot, "Next", UiCommand::ReplayNextShot),
        (PromptGlyph::ReplayView, "View", UiCommand::ReplayNextView),
        (
            PromptGlyph::FreeOrbit,
            if orbit { "Follow" } else { "Free orbit" },
            UiCommand::ReplayToggleOrbit,
        ),
    ];
    if !orbit {
        actions.push((PromptGlyph::Scrub, "Scrub", UiCommand::None));
    }
    if paused {
        actions.push((PromptGlyph::ReplayStep, "Frame", UiCommand::None));
    }
    actions.push((
        PromptGlyph::PhotoMode,
        "Photo",
        UiCommand::Photo(crate::game::photo::Command::Open),
    ));
    actions.push((PromptGlyph::Back, "Exit", UiCommand::ExitReplay));
    // Keep the strip still when the camera, input device or play state changes.
    let screen = ctx.content_rect();
    let s = scale.min(screen.width() / 810.);
    let size = vec2((1030. * s).min(screen.width() - 28. * s), 69. * s);
    let panel = Rect::from_center_size(
        screen.center_bottom() - vec2(0., 7. * s + size.y * 0.5),
        size,
    );
    // Keep the skier's boots and the transport clear at close range.
    // Manual hints fade with the rest of the replay tools.
    let mut orbit_action = UiCommand::None;
    if orbit {
        let controls = [
            (PromptGlyph::Fly, "Pan", UiCommand::None),
            (PromptGlyph::Orbit, "Orbit", UiCommand::None),
            (PromptGlyph::Zoom, "Zoom", UiCommand::None),
            (PromptGlyph::PhotoReset, "Center", UiCommand::ReplayRecenter),
        ];
        let tools = Rect::from_min_size(screen.min + vec2(10., 10.) * s, vec2(510., 38.) * s);
        let row = crate::ui::prompts::ActionRow::new(
            ctx,
            theme,
            device,
            session.pad_style(),
            &controls,
            s,
        );
        orbit_action = egui::Area::new(egui::Id::unique("replay_orbit"))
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
            .inner;
    }
    let row =
        crate::ui::prompts::ActionRow::new(ctx, theme, device, session.pad_style(), &actions, s);
    egui::Area::new(egui::Id::unique("replay_transport"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(panel.min)
        .default_size(panel.size())
        .show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_opacity(opacity);
            let p = ui.painter();
            p.rect_filled(panel, 8., theme.bar_bg());
            let top = Rect::from_min_size(panel.min, vec2(size.x, 31. * s));
            let y = top.center().y + s;
            let caption = session.playback.caption(player.replay_time());
            let title = p.text(
                pos2(top.left() + 20. * s, y),
                Align2::LEFT_CENTER,
                format!("{caption}   /   {shot}   /   {rate}"),
                FontId::proportional(15. * s),
                theme.text_primary(),
            );
            let start = player.clip().start_time();
            let duration = (player.clip().end_time() - start).max(0.01);
            let t = player.replay_time() - start;
            let time = p.text(
                pos2(top.right() - 20. * s, y),
                Align2::RIGHT_CENTER,
                if paused {
                    format!("{t:.3} / {duration:.1} s")
                } else {
                    format!("{t:.1} / {duration:.1} s")
                },
                FontId::monospace(13. * s),
                theme.text_muted(),
            );
            // Keep the track fixed across automatic shot and speed changes.
            let track = Rect::from_min_max(
                pos2(
                    (top.left() + 304. * s).max(title.right() + 18. * s),
                    top.top(),
                ),
                pos2(
                    (top.right() - 164. * s).min(time.left() - 18. * s),
                    top.bottom(),
                ),
            );
            let seek = timeline(
                ui,
                theme,
                track,
                &session.playback.moments,
                (start, duration, t),
                s,
            );
            let action = row.draw(ui, Rect::from_min_max(top.left_bottom(), panel.max));
            if orbit_action != UiCommand::None {
                orbit_action
            } else if action != UiCommand::None {
                action
            } else {
                seek
            }
        })
        .inner
}

/// A jump occupies time. A fall happens at an instant. Use different
/// shapes so the two can be read without relying on colour.
fn timeline(
    ui: &mut Ui,
    theme: &UiTheme,
    track: Rect,
    moments: &[crate::game::playback::Moment],
    (start, duration, t): (f64, f64, f64),
    s: f32,
) -> UiCommand {
    use crate::game::playback::Moment;
    let response = ui
        .interact(
            track.expand2(vec2(8. * s, 0.)),
            ui.scope_id().with("time"),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let y = track.center().y;
    let x = |dt: f64| track.left() + track.width() * (dt / duration).clamp(0., 1.) as f32;
    let at = |px: f32| duration * f64::from(((px - track.left()) / track.width()).clamp(0., 1.));
    let now = pos2(x(t), y);
    p.line_segment(
        [track.left_center(), track.right_center()],
        Stroke::new(3. * s, theme.outline()),
    );
    p.line_segment(
        [track.left_center(), now],
        Stroke::new(3. * s, theme.accent()),
    );
    let hover = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos());
    let mut label = None;
    for moment in moments {
        let (left, right, name) = match *moment {
            Moment::Jump { takeoff, landing } => {
                let a = x(takeoff - start);
                let b = x(landing - start);
                let top = y - 8. * s;
                p.add(Shape::line(
                    vec![
                        pos2(a, top + 3. * s),
                        pos2(a, top),
                        pos2(b, top),
                        pos2(b, top + 3. * s),
                    ],
                    Stroke::new(1.8 * s, theme.accent()),
                ));
                (a, b, "Jump")
            }
            Moment::Fall(time) => {
                let a = x(time - start);
                let top = pos2(a, y - 5. * s);
                p.add(Shape::convex_polygon(
                    vec![top, top + vec2(-5., -7.) * s, top + vec2(5., -7.) * s],
                    theme.accent_alert(),
                    Stroke::NONE,
                ));
                (a, a, "Fall")
            }
        };
        if hover.is_some_and(|h| (left - 6. * s..=right + 6. * s).contains(&h.x)) {
            label = Some(name);
        }
    }
    p.circle_filled(now, 5. * s, theme.text_primary());
    if let Some(h) = hover {
        let preview = match label {
            Some(name) => format!("{name}   {:.1} s", at(h.x)),
            None => format!("{:.1} s", at(h.x)),
        };
        let text = p.layout_no_wrap(preview, FontId::proportional(14. * s), theme.text_primary());
        let r = Rect::from_center_size(
            pos2(h.x.clamp(track.left(), track.right()), y - 40. * s),
            text.size(),
        );
        p.rect_filled(r.expand2(vec2(10., 5.) * s), 5., theme.panel_solid());
        p.galley(r.min, text, theme.text_primary());
    }
    response
        .interact_pointer_pos()
        .map_or(UiCommand::None, |pt| {
            UiCommand::ReplayScrub(start + at(pt.x))
        })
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
