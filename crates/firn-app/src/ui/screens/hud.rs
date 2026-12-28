mod corner;
mod recovery;
mod technique;

use super::*;
use crate::game::TURNED_OVER;
use firn_sim::grind::Exit;
use glam::DVec2;

pub(super) fn draw_skiing(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let aspect = screen.width() / screen.height().max(1.0);
    let scale = scale.min(screen.width() / 780.);

    if session.settings.hud == HudMode::Minimal {
        map::bearing(ctx, theme, session, scale);
    }

    // 3D Pin beacon marker in the world.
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

    if session.settings.hud == HudMode::Minimal && session.camera.mode != CamMode::Scout {
        corner::speed(&fg, theme, session, scale);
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

    // The edge of the map is near. Past it the run starts again.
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
        return UiCommand::None;
    }
    if session.camera.mode == CamMode::Scout && session.scout_from_overview {
        return action_bar(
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
    }
    if session.last_snapshot.mode == SkierMode::Crashed {
        // Ignore inputs carried through the first part of a fall.
        if session.last_snapshot.rise == 0. && session.crash_timer > 0.35 {
            return recovery::fall(ctx, theme, session, device, scale);
        }
    } else if session.camera.mode != CamMode::Scout {
        if session.restart_hold_progress > 0.01 {
            recovery::restart(&fg, theme, session, device, scale);
        } else if let Some(lift) = session.nearby_lift() {
            let name = &session.mapped_place().lines[lift.drop].0;
            return action_bar(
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
        } else {
            technique::draw(&fg, theme, session, device, scale);
        }
    }
    UiCommand::None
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
