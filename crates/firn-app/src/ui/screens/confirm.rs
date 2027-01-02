//! Confirmation dialog drawn over any screen.

use super::*;
use crate::ui::prompts::paint_prompt_bar_over;

pub(super) fn draw_confirm(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    confirm: Confirm,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let mut cmd = UiCommand::None;
    // Above every screen and its prompt bar. Sensing the whole window keeps
    // clicks away from the widgets behind.
    egui::Area::new(egui::Id::unique("confirm_dialog"))
        .order(egui::Order::Tooltip)
        .fade_in(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            let painter = ui.painter().clone();
            painter.rect_filled(screen, 0.0, Color32::from_black_alpha(176));
            let size = vec2((500.0 * scale).min(screen.width() * 0.9), 196.0 * scale);
            let card = Rect::from_center_size(screen.center(), size);
            painter.rect_filled(card, 10., theme.panel_solid());
            let left = card.left() + 26. * scale;
            let (title, action) = confirm.prompt(session);
            painter.text(
                pos2(left, card.top() + 22. * scale),
                Align2::LEFT_TOP,
                title,
                FontId::proportional(26. * scale),
                theme.text_primary(),
            );
            let body = painter.layout(
                confirm.body(session),
                FontId::proportional(16. * scale),
                theme.text_muted(),
                card.width() - 52. * scale,
            );
            painter.galley(
                pos2(left, card.top() + 66. * scale),
                body,
                theme.text_muted(),
            );
            let cancel = match (confirm, session.screen) {
                (Confirm::LeaveGroup, Screen::Pause) => "Resume",
                (Confirm::LeaveGroup, _) => "Stay",
                _ => "Cancel",
            };
            let choices = [(cancel, theme.accent()), (action, theme.accent_alert())];
            let gap = 10.0 * scale;
            let w = (card.width() - 52.0 * scale - gap) * 0.5;
            let moved = pointer_moved(ui);
            for (i, (label, accent)) in choices.into_iter().enumerate() {
                let button = Rect::from_min_size(
                    pos2(left + (w + gap) * i as f32, card.bottom() - 70.0 * scale),
                    vec2(w, 44.0 * scale),
                );
                let resp = ui.interact(button, ui.scope_id().with(label), egui::Sense::click());
                let (fill, ink) = if session.menus.confirm_choice == i {
                    (accent, theme.text_dark())
                } else {
                    (theme.well(), theme.text_primary())
                };
                painter.rect_filled(button, 5., fill);
                painter.text(
                    button.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(17. * scale),
                    ink,
                );
                if moved && resp.hovered() {
                    session.menus.confirm_choice = i;
                }
                if resp.clicked() {
                    cmd = UiCommand::ChooseConfirm(i);
                }
            }
            paint_prompt_bar_over(
                &painter,
                screen,
                theme,
                device,
                session.pad_style(),
                &[
                    (PromptGlyph::Navigate, "Choose"),
                    (PromptGlyph::Confirm, "Select"),
                    (PromptGlyph::Back, cancel),
                ],
                scale,
            );
        });
    cmd
}
