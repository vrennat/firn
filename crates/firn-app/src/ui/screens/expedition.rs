//! Expedition stops share the shell's type, focus and input conventions.
use super::*;
use crate::game::expedition::{Expedition, GATES, LEGS, Outcome, Phase, REQUIRED};

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let e = session.expedition.as_ref().unwrap();
    let screen = ctx.content_rect();
    let scale = scale.min(screen.width() / 850.).min(screen.height() / 565.);
    let (panel, bg) = paint_panel(ctx, theme, e.heading(), session.transition_t, scale, 0.);
    let origin = panel.min + vec2(34., 84.) * scale;
    let text = |x: f32, y: f32, label: String, font: f32, color| {
        bg.text(
            origin + vec2(x, y) * scale,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(font * scale),
            color,
        );
    };
    let muted = theme.text_muted();
    let white = theme.text_primary();
    let warm = theme.accent_warm();
    let blue = theme.accent();
    // A continuous line from the summit to the valley. Hut symbols mark
    // equipment stops, rather than counting as extra descents.
    text(
        0.,
        0.,
        format!("Expedition    /    {:08X}", e.seed),
        13.,
        blue,
    );
    let gap = (panel.height() / scale - 200.) / (LEGS - 1) as f32;
    let node = |i: usize| {
        origin
            + vec2(
                if i.is_multiple_of(2) { 19. } else { 48. },
                44. + i as f32 * gap,
            ) * scale
    };
    for i in 0..LEGS - 1 {
        bg.line_segment(
            [node(i), node(i + 1)],
            Stroke::new(
                2. * scale,
                if i < e.cleared { blue } else { theme.outline() },
            ),
        );
    }
    for (i, name) in [
        "Summit",
        "High hut",
        "Mid mountain",
        "Low hut",
        "Tree line",
        "Valley",
    ]
    .iter()
    .enumerate()
    {
        let p = node(i);
        let active = i == e.cleared;
        let color = if i < e.cleared {
            blue
        } else if active {
            warm
        } else {
            muted
        };
        let fill = if i < e.cleared {
            color
        } else {
            theme.panel_solid()
        };
        let stroke = Stroke::new(2. * scale, color);
        if i == 1 || i == 3 {
            bg.add(Shape::convex_polygon(
                [vec2(0., -10.), vec2(10., 0.), vec2(0., 10.), vec2(-10., 0.)]
                    .map(|v| p + v * scale)
                    .to_vec(),
                fill,
                stroke,
            ));
        } else {
            bg.circle(p, 7. * scale, fill, stroke);
        }
        text(
            78.,
            44. + i as f32 * gap,
            format!("0{}   {}", i + 1, name),
            14.,
            color,
        );
    }
    let x = 276.;
    let units = session.settings.ui.units;
    let done = matches!(e.phase, Phase::Won | Phase::Lost);
    let gate_line = format!(
        "Pass at least {REQUIRED} of {GATES} gates, {} wide. Finish on your skis.",
        units.height_text(e.gate_half_width() * 2.)
    );
    let description = match e.phase {
        Phase::Hut => "Take one pair for the next descents, or keep your skis.",
        Phase::Recover if e.outcome == Some(Outcome::Missed) => {
            "Four gates missed. You can miss up to three on each descent."
        }
        Phase::Recover => "A crash ends the attempt. Retry the same route and skis.",
        Phase::Won => "All six descents complete. You made it to the valley.",
        Phase::Lost if e.outcome == Some(Outcome::Missed) => {
            "Missed four gates with no recoveries left."
        }
        Phase::Lost => "Out of recoveries. Your next expedition starts at the summit.",
        _ => gate_line.as_str(),
    };
    text(
        x,
        0.,
        format!(
            "{} of {} cleared     •     {} {}",
            e.cleared,
            LEGS,
            e.recoveries,
            if e.recoveries == 1 {
                "recovery"
            } else {
                "recoveries"
            }
        ),
        15.,
        warm,
    );
    text(
        x,
        31.,
        format!("{}   /   {}", e.ski.name(), session.active_weather().name),
        15.,
        white,
    );
    text(x, 61., description.into(), 14., muted);
    let seconds = e.seconds as u64;
    let summary = format!(
        "{}:{:02}    /    {} vertical    /    {} peak    /    {} {}",
        seconds / 60,
        seconds % 60,
        units.height_text(e.vertical),
        units.speed_text(e.top_speed),
        e.crashes,
        if e.crashes == 1 { "fall" } else { "falls" }
    );
    text(x, 91., summary, 14., if done { white } else { blue });
    let items = session.expedition_items();
    let mut focus = e.focus;
    let mut cmd = UiCommand::None;
    let top = origin + vec2(x, 122.) * scale;
    let size = vec2(
        panel.right() - top.x - 38. * scale,
        panel.bottom() - top.y - 24. * scale,
    );
    egui::Area::new(egui::Id::unique("expedition_choices"))
        .fade_in(false)
        .fixed_pos(top)
        .default_size(size)
        .show(ctx, |ui| {
            if session.confirm.is_some() {
                ui.disable();
            }
            cmd = menu_list(ui, theme, &items, &mut focus, size, 60. * scale, scale);
        });
    if session.confirm.is_some() {
        return UiCommand::None;
    }
    session.expedition.as_mut().unwrap().focus = focus;
    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Navigate, "Choose"),
            (PromptGlyph::Confirm, "Select"),
            (
                PromptGlyph::Back,
                if done { "Title" } else { "End expedition" },
            ),
        ],
        scale,
    );
    cmd
}

pub(super) fn hud(
    bg: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    e: &Expedition,
    scale: f32,
) {
    let screen = bg.clip_rect();
    if e.outcome.is_none() {
        let aspect = screen.width() / screen.height().max(1.);
        if let Some(gate) = e.next_gate() {
            let distance = session.last_snapshot.com.distance(gate);
            // Above the next crest the diamond gives a bearing. Up close
            // leave the gap between the two real flags unobstructed.
            if distance > 16.
                && let Some((u, v)) = session.last_view.project_uv(gate + DVec3::Y * 4., aspect)
            {
                let point = screen.min
                    + vec2(
                        screen.width() * u.clamp(0.10, 0.90),
                        screen.height() * v.clamp(0.22, 0.75),
                    );
                let gate = e.gate_number();
                let label = if u < 0. {
                    format!("< Gate {gate} of {GATES}")
                } else if u > 1. {
                    format!("Gate {gate} of {GATES} >")
                } else {
                    format!("Gate {gate} of {GATES}")
                };
                paint_world_beacon(
                    bg.ctx(),
                    theme,
                    point,
                    &label,
                    &session.settings.ui.units.distance_text(distance),
                    theme.accent(),
                    scale,
                );
            }
        } else if let Some(goal) = e.finish_goal() {
            let distance = session.last_snapshot.com.distance(goal.center);
            // Once all gates are behind you, guide the eye to the finish arch
            // from afar and clear out up close so the timber portal frames the line.
            if distance > 26.
                && let Some((u, v)) = session.last_view.project_uv(
                    DVec3::new(goal.center.x, goal.beam_y + 3.5, goal.center.z),
                    aspect,
                )
            {
                let point = screen.min
                    + vec2(
                        screen.width() * u.clamp(0.10, 0.90),
                        screen.height() * v.clamp(0.22, 0.75),
                    );
                let label = if u < 0. {
                    "< Finish"
                } else if u > 1. {
                    "Finish >"
                } else {
                    "Finish"
                };
                paint_world_beacon(
                    bg.ctx(),
                    theme,
                    point,
                    label,
                    &session.settings.ui.units.distance_text(distance),
                    theme.accent_warm(),
                    scale,
                );
            }
        }
    }
    let pos = screen.left_top() + vec2(24., 24.) * scale;
    let card = Rect::from_min_size(pos, vec2(302., 72.) * scale);
    bg.rect_filled(card, 7., theme.panel_bg());
    let z = session.last_snapshot.com.z;
    let remaining = session.settings.ui.units.distance_text(e.remaining(z));
    let status = match e.outcome {
        Some(Outcome::Fall) => "Fall".into(),
        Some(Outcome::Missed) => "Missed four gates".into(),
        Some(Outcome::Clear) if e.tumbled => "Finished, the hard way".into(),
        Some(Outcome::Clear) if e.cleared + 1 == LEGS => "Valley reached".into(),
        Some(Outcome::Clear) => "Descent cleared".into(),
        None => format!(
            "{remaining} left   •   {}/{GATES} gates   •   {} {}",
            e.passed,
            e.recoveries,
            if e.recoveries == 1 {
                "retry"
            } else {
                "retries"
            },
        ),
    };
    if e.outcome.is_none() {
        let goal = match REQUIRED.saturating_sub(e.passed) {
            0 if e.next_gate().is_none() => "Finish on skis".into(),
            0 => "Gate goal met".into(),
            n => format!("{n} more needed"),
        };
        bg.text(
            card.right_top() + vec2(-16., 18.) * scale,
            Align2::RIGHT_CENTER,
            goal,
            FontId::proportional(14. * scale),
            theme.accent_warm(),
        );
    }
    for (y, label, c) in [
        (
            18.,
            format!("{} / {}    {}", e.cleared + 1, LEGS, e.line_name()),
            theme.text_primary(),
        ),
        (41., status, theme.accent()),
    ] {
        bg.text(
            pos + vec2(16., y) * scale,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14. * scale),
            c,
        );
    }
    let start = pos + vec2(16., 59.) * scale;
    for (fraction, color) in [(1., theme.outline()), (e.fraction(z), theme.accent())] {
        bg.line_segment(
            [start, start + vec2(270. * fraction, 0.) * scale],
            Stroke::new(3. * scale, color),
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn expedition_shows_the_tally_beyond_the_target() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    let ctx = egui::Context::default();
    let mut trip = Expedition::new(389255672, game.settings.ski);
    trip.phase = Phase::Riding;
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    for (passed, next, hint) in [
        (8, 10, "1 more needed"),
        (9, 10, "Gate goal met"),
        (11, 11, "Gate goal met"),
        (12, 12, "Finish on skis"),
    ] {
        trip.passed = passed;
        trip.next = next;
        let (labels, _) = painted_by(
            &ctx,
            &mut game,
            vec2(800., 450.),
            vec![],
            |ctx, theme, game, scale| {
                hud(
                    &ctx.layer_painter(egui::LayerId::background()),
                    theme,
                    game,
                    &trip,
                    scale,
                );
                UiCommand::None
            },
        );
        let count = format!("{passed}/12 gates");
        assert!(labels.iter().any(|(s, _)| s.contains(&count)), "{labels:?}");
        let rect = |text: &str| labels.iter().find(|(s, _)| s.contains(text)).unwrap().1;
        assert!(rect(trip.line_name()).right() < rect(hint).left());
    }
}
