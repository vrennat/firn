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
            painter.rect_filled(screen, 0.0, theme.scrim());
            let size = vec2((500.0 * scale).min(screen.width() * 0.9), 196.0 * scale);
            let card = Rect::from_center_size(screen.center(), size);
            let slant = theme.slant * scale;
            paint_slant_rect(
                &painter,
                card,
                slant,
                theme.panel_solid(),
                Stroke::new(1.5 * scale, theme.accent()),
            );
            let left = card.left() + 30.0 * scale;
            paint_italic_wordmark(
                &painter,
                pos2(left, card.top() + 26.0 * scale),
                confirm.title(),
                26.0 * scale,
                theme.text_primary(),
                Color32::from_black_alpha(160),
            );
            painter.text(
                pos2(left, card.top() + 84.0 * scale),
                Align2::LEFT_CENTER,
                confirm.body(),
                FontId::proportional(14.0 * scale),
                theme.text_muted(),
            );
            let choices = confirm.choices();
            let gap = 10.0 * scale;
            let n = choices.len() as f32;
            let w = (card.right() - 30.0 * scale - left - gap * (n - 1.0)) / n;
            let moved = pointer_moved(ui);
            for (i, (label, tone, _)) in choices.into_iter().enumerate() {
                let accent = match tone {
                    Tone::Normal => theme.accent(),
                    Tone::Warm => theme.accent_warm(),
                    Tone::Danger => theme.accent_alert(),
                };
                let rect = Rect::from_min_size(
                    pos2(left + (w + gap) * i as f32, card.bottom() - 70.0 * scale),
                    vec2(w, 44.0 * scale),
                );
                let mut slot = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                let resp = menu_button(
                    &mut slot,
                    theme,
                    rect.size(),
                    label,
                    None,
                    session.confirm_choice == i,
                    accent,
                    scale,
                );
                if moved && resp.hovered() {
                    session.confirm_choice = i;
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
                    (PromptGlyph::Back, "Cancel"),
                ],
                scale,
            );
        });
    cmd
}
