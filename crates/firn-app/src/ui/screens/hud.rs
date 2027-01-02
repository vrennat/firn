pub(super) mod corner;
mod lift;
mod recovery;
pub(super) mod technique;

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

    if session.settings.ui.hud == HudMode::Minimal {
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
                &session.settings.ui.units.height_text(dist),
                theme.accent_warm(),
                scale,
            );
        }
    }

    // Approach beacon for the active run's finish portal (stays visible over crests
    // and clears once the 3D alpine arch fills the view).
    if session.settings.ui.hud == HudMode::Minimal
        && session.expedition.is_none()
        && session.race.on().is_none()
        && session.camera.mode != CamMode::Scout
        && session.last_snapshot.mode != SkierMode::Crashed
        && let Some((goal, dist)) = session.finishes.approaching(
            session.settings.run.drop_index,
            session.last_snapshot.com,
            320.0,
        )
        && dist > 18.0
        && let Some((u, v)) = session.last_view.project_uv(
            DVec3::new(goal.center.x, goal.beam_y + 3.5, goal.center.z),
            aspect,
        )
        && (0.04..=0.96).contains(&u)
        && (0.06..=0.88).contains(&v)
    {
        let px = pos2(
            screen.left() + u * screen.width(),
            screen.top() + v * screen.height(),
        );
        paint_finish_beacon(
            ctx,
            theme,
            px,
            &goal.label,
            &session.settings.ui.units.approach_text(dist),
            theme.accent_warm(),
            scale,
        );
    }

    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("skiing_hud"),
    ));

    if let Some(e) = &session.expedition {
        expedition::hud(&fg, theme, session, e, scale);
    }

    if session.settings.ui.hud != HudMode::Off
        && session.expedition.is_none()
        && session.race.on().is_none()
        && session.camera.mode != CamMode::Scout
        && let Some(arrival) = session.finishes.arrival()
        && (session.last_snapshot.mode != SkierMode::Crashed
            || arrival.outcome != crate::game::finishes::ArrivalOutcome::Missed)
    {
        paint_arrival(&fg, theme, session, arrival, scale);
    }

    if session.settings.ui.hud == HudMode::Minimal && session.camera.mode != CamMode::Scout {
        if session.settings.ui.minimap && session.confirm.is_none() && !session.on_ridge() {
            map::minimap(&fg, session, scale);
        }
        corner::on_snow(&fg, scale, || {
            corner::speed(&fg, theme, session, scale);
            if session.race.on().is_none()
                && session.expedition.is_none()
                && !session.ride.is_playing_back()
                && session.finishes.arrival().is_none()
            {
                corner::combo(&fg, theme, &session.segment.score, scale);
            }
        });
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
        let run = session.drop_infos.get(session.settings.run.drop_index);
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
        let mut actions = vec![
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
        ];
        if let Some(label) = session.camera.flyover_action() {
            actions.push((PromptGlyph::ActionY, label, UiCommand::ScoutFlyover));
        }
        actions.extend([
            (PromptGlyph::Confirm, "Drop in", UiCommand::DropIn),
            (PromptGlyph::Back, "Back to setup", UiCommand::Back),
        ]);
        return action_bar(ctx, theme, device, session.pad_style(), &actions, scale);
    }
    if session.last_snapshot.mode == SkierMode::Crashed {
        // Ignore inputs carried through the first part of a fall.
        if session.last_snapshot.rise == 0. && session.segment.crash_timer > 0.35 {
            return recovery::fall(ctx, theme, session, device, scale);
        }
    } else if session.camera.mode != CamMode::Scout {
        if session.segment.restart_hold_progress > 0.01 {
            corner::on_snow(&fg, scale, || {
                recovery::restart(&fg, theme, session, device, scale)
            });
        } else if let Some(crate::game::hints::Cue::Lift(drop)) = session.hints.cue {
            return lift::draw(ctx, theme, session, device, scale, drop);
        } else {
            technique::draw(&fg, theme, session, device, scale);
        }
    }
    UiCommand::None
}

/// Non-blocking alpine arrival or fault card shown briefly after crossing a finish plane.
fn paint_arrival(
    p: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    arrival: &crate::game::finishes::Arrival,
    scale: f32,
) {
    use crate::game::finishes::{ARRIVAL_SECS, ArrivalOutcome};
    use crate::game::hints::ease;
    let elapsed = (ARRIVAL_SECS - arrival.remaining).max(0.0);
    let alpha = ease(elapsed / 0.18).min(ease(arrival.remaining / 0.65));
    if alpha <= 0.01 {
        return;
    }
    let mut p = p.clone();
    p.set_opacity(alpha);
    let screen = p.clip_rect();
    let units = session.settings.ui.units;
    let (title, detail, accent) = match arrival.outcome {
        ArrivalOutcome::Complete | ArrivalOutcome::Tumbled => {
            let title = if arrival.is_target {
                if arrival.destination.eq_ignore_ascii_case(&arrival.run_name) {
                    format!("{} complete", arrival.run_name)
                } else {
                    format!("{}   ·   {}", arrival.run_name, arrival.destination)
                }
            } else {
                format!("{} reached", arrival.destination)
            };
            let detail = format!(
                "{}   ·   {} vert   ·   {} peak",
                race::time_text(arrival.time),
                units.height_text(arrival.vertical),
                units.speed_text(arrival.top_speed),
            );
            let detail = if arrival.outcome == ArrivalOutcome::Tumbled {
                format!("Finished, the hard way   ·   {detail}")
            } else {
                detail
            };
            (title, detail, theme.accent_warm())
        }
        ArrivalOutcome::Crashed => (
            format!("{}   ·   Fell before finish", arrival.destination),
            "Not counted   ·   Get up or restart to finish clean".to_owned(),
            Color32::from_rgb(232, 122, 96),
        ),
        ArrivalOutcome::Missed => (
            format!("{}   ·   Missed finish arch", arrival.destination),
            "Ski through the portal to complete the run".to_owned(),
            Color32::from_rgb(196, 208, 222),
        ),
    };
    let title_galley = p.layout_no_wrap(
        title,
        FontId::proportional(19.0 * scale),
        theme.text_primary(),
    );
    let detail_galley = p.layout_no_wrap(detail, FontId::proportional(13.5 * scale), accent);
    let width = title_galley
        .size()
        .x
        .max(detail_galley.size().x)
        .max(220.0 * scale)
        + 44.0 * scale;
    let height = 60.0 * scale;
    let rect = Rect::from_min_size(
        pos2(screen.center().x - width * 0.5, screen.top() + 20.0 * scale),
        vec2(width, height),
    );
    p.rect_filled(rect, 7.0, theme.panel_bg());
    // Crisp alpine crest rule along top edge.
    let bar = Rect::from_min_size(rect.min, vec2(width, 2.5 * scale));
    p.rect_filled(bar, 2.0, accent);
    p.galley(
        pos2(
            rect.center().x - title_galley.size().x * 0.5,
            rect.top() + 12.0 * scale,
        ),
        title_galley,
        theme.text_primary(),
    );
    p.galley(
        pos2(
            rect.center().x - detail_galley.size().x * 0.5,
            rect.top() + 37.0 * scale,
        ),
        detail_galley,
        accent,
    );
}

/// Paints a stemless, high-contrast approach marker above the active finish portal.
fn paint_finish_beacon(
    ctx: &egui::Context,
    theme: &UiTheme,
    pos: Pos2,
    label: &str,
    detail: &str,
    color: Color32,
    scale: f32,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("finish_beacon"),
    ));
    let r = 6.5 * scale;
    let diamond = vec![
        pos2(pos.x, pos.y - r),
        pos2(pos.x + r, pos.y),
        pos2(pos.x, pos.y + r),
        pos2(pos.x - r, pos.y),
    ];
    painter.add(Shape::convex_polygon(
        diamond,
        color,
        Stroke::new(1.5 * scale, theme.text_dark()),
    ));

    if label.is_empty() && detail.is_empty() {
        return;
    }
    let tag = if detail.is_empty() {
        label.to_owned()
    } else {
        format!("{label}  {detail}")
    };
    let screen = ctx.content_rect().shrink(6. * scale);
    let galley = painter.layout(
        tag,
        FontId::proportional(13. * scale),
        theme.text_primary(),
        (screen.width() - 22. * scale).max(1.),
    );
    let size = galley.size() + vec2(22., 10.) * scale;
    let half = size.x * 0.5;
    let center = pos2(
        pos.x.max(screen.left() + half).min(screen.right() - half),
        (pos.y - r - 17. * scale).max(screen.top() + size.y * 0.5),
    );
    let pill = Rect::from_center_size(center, size);
    let rim = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 145);
    painter.rect_filled(pill, 5., theme.panel_bg());
    painter.rect_stroke(
        pill,
        5.,
        Stroke::new(1.0 * scale, rim),
        egui::StrokeKind::Inside,
    );
    painter.galley(center - galley.size() * 0.5, galley, Color32::WHITE);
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
