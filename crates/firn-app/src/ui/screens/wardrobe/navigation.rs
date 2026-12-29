use super::*;
use crate::game::wardrobe::Section;

/// The first row changes section. Only show the pieces in that section.
/// Leave both rows visible while scrolling the cuts or colours below.
pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    room: &Wardrobe,
    bar: Rect,
    s: f32,
    device: InputDevice,
    pad: PadStyle,
) -> (Option<Dress>, f32) {
    let Some(current) = room.tab.section() else {
        return (None, bar.top());
    };
    let mut picked = None;
    egui::Area::new(egui::Id::unique("wardrobe_sections"))
        .fade_in(false)
        .fixed_pos(bar.min)
        .default_size(bar.size())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6. * s;
                for section in Section::ALL {
                    if tab_button(ui, theme, section.label(), current == section, s).clicked() {
                        picked = Some(Dress::Browse(room.last_in(section)));
                    }
                }
            });
        });
    let top = bar.bottom() + 14. * s;
    if current == Section::Looks {
        return (picked, top);
    }
    let parts = current.tabs();
    let strip = Rect::from_min_size(pos2(bar.left(), top), vec2(bar.width() - 12. * s, 34. * s));
    egui::Area::new(egui::Id::unique("wardrobe_parts"))
        .fade_in(false)
        .fixed_pos(strip.min)
        .default_size(strip.size())
        .show(ctx, |ui| {
            ui.set_min_size(strip.size());
            let strip = if current == Section::Face {
                for (forward, glyph) in [
                    (false, PromptGlyph::PrevOutfit),
                    (true, PromptGlyph::NextOutfit),
                ] {
                    let x = if forward {
                        strip.right() - 15. * s
                    } else {
                        strip.left() + 15. * s
                    };
                    let size = s * 0.9;
                    let at = pos2(x, strip.center().y);
                    let hit = ui
                        .interact(
                            Rect::from_center_size(at, vec2(30. * s, strip.height())),
                            ui.scope_id().with(("face_page", forward)),
                            egui::Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if hit.hovered() {
                        ui.painter().rect_filled(hit.rect, 4., theme.panel_hi());
                    }
                    paint_badge(
                        ui.painter(),
                        theme,
                        at - vec2(glyph.width(device, pad, size) * 0.5, 0.),
                        glyph,
                        device,
                        pad,
                        size,
                    );
                    if hit.clicked() {
                        picked = Some(room.face_page(forward));
                    }
                }
                strip.shrink2(vec2(34. * s, 0.))
            } else {
                strip
            };
            let gap = 4. * s;
            let pitch = (strip.width() + gap) / parts.len() as f32;
            for (i, &tab) in parts.iter().enumerate() {
                let active = room.tab == tab;
                let rect = Rect::from_min_size(
                    strip.min + vec2(i as f32 * pitch, 0.),
                    vec2(pitch - gap, strip.height()),
                );
                let hit = ui
                    .interact(rect, ui.scope_id().with(tab.label()), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = ui.painter();
                let fill = if active || hit.hovered() {
                    theme.panel_hi()
                } else {
                    theme.well()
                };
                p.rect_filled(rect, 5., fill);
                if active && room.row == 0 {
                    p.rect_stroke(
                        rect,
                        5.,
                        Stroke::new(1.6 * s, theme.accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                let label = if tab == Tab::Body {
                    "Proportions"
                } else {
                    tab.label()
                };
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(14. * s),
                    if active {
                        theme.accent()
                    } else {
                        theme.text_primary()
                    },
                );
                if hit.clicked() {
                    picked = Some(Dress::Tab(tab));
                }
            }
        });
    (picked, strip.bottom() + 12. * s)
}
