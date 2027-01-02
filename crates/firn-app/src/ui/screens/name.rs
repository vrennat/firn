//! One keyboard for the pad, pointer and typed names.
use super::*;
use crate::game::name::{Key, LIMIT};
use crate::ui::prompts::paint_prompt_bar_over;

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) {
    let pad = session.pad_style();
    let Some(edit) = &mut session.name_editor else {
        return;
    };
    let mut picked = edit.finish.take();
    let fresh = std::mem::take(&mut edit.fresh);
    ctx.input(|input| {
        if matches!(picked, Some(Key::Cancel)) || input.key_pressed(egui::Key::Escape) {
            picked = Some(Key::Cancel);
            return;
        }
        for event in &input.events {
            match event {
                egui::Event::Text(text) if fresh && text == " " => {}
                egui::Event::Paste(text) | egui::Event::Text(text) => edit.insert(text),
                egui::Event::Ime(egui::ImeEvent::Commit(text)) => edit.insert(text),
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    ..
                } => match key {
                    egui::Key::Enter if !fresh && !repeat => {
                        picked = Some(Key::Save);
                        break;
                    }
                    egui::Key::Backspace | egui::Key::Delete => edit.erase(),
                    _ => {}
                },
                _ => {}
            }
        }
    });
    let screen = ctx.content_rect();
    let s = scale.min(screen.height() / 540.).min(screen.width() / 640.);
    let size = vec2(536., 392.) * s;
    let left = screen.left() + ((screen.width() - size.x) / 2.).min(40. * s);
    let card = Rect::from_min_size(pos2(left, screen.center().y - 220. * s), size);
    egui::Area::new(egui::Id::unique("skier_name"))
        .order(egui::Order::Tooltip)
        .fade_in(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(screen, 0., Color32::from_black_alpha(64));
            p.rect_filled(card, 10., theme.panel_solid());
            let base = card.min + vec2(21., 24.) * s;
            let text = |x, y, align, label: &str, pt, ink| {
                p.text(
                    base + vec2(x, y) * s,
                    align,
                    label,
                    FontId::proportional(pt * s),
                    ink,
                )
            };
            text(
                0.,
                0.,
                Align2::LEFT_TOP,
                if edit.friend {
                    "Friend’s name"
                } else {
                    "Skier name"
                },
                25.,
                theme.text_primary(),
            );
            text(
                0.,
                34.,
                Align2::LEFT_TOP,
                if edit.friend {
                    "Only you see this name. It clears on disconnect."
                } else {
                    "Only on this device. Save a blank name to remove it."
                },
                15.,
                theme.text_muted(),
            );
            let field = Rect::from_min_size(base + vec2(0., 66.) * s, vec2(494., 46.) * s);
            p.rect_filled(field, 5., theme.well());
            let caret = text(
                14.,
                89.,
                Align2::LEFT_CENTER,
                &edit.draft,
                21.,
                theme.text_primary(),
            );
            p.line_segment(
                [
                    caret.right_center() + vec2(2., -11.) * s,
                    caret.right_center() + vec2(2., 11.) * s,
                ],
                Stroke::new(1.5 * s, theme.accent()),
            );
            let count = format!("{} / {LIMIT}", edit.draft.chars().count());
            text(
                480.,
                89.,
                Align2::RIGHT_CENTER,
                &count,
                14.,
                theme.text_muted(),
            );
            let moved = pointer_moved(ui);
            for i in 0..45 {
                let (label, key) = edit.button(i);
                let width = if i < 40 { 50. } else { 100. };
                let at = base + vec2((i % 10) as f32 * width, 129. + (i / 10) as f32 * 45.) * s;
                let rect = Rect::from_min_size(at, vec2(width - 6., 39.) * s);
                let resp = ui
                    .interact(rect, ui.scope_id().with(i), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if moved && resp.hovered() {
                    edit.cursor = i;
                }
                // Enter and Space belong to typing even with a focused key.
                if resp.clicked_by(egui::PointerButton::Primary)
                    && (picked.is_none() || matches!(key, Key::Cancel))
                {
                    picked = Some(key);
                }
                let (fill, ink) = if edit.cursor == i {
                    (theme.accent(), theme.text_dark())
                } else if matches!(key, Key::Save) {
                    (theme.well(), theme.accent())
                } else {
                    (theme.well(), theme.text_primary())
                };
                p.rect_filled(rect, 5., fill);
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(17. * s),
                    ink,
                );
            }
            if device == InputDevice::Gamepad {
                paint_prompt_bar_over(
                    &p,
                    screen,
                    theme,
                    device,
                    pad,
                    &[
                        (PromptGlyph::Navigate, "Choose"),
                        (PromptGlyph::Confirm, "Select"),
                        (PromptGlyph::ActionX, "Erase"),
                        (PromptGlyph::ActionY, "Save"),
                        (PromptGlyph::Back, "Cancel"),
                    ],
                    s,
                );
            }
        });
    if let Some(key) = picked {
        session.name_key(key);
    }
}
