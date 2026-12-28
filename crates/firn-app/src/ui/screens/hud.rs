use super::*;
use crate::game::TURNED_OVER;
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

    if session.settings.hud == HudMode::Minimal {
        map::bearing(ctx, theme, session, scale);
    }

    // 1. 3D Pin beacon marker in the world.
    if let Some(pin) = session.ride.pin() {
        let pin_y = session.ride.hill.height(pin.x, pin.z);
        let pin_world = DVec3::new(pin.x, pin_y + 1.5, pin.z);
        let dist = (session.last_snapshot.com - DVec3::new(pin.x, pin_y, pin.z)).length();
        // At the pin the beacon would land on the skier's back.
        if dist > 6.
            && let Some((u, v)) = session.last_view.project_uv(pin_world, aspect)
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
                "Pin",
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

    // 2. Speed, live weather and a warning when climbing.
    if session.settings.hud == HudMode::Minimal && session.camera.mode != CamMode::Scout {
        let snap = &session.last_snapshot;
        let (speed, speed_unit) = session.settings.units.speed(snap.velocity.length());
        let uphill = if snap.mode == SkierMode::Skiing && !on_rail {
            let surf = session.ride.hill.surface(snap.com.x, snap.com.z);
            uphill_degrees(DVec2::new(surf.dhdx, surf.dhdz), snap.velocity)
        } else {
            None
        };
        let wind = session.ride.air().at(snap.com, snap.time);
        let wind_speed = wind.x.hypot(wind.z);
        let show_wind = wind_speed >= 0.5 || session.ride.weather(snap.time).snow > 0.05;

        let hud_w = if show_wind || uphill.is_some() {
            222.
        } else {
            132.
        } * scale;
        let hud_h = if show_wind { 79. } else { 51. } * scale;
        let hints =
            session.settings.button_hints || session.lap_over() || snap.mode == SkierMode::Crashed;
        let bottom = screen.bottom()
            - (if snap.mode == SkierMode::Crashed {
                84.
            } else if hints {
                58.
            } else {
                22.
            }) * scale;
        let rect = Rect::from_min_size(
            pos2(screen.left() + 22. * scale, bottom - hud_h),
            vec2(hud_w, hud_h),
        );
        fg.rect_filled(rect, 8., theme.bar_bg());
        let left = rect.left() + 15. * scale;
        let right = rect.right() - 15. * scale;
        let center = rect.top() + 25. * scale;
        let speed_rect = fg.text(
            pos2(left, center),
            Align2::LEFT_CENTER,
            format!("{speed:.0}"),
            FontId::monospace(30. * scale),
            theme.text_primary(),
        );
        fg.text(
            pos2(speed_rect.right() + 6. * scale, center + 5. * scale),
            Align2::LEFT_CENTER,
            speed_unit,
            FontId::proportional(14. * scale),
            theme.text_muted(),
        );
        if let Some(degrees) = uphill {
            fg.text(
                pos2(right, center),
                Align2::RIGHT_CENTER,
                format!("Uphill +{degrees}°"),
                FontId::proportional(17. * scale),
                theme.accent_warm(),
            );
        }
        if switch {
            let tag = Rect::from_min_size(
                rect.left_top() - vec2(0., 32.) * scale,
                vec2(77., 27.) * scale,
            );
            fg.rect_filled(tag, 5., theme.panel_bg());
            fg.text(
                tag.center(),
                Align2::CENTER_CENTER,
                "Switch",
                FontId::proportional(15. * scale),
                theme.accent_warm(),
            );
        }
        if show_wind {
            let cy = rect.bottom() - 17. * scale;
            fg.hline(
                left..=right,
                rect.top() + 46. * scale,
                Stroke::new(1., theme.outline()),
            );
            fg.text(
                pos2(left, cy),
                Align2::LEFT_CENTER,
                session.active_weather().name,
                FontId::proportional(13. * scale),
                theme.text_muted(),
            );
            if wind_speed >= 0.5 {
                let speed_txt = session.settings.units.speed_text(wind_speed);
                let text_x = right;
                let tw = fg
                    .text(
                        pos2(text_x, cy),
                        Align2::RIGHT_CENTER,
                        speed_txt,
                        FontId::proportional(13. * scale),
                        theme.text_primary(),
                    )
                    .width();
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
        }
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
                    "Backflip".into()
                } else {
                    "Frontflip".into()
                }
            } else if spin.abs() > 0.5 {
                let degrees = (spin.to_degrees().abs() / 15.).floor() * 15.;
                format!("{degrees:.0}°")
            } else {
                "Air".into()
            };
            // Players who know the words still like to be told the moment.
            let grab = if session.lets_go_now() {
                "Let go".into()
            } else {
                air.grab.map_or(String::new(), |g| g.name().to_string())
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
                .map_or("Rail", |r| r.plan.name.as_str());
            let snap = &session.last_snapshot;
            let (label, fade) = match slide.exit {
                Some((exit, at)) => {
                    let word = match exit {
                        Exit::Pop => "Pop out",
                        Exit::Side => "Step off",
                        Exit::End => "Ride off",
                        Exit::Lost => "Slip",
                    };
                    (word, ((1.15 - (snap.time - at)) / 0.3).clamp(0., 1.) as f32)
                }
                None if snap.grind.yaw.sin().abs() > 0.68 => ("Slide", 1.),
                None => ("50-50", 1.),
            };
            let (length, unit) = session.settings.units.height(slide.metres);
            let words = [name.to_uppercase(), format!("{label}   {length:.1} {unit}")];
            draw_note(&fg, theme, screen, words, theme.accent(), fade, scale);
        } else if let Some((trick, landed, left)) = session.trick_note {
            draw_trick(&fg, theme, screen, (trick, landed), left, scale);
        }
    }

    if session.camera.mode == CamMode::Scout {
        let run = session.drop_infos.get(session.settings.drop_index);
        let title = if session.scout_from_overview
            && let Some(info) = run
        {
            format!("Scouting   /   {}", info.name)
        } else {
            "Scout camera".to_owned()
        };
        let text = fg.layout_no_wrap(
            title,
            FontId::proportional(18. * scale),
            theme.text_primary(),
        );
        let size = text.size() + vec2(30., 20.) * scale;
        let r = Rect::from_min_size(screen.min + vec2(22., 20.) * scale, size);
        fg.rect_filled(r, 7., theme.panel_bg());
        fg.galley(r.center() - text.size() * 0.5, text, theme.text_primary());
    }

    // 4. Hold-to-restart radial ring (SPEC 14, shell.md #3).
    if session.restart_hold_progress > 0.01 {
        let center = screen.right_bottom() - vec2(105., 128.) * scale;
        let radius = 32.0 * scale;
        fg.circle_filled(center, radius + 6.0 * scale, theme.panel_bg());
        fg.circle_stroke(center, radius, Stroke::new(5.0 * scale, theme.outline()));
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
            "Return to pin"
        } else {
            "Restart"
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
        fg.rect_filled(label_rect, 4., theme.panel_bg());
        fg.text(
            label_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14. * scale),
            theme.text_primary(),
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
        let msg = "Edge of the map. Turn back.";
        let galley = fg.layout_no_wrap(
            msg.to_owned(),
            FontId::proportional(18.0 * scale),
            theme.accent_warm(),
        );
        let box_rect = Rect::from_center_size(
            pos2(screen.center().x, screen.top() + 84.0 * scale),
            vec2(galley.size().x + 44.0 * scale, 36.0 * scale),
        );
        fg.rect_filled(box_rect, 6., theme.panel_bg());
        fg.galley(
            box_rect.center() - galley.size() * 0.5,
            galley,
            theme.accent_warm(),
        );
    }

    // Only offer actions the current run accepts. An expedition resolves
    // at the hut, and a fall already in recovery needs no second prompt.
    if session
        .expedition
        .as_ref()
        .is_some_and(|e| e.outcome.is_some())
    {
        return cmd;
    }
    if session.camera.mode == CamMode::Scout && session.scout_from_overview {
        cmd = action_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::Fly, "Fly", UiCommand::None),
                (PromptGlyph::Orbit, "Look", UiCommand::None),
                (
                    PromptGlyph::Zoom,
                    if device == InputDevice::Gamepad {
                        "Down / up"
                    } else {
                        "Up / down"
                    },
                    UiCommand::None,
                ),
                (PromptGlyph::Confirm, "Drop in", UiCommand::DropIn),
                (PromptGlyph::Back, "Back to runs", UiCommand::Back),
            ],
            scale,
        );
    } else if session.last_snapshot.mode == SkierMode::Crashed {
        // The first part of a fall ignores inputs carried over from skiing.
        if session.last_snapshot.rise == 0. && session.crash_timer > 0.35 {
            let mut items = vec![(PromptGlyph::Confirm, "Get up", UiCommand::GetUp)];
            if session.expedition.is_none() {
                items.push((PromptGlyph::TapRestart, "Restart", UiCommand::RestartRun));
            }
            if session.crash_timer > 0.6 {
                items.push((PromptGlyph::ActionY, "Watch replay", UiCommand::EnterReplay));
            }
            items.push((PromptGlyph::Pause, "Pause", UiCommand::Pause));
            cmd = action_bar(ctx, theme, device, session.pad_style(), &items, scale);
        }
    } else if let Some(lift) = session.nearby_lift() {
        let name = &session.mapped_place().lines[lift.drop].0;
        cmd = action_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (
                    PromptGlyph::Gondola,
                    &format!("Gondola to {name}"),
                    UiCommand::Gondola,
                ),
                (PromptGlyph::MountainMap, "Map", UiCommand::EnterMountainMap),
                (PromptGlyph::Pause, "Pause", UiCommand::Pause),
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
                (PromptGlyph::HoldRestart, "Again from the top"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    } else if session.settings.button_hints {
        let on_wall = skier.is_some_and(|s| s.ride.on());
        let rail = on_rail || skier.is_some_and(|s| s.grind.mode == RailMode::Aim);
        let snap = &session.last_snapshot;
        let trick = snap.trick.on
            || snap.trick.grab.is_some()
            || on_wall && snap.mode == SkierMode::Airborne;
        // Give the player time to read at the start. At cruising speed keep
        // the snow clear until they slow down or the controls change.
        let opacity = if rail || on_wall || switch || trick || session.restart_hold_progress > 0. {
            1.
        } else {
            let elapsed = (session.stats.time - 4.).clamp(0., 1.);
            let moving = ((snap.velocity.length() - 2.5) / 2.5).clamp(0., 1.);
            (1. - elapsed * moving) as f32
        };
        if opacity == 0. {
            return cmd;
        }
        let mut items = if rail {
            vec![
                (PromptGlyph::Turn, "Tap to turn, hold to spin"),
                (PromptGlyph::Pop, "Pop off"),
                (PromptGlyph::Slow, "Slow"),
            ]
        } else if trick {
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
            vec![
                (PromptGlyph::Turn, "Turn"),
                (PromptGlyph::Go, "Go"),
                (PromptGlyph::MountainMap, "Map"),
            ]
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
        let restart = match (session.ride.pin().is_some(), device) {
            (true, InputDevice::Gamepad) => "Hold to return",
            (false, InputDevice::Gamepad) => "Hold to restart",
            (true, _) => "Return to pin",
            (false, _) => "Restart",
        };
        if session.expedition.is_none() {
            items.push((PromptGlyph::HoldRestart, restart));
        }
        items.extend([
            (PromptGlyph::Camera, "Camera"),
            (PromptGlyph::Pause, "Pause"),
        ]);
        for (glyph, _) in &mut items {
            *glyph = glyph.skiing(session.settings.ski_controls, device);
        }
        crate::ui::prompts::paint_prompt_bar_with_opacity(
            ctx,
            theme,
            device,
            session.pad_style(),
            &items,
            scale,
            opacity,
        );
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
        Landed::Clean => ("Clean", theme.accent()),
        Landed::Sketchy => ("Sketchy", theme.accent_warm()),
        Landed::Bail => ("Bail", theme.accent_alert()),
    };
    let words = [trick.name().to_string(), word.into()];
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
    fg.rect_filled(rect, 6., theme.panel_bg().gamma_multiply(fade));
    let start = middle - vec2(0.5 * wide, 0.0);
    let after = start + vec2(name.size().x + gap, 0.0);
    fg.galley(start - vec2(0.0, 0.5 * name.size().y), name, Color32::WHITE);
    fg.galley(after - vec2(0.0, 0.5 * word.size().y), word, Color32::WHITE);
}

/// Use travel over the snow, even when skiing switch. Ignore drift at rest
/// and grades that would round to a zero-degree warning.
fn uphill_degrees(grade: DVec2, velocity: DVec3) -> Option<i32> {
    let travel = DVec2::new(velocity.x, velocity.z);
    let speed = travel.length();
    if speed < 0.25 {
        return None;
    }
    let degrees = (grade.dot(travel) / speed).atan().to_degrees().round() as i32;
    (degrees > 0).then_some(degrees)
}

#[cfg(test)]
#[test]
fn uphill_ignores_body_bob_and_almost_level_travel() {
    let grade = DVec2::new(0., -1.);
    assert_eq!(uphill_degrees(grade, -DVec3::Z), Some(45));
    assert_eq!(uphill_degrees(grade, DVec3::new(0., 2., 1.)), None);
    assert_eq!(uphill_degrees(grade, DVec3::new(0., 2., -0.01)), None);
    assert_eq!(uphill_degrees(grade, DVec3::new(10., 0., -0.05)), None);
}
