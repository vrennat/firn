//! The question about sharing reports, asked over the title on first launch.
use super::*;
use crate::reports::{KEEP, SHARE};
use crate::ui::prompts::paint_prompt_bar_over;

const WHY: &str = "Firn is experimental. You can send these reports automatically to help the developer find bugs and improve the game.";
const SENT: [(&str, &str); 3] = [
    (
        "While you play",
        "Game version, system, graphics, processor cores, screen, controller type, some settings, frame times, errors, runs, tricks, where you fall and time in each mode.",
    ),
    (
        "Feedback (F)",
        "Your saved note, a screenshot, a session log in numbers and the run recording, including earlier tries. With other players, no screenshot or recording.",
    ),
    (
        "Left out",
        "Skier names, friends, invites, music and other files. Keep personal details out of your notes.",
    ),
];
const KEPT: &str = "Reports are private and deleted after about 30 days. With sharing off, logs and notes stay on this computer. Change this any time in Settings under Interface.";

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let s = scale.min(screen.width() / 700.).min(screen.height() / 520.);
    let pad = session.pad_style();
    let Some(question) = session.question.as_mut() else {
        return UiCommand::None;
    };
    egui::Area::new(egui::Id::unique("share_reports"))
        .order(egui::Order::Tooltip)
        .fade_in(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(screen, 0., theme.scrim());
            let wide = 560. * s;
            let layout = |text: &str, pt: f32, ink, width| {
                p.layout(text.into(), FontId::proportional(pt * s), ink, width)
            };
            let title = layout("Help improve Firn", 26., theme.text_primary(), wide);
            let why = layout(WHY, 16., theme.text_primary(), wide);
            let label = 132. * s;
            let rows = SENT.map(|(name, what)| {
                (
                    layout(name, 15., theme.accent(), label),
                    layout(what, 15., theme.text_primary(), wide - label),
                )
            });
            let kept = layout(KEPT, 14., theme.text_muted(), wide);
            let (gap, edge, button) = (12. * s, 26. * s, 44. * s);
            let height = edge * 2.
                + title.size().y
                + why.size().y
                + rows
                    .iter()
                    .map(|(_, what)| what.size().y + gap)
                    .sum::<f32>()
                + kept.size().y
                + button
                + gap * 4.;
            let card = Rect::from_center_size(
                screen.center() - vec2(0., 24. * s),
                vec2(wide + edge * 2., height),
            );
            p.rect_filled(card, 10., theme.panel_solid());
            let mut at = card.min + vec2(edge, edge);
            for text in [title, why] {
                let tall = text.size().y;
                p.galley(at, text, theme.text_primary());
                at.y += tall + gap;
            }
            for (name, what) in rows {
                let tall = what.size().y;
                p.galley(at, name, theme.accent());
                p.galley(at + vec2(label, 0.), what, theme.text_primary());
                at.y += tall + gap;
            }
            let tall = kept.size().y;
            p.galley(at, kept, theme.text_muted());
            at.y += tall + gap * 2.;
            let moved = pointer_moved(ui);
            let size = vec2((wide - gap) * 0.5, button);
            for (i, label) in [(KEEP, "Keep on this computer"), (SHARE, "Share reports")] {
                let area = Rect::from_min_size(at + vec2((size.x + gap) * i as f32, 0.), size);
                let resp = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                        action_button(ui, theme, size, label, question.focus == i, s)
                    })
                    .inner;
                if moved && resp.hovered() {
                    question.focus = i;
                }
                if resp.clicked_by(egui::PointerButton::Primary) {
                    question.choose(i);
                }
            }
            paint_prompt_bar_over(
                &p,
                screen,
                theme,
                device,
                pad,
                &[
                    (PromptGlyph::Navigate, "Choose"),
                    (PromptGlyph::Confirm, "Select"),
                ],
                s,
            );
        });
    question
        .answer()
        .map_or(UiCommand::None, UiCommand::ShareReports)
}

#[cfg(test)]
#[path = "sharing_tests.rs"]
mod tests;
