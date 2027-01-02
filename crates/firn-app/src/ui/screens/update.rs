//! A title-screen notice beside the menu. Arrival never moves the menu or its focus.
use super::*;
use crate::ui::prompts::ActionRow;

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let Some(release) = game.update_notice() else {
        return UiCommand::None;
    };
    let items = [(
        PromptGlyph::ActionY,
        "Download page",
        UiCommand::Ask(Confirm::Download),
    )];
    let row = ActionRow::new(ctx, theme, device, game.pad_style(), &items, scale);
    let screen = ctx.content_rect();
    let width = 352. * scale;
    let inset = 18. * scale;
    let painter = ctx.layer_painter(egui::LayerId::background());
    let news = painter.layout(
        release.news.clone(),
        FontId::proportional(16. * scale),
        theme.text_muted(),
        width - 2. * inset,
    );
    let size = vec2(width, 106. * scale + news.size().y);
    let card = Rect::from_min_size(screen.right_bottom() - vec2(28., 72.) * scale - size, size);
    egui::Area::new(egui::Id::unique("update_notice"))
        .fade_in(false)
        .fixed_pos(card.min)
        .default_size(size)
        .show(ctx, |ui| {
            ui.set_min_size(size);
            let p = ui.painter();
            p.rect_filled(card, 8., theme.panel_bg());
            p.text(
                card.min + vec2(inset, 25. * scale),
                Align2::LEFT_CENTER,
                format!("Firn {} is out", release.version),
                FontId::proportional(20. * scale),
                theme.accent(),
            );
            p.galley(
                card.min + vec2(inset, 46. * scale),
                news,
                theme.text_muted(),
            );
            let area = Rect::from_min_size(
                card.left_bottom() + vec2(8., -53.) * scale,
                vec2(width - 16. * scale, 48. * scale),
            );
            row.draw(ui, area)
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        controls::MenuActions,
        settings::{TEST_HILL, UiSize, UserSettings},
        updates::{Check, Release},
    };

    #[test]
    fn updates_fit_beside_the_menu_and_never_interrupt_a_ride() {
        for (size, ui_size) in [
            (vec2(800., 450.), UiSize::Large),
            (vec2(1512., 949.), UiSize::Normal),
        ] {
            let mut settings = UserSettings::default();
            settings.choose_place(TEST_HILL);
            settings.ui.reduced_motion = true;
            settings.ui.ui_size = ui_size;
            let mut game = GameSession::new_sync(settings, false).unwrap();
            let ctx = egui::Context::default();
            let frame = |game: &mut GameSession| painted(&ctx, game, size, vec![]).0;
            frame(&mut game);
            let before = frame(&mut game);
            let news = "W".repeat(92);
            game.menus.updates = Check::Ready(Release {
                version: "999.999.999".into(),
                news: news.clone(),
            });
            frame(&mut game);
            let texts = frame(&mut game);
            let bounds = |label: &str| texts.iter().find(|(t, _)| t == label).unwrap().1;
            let title = texts
                .iter()
                .find(|(t, _)| t.ends_with(" is out"))
                .unwrap()
                .1;
            let summary = bounds(&news);
            let button = bounds("Download page");
            let notice = title.union(summary).union(button);
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(notice));
            assert!(title.bottom() <= summary.top() && summary.bottom() <= button.top());
            assert!(before.iter().all(|(_, rect)| !rect.intersects(notice)));
            assert_eq!(game.menus.title_focus, 0);
            assert_eq!(
                click_at(&ctx, &mut game, size, button.center()),
                UiCommand::Ask(Confirm::Download)
            );
            game.step_frame(
                0.01,
                Default::default(),
                glam::DVec2::ZERO,
                MenuActions {
                    action_y: true,
                    ..Default::default()
                },
            );
            assert_eq!(game.confirm, Some(Confirm::Download));
            game.apply_command(UiCommand::ChooseConfirm(0));
            game.apply_command(UiCommand::DropTestHill);
            assert_eq!(game.screen, Screen::Skiing);
            for command in [UiCommand::None, UiCommand::Pause, UiCommand::OpenSettings] {
                game.apply_command(command);
                assert!(game.update_notice().is_none());
                assert!(
                    !frame(&mut game)
                        .iter()
                        .any(|(t, _)| t == "Download page" || t == &news)
                );
            }
        }
    }
}
