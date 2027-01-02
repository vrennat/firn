use super::super::{click_label, painted_by};
use super::*;
use crate::controls::MenuActions;
use crate::options::OptionsTab;
use crate::runlog::RunLog;
use crate::settings::{UiSize, UserSettings};
use crate::ui::prompts::PadStyle;
use std::path::{Path, PathBuf};

const LOG: &str = "0 session unix_ms=9 version=0.1.1\n1 change key=screen value=Skiing\n";

fn profile(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("firn-report-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    root
}

/// Lets the thread that reads and saves finish.
fn settle(game: &mut GameSession, root: &Path) {
    let mut runs = RunLog::new(root.join("runs"));
    for _ in 0..500 {
        let archive = game.archive.as_mut().unwrap();
        archive.poll(root, 20, &mut runs);
        if !archive.busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the report never finished");
}

fn open(size: egui::Vec2, ui_size: UiSize) -> (egui::Context, GameSession) {
    let mut settings = UserSettings::default();
    settings.ui.reduced_motion = true;
    settings.ui.ui_size = ui_size;
    let mut game = GameSession::new_sync(settings, false).unwrap();
    let ctx = egui::Context::default();
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Interface));
    game.transition_t = 1.;
    click_label(&ctx, &mut game, size, "Feedback & logs");
    assert!(game.archive.is_some());
    (ctx, game)
}

#[test]
fn a_report_is_saved_from_settings_and_back_returns_there() {
    let root = profile("save");
    std::fs::write(root.join("sessions/session-20-7.log"), LOG).unwrap();
    let size = vec2(960., 540.);
    let (ctx, mut game) = open(size, UiSize::Large);
    settle(&mut game, &root);
    // Choosing acts inside the box and asks nothing of the game.
    let press = |game: &mut GameSession, actions: MenuActions| {
        game.archive.as_mut().unwrap().input(actions);
    };
    let down = MenuActions {
        down: true,
        ..Default::default()
    };
    let confirm = MenuActions {
        confirm: true,
        ..Default::default()
    };
    press(&mut game, down);
    press(&mut game, confirm);
    assert!(game.archive.as_ref().unwrap().include);
    press(&mut game, down);
    press(&mut game, confirm);
    settle(&mut game, &root);
    let archive = game.archive.as_ref().unwrap();
    assert_eq!(archive.action(), "Show in folder");
    assert!(archive.status().contains("No complete run"));
    assert!(root.join("Reports/Firn-20-1/session.txt").is_file());
    // Nothing behind the box can be reached until it is closed.
    game.apply_command(UiCommand::OpenWardrobe);
    assert!(matches!(game.screen, Screen::Settings { .. }) && game.archive.is_some());
    click_label(&ctx, &mut game, size, "Back");
    assert!(game.archive.is_none());
    assert!(matches!(game.screen, Screen::Settings { .. }));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_empty_profile_offers_nothing_to_save() {
    let root = profile("empty");
    let (_, mut game) = open(vec2(1280., 720.), UiSize::Normal);
    settle(&mut game, &root);
    let archive = game.archive.as_mut().unwrap();
    assert_eq!(archive.session(), "No sessions found");
    archive.choose(2, false);
    assert!(!archive.busy());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_report_box_fits_every_screen_and_text_size() {
    let root = profile("fit");
    std::fs::write(root.join("sessions/session-20-7.log"), LOG).unwrap();
    for (size, ui_size) in [
        (vec2(800., 450.), UiSize::Small),
        (vec2(800., 450.), UiSize::Large),
        (vec2(800., 600.), UiSize::Large),
        (vec2(960., 540.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
        (vec2(1920., 1080.), UiSize::Small),
        (vec2(3440., 1440.), UiSize::Large),
    ] {
        let (ctx, mut game) = open(size, ui_size);
        settle(&mut game, &root);
        for include in [false, true] {
            for (device, pad) in [
                (InputDevice::KeyboardMouse, PadStyle::Xbox),
                (InputDevice::Gamepad, PadStyle::PlayStation),
            ] {
                game.set_controller(Some("Pad"), pad);
                game.archive.as_mut().unwrap().include = include;
                let mut frame = || {
                    painted_by(&ctx, &mut game, size, vec![], |ctx, theme, game, s| {
                        draw_screen(ctx, theme, game, device, s)
                    })
                    .0
                };
                frame();
                let all = frame();
                let title = all.iter().position(|(t, _)| t == "Save a bug report");
                // What is behind the box is covered.
                let texts = &all[title.expect("the title")..];
                for label in ["Session", "Include last run", "Save a copy", "Back"] {
                    assert!(texts.iter().any(|(t, _)| t == label), "{label} {size:?}");
                }
                let screen = Rect::from_min_size(Pos2::ZERO, size);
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
    let _ = std::fs::remove_dir_all(root);
}
