use super::*;
use crate::{
    game::{Confirm, UiCommand},
    options::{OptionId, OptionsTab},
    settings::{MemoryStorage, TEST_HILL, UserSettings},
};

#[test]
fn only_newer_numbered_releases_with_one_short_plain_note() {
    assert!(version("1.10.0").unwrap() > version("1.9.99").unwrap());
    assert!(version("2.0.0").unwrap() > version("1.99.99").unwrap());
    let notice = |s: &str| Release::parse(format!("{s}\nA new lift.\n").as_bytes());
    assert_eq!(notice("12.3.4").unwrap().version, "12.3.4");
    for s in [
        crate::version::release(),
        "0.0.0",
        "01.2.3",
        "2.03.4",
        "2.3.+4",
        "2.3",
        "2.3.4.5",
        "2.3.4-beta",
        "2.3.4+1",
        "v2.3.4",
        "1000.0.0",
        "4294967296.0.0",
        "2.3.4\r",
    ] {
        assert_eq!(notice(s), None, "{s}");
    }
    for s in [
        "",
        "  ",
        " A",
        "A ",
        "A\nB",
        "A\r",
        "A\tB",
        "A\0",
        "https://other.invalid",
        "<p>Fake</p>",
        "A\u{202e}B",
        &"W".repeat(93),
    ] {
        assert_eq!(
            Release::parse(format!("12.3.4\n{s}\n").as_bytes()),
            None,
            "{s}"
        );
    }
}

fn session() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    GameSession::new_sync(settings, false).unwrap()
}

#[test]
fn missing_update_key_preserves_other_choices_and_tests_never_dial() {
    let prefs = UserSettings::from_ron_recover("(button_hints: false, reduced_motion: true)");
    assert!(prefs.ui.check_updates);
    assert!(!prefs.ui.button_hints);
    assert!(prefs.ui.reduced_motion);
    assert!(matches!(Check::launch(true), Check::Idle));
}

#[test]
fn setting_survives_save_and_turning_off_cancels_the_check() {
    let mut game = session();
    assert!(game.settings.ui.check_updates);
    assert!(
        OptionsTab::Interface
            .options()
            .contains(&OptionId::CheckUpdates)
    );
    let (tx, rx) = oneshot::channel();
    game.menus.updates = Check::Waiting(rx);
    game.update_frame();
    assert!(!tx.is_closed());
    assert!(OptionId::CheckUpdates.adjust(&mut game.settings, 0, None));
    game.update_frame();
    assert!(tx.is_closed());
    let store = MemoryStorage::default();
    game.settings.save(&store).unwrap();
    let saved = UserSettings::load(&store);
    assert!(!saved.ui.check_updates);
    assert!(matches!(Check::launch(saved.ui.check_updates), Check::Idle));
}

#[test]
fn slow_check_cannot_hold_up_a_drop_and_offline_is_quiet() {
    let mut game = session();
    let (tx, rx) = oneshot::channel();
    game.menus.updates = Check::Waiting(rx);
    drop(tx);
    game.update_frame();
    assert!(game.update_notice().is_none());
    assert!(game.status_banner.is_none());
    let (tx, rx) = oneshot::channel();
    game.menus.updates = Check::Waiting(rx);
    game.apply_command(UiCommand::DropTestHill);
    assert_eq!(game.screen, Screen::Skiing);
    game.update_frame();
    assert!(tx.is_closed());
    assert!(game.update_notice().is_none());
}

#[test]
fn only_a_confirmed_title_action_can_request_the_fixed_page() {
    let mut game = session();
    let (tx, rx) = oneshot::channel();
    game.menus.updates = Check::Waiting(rx);
    tx.send(Release::parse(b"12.3.4\nNew lifts.\n").unwrap())
        .unwrap();
    game.update_frame();
    assert!(game.update_notice().is_some());
    let ask = UiCommand::Ask(Confirm::Download);
    game.apply_command(ask.clone());
    assert_eq!(game.menus.confirm_choice, 0);
    game.apply_command(UiCommand::ChooseConfirm(0));
    assert!(game.update_notice().is_some());
    game.apply_command(ask);
    game.apply_command(UiCommand::ChooseConfirm(1));
    assert!(matches!(game.menus.updates, Check::OpenPage));
    assert_eq!(PAGE, "https://firn.vrennat.com/download/");
    game.apply_command(UiCommand::DropTestHill);
    game.update_frame();
    assert!(matches!(game.menus.updates, Check::Idle));
}
