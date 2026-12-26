//! Expedition stops share the shell's type, focus and input conventions.
use super::*;
use crate::game::expedition::{Expedition, LEGS, Outcome, Phase, REQUIRED};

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
    let (panel, bg) = paint_panel(ctx, theme, e.heading(), session.transition_t, scale);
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
        format!("EXPEDITION    /    {:08X}", e.seed),
        13.,
        blue,
    );
    let gap = (panel.height() / scale - 200.) / 5.;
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
        "SUMMIT",
        "HIGH HUT",
        "MID MOUNTAIN",
        "LOW HUT",
        "TREE LINE",
        "VALLEY",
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
    let units = session.settings.units;
    let done = matches!(e.phase, Phase::Won | Phase::Lost);
    let gate_line = format!(
        "Pass 3 of 4 offset blue gates ({:.0} m wide). Finish on your skis.",
        e.gate_half_width() * 2.
    );
    let description = match e.phase {
        Phase::Hut => "Take one pair for the next descents, or keep your skis.",
        Phase::Recover if e.outcome == Some(Outcome::Missed) => {
            "Missed two gates. Pass at least three pairs of blue flags."
        }
        Phase::Recover => "A crash ends the attempt. Retry the same route and skis.",
        Phase::Won => "All six descents complete. You made it to the valley.",
        Phase::Lost if e.outcome == Some(Outcome::Missed) => {
            "Missed two gates with no recoveries left."
        }
        Phase::Lost => "Out of recoveries. Your next expedition starts at the summit.",
        _ => gate_line.as_str(),
    };
    text(
        x,
        0.,
        format!(
            "{} / {} CLEARED     •     {} RECOVERIES",
            e.cleared, LEGS, e.recoveries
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
        "{}:{:02}    /    {} vertical    /    {} peak    /    {} falls",
        seconds / 60,
        seconds % 60,
        units.height_text(e.vertical),
        units.speed_text(e.top_speed),
        e.crashes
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
            cmd = menu_list(ui, theme, &items, &mut focus, size, 60. * scale, scale);
        });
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
                if done { "Title" } else { "End Expedition" },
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
    if e.outcome.is_none()
        && let Some(gate) = e.next_gate()
    {
        let aspect = screen.width() / screen.height().max(1.);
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
                format!("< GATE {gate}")
            } else if u > 1. {
                format!("GATE {gate} >")
            } else {
                format!("GATE {gate}")
            };
            paint_world_beacon(
                bg.ctx(),
                theme,
                point,
                &label,
                &session.settings.units.distance_text(distance),
                theme.accent(),
                scale,
            );
        }
    }
    let pos = screen.left_top() + vec2(24., 24.) * scale;
    let card = Rect::from_min_size(pos, vec2(302., 72.) * scale);
    paint_slant_rect(
        bg,
        card,
        theme.slant * 0.6 * scale,
        theme.panel_bg(),
        Stroke::new(scale, theme.outline()),
    );
    let z = session.last_snapshot.com.z;
    let remaining = session.settings.units.distance_text(e.remaining(z));
    let status = match e.outcome {
        Some(Outcome::Fall) => "FALL".into(),
        Some(Outcome::Missed) => "MISSED TWO GATES".into(),
        Some(Outcome::Clear) if e.cleared + 1 == LEGS => "VALLEY REACHED".into(),
        Some(Outcome::Clear) => "DESCENT CLEARED".into(),
        None => format!(
            "{remaining} left   •   {}/{} gates   •   {} retries",
            e.passed.min(REQUIRED),
            REQUIRED,
            e.recoveries,
        ),
    };
    for (y, label, c) in [
        (
            18.,
            format!("{} / {}    {}", e.cleared + 1, LEGS, e.line_name()),
            theme.text_primary(),
        ),
        (41., status, theme.accent_warm()),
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
fn expedition_stops_fit_and_results_can_be_clicked() {
    use crate::settings::UiSize;
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.screen = Screen::Expedition;
    session.transition_t = 1.;
    for size in [vec2(960., 600.), vec2(1280., 720.)] {
        for ui_size in [UiSize::Small, UiSize::Large] {
            session.settings.ui_size = ui_size;
            for phase in [Phase::Hut, Phase::Recover, Phase::Won, Phase::Lost] {
                let ctx = egui::Context::default();
                let mut e = Expedition::new(42, session.settings.ski);
                e.phase = phase;
                e.cleared = if phase == Phase::Won { LEGS } else { 2 };
                session.expedition = Some(e);
                painted(&ctx, &mut session, size, vec![]);
                let (texts, _) = painted(&ctx, &mut session, size, vec![]);
                let window = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                for (text, bounds) in &texts {
                    assert!(window.contains_rect(*bounds), "{phase:?} {text} {bounds:?}");
                }
                for item in session.expedition_items() {
                    assert!(texts.iter().any(|(s, _)| s == item.label), "{}", item.label);
                }
                if phase == Phase::Won {
                    let pos = texts
                        .iter()
                        .find(|(s, _)| s == "NEW EXPEDITION")
                        .unwrap()
                        .1
                        .center();
                    let click = |pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    };
                    painted(
                        &ctx,
                        &mut session,
                        size,
                        vec![egui::Event::PointerMoved(pos), click(true)],
                    );
                    assert_eq!(
                        painted(&ctx, &mut session, size, vec![click(false)]).1,
                        UiCommand::NewExpedition
                    );
                }
            }
        }
    }
}
