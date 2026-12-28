//! Pointer journeys through rendered egui widgets at playing size.
use super::*;
use crate::{
    controls::MenuActions,
    game::Guide,
    options::OptionsTab,
    settings::{TEST_HILL, UiSize, UserSettings},
};

fn session() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    settings.reduced_motion = true;
    GameSession::new_sync(settings, false).unwrap()
}

fn ski(game: &mut GameSession, frames: usize) {
    for _ in 0..frames {
        game.step_frame(
            1. / 60.,
            Default::default(),
            glam::DVec2::ZERO,
            Default::default(),
        );
    }
}

#[test]
fn screenshots_identify_the_build_without_covering_other_readouts() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.settings.ui_size = UiSize::Large;
    game.settings.hud = HudMode::Off;
    let check = |game: &mut GameSession| {
        for size in [vec2(960., 540.), vec2(1440., 900.)] {
            let texts = painted(&ctx, game, size, vec![]).0;
            let label = crate::version::SCREEN_LABEL.as_str();
            let stamps: Vec<_> = texts.iter().filter(|(t, _)| t == label).collect();
            assert_eq!(stamps.len(), 1, "{:?}", game.screen);
            let stamp = stamps[0].1;
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(stamp));
            assert!(stamp.right() > size.x * 0.95 && stamp.top() < size.y * 0.03);
            for (text, r) in texts {
                if text != label {
                    assert!(!stamp.expand(2.).intersects(r), "{:?} {text}", game.screen);
                }
            }
        }
    };
    check(&mut game);
    game.begin_drop_in();
    ski(&mut game, 80);
    check(&mut game);
    game.settings.show_fps = true;
    game.company = Some(crate::net::Company {
        line: "Together".into(),
        at: None,
    });
    check(&mut game);
    game.apply_command(UiCommand::EnterMountainMap);
    assert_eq!(game.screen, Screen::MountainMap);
    check(&mut game);
    game.apply_command(UiCommand::Back);
    game.focus_lost();
    assert_eq!(game.screen, Screen::Pause);
    check(&mut game);
    game.apply_command(UiCommand::EnterReplay);
    assert_eq!(game.screen, Screen::Replay);
    check(&mut game);
}

#[test]
fn mouse_chooses_gear_drops_in_and_cancels_a_different_setup() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.settings.ui_size = UiSize::Large;
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(960., 540.), text);
    click(&mut game, "Choose a run");
    click(&mut game, "Skis & light");
    click(&mut game, SkiPreset::Powder.name());
    click(&mut game, "Night");
    click(&mut game, "Drop in");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.ski, SkiPreset::Powder);
    assert_eq!(game.settings.time_of_day, TimeOfDay::Night);
    ski(&mut game, 10);
    game.focus_lost();
    let at = game.ride.snapshot().tick;
    click(&mut game, "Choose a run");
    click(&mut game, "Skis & light");
    click(&mut game, SkiPreset::Carver.name());
    click(&mut game, "Low Sun");
    click(&mut game, "Pause");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.ride.snapshot().tick, at);
    assert_eq!(game.settings.ski, SkiPreset::Powder);
    assert_eq!(game.settings.time_of_day, TimeOfDay::Night);
}

#[test]
fn picker_actions_fit_for_keyboard_and_both_controller_layouts() {
    use crate::ui::prompts::PadStyle;
    let mut game = session();
    game.apply_command(UiCommand::GoOverview);
    game.settings.ui_size = UiSize::Large;
    for (device, pad) in [
        (InputDevice::KeyboardMouse, PadStyle::Xbox),
        (InputDevice::Gamepad, PadStyle::Xbox),
        (InputDevice::Gamepad, PadStyle::PlayStation),
    ] {
        game.set_controller(Some("Gamepad"), pad);
        let ctx = egui::Context::default();
        let size = vec2(960., 540.);
        let frame = |game: &mut GameSession| {
            painted_by(&ctx, game, size, vec![], |ctx, theme, game, s| {
                draw_screen(ctx, theme, game, device, s)
            })
            .0
        };
        frame(&mut game);
        let texts = frame(&mut game);
        let mut prev = 0.;
        for label in ["Drop in", "Scout", "Section", "Choose", "Settings", "Title"] {
            let rect = texts
                .iter()
                .find(|(s, _)| s == label)
                .unwrap_or_else(|| panic!("{label} on {device:?} {pad:?}"))
                .1;
            assert!(
                rect.left() >= prev && rect.right() <= size.x && rect.bottom() <= size.y,
                "{label} on {device:?} {pad:?}: {rect:?}"
            );
            prev = rect.right();
        }
    }
}

#[test]
fn guide_returns_to_controls_settings_then_title() {
    let mut game = session();
    let ctx = egui::Context::default();
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(1280., 720.), text);
    click(&mut game, "Settings");
    click(&mut game, "Controls");
    click(&mut game, "View controls");
    click(&mut game, "Tricks & rails");
    assert_eq!(game.guide, Guide::Tricks);
    click(&mut game, "Camera & menus");
    assert_eq!(game.guide, Guide::Camera);
    click(&mut game, "Done");
    assert!(matches!(game.screen, Screen::Settings { .. }));
    assert_eq!(game.options_tab, OptionsTab::Controls);
    click(&mut game, "Done");
    assert_eq!(game.screen, Screen::Title);
    assert_eq!(
        game.title_items()[game.title_focus].command,
        UiCommand::OpenSettings
    );
}

#[test]
fn wardrobe_colour_selection_keeps_focus_when_returning_to_rows() {
    let mut game = session();
    let ctx = egui::Context::default();
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(1280., 720.), text);
    click(&mut game, "Skier");
    click(&mut game, "Jacket");
    click(&mut game, "Main");
    let focused = game.wardrobe.as_ref().unwrap().row;
    for close in ["Rows", "Done"] {
        click(&mut game, "Colours");
        assert!(game.wardrobe.as_ref().unwrap().in_palette);
        click(&mut game, close);
        let room = game.wardrobe.as_ref().unwrap();
        assert!(!room.in_palette);
        assert_eq!(room.row, focused);
    }
    click(&mut game, "Done");
    assert_eq!(game.screen, Screen::Title);
}

#[test]
fn mountain_map_route_buttons_and_mark_obey_the_dialog() {
    let mut game = session();
    game.begin_drop_in();
    game.apply_command(UiCommand::EnterMountainMap);
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let click = |game: &mut GameSession, label| click_label(&ctx, game, size, label);
    // The map number and the route entry both preview the run.
    let drop = game.settings.drop_index;
    let badges: Vec<_> = painted(&ctx, &mut game, size, vec![])
        .0
        .into_iter()
        .filter(|(t, _)| t == "3")
        .collect();
    assert_eq!(badges.len(), 2);
    let at = badges
        .iter()
        .map(|(_, r)| r.center())
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    let cmd = click_at(&ctx, &mut game, size, at);
    assert_eq!(cmd, UiCommand::MapRun(2));
    game.apply_command(cmd);
    assert_eq!(game.map.selected, 2);
    assert_eq!(game.settings.drop_index, drop);
    let lane = &game.mapped_place().lines[4].0;
    click(&mut game, lane);
    assert_eq!(game.map.selected, 4);
    click(&mut game, "Find me");
    assert!(game.map.zoom > 1.);
    click(&mut game, "Fit map");
    assert_eq!(game.map.zoom, 1.);
    click(&mut game, "Mark");
    assert!(game.map.on_mark());
    let cursor = game.map.cursor;
    click(&mut game, "Clear tracks");
    assert_eq!(game.confirm, Some(Confirm::ClearTracks));
    let _ = click_at(&ctx, &mut game, size, pos2(480., 62.));
    assert_eq!(game.map.cursor, cursor);
    assert_eq!(game.confirm, Some(Confirm::ClearTracks));
    click(&mut game, "Cancel");
    click(&mut game, "Remove");
    assert!(game.map.waypoint.is_none());
    click(&mut game, "Back");
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn replay_controls_and_map_cancel_are_clickable() {
    let mut game = session();
    let ctx = egui::Context::default();
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(960., 540.), text);
    game.begin_drop_in();
    ski(&mut game, 80);
    game.focus_lost();
    let paused_at = game.last_snapshot.time;
    click(&mut game, "Watch replay");
    assert_eq!(game.screen, Screen::Replay);
    click(&mut game, "Pause");
    assert!(game.replay_player.as_ref().unwrap().is_paused());
    ski(&mut game, 1);
    click(&mut game, "Slow");
    assert!(game.replay_player.as_ref().unwrap().manual_slow_motion());
    click(&mut game, "Auto speed");
    assert!(!game.replay_player.as_ref().unwrap().manual_slow_motion());
    click(&mut game, "Free orbit");
    assert!(game.replay_player.as_ref().unwrap().is_free_orbit());
    click(&mut game, "Follow");
    assert!(!game.replay_player.as_ref().unwrap().is_free_orbit());
    click(&mut game, "Exit");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.last_snapshot.time, paused_at);
    assert_eq!(
        game.pause_items()[game.pause_focus].command,
        UiCommand::EnterReplay
    );
    click(&mut game, "Mountain map");
    let overlay = game.overlay;
    click(&mut game, "Clear tracks");
    assert_eq!(game.confirm, Some(Confirm::ClearTracks));
    click(&mut game, "Cancel");
    assert!(game.confirm.is_none());
    assert_eq!(game.overlay, overlay);
    click(&mut game, "Back");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(
        game.pause_items()[game.pause_focus].command,
        UiCommand::EnterMountainMap
    );
    click(&mut game, "Mountain map");
    click(&mut game, "Replay");
    click(&mut game, "Exit");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.last_snapshot.time, paused_at);
    click(&mut game, "Resume");
    game.apply_command(UiCommand::EnterReplay);
    click(&mut game, "Exit");
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn pointer_can_get_up_after_a_fall() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.begin_drop_in();
    crate::net::robot::trip(&mut game.ride);
    ski(&mut game, 45);
    assert_eq!(game.last_snapshot.mode, SkierMode::Crashed);
    click_label(&ctx, &mut game, vec2(1280., 720.), "Get up");
    ski(&mut game, 300);
    assert_ne!(game.last_snapshot.mode, SkierMode::Crashed);
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn slope_warning_only_appears_while_skiing_uphill() {
    let mut game = session();
    game.begin_drop_in();
    // The groomed lane falls 15° toward +Z here, with a flat runout past z=576.
    game.last_snapshot.com = DVec3::new(20., 0., 100.);
    let ctx = egui::Context::default();
    let draw = |game: &mut GameSession, velocity, mode| {
        game.last_snapshot.velocity = velocity;
        game.last_snapshot.mode = mode;
        painted(&ctx, game, vec2(1280., 720.), vec![]).0
    };
    let up = -DVec3::Z * 32.;
    let texts = draw(&mut game, up, SkierMode::Skiing);
    let label = |name: &str| {
        texts
            .iter()
            .find(|(s, _)| s == name)
            .unwrap_or_else(|| panic!("missing {name} in {texts:?}"))
            .1
    };
    assert!(label("Uphill +15°").left() > label("km/h").right());
    let clear = |game: &mut GameSession, velocity, mode| {
        let texts = draw(game, velocity, mode);
        assert!(
            !texts
                .iter()
                .any(|(s, _)| s.contains('°') || s.contains("Uphill")),
            "{texts:?}"
        );
    };
    // Same context and consecutive frames catch warnings that linger after a turn.
    clear(&mut game, -up, SkierMode::Skiing);
    clear(&mut game, DVec3::X * 12., SkierMode::Skiing);
    clear(&mut game, DVec3::ZERO, SkierMode::Skiing);
    clear(&mut game, up, SkierMode::Airborne);
    clear(&mut game, up, SkierMode::Crashed);
    game.slide = Some(Default::default());
    clear(&mut game, up, SkierMode::Skiing);
    game.slide = None;
    game.last_snapshot.com.z = 610.;
    clear(&mut game, up, SkierMode::Skiing);
    game.last_snapshot.com.z = 100.;
    game.settings.hud = HudMode::Off;
    clear(&mut game, up, SkierMode::Skiing);
    game.settings.hud = HudMode::Minimal;
    game.camera.set_mode(CamMode::Scout);
    clear(&mut game, up, SkierMode::Skiing);
}

#[test]
fn hints_clear_at_speed_and_return_for_stops_and_tricks() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.begin_drop_in();
    let shows = |game: &mut GameSession, label| {
        painted(&ctx, game, vec2(1280., 720.), vec![])
            .0
            .iter()
            .any(|(s, _)| s == label)
    };
    game.last_snapshot.velocity = DVec3::Z * 12.;
    assert!(shows(&mut game, "Brake"));
    game.stats.time = 6.;
    assert!(!shows(&mut game, "Brake"));
    game.last_snapshot.trick.on = true;
    assert!(shows(&mut game, "Grab"));
    game.last_snapshot.trick.on = false;
    game.last_snapshot.velocity = DVec3::ZERO;
    assert!(shows(&mut game, "Go"));
    game.settings.button_hints = false;
    assert!(!shows(&mut game, "Go"));
}

#[test]
fn display_focus_reaches_both_ends_and_cancel_returns_to_the_same_row() {
    let mut game = session();
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Display));
    for (size, ui_size) in [
        (vec2(960., 540.), UiSize::Large),
        (vec2(1024., 768.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
        (vec2(1440., 900.), UiSize::Large),
        (vec2(1920., 1080.), UiSize::Large),
        (vec2(2560., 1440.), UiSize::Normal),
        (vec2(3840., 2160.), UiSize::Normal),
    ] {
        let ctx = egui::Context::default();
        game.settings.ui_size = ui_size;
        for (up, label) in [(true, "Show Frame Rate"), (false, "Fullscreen")] {
            game.step_frame(
                1. / 60.,
                Default::default(),
                glam::DVec2::ZERO,
                MenuActions {
                    up,
                    down: !up,
                    ..Default::default()
                },
            );
            let focus = game.options_focus;
            let id = game.options_tab.options()[focus];
            assert_eq!(id.label(), label);
            painted(&ctx, &mut game, size, vec![]);
            let (texts, _) = painted(&ctx, &mut game, size, vec![]);
            let bounds = |name: &str| {
                texts
                    .iter()
                    .find(|(s, _)| s == name)
                    .unwrap_or_else(|| panic!("missing {name} at {size:?}"))
                    .1
            };
            let row = bounds(label);
            let help = bounds(id.help());
            assert!(
                row.top() > bounds("Display").bottom(),
                "{label} at {size:?}"
            );
            assert!(row.bottom() < bounds("Done").top(), "{label} at {size:?}");
            assert!(
                help.bottom() < size.y && help.right() <= size.x,
                "{help:?} at {size:?}"
            );
            click_label(&ctx, &mut game, size, "Reset to defaults");
            assert_eq!(
                game.confirm,
                Some(Confirm::ResetOptions(OptionsTab::Display))
            );
            click_label(&ctx, &mut game, size, "Cancel");
            assert!(game.confirm.is_none());
            assert_eq!(game.options_focus, focus);
            assert_eq!(game.settings.ui_size, ui_size);
        }
    }
}
