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
                    if tab_button(ui, theme, section.label(), current == section, s)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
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
            // Share spare space equally after measuring the labels. Longer
            // names like "Facial hair" still fit between the trigger badges.
            let labels: Vec<_> = parts
                .iter()
                .map(|&tab| {
                    let label = if tab == Tab::Body {
                        "Proportions"
                    } else {
                        tab.label()
                    };
                    ui.painter().layout_no_wrap(
                        label.to_owned(),
                        FontId::proportional(14. * s),
                        Color32::PLACEHOLDER,
                    )
                })
                .collect();
            let gap = 4. * s;
            let text_width = labels.iter().map(|label| label.size().x).sum::<f32>();
            let padding = (strip.width() + gap - text_width) / parts.len() as f32 - gap;
            let mut x = strip.left();
            for (&tab, label) in parts.iter().zip(labels) {
                let active = room.tab == tab;
                let rect = Rect::from_min_size(
                    pos2(x, strip.top()),
                    vec2(label.size().x + padding, strip.height()),
                );
                x = rect.right() + gap;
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
                p.galley(
                    rect.center() - label.size() * 0.5,
                    label,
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::settings::{TEST_HILL, UiSize, UserSettings};

    fn skier() -> GameSession {
        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        settings.ui.reduced_motion = true;
        settings.ui.ui_size = UiSize::Large;
        let mut game = GameSession::new_sync(settings, false).unwrap();
        game.apply_command(UiCommand::OpenWardrobe);
        game
    }

    #[test]
    fn face_pages_fit_between_keyboard_and_controller_shortcuts() {
        let mut game = skier();
        game.apply_command(UiCommand::Dress(Dress::Tab(Tab::FacialHair)));
        let ctx = egui::Context::default();
        let size = vec2(800., 450.);
        painted(&ctx, &mut game, size, vec![]);
        for (device, pad, left, right) in [
            (InputDevice::KeyboardMouse, PadStyle::Xbox, "[", "]"),
            (InputDevice::Gamepad, PadStyle::Xbox, "LT", "RT"),
            (InputDevice::Gamepad, PadStyle::PlayStation, "L2", "R2"),
        ] {
            game.set_controller(Some("Gamepad"), pad);
            let (labels, _) =
                painted_by(&ctx, &mut game, size, vec![], |ctx, theme, game, scale| {
                    draw_screen(ctx, theme, game, device, scale)
                });
            // The broader sculpt layout test also checks the interior tabs.
            for strip in [
                [left, "Shape", "Facial hair", right],
                ["Section", "Next", "Random face", "Random page"],
                ["Random face", "Random page", "Undo", "Done"],
            ] {
                let mut end = 0.;
                for label in strip {
                    let rect = labels.iter().find(|(s, _)| s == label).expect(label).1;
                    assert!(
                        rect.left() >= end && rect.right() <= size.x,
                        "{device:?} {pad:?} {label}"
                    );
                    end = rect.right();
                }
            }
        }
    }

    #[test]
    fn pointer_offers_distinct_face_styles_and_boot_colours() {
        let mut game = skier();
        game.settings.look.part_mut(Part::Face).style = 3;
        game.settings.look.part_mut(Part::Boots).style = 2;
        let before = game.settings.look;
        let ctx = egui::Context::default();
        let size = vec2(800., 450.);
        let click = |game: &mut GameSession, names: &[&str]| {
            for &name in names {
                click_label(&ctx, game, size, name);
            }
        };
        let styles = ["None", "Beard", "Stubble", "Buff", "Balaclava"];
        let mut expected = before;
        for (section, tab, choices) in [
            ("Face", "Facial hair", [("Stubble", 4), ("Beard", 1)]),
            ("Gear", "Face cover", [("Buff", 2), ("Balaclava", 3)]),
        ] {
            click(&mut game, &[section, tab]);
            let (labels, _) = painted(&ctx, &mut game, size, vec![]);
            assert!(labels.iter().any(|(label, _)| label == "Style"));
            let offered = labels
                .iter()
                .filter(|(label, _)| styles.contains(&label.as_str()));
            assert_eq!(offered.count(), 3, "{tab}");
            click(&mut game, &["None"]);
            assert_eq!(game.settings.look, expected);
            for (label, style) in choices {
                click(&mut game, &[label]);
                expected.part_mut(Part::Face).style = style;
                assert_eq!(game.settings.look, expected, "{tab}: {label}");
            }
        }
        click(&mut game, &["Clothing", "Boots"]);
        let room = game.wardrobe.as_ref().unwrap();
        assert_eq!(room.tab.rows()[room.row], Row::Dye(0));
        let (labels, _) = painted(&ctx, &mut game, size, vec![]);
        let has = |label| labels.iter().any(|(text, _)| text == label);
        assert!(has("Shell") && has("Cuff") && !has("Style") && !has("Overlap"));
        click(&mut game, &["Buckles", "Colours"]);
        let room = game.wardrobe.as_ref().unwrap();
        assert!(room.in_palette);
        assert_eq!(room.tab.rows()[room.row], Row::Dye(2));
        assert_eq!(game.settings.look, before);
    }
}
