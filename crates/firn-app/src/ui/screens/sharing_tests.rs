use super::super::{click_label, painted_by};
use super::*;
use crate::controls::MenuActions;
use crate::options::{OptionId, OptionsTab, Value};
use crate::settings::{UiSize, UserSettings};
use crate::ui::prompts::PadStyle;

fn asked(ui_size: UiSize) -> GameSession {
    let mut settings = UserSettings::default();
    settings.ui.reduced_motion = true;
    settings.ui.ui_size = ui_size;
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.screen = Screen::Title;
    game.transition_t = 1.;
    game.question = Some(Default::default());
    assert!(game.asks_to_share());
    game
}

#[test]
fn nothing_is_shared_until_the_player_says_yes() {
    // The answer has a file of its own, so the settings can neither give nor lose it.
    for text in ["()", "(share_reports:true)", "(share_reports:Some(true))"] {
        let settings = UserSettings::from_ron_recover(text);
        assert_eq!(settings.reports.share_reports, None, "{text}");
        assert!(!settings.reports.sharing());
    }
}

#[test]
fn the_question_comes_first_and_only_an_answer_closes_it() {
    let size = vec2(960., 540.);
    for (label, yes) in [("Keep on this computer", false), ("Share reports", true)] {
        let mut game = asked(UiSize::Large);
        for other in [
            UiCommand::Back,
            UiCommand::OpenSettings,
            UiCommand::GoOverview,
        ] {
            game.apply_command(other);
            assert!(game.asks_to_share());
        }
        click_label(&egui::Context::default(), &mut game, size, label);
        assert!(game.question.is_none());
        assert_eq!(game.settings.reports.share_reports, Some(yes));
        assert_eq!(game.screen, Screen::Title);
    }
}

#[test]
fn a_careless_press_shares_nothing() {
    let press = |set: fn(&mut MenuActions)| {
        let mut actions = MenuActions::default();
        set(&mut actions);
        actions
    };
    let mut question = crate::reports::Question::default();
    question.input(press(|a| a.back = true));
    assert_eq!(question.answer(), None);
    question.input(press(|a| a.confirm = true));
    assert_eq!(question.answer(), Some(false));
    let mut question = crate::reports::Question::default();
    question.input(press(|a| a.right = true));
    question.input(press(|a| a.confirm = true));
    assert_eq!(question.answer(), Some(true));
}

#[test]
fn settings_change_the_same_choice_and_a_reset_leaves_it() {
    let mut game = asked(UiSize::Normal);
    game.apply_command(UiCommand::ShareReports(true));
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::ResetOptions(OptionsTab::Interface));
    assert!(game.settings.reports.sharing());
    assert!(OptionId::ShareReports.set(&mut game.settings, Value::Index(0), None));
    game.apply_command(UiCommand::ResetOptions(OptionsTab::Interface));
    assert_eq!(game.settings.reports.share_reports, Some(false));
}

#[test]
fn the_question_fits_every_screen_and_text_size() {
    for (size, ui_size) in [
        (vec2(800., 450.), UiSize::Small),
        (vec2(800., 450.), UiSize::Large),
        (vec2(800., 600.), UiSize::Large),
        (vec2(960., 540.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
        (vec2(1920., 1080.), UiSize::Small),
        (vec2(3440., 1440.), UiSize::Large),
    ] {
        let mut game = asked(ui_size);
        for (device, pad) in [
            (InputDevice::KeyboardMouse, PadStyle::Xbox),
            (InputDevice::Gamepad, PadStyle::PlayStation),
        ] {
            game.set_controller(Some("Pad"), pad);
            let ctx = egui::Context::default();
            let mut frame = || {
                painted_by(&ctx, &mut game, size, vec![], |ctx, theme, game, s| {
                    draw_screen(ctx, theme, game, device, s)
                })
                .0
            };
            frame();
            let texts = frame();
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            assert!(texts.iter().any(|(t, _)| t == "Help improve Firn"));
            for (i, (text, area)) in texts.iter().enumerate() {
                assert!(screen.contains_rect(*area), "{size:?} {text} {area:?}");
                if text.chars().count() < 3 {
                    continue;
                }
                for (other, before) in &texts[..i] {
                    assert!(
                        other.chars().count() < 3 || !area.shrink(1.).intersects(*before),
                        "{size:?} {text} overlaps {other}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_setting_says_when_a_no_is_not_saved() {
    for (size, ui_size) in [
        (vec2(800., 450.), UiSize::Small),
        (vec2(800., 450.), UiSize::Large),
        (vec2(800., 600.), UiSize::Large),
        (vec2(1920., 1080.), UiSize::Small),
    ] {
        let mut game = asked(ui_size);
        game.apply_command(UiCommand::ShareReports(false));
        game.apply_command(UiCommand::OpenSettings);
        game.menus.options_tab = OptionsTab::Interface;
        let rows = OptionsTab::Interface.options();
        let row = rows.iter().position(|&id| id == OptionId::ShareReports);
        game.menus.options_focus = row.unwrap();
        game.transition_t = 1.;
        for unsaved in [false, true] {
            game.no_unsaved = unsaved;
            let ctx = egui::Context::default();
            let mut frame = || {
                painted_by(&ctx, &mut game, size, vec![], |ctx, theme, game, s| {
                    draw_screen(ctx, theme, game, InputDevice::KeyboardMouse, s)
                })
                .0
            };
            frame();
            let texts = frame();
            let said = texts.iter().find(|(t, _)| t.contains("could not be saved"));
            assert_eq!(said.is_some(), unsaved, "{size:?}");
            if let Some((_, area)) = said {
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(*area));
            }
        }
    }
}
