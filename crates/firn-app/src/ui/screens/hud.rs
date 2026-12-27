use super::*;
use crate::game::TURNED_OVER;
use crate::ui::prompts::paint_badge;
use firn_sim::grind::{Exit, Mode as RailMode};
use glam::DVec2;

pub(super) fn draw_skiing(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let skier = session.ride.sim().map(|sim| &sim.skier);
    let switch = skier.is_some_and(|s| s.tricks.in_switch())
        && session.last_snapshot.mode == SkierMode::Skiing;
    let on_rail = session.slide.is_some_and(|s| s.exit.is_none());
    let aspect = screen.width() / screen.height().max(1.0);
    let mut cmd = UiCommand::None;

    // 1. 3D Pin beacon marker in the world.
    if let Some(pin) = session.ride.pin() {
        let pin_y = session.ride.hill.height(pin.x, pin.z);
        let pin_world = DVec3::new(pin.x, pin_y + 1.5, pin.z);
        let dist = (session.last_snapshot.com - DVec3::new(pin.x, pin_y, pin.z)).length();
        if let Some((u, v)) = session.last_view.project_uv(pin_world, aspect)
            && (0.02..=0.98).contains(&u)
            && (0.04..=0.92).contains(&v)
        {
            let px = pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            );
            paint_world_beacon(
                ctx,
                theme,
                px,
                "PIN",
                &session.settings.units.height_text(dist),
                theme.accent_warm(),
                scale,
            );
        }
    }

    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("skiing_hud"),
    ));

    if let Some(e) = &session.expedition {
        expedition::hud(&fg, theme, session, e, scale);
    }

    // 2. Minimal HUD (speed, slope angle and live wind/weather) when enabled.
    if session.settings.hud == HudMode::Minimal && session.camera.mode != CamMode::Scout {
        let snap = &session.last_snapshot;
        let (speed, speed_unit) = session.settings.units.speed(snap.velocity.length());
        let surf = session.ride.hill.surface(snap.com.x, snap.com.z);
        let ahead = if snap.velocity.length() > 1. {
            snap.velocity
        } else {
            snap.pelvis.forward()
        };
        // Bumps and quick turns would make the number flicker.
        let pitch = ctx.animate_value_with_time(
            egui::Id::unique("hud_pitch"),
            pitch(DVec2::new(surf.dhdx, surf.dhdz), ahead) as f32,
            0.2,
        );
        let wind = session.ride.air().at(snap.com, snap.time);
        let wind_speed = wind.x.hypot(wind.z);
        let show_wind = wind_speed >= 0.5 || session.ride.weather(snap.time).snow > 0.05;

        let hud_w = 216.0 * scale;
        let top_h = if show_wind { 22.0 * scale } else { 0.0 };
        let hud_h = 66.0 * scale + top_h;
        let rect = Rect::from_min_size(
            pos2(
                screen.left() + 24.0 * scale,
                screen.bottom() - hud_h - 48.0 * scale,
            ),
            vec2(hud_w, hud_h),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.75 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(64, 174, 240, 145)),
        );
        let stripe = Rect::from_min_max(rect.min, pos2(rect.left() + 6.0 * scale, rect.max.y));
        paint_slant_rect(
            &fg,
            stripe,
            theme.slant * 0.75 * scale,
            theme.accent(),
            Stroke::NONE,
        );

        let body_top = rect.top() + top_h;
        if show_wind {
            let cy = rect.top() + top_h * 0.5 + 1.0 * scale;
            let weather = session.active_weather().name.to_uppercase();
            fg.text(
                pos2(rect.left() + 22.0 * scale, cy),
                Align2::LEFT_CENTER,
                weather,
                FontId::proportional(10.2 * scale),
                Color32::from_rgb(204, 226, 248),
            );
            if wind_speed >= 0.5 {
                let speed_txt = session.settings.units.speed_text(wind_speed);
                let text_x = rect.right() - 10.0 * scale;
                let g = fg.layout_no_wrap(
                    speed_txt,
                    FontId::monospace(10.0 * scale),
                    theme.text_primary(),
                );
                let tw = g.size().x;
                fg.galley(
                    pos2(text_x - tw, cy - g.size().y * 0.5),
                    g,
                    theme.text_primary(),
                );
                // Wind arrow relative to camera view heading (up = tailwind, down = headwind).
                let fwd = session
                    .last_view
                    .direction
                    .with_y(0.0)
                    .normalize_or(DVec3::Z);
                let right = fwd.cross(DVec3::Y).normalize_or(DVec3::X);
                let wx = (wind.dot(right) / wind_speed) as f32;
                let wy = -(wind.dot(fwd) / wind_speed) as f32;
                let dir = vec2(wx, wy).normalized();
                let perp = dir.rot90();
                let center = pos2(text_x - tw - 11.0 * scale, cy);
                let r = 5.0 * scale;
                let tip = center + dir * r;
                let tail = center - dir * r;
                let head = center + dir * (r * 0.15);
                let col = theme.accent();
                fg.line_segment([tail, tip], Stroke::new(1.5 * scale, col));
                fg.line_segment(
                    [tip, head + perp * (r * 0.55)],
                    Stroke::new(1.5 * scale, col),
                );
                fg.line_segment(
                    [tip, head - perp * (r * 0.55)],
                    Stroke::new(1.5 * scale, col),
                );
            }
            fg.line_segment(
                [
                    pos2(rect.left() + 14.0 * scale, body_top),
                    pos2(rect.right() - 8.0 * scale, body_top),
                ],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 160, 220, 70)),
            );
        }

        // Speed number + label.
        fg.text(
            pos2(rect.left() + 22.0 * scale, body_top + 28.0 * scale),
            Align2::LEFT_CENTER,
            format!("{speed:02.0}"),
            FontId::monospace(30.0 * scale),
            theme.text_primary(),
        );
        fg.text(
            pos2(rect.left() + 22.0 * scale, rect.bottom() - 12.0 * scale),
            Align2::LEFT_CENTER,
            speed_unit.to_uppercase(),
            FontId::proportional(10.5 * scale),
            theme.accent(),
        );

        if switch {
            fg.text(
                pos2(rect.left() + 103.0 * scale, rect.bottom() - 12.0 * scale),
                Align2::RIGHT_CENTER,
                "SWITCH",
                FontId::proportional(10.5 * scale),
                theme.accent_warm(),
            );
        }

        // Divider + slope angle.
        let div_x = rect.left() + 114.0 * scale;
        fg.line_segment(
            [
                pos2(div_x + 4.0 * scale, body_top + 12.0 * scale),
                pos2(div_x, rect.bottom() - 12.0 * scale),
            ],
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(110, 160, 220, 110)),
        );
        fg.text(
            pos2(div_x + 16.0 * scale, body_top + 28.0 * scale),
            Align2::LEFT_CENTER,
            signed(pitch.to_degrees()),
            FontId::monospace(26.0 * scale),
            theme.accent_warm(),
        );
        fg.text(
            pos2(div_x + 16.0 * scale, rect.bottom() - 12.0 * scale),
            Align2::LEFT_CENTER,
            "SLOPE",
            FontId::proportional(10.5 * scale),
            theme.text_muted(),
        );
        // The ground from the side, on the way to the right.
        let (mid, half) = (
            pos2(rect.right() - 26.0 * scale, rect.bottom() - 13.0 * scale),
            10.0 * scale,
        );
        let lean = vec2(pitch.cos(), -pitch.sin()) * half;
        fg.line_segment(
            [mid - vec2(half, 0.0), mid + vec2(half, 0.0)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 160, 220, 110)),
        );
        fg.line_segment(
            [mid - lean, mid + lean],
            Stroke::new(2.0 * scale, theme.accent_warm()),
        );
    }

    // The clock of a race course.
    if !session.scout_from_overview && session.last_snapshot.mode != SkierMode::Crashed {
        let hands = (device, session.pad_style());
        race::draw(
            &fg,
            theme,
            &session.race,
            &session.settings.bests,
            hands,
            scale,
        );
    }

    if session.camera.mode != CamMode::Scout {
        let live = session.settings.hud == HudMode::Minimal;
        let air = &session.last_snapshot.trick;
        // A trim is no trick to talk about, also not on top of the slope of the landing.
        let [spin, flip] = air.turned;
        let over = flip.abs() > TURNED_OVER;
        let turns = air.on && (spin.abs() > 0.5 || over);
        if session.says_let_go() {
            let words = ["Let go to land", ""].map(String::from);
            draw_note(&fg, theme, screen, words, theme.accent(), 1.0, scale);
        } else if live && (turns || air.grab.is_some()) {
            let move_name = if over && flip.abs() > spin.abs() {
                if flip < 0. {
                    "BACKFLIP".into()
                } else {
                    "FRONTFLIP".into()
                }
            } else if spin.abs() > 0.5 {
                let degrees = (spin.to_degrees().abs() / 15.).floor() * 15.;
                format!("{degrees:.0}°")
            } else {
                "AIR".into()
            };
            // Players who know the words still like to be told the moment.
            let grab = if session.lets_go_now() {
                "LET GO".into()
            } else {
                air.grab.map_or(String::new(), |g| g.name().to_uppercase())
            };
            draw_note(
                &fg,
                theme,
                screen,
                [move_name, grab],
                theme.accent(),
                1.,
                scale,
            );
        } else if live
            && let Some(slide) = session.slide
            && slide.metres > 0.1
        {
            let name = slide
                .rail
                .and_then(|i| session.ride.hill.rails().get(i))
                .map_or("RAIL", |r| r.plan.name.as_str());
            let snap = &session.last_snapshot;
            let (label, fade) = match slide.exit {
                Some((exit, at)) => {
                    let word = match exit {
                        Exit::Pop => "POP OUT",
                        Exit::Side => "STEP OFF",
                        Exit::End => "RIDE OFF",
                        Exit::Lost => "SLIP",
                    };
                    (word, ((1.15 - (snap.time - at)) / 0.3).clamp(0., 1.) as f32)
                }
                None if snap.grind.yaw.sin().abs() > 0.68 => ("SLIDE", 1.),
                None => ("50-50", 1.),
            };
            let (length, unit) = session.settings.units.height(slide.metres);
            let words = [name.to_uppercase(), format!("{label}   {length:.1} {unit}")];
            draw_note(&fg, theme, screen, words, theme.accent(), fade, scale);
        } else if let Some((trick, landed, left)) = session.trick_note {
            draw_trick(&fg, theme, screen, (trick, landed), left, scale);
        }
    }

    // 3. Scout mode badge.
    if session.camera.mode == CamMode::Scout {
        let badge = Rect::from_min_size(
            pos2(screen.left() + 26.0 * scale, screen.top() + 22.0 * scale),
            vec2(210.0 * scale, 38.0 * scale),
        );
        paint_slant_rect(
            &fg,
            badge,
            theme.slant * 0.65 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, theme.accent()),
        );
        fg.text(
            badge.center(),
            Align2::CENTER_CENTER,
            "SCOUT CAMERA",
            FontId::proportional(14.0 * scale),
            theme.accent(),
        );
    }

    // 4. Hold-to-restart radial ring (SPEC 14, shell.md #3).
    if session.restart_hold_progress > 0.01 {
        let center = pos2(screen.center().x, screen.bottom() - 128.0 * scale);
        let radius = 32.0 * scale;
        fg.circle_filled(center, radius + 6.0 * scale, theme.panel_bg());
        fg.circle_stroke(
            center,
            radius,
            Stroke::new(
                5.0 * scale,
                Color32::from_rgba_unmultiplied(64, 102, 152, 160),
            ),
        );
        let steps = 40;
        let sweep = session.restart_hold_progress.clamp(0.0, 1.0) * TAU;
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = -std::f32::consts::FRAC_PI_2 + sweep * t;
            pts.push(pos2(
                center.x + a.cos() * radius,
                center.y + a.sin() * radius,
            ));
        }
        fg.add(Shape::line(
            pts,
            Stroke::new(5.5 * scale, theme.accent_warm()),
        ));
        let label = if session.ride.pin().is_some() {
            "RETURN TO PIN"
        } else {
            "RESTART"
        };
        fg.text(
            center,
            Align2::CENTER_CENTER,
            format!("{:2.0}%", session.restart_hold_progress * 100.0),
            FontId::monospace(13.0 * scale),
            theme.text_primary(),
        );
        let label_w = (label.len() as f32 * 8.2 + 22.0) * scale;
        let label_rect = Rect::from_center_size(
            pos2(center.x, center.y + radius + 20.0 * scale),
            vec2(label_w, 24.0 * scale),
        );
        paint_slant_rect(
            &fg,
            label_rect,
            4.5 * scale,
            Color32::from_rgba_unmultiplied(8, 18, 40, 232),
            Stroke::new(1.2, theme.accent_warm()),
        );
        fg.text(
            label_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5 * scale),
            theme.accent_warm(),
        );
    }

    // 5. The edge of the map is near. Past it the run starts again.
    let at = session.last_snapshot.com;
    let map = session.ride.hill.bounds();
    let room = (at.x - map.min_x)
        .min(map.max_x - at.x)
        .min(map.max_z - at.z);
    // About 90 m on the mountain, and 10 m on the narrow test hill.
    let near = 0.028 * (map.max_x - map.min_x);
    if room < near && session.last_snapshot.mode != SkierMode::Crashed {
        let msg = "EDGE OF THE MAP  -  TURN BACK";
        let galley = fg.layout_no_wrap(
            msg.to_owned(),
            FontId::proportional(18.0 * scale),
            theme.accent_warm(),
        );
        let box_rect = Rect::from_center_size(
            pos2(screen.center().x, screen.top() + 84.0 * scale),
            vec2(galley.size().x + 44.0 * scale, 36.0 * scale),
        );
        paint_slant_rect(
            &fg,
            box_rect,
            theme.slant * 0.6 * scale,
            theme.panel_bg(),
            Stroke::new(1.8 * scale, theme.accent_warm()),
        );
        fg.galley(
            box_rect.center() - galley.size() * 0.5,
            galley,
            theme.accent_warm(),
        );
    }

    // 6. Crash banner with instant Replay & Restart buttons. Not for a slip that
    // is over in a second, and gone as soon as the skier gets up.
    if session
        .expedition
        .as_ref()
        .is_some_and(|e| e.outcome.is_some())
    {
        return cmd;
    }
    let down = session.last_snapshot.mode == SkierMode::Crashed;
    let long = session.crash_timer > 1.3 && session.last_snapshot.rise == 0.0;
    if !session.scout_from_overview && down && long {
        let bw = 420.0 * scale;
        let bh = 96.0 * scale;
        let rect = Rect::from_center_size(
            pos2(screen.center().x, screen.bottom() - 104.0 * scale),
            vec2(bw, bh),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.7 * scale,
            theme.panel_bg(),
            Stroke::new(2.0 * scale, theme.accent_alert()),
        );
        paint_italic_wordmark(
            &fg,
            pos2(rect.left() + 22.0 * scale, rect.top() + 14.0 * scale),
            "CRASHED",
            22.0 * scale,
            theme.accent_alert(),
            Color32::from_rgba_unmultiplied(0, 0, 0, 180),
        );
        // Nobody gets up without it, so it stands where the eyes are.
        let at = pos2(rect.center().x + 20.0 * scale, rect.top() + 27.0 * scale);
        let glyph = PromptGlyph::Confirm;
        let wide = paint_badge(&fg, theme, at, glyph, device, session.pad_style(), scale);
        fg.text(
            at + vec2(wide + 8.0 * scale, 0.0),
            Align2::LEFT_CENTER,
            "GET UP",
            FontId::proportional(17.0 * scale),
            theme.text_primary(),
        );
        egui::Area::new(egui::Id::unique("crash_actions"))
            .fade_in(false)
            .fixed_pos(pos2(rect.left() + 20.0 * scale, rect.top() + 50.0 * scale))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if slant_tab(ui, theme, "RESTART NOW", false, scale).clicked() {
                        cmd = UiCommand::RestartRun;
                    }
                    if slant_tab(ui, theme, "WATCH REPLAY", false, scale).clicked() {
                        cmd = UiCommand::EnterReplay;
                    }
                });
            });
    }

    // 7. Device-aware prompt bar.
    if session.camera.mode == CamMode::Scout && session.scout_from_overview {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::Orbit, "Fly / Look"),
                (PromptGlyph::Zoom, "Up / Down"),
                (PromptGlyph::Confirm, "Drop In"),
                (PromptGlyph::Back, "Back to Overview"),
            ],
            scale,
        );
    } else if session.last_snapshot.mode == SkierMode::Crashed {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::Confirm, "Get Up"),
                (PromptGlyph::TapRestart, "Restart Now"),
                (PromptGlyph::ActionY, "Watch Replay"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    } else if session.lap_over() {
        // Shown to everybody: nobody should have to ask what to do down here.
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::HoldRestart, "Again from the Top"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    } else if session.settings.button_hints {
        let on_wall = skier.is_some_and(|s| s.ride.on());
        let rail = on_rail || skier.is_some_and(|s| s.grind.mode == RailMode::Aim);
        let snap = &session.last_snapshot;
        let mut items = if rail {
            vec![
                (PromptGlyph::Turn, "Tap to turn, hold to spin"),
                (PromptGlyph::Pop, "Pop off"),
                (PromptGlyph::Slow, "Slow"),
            ]
        } else if snap.trick.on
            || snap.trick.grab.is_some()
            || on_wall && snap.mode == SkierMode::Airborne
        {
            vec![
                (PromptGlyph::Spin, "Spin"),
                (PromptGlyph::Flip, "Flip"),
                (PromptGlyph::Grab, "Grab"),
            ]
        } else if on_wall {
            vec![
                (PromptGlyph::Turn, "Ride wall"),
                (PromptGlyph::Pop, "Pop at lip"),
                (PromptGlyph::Spin, "Spin"),
                (PromptGlyph::Flip, "Flip"),
            ]
        } else if snap.velocity.length() < 2.5 {
            vec![(PromptGlyph::Turn, "Turn"), (PromptGlyph::Go, "Go")]
        } else {
            vec![
                (PromptGlyph::Turn, "Turn"),
                (PromptGlyph::Slow, "Brake"),
                (PromptGlyph::Pop, "Pop"),
                (
                    PromptGlyph::Switch,
                    if switch { "Face forward" } else { "Switch" },
                ),
            ]
        };
        let restart = if session.ride.pin().is_some() {
            "Return to Pin"
        } else {
            "Restart"
        };
        if session.expedition.is_none() {
            items.push((PromptGlyph::HoldRestart, restart));
        }
        items.extend([
            (PromptGlyph::Camera, "Camera"),
            (PromptGlyph::Pause, "Pause"),
        ]);
        paint_prompt_bar(ctx, theme, device, session.pad_style(), &items, scale);
    }

    cmd
}

/// The name of a trick and how it was landed, high up where the skier is not.
fn draw_trick(
    fg: &egui::Painter,
    theme: &UiTheme,
    screen: Rect,
    (trick, landed): (Trick, Landed),
    left: f32,
    scale: f32,
) {
    let fade = (left / 0.35).min(1.0);
    let (word, color) = match landed {
        Landed::Clean => ("CLEAN", theme.accent()),
        Landed::Sketchy => ("SKETCHY", theme.accent_warm()),
        Landed::Bail => ("BAIL", theme.accent_alert()),
    };
    let words = [trick.name().to_uppercase(), word.into()];
    draw_note(fg, theme, screen, words, color, fade, scale);
}

/// A few words high up, and one more behind them in `color`.
fn draw_note(
    fg: &egui::Painter,
    theme: &UiTheme,
    screen: Rect,
    [name, word]: [String; 2],
    color: Color32,
    fade: f32,
    scale: f32,
) {
    let line = |text: String, size: f32, color: Color32| {
        let font = FontId::proportional(size * scale);
        fg.layout_no_wrap(text, font, color.gamma_multiply(fade))
    };
    let name = line(name, 21.0, theme.text_primary());
    let gap = if word.is_empty() { 0.0 } else { 14.0 * scale };
    let word = line(word, 14.0, color);
    let wide = name.size().x + gap + word.size().x;
    let middle = pos2(screen.center().x, screen.top() + 132.0 * scale);
    let rect = Rect::from_center_size(middle, vec2(wide + 44.0 * scale, 38.0 * scale));
    paint_slant_rect(
        fg,
        rect,
        theme.slant * 0.6 * scale,
        theme.panel_bg().gamma_multiply(fade),
        Stroke::new(1.6 * scale, color.gamma_multiply(fade)),
    );
    let start = middle - vec2(0.5 * wide, 0.0);
    let after = start + vec2(name.size().x + gap, 0.0);
    fg.galley(start - vec2(0.0, 0.5 * name.size().y), name, Color32::WHITE);
    fg.galley(after - vec2(0.0, 0.5 * word.size().y), word, Color32::WHITE);
}

/// How steep the ground is on the way `ahead`, rad. Below zero it goes down.
fn pitch(grade: DVec2, ahead: DVec3) -> f64 {
    let way = DVec2::new(ahead.x, ahead.z).normalize_or_zero();
    grade.dot(way).atan()
}

/// Whole degrees with a sign, and none on the flat.
fn signed(degrees: f32) -> String {
    match degrees.round() as i32 {
        0 => "0°".into(),
        d if d < 0 => format!("−{}°", -d),
        d => format!("+{d}°"),
    }
}

#[cfg(test)]
#[test]
fn slope_has_the_sign_of_the_way_ahead() {
    let falls_to_z = DVec2::new(0., -1.);
    let shown = |ahead| signed(pitch(falls_to_z, ahead).to_degrees() as f32);
    assert_eq!(
        [DVec3::Z, -DVec3::Z, DVec3::X].map(shown),
        ["−45°", "+45°", "0°"]
    );
}
