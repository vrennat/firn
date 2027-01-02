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
    settings.ui.reduced_motion = true;
    GameSession::new_sync(settings, false).unwrap()
}

#[test]
fn private_trick_message_uses_only_the_friend_label_and_respects_quiet_motion() {
    use crate::{
        game::lobby::Friend,
        net::{Company, Landing},
    };
    use firn_sim::skier::{Grab, Trick};
    let mut game = session();
    game.apply_command(UiCommand::DropTestHill);
    game.settings.ui.ui_size = UiSize::Large;
    game.settings.run.skier_name = "Local".into();
    game.company = Some(Company {
        line: "With a friend".into(),
        at: None,
    });
    game.lobby.friend = Some(Friend::default());
    let size = vec2(800., 450.);
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let ctx = egui::Context::default();
    let trick = Trick {
        flips: -1,
        spins: 4,
        grab: Some(Grab::Safety),
    };
    let painted_at = |g: &mut GameSession, phase: f32, landed| {
        g.lobby.friend.as_mut().unwrap().landing = Some(Landing {
            trick,
            landed,
            phase,
        });
        painted(&ctx, g, size, vec![]).0
    };
    let frame = |g: &mut GameSession, phase: f32, name: &str, grade: &str, landed| {
        let labels = painted_at(g, phase, landed);
        let line = |label: &str| labels.iter().find(|(t, _)| t == label).unwrap().1;
        let title = line(&format!("{name}   /   {grade}"));
        let body = line(&trick.name());
        assert!(screen.contains_rect(title.union(body)));
        assert!(title.bottom() <= body.top() + 1.);
        assert!(
            !labels
                .iter()
                .any(|(s, _)| s.contains("Local") || s == "With a friend")
        );
        title
    };
    frame(&mut game, 0., "Your friend", "Bail", Landed::Bail);
    let who = "WWWWWWWWWWWWWWWW";
    game.lobby.friend.as_mut().unwrap().name = who.into();
    for quiet in [false, true] {
        game.settings.ui.reduced_motion = quiet;
        let first = frame(&mut game, 0., who, "Clean", Landed::Clean);
        let rest = frame(&mut game, 0.5, who, "Clean", Landed::Clean);
        assert_eq!(first == rest, quiet);
    }
    frame(&mut game, 0.5, who, "Sketchy", Landed::Sketchy);
    for (shared, note) in [(true, false), (false, true)] {
        game.lobby.shared = shared;
        game.note_open = note;
        let labels = painted_at(&mut game, 0.5, Landed::Clean);
        assert!(
            !labels
                .iter()
                .any(|(t, _)| t.contains(who) || t == &trick.name())
        );
    }
}

#[test]
fn skier_name_stays_local_when_changing_and_sharing_outfits() {
    use crate::{
        game::wardrobe::{Dress, Row, Tab},
        settings::MemoryStorage,
    };
    let mut game = session();
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    game.settings.ui.ui_size = UiSize::Large;
    let before = game.settings.look.code();
    game.apply_command(UiCommand::OpenWardrobe);
    click_label(&ctx, &mut game, size, "Set name");
    assert!(game.name_editor.is_some());
    let type_in = |game: &mut GameSession, name: &str| {
        painted(&ctx, game, size, vec![egui::Event::Paste(name.into())]);
    };
    let press = |game: &mut GameSession, text: &str| {
        let line = painted(&ctx, game, size, vec![])
            .0
            .into_iter()
            .find(|(t, _)| t == text)
            .unwrap();
        click_at(&ctx, game, size, line.1.center());
    };
    type_in(&mut game, "  Zoë   O’Neill\nother line");
    press(&mut game, "Save");
    assert!(game.name_editor.is_none());
    assert_eq!(game.settings.run.skier_name, "Zoë O’Neill");
    assert_eq!(game.settings.look.code(), before);
    assert!(game.settings_dirty);
    let store = MemoryStorage::default();
    game.settings.save(&store).unwrap();
    assert_eq!(UserSettings::load(&store), game.settings);
    let dress = |game: &mut GameSession, cmd| game.apply_command(UiCommand::Dress(cmd));
    dress(&mut game, Dress::RandomAll);
    dress(&mut game, Dress::Undo);
    assert_eq!(game.settings.look.code(), before);
    dress(&mut game, Dress::Tab(Tab::Looks));
    click_label(&ctx, &mut game, size, "Zoë O’Neill");
    assert!(game.name_editor.is_some());
    game.name_input(MenuActions {
        back: true,
        ..Default::default()
    });
    painted(&ctx, &mut game, size, vec![]);
    dress(&mut game, Dress::Tab(Tab::Body));
    let name = Tab::Body
        .rows()
        .iter()
        .position(|&r| r == Row::Name)
        .unwrap();
    dress(&mut game, Dress::Focus(name));
    game.apply_command(UiCommand::ConfirmWardrobe);
    type_in(&mut game, " XX");
    press(&mut game, "Cancel");
    assert_eq!(game.settings.run.skier_name, "Zoë O’Neill");
    for note in [true, false] {
        game.note_open = note;
        let visible = |t: &str| t.contains("O’Neill");
        assert_eq!(
            painted(&ctx, &mut game, size, vec![])
                .0
                .iter()
                .any(|(t, _)| visible(t)),
            !note
        );
        assert_eq!(game.title_items().iter().any(|m| visible(&m.detail)), !note);
        assert_eq!(game.pause_items().iter().any(|m| visible(&m.detail)), !note);
    }
}

#[test]
fn cancelling_a_skier_name_beats_a_simultaneous_save_click() {
    use crate::game::wardrobe::Dress;
    let mut game = session();
    game.apply_command(UiCommand::OpenWardrobe);
    game.apply_command(UiCommand::Dress(Dress::Name));
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    painted(&ctx, &mut game, size, vec![egui::Event::Text("Noa".into())]);
    let texts = painted(&ctx, &mut game, size, vec![]).0;
    assert!(texts.iter().any(|(t, _)| t == "Noa"));
    let pos = texts
        .into_iter()
        .find(|(t, _)| t == "Save")
        .unwrap()
        .1
        .center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: Default::default(),
    };
    painted(
        &ctx,
        &mut game,
        size,
        vec![egui::Event::PointerMoved(pos), button(true)],
    );
    let cancel = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    painted(&ctx, &mut game, size, vec![cancel.clone(), button(false)]);
    assert!(game.name_editor.is_none());
    assert!(game.settings.run.skier_name.is_empty());
    for (events, expected) in [
        (vec![cancel], ""),
        (vec![egui::Event::Text("a".into())], "Noa"),
    ] {
        game.apply_command(UiCommand::Dress(Dress::Name));
        painted(&ctx, &mut game, size, vec![egui::Event::Text("No".into())]);
        game.name_input(MenuActions {
            action_y: true,
            ..Default::default()
        });
        painted(&ctx, &mut game, size, events);
        assert!(game.name_editor.is_none());
        assert_eq!(game.settings.run.skier_name, expected);
    }
}

#[test]
fn skier_name_accepts_a_controller_and_a_blank_save() {
    use crate::game::wardrobe::Dress;
    let ctx = egui::Context::default();
    let mut game = session();
    game.apply_command(UiCommand::OpenWardrobe);
    let open = |g: &mut GameSession| g.apply_command(UiCommand::Dress(Dress::Name));
    let confirm = MenuActions {
        confirm: true,
        ..Default::default()
    };
    let save = MenuActions {
        action_y: true,
        ..Default::default()
    };
    let erase = MenuActions {
        action_x: true,
        ..Default::default()
    };
    open(&mut game);
    game.name_input(confirm);
    game.name_input(MenuActions {
        right: true,
        ..Default::default()
    });
    game.name_input(confirm);
    game.name_input(erase);
    game.name_input(MenuActions {
        down: true,
        ..Default::default()
    });
    game.name_input(confirm);
    game.name_input(save);
    painted(&ctx, &mut game, vec2(800., 450.), vec![]);
    assert_eq!(game.settings.run.skier_name, "Al");
    open(&mut game);
    game.name_input(erase);
    game.name_input(erase);
    game.name_input(save);
    painted(&ctx, &mut game, vec2(800., 450.), vec![]);
    assert!(game.settings.run.skier_name.is_empty());
    assert!(game.name_editor.is_none());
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
fn title_credits_seafarer_above_the_mountain_and_menu() {
    let mut game = session();
    for size in [vec2(960., 540.), vec2(1280., 720.), vec2(1920., 1080.)] {
        for ui in [UiSize::Small, UiSize::Normal, UiSize::Large] {
            game.settings.ui.ui_size = ui;
            let ctx = egui::Context::default();
            painted(&ctx, &mut game, size, vec![]);
            let lines = painted(&ctx, &mut game, size, vec![]).0;
            let bounds = |label: &str| {
                lines
                    .iter()
                    .find(|(s, _)| s.starts_with(label))
                    .unwrap_or_else(|| panic!("missing {label} at {size:?}"))
                    .1
            };
            let credit = bounds("Music by");
            assert!(lines.iter().any(|(text, _)| text == "Music by"));
            let place = bounds("Practice");
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(credit));
            assert!((credit.left() - place.left()).abs() < 1.);
            assert!(credit.bottom() < place.top());
            assert!(place.bottom() < bounds("Ride solo").top());
        }
    }
}

#[test]
fn screenshots_identify_the_build_without_covering_other_readouts() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.settings.ui.ui_size = UiSize::Large;
    game.settings.ui.hud = HudMode::Off;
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
    game.settings.ui.show_fps = true;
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
    use crate::{character::look::Part, settings::MemoryStorage};
    let mut game = session();
    let storage = MemoryStorage::default();
    let ctx = egui::Context::default();
    game.settings.ui.ui_size = UiSize::Large;
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(960., 540.), text);
    click(&mut game, "Mountain map");
    click(&mut game, "Run setup");
    click(&mut game, "Skis & light");
    click(&mut game, SkiPreset::Powder.name());
    assert_eq!(game.menus.gear_row, crate::game::GearRow::Skis);
    click(&mut game, "Park");
    let poles = game.settings.look.part(Part::Poles);
    assert_eq!(Part::Poles.styles()[usize::from(poles.style)].name, "Park");
    click(&mut game, "Preview & colours");
    click(&mut game, "None");
    assert!(!game.settings.look.has_poles());
    let labels = painted(&ctx, &mut game, vec2(960., 540.), vec![]).0;
    assert!(!labels.iter().any(|(s, _)| matches!(
        s.as_str(),
        "Shaft" | "Grip" | "Basket" | "Random" | "Section"
    )));
    click(&mut game, "Undo");
    click(&mut game, "Done");
    assert_eq!(game.menus.gear_row, crate::game::GearRow::Poles);
    assert_eq!(game.settings.look.part(Part::Poles), poles);
    click(&mut game, "Night");
    assert_eq!(game.menus.gear_row, crate::game::GearRow::Light);
    let move_across = |game: &mut GameSession, right| {
        game.step_frame(
            1. / 60.,
            Default::default(),
            glam::DVec2::ZERO,
            MenuActions {
                right,
                left: !right,
                ..Default::default()
            },
        );
    };
    move_across(&mut game, true);
    assert_eq!(game.settings.run.time_of_day, TimeOfDay::Dawn);
    assert_eq!(game.settings.ski, SkiPreset::Powder);
    move_across(&mut game, false);
    click(&mut game, "Drop in");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.ski, SkiPreset::Powder);
    assert_eq!(game.settings.run.time_of_day, TimeOfDay::Night);
    ski(&mut game, 10);
    game.focus_lost();
    let at = game.ride.snapshot().tick;
    click(&mut game, "Mountain map");
    click(&mut game, "Run setup");
    click(&mut game, "Skis & light");
    click(&mut game, SkiPreset::Carver.name());
    move_across(&mut game, false);
    assert_eq!(game.settings.ski, SkiPreset::FlatTail);
    assert_eq!(game.settings.run.time_of_day, TimeOfDay::Night);
    click(&mut game, "Low Sun");
    click(&mut game, "None");
    assert!(!game.settings.look.has_poles());
    game.flush_settings(&storage);
    assert_eq!(UserSettings::load(&storage).look.part(Part::Poles), poles);
    click(&mut game, "Map");
    click(&mut game, "Back");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.ride.snapshot().tick, at);
    assert_eq!(game.settings.ski, SkiPreset::Powder);
    assert_eq!(game.settings.run.time_of_day, TimeOfDay::Night);
    assert_eq!(game.settings.look.part(Part::Poles), poles);
}

#[test]
fn the_selected_skis_follow_the_player_from_the_picker_into_replay() {
    use firn_sim::{input::InputFrame, ski::SkiShape};
    for (from_skier, preset) in [
        SkiPreset::UltraCompact,
        SkiPreset::TwinTip,
        SkiPreset::FlatTail,
    ]
    .into_iter()
    .flat_map(|pair| [(true, pair), (false, pair)])
    {
        let mut game = session();
        game.settings.ui.ui_size = UiSize::Large;
        let ctx = egui::Context::default();
        let click = |g: &mut GameSession, label| click_label(&ctx, g, vec2(960., 540.), label);
        let path = if from_skier {
            ["Skier", "Gear", "Skis"]
        } else {
            ["Mountain map", "Run setup", "Skis & light"]
        };
        for label in path {
            click(&mut game, label);
        }
        let look = game.settings.look;
        click(&mut game, preset.name());
        assert_eq!(game.settings.ski, preset);
        assert_eq!(game.settings.look, look);
        if from_skier {
            click(&mut game, "Done");
            click(&mut game, "Ride solo");
        } else {
            click(&mut game, "Drop in");
        }
        assert_eq!(game.screen, Screen::Skiing);
        assert_eq!(game.ride.sim().unwrap().setup.ski, preset);
        for _ in 0..42 {
            game.step_frame(
                1. / 60.,
                InputFrame::default().with_pressure(0.3),
                glam::DVec2::ZERO,
                MenuActions::default(),
            );
        }
        let live = game.last_snapshot.skis;
        game.apply_command(UiCommand::EnterReplay);
        ski(&mut game, 3);
        let replay = &game.replay.frame.as_ref().unwrap().snapshot;
        let shape = SkiShape::preset(preset);
        for foot in live.iter().chain(&replay.skis) {
            assert_eq!(foot.preset, Some(preset));
            assert!((foot.nodes[0].s - shape.tail()).abs() < 1e-6);
            assert!((foot.nodes.last().unwrap().s - shape.tip()).abs() < 1e-6);
        }
    }
}

#[test]
fn picker_actions_fit_for_keyboard_and_both_controller_layouts() {
    use crate::ui::prompts::PadStyle;
    let mut game = session();
    game.apply_command(UiCommand::GoOverview);
    game.settings.ui.ui_size = UiSize::Large;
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
        for (origin, start, back) in [
            (Screen::Title, "Drop in", "Title"),
            (Screen::Pause, "Apply & restart", "Cancel"),
        ] {
            game.overview_return.back = origin;
            let texts = frame(&mut game);
            let mut prev = 0.;
            for label in [start, "Scout", "Section", "Choose", "Settings", back] {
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
}

#[test]
fn guide_returns_to_controls_settings_then_title() {
    let mut game = session();
    let ctx = egui::Context::default();
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(1280., 720.), text);
    click(&mut game, "Settings");
    click(&mut game, "Controls");
    click(&mut game, "View controls");
    assert_eq!(game.menus.guide, Guide::Skiing);
    click(&mut game, "Basics");
    assert_eq!(game.menus.guide, Guide::Basics);
    click(&mut game, "Tricks & rails");
    assert_eq!(game.menus.guide, Guide::Tricks);
    click(&mut game, "Camera & menus");
    assert_eq!(game.menus.guide, Guide::Camera);
    click(&mut game, "Done");
    assert!(matches!(game.screen, Screen::Settings { .. }));
    assert_eq!(game.menus.options_tab, OptionsTab::Controls);
    click(&mut game, "Done");
    assert_eq!(game.screen, Screen::Title);
    assert_eq!(
        game.title_items()[game.menus.title_focus].command,
        UiCommand::OpenSettings
    );
}

#[test]
fn sharing_is_optional_and_closes_back_on_the_same_outfit() {
    let mut game = session();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui.ui_size = UiSize::Large;
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    click(&mut game, "Skier");
    let code = game.settings.look.code();
    let shows_code = |game: &mut GameSession| {
        painted(&ctx, game, size, vec![])
            .0
            .iter()
            .any(|(s, _)| s.contains(&code))
    };
    shows_code(&mut game);
    assert!(!shows_code(&mut game));
    click(&mut game, "Share outfit");
    shows_code(&mut game);
    assert!(shows_code(&mut game));
    click(&mut game, "Back");
    assert!(matches!(game.screen, Screen::Wardrobe { .. }));
    assert!(!shows_code(&mut game));
    assert_eq!(game.settings.look.code(), code);
    click(&mut game, "Done");
    assert_eq!(game.screen, Screen::Title);
}

#[test]
fn share_outfit_stays_in_its_grid_cell_and_can_be_reached_sideways() {
    use crate::game::wardrobe::{Dress, Row, Tab};
    let mut game = session();
    game.apply_command(UiCommand::OpenWardrobe);
    game.apply_command(UiCommand::Dress(Dress::Tab(Tab::Looks)));
    game.transition_t = 1.;
    let rows = Tab::Looks.rows();
    let last = rows.len() - 1;
    game.apply_command(UiCommand::Dress(Dress::Focus(last)));
    for (size, ui_size) in [
        (vec2(800., 450.), UiSize::Large),
        (vec2(1512., 949.), UiSize::Normal),
        (vec2(2560., 1440.), UiSize::Large),
    ] {
        game.settings.ui.ui_size = ui_size;
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let frame = |game: &mut GameSession| {
            wardrobe_shapes(&ctx, screen, game, InputDevice::KeyboardMouse)
        };
        frame(&mut game);
        let shapes = frame(&mut game);
        let cell = |row: Row| {
            let label = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == row.label(Tab::Looks) => Some(t.pos),
                    _ => None,
                })
                .unwrap();
            shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Rect(r) if r.rect.contains(label) => Some(r.rect),
                    _ => None,
                })
                .min_by(|a, b| a.area().total_cmp(&b.area()))
                .unwrap()
        };
        let share = cell(Row::Share);
        let above = cell(rows[last - 2]);
        assert!(
            (share.left() - above.left()).abs() < 1.,
            "{size}: {share:?}"
        );
        assert!(
            (share.right() - above.right()).abs() < 1.,
            "{size}: {share:?} vs {above:?}"
        );
    }
    if last % 2 == 1 {
        for (left, expected) in [(true, last - 1), (false, last)] {
            game.step_frame(
                1. / 60.,
                Default::default(),
                glam::DVec2::ZERO,
                MenuActions {
                    left,
                    right: !left,
                    ..Default::default()
                },
            );
            assert_eq!(game.wardrobe.as_ref().unwrap().row, expected);
        }
    }
}

#[test]
fn skier_keeps_the_grid_column_and_worn_look_on_reentry() {
    let mut game = session();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui.ui_size = UiSize::Large;
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    click(&mut game, "Skier");
    click(&mut game, "Arcade");
    let row = game.wardrobe.as_ref().unwrap().row;
    assert_eq!(row % 2, 1);
    let worn = game.settings.look;
    click(&mut game, "Share outfit");
    click(&mut game, "Back");
    game.step_frame(
        1. / 60.,
        Default::default(),
        glam::DVec2::ZERO,
        MenuActions {
            up: true,
            ..Default::default()
        },
    );
    assert_eq!(game.wardrobe.as_ref().unwrap().row, row);
    click(&mut game, "Done");
    click(&mut game, "Skier");
    assert_eq!(game.wardrobe.as_ref().unwrap().row, row);
    assert_eq!(game.settings.look, worn);
}

#[test]
fn compact_skier_keeps_skin_and_jacket_styles_in_reach() {
    use crate::game::wardrobe::Row;
    let mut game = session();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui.ui_size = UiSize::Large;
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    click(&mut game, "Skier");
    click(&mut game, "Face");
    click(&mut game, "Skin");
    click(&mut game, "Skin tone");
    let room = game.wardrobe.as_ref().unwrap();
    assert_eq!(room.tab.rows()[room.row], Row::Skin);
    let top = painted(&ctx, &mut game, size, vec![]).0;
    let skin = top.iter().find(|(t, _)| t == "Skin tone").unwrap().1;
    let bar = top.iter().find(|(t, _)| t == "Done").unwrap().1;
    assert!(skin.bottom() + 36. < bar.top() - 14., "{skin:?} {bar:?}");
    click(&mut game, "Gear");
    click(&mut game, "Skis");
    let gear = painted(&ctx, &mut game, size, vec![]).0;
    assert!(gear.iter().any(|(text, _)| text == "Headwear"));
    assert!(!gear.iter().any(|(text, _)| text == "Poles"));
    click(&mut game, "Clothing");
    click(&mut game, "Jacket");
    click(&mut game, "Main");
    click(&mut game, "Colours");
    assert!(game.wardrobe.as_ref().unwrap().in_palette);
    click(&mut game, "Puffer");
    let room = game.wardrobe.as_ref().unwrap();
    assert_eq!(room.tab.rows()[room.row], Row::Style);
    assert!(!room.in_palette);
}

fn wardrobe_shapes(
    ctx: &egui::Context,
    screen: Rect,
    game: &mut GameSession,
    device: InputDevice,
) -> Vec<egui::epaint::ClippedShape> {
    let theme = UiTheme::load_embedded();
    let mut output = ctx.run_pass(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ctx| {
            let scale = UiTheme::scale_for(screen, game.settings.ui.ui_size);
            theme.apply_to_ctx(ctx, scale);
            draw_screen(ctx, &theme, game, device, scale);
        },
    );
    // Layout-only passes have no renderer to consume font uploads.
    output.textures_delta.clear();
    output.shapes
}

#[test]
fn sculpt_controls_fit_their_clip_rect_and_leave_the_action_bar_clear() {
    use crate::{
        game::wardrobe::{Dress, FacePage, Feature, Row, Tab},
        ui::prompts::PadStyle,
    };
    let mut game = session();
    game.apply_command(UiCommand::OpenWardrobe);
    game.transition_t = 1.;
    let look = &mut game.settings.look;
    look.sculpt.0.fill(1);
    for later in [
        Feature::NoseLength,
        Feature::NoseTip,
        Feature::ChinWidth,
        Feature::FaceLength,
        Feature::CheekFullness,
        Feature::JawEdge,
        Feature::BrowRidge,
        Feature::BrowThickness,
        Feature::BrowArch,
    ] {
        later.set(look, 1);
    }
    for (size, ui_size) in [
        (vec2(800., 450.), UiSize::Large),
        (vec2(960., 540.), UiSize::Large),
        (vec2(1024., 768.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
        (vec2(2560., 1440.), UiSize::Normal),
        (vec2(3440., 1440.), UiSize::Large),
    ] {
        game.settings.ui.ui_size = ui_size;
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        for (device, pad) in [
            (InputDevice::KeyboardMouse, PadStyle::Xbox),
            (InputDevice::Gamepad, PadStyle::Xbox),
            (InputDevice::Gamepad, PadStyle::PlayStation),
        ] {
            game.set_controller(Some("Controller"), pad);
            let ctx = egui::Context::default();
            let frame = |game: &mut GameSession| wardrobe_shapes(&ctx, screen, game, device);
            for page in FacePage::ALL {
                let tab = Tab::Sculpt(page);
                game.apply_command(UiCommand::Dress(Dress::Tab(tab)));
                frame(&mut game);
                let focus = page.rows().len() - 1;
                game.apply_command(UiCommand::Dress(Dress::Focus(focus)));
                let shapes = frame(&mut game);
                let mut labels = Vec::new();
                for clipped in &shapes {
                    let Shape::Text(text) = &clipped.shape else {
                        continue;
                    };
                    let label = text.galley.text();
                    let bounds = Rect::from_min_size(text.pos, text.galley.size());
                    assert!(
                        screen.contains_rect(bounds)
                            && clipped.clip_rect.expand(1.).contains_rect(bounds),
                        "{size:?} {page:?} {label} at {bounds:?} clipped by {:?}",
                        clipped.clip_rect
                    );
                    if label.chars().count() < 3 {
                        continue;
                    }
                    for (other, area) in &labels {
                        assert!(
                            !bounds.shrink(1.).intersects(*area),
                            "{size:?} {page:?} {label} overlaps {other}"
                        );
                    }
                    labels.push((label, bounds));
                }
                for &row in page.rows() {
                    assert!(
                        labels.iter().any(|(s, _)| *s == row.label(tab)),
                        "{size:?} missing {row:?}"
                    );
                }
                for action in ["Adjust", "Reset", "Undo", "Done"] {
                    assert!(
                        labels.iter().any(|(s, _)| *s == action),
                        "{pad:?} missing {action}"
                    );
                }
                assert!(matches!(page.rows()[focus], Row::Sculpt(_)));
            }
        }
    }
}

#[test]
fn base_face_previews_and_their_names_select_the_same_shape() {
    use crate::{
        character::look::FACES,
        game::wardrobe::{Dress, Row},
    };
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    game.settings.look.sculpt.0[0] = 6;
    let original = game.settings.look;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    click_label(&ctx, &mut game, size, "Skier");
    click_label(&ctx, &mut game, size, "Face");
    wardrobe_shapes(&ctx, screen, &mut game, InputDevice::KeyboardMouse);
    let shapes = wardrobe_shapes(&ctx, screen, &mut game, InputDevice::KeyboardMouse);
    for (i, name) in FACES.iter().enumerate() {
        let label = shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == *name => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .unwrap();
        let icon = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Path(p) if p.closed && p.points.len() > 8 => {
                    Some(Rect::from_points(&p.points))
                }
                _ => None,
            })
            .filter(|r| r.y_range().contains(label.center().y) && r.right() < label.left())
            .max_by(|a, b| a.right().total_cmp(&b.right()))
            .expect(name);
        for point in [icon.center(), label.center()] {
            let cmd = click_at(&ctx, &mut game, size, point);
            assert_eq!(cmd, UiCommand::Dress(Dress::Set(Row::Face, i)));
            game.apply_command(cmd);
            assert_eq!(game.settings.look.features(), i);
            assert_eq!(game.settings.look.sculpt, original.sculpt);
        }
    }
}

#[test]
fn random_face_is_clickable_on_entry_and_keeps_reset_for_edits() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.settings.ui.ui_size = UiSize::Large;
    let size = vec2(800., 450.);
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    click(&mut game, "Skier");
    click(&mut game, "Face");
    let original = game.settings.look;
    click(&mut game, "Random face");
    let rolled = game.settings.look;
    assert_ne!(rolled.features(), original.features());
    click(&mut game, "Base face");
    click(&mut game, "Random face");
    click(&mut game, "Undo");
    assert_eq!(game.settings.look, rolled);
    click(&mut game, "Jaw");
    click(&mut game, "Wide");
    click(&mut game, "Reset");
    assert_eq!(game.settings.look.features(), rolled.features());
    assert_eq!(game.settings.look.sculpt.0[0], 0);
    click(&mut game, "Undo");
    click(&mut game, "Undo");
    assert_eq!(game.settings.look, rolled);
    click(&mut game, "Undo");
    assert_eq!(game.settings.look, original);
}

#[test]
fn sculpt_drag_reaches_every_jaw_position_and_undo_restores_inheritance() {
    let mut game = session();
    let ctx = egui::Context::default();
    game.settings.ui.ui_size = UiSize::Large;
    let size = vec2(800., 450.);
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    click_label(&ctx, &mut game, size, "Skier");
    click_label(&ctx, &mut game, size, "Face");
    click_label(&ctx, &mut game, size, "Jaw");
    click_label(&ctx, &mut game, size, "Jaw width");
    let before = game.settings.look;
    let shapes = wardrobe_shapes(&ctx, screen, &mut game, InputDevice::KeyboardMouse);
    let y = shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Narrow" => {
                Some(t.pos.y + t.galley.size().y * 0.5)
            }
            _ => None,
        })
        .unwrap();
    let line = shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r)
                if r.rect.height() < 5.
                    && r.rect.width() > 100.
                    && (r.rect.center().y - y).abs() < 1. =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("jaw slider");
    let at = |step: u8| pos2(line.left() + line.width() * f32::from(step - 1) / 48., y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let send = |game: &mut GameSession, events| {
        let cmd = painted(&ctx, game, size, events).1;
        game.apply_command(cmd);
    };
    send(&mut game, vec![egui::Event::PointerMoved(at(1))]);
    send(&mut game, vec![button(at(1), true)]);
    for step in (1..=49).rev() {
        send(&mut game, vec![egui::Event::PointerMoved(at(step))]);
        assert_eq!(game.settings.look.sculpt.place(0), Some(step as i8 - 25));
    }
    send(&mut game, vec![button(at(1), false)]);
    click_label(&ctx, &mut game, size, "Undo");
    assert_eq!(game.settings.look, before);
}

#[test]
fn sculpt_pointer_steps_and_resets_the_focused_feature() {
    use crate::game::wardrobe::{Feature, Row};
    let mut game = session();
    let before = game.settings.look;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    game.settings.ui.ui_size = UiSize::Large;
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    click(&mut game, "Skier");
    click(&mut game, "Face");
    click(&mut game, "Jaw");
    click(&mut game, "Wide");
    let room = game.wardrobe.as_ref().unwrap();
    assert_eq!(room.tab.rows()[room.row], Row::Sculpt(Feature::Jaw));
    assert_eq!(game.settings.look.sculpt.0[0], 7);
    click(&mut game, "Profile");
    assert!(game.wardrobe.as_ref().unwrap().side_on());
    click(&mut game, "Reset");
    assert_eq!(game.settings.look, before);
    click(&mut game, "Undo");
    assert_eq!(game.settings.look.sculpt.0[0], 7);
    click(&mut game, "Undo");
    assert_eq!(game.settings.look, before);
    click(&mut game, "Eyes");
    click(&mut game, "Eye colour");
    let room = game.wardrobe.as_ref().unwrap();
    assert_eq!(room.tab.rows()[room.row], Row::Sculpt(Feature::Iris));
    assert_eq!(game.settings.look, before);
}

#[test]
fn wardrobe_colour_selection_keeps_focus_when_returning_to_rows() {
    let mut game = session();
    let ctx = egui::Context::default();
    let click = |game: &mut GameSession, text| click_label(&ctx, game, vec2(1280., 720.), text);
    click(&mut game, "Skier");
    click(&mut game, "Clothing");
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
    // The map uses the full name where it fits and a number otherwise.
    let drop = game.settings.run.drop_index;
    let name = game.mapped_place().lines[2].0.clone();
    let labels = painted(&ctx, &mut game, size, vec![]).0;
    let mut on_map = labels.iter().filter(|(t, r)| {
        (t == "3" || t == &name) && (size.x * 0.3..size.x * 0.76).contains(&r.center().x)
    });
    let at = on_map.next().expect("route on map").1.center();
    assert!(on_map.next().is_none());
    let cmd = click_at(&ctx, &mut game, size, at);
    assert_eq!(cmd, UiCommand::MapRun(2));
    game.apply_command(cmd);
    assert_eq!(game.map.selected, 2);
    assert_eq!(game.settings.run.drop_index, drop);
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
    assert!(game.replay.player.as_ref().unwrap().is_paused());
    ski(&mut game, 1);
    click(&mut game, "Slow");
    assert!(game.replay.player.as_ref().unwrap().manual_slow_motion());
    click(&mut game, "Auto speed");
    assert!(!game.replay.player.as_ref().unwrap().manual_slow_motion());
    click(&mut game, "Free orbit");
    assert!(game.replay.player.as_ref().unwrap().is_free_orbit());
    click(&mut game, "Follow");
    assert!(!game.replay.player.as_ref().unwrap().is_free_orbit());
    click(&mut game, "Exit");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.last_snapshot.time, paused_at);
    assert_eq!(
        game.pause_items()[game.menus.pause_focus].command,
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
        game.pause_items()[game.menus.pause_focus].command,
        UiCommand::EnterMountainMap
    );
    click(&mut game, "Watch replay");
    click(&mut game, "Exit");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.last_snapshot.time, paused_at);
    click(&mut game, "Resume");
    game.apply_command(UiCommand::EnterReplay);
    click(&mut game, "Exit");
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn replay_gets_out_of_the_way_and_the_first_input_still_works() {
    let mut game = session();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.begin_drop_in();
    ski(&mut game, 100);
    game.enter_replay();
    let visible = |game: &mut GameSession, events| {
        painted(&ctx, game, size, events)
            .0
            .iter()
            .any(|(s, _)| s == "Pause" || s == "Play")
    };
    visible(&mut game, vec![]);
    assert!(visible(&mut game, vec![]));
    ski(&mut game, 180);
    assert!(!visible(&mut game, vec![]));
    // Motion wakes a hidden control. Resting a mouse over the scene does not.
    visible(&mut game, vec![egui::Event::PointerMoved(pos2(130., 60.))]);
    assert!(visible(&mut game, vec![]));
    ski(&mut game, 180);
    assert!(!visible(&mut game, vec![]));
    let step = |game: &mut GameSession, actions| {
        game.step_frame(1. / 60., Default::default(), glam::DVec2::ZERO, actions)
    };
    step(
        &mut game,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(game.replay.player.as_ref().unwrap().is_paused());
    ski(&mut game, 180);
    assert!(visible(&mut game, vec![]));
    let lines = painted(&ctx, &mut game, size, vec![]).0;
    let title = lines.iter().find(|(s, _)| s.contains("Paused")).unwrap().1;
    let play = lines.iter().find(|(s, _)| s == "Play").unwrap().1;
    // The timeline has the row between the status and the shortcuts.
    let y = (title.center().y + play.center().y) * 0.5;
    let seek = click_at(&ctx, &mut game, size, pos2(size.x * 0.6, y));
    assert!(matches!(seek, UiCommand::ReplayScrub(_)));
    game.apply_command(seek);
    let player = game.replay.player.as_ref().unwrap();
    assert!(player.is_paused());
    assert!((player.clip().start_time()..player.clip().end_time()).contains(&player.replay_time()));
    click_label(&ctx, &mut game, size, "Play");
    ski(&mut game, 180);
    assert!(!visible(&mut game, vec![]));
    step(
        &mut game,
        MenuActions {
            right: true,
            ..Default::default()
        },
    );
    assert!(visible(&mut game, vec![]));
    click_label(&ctx, &mut game, size, "Free orbit");
    click_label(&ctx, &mut game, size, "View");
    assert!(!game.replay.player.as_ref().unwrap().is_free_orbit());
    assert!(game.replay.camera.is_some());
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
    // Exercise the wider three-digit speed and label, regardless of the default.
    game.settings.ui.units = crate::settings::Units::Metric;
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
    // Three-digit speed, an uphill warning and a partially faded stance.
    for amount in [0.1, 1.] {
        game.hints.switch = amount;
        let stacked = draw(&mut game, up, SkierMode::Skiing);
        let at = |name: &str| stacked.iter().find(|(s, _)| s == name).unwrap().1;
        assert!(at("Uphill +15°").bottom() < at("115").top());
        assert!(at("km/h").right() < at("Switch").left());
        assert_eq!(at("km/h"), label("km/h"));
    }
    game.hints.switch = 0.;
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
    game.segment.slide = Some(Default::default());
    clear(&mut game, up, SkierMode::Skiing);
    game.segment.slide = None;
    game.last_snapshot.com.z = 610.;
    clear(&mut game, up, SkierMode::Skiing);
    game.last_snapshot.com.z = 100.;
    game.settings.ui.hud = HudMode::Off;
    clear(&mut game, up, SkierMode::Skiing);
    game.settings.ui.hud = HudMode::Minimal;
    game.camera.set_mode(CamMode::Scout);
    clear(&mut game, up, SkierMode::Skiing);
}

#[test]
fn skiing_switch_only_changes_the_stance_after_the_start_hints_fade() {
    use firn_sim::input::{Buttons, InputFrame};
    let mut game = session();
    let ctx = egui::Context::default();
    game.begin_drop_in();
    let frame = |game: &mut GameSession| painted(&ctx, game, vec2(1280., 720.), vec![]).0;
    let has = |labels: &[(String, Rect)], target: &str| labels.iter().any(|(s, _)| s == target);
    ski(&mut game, 24);
    let start = frame(&mut game);
    for label in ["Turn", "Go", "Brake"] {
        assert!(has(&start, label), "{start:?}");
    }
    ski(&mut game, 293);
    let before = frame(&mut game);
    let unit = game.settings.ui.units.speed(0.).1;
    let speed_y =
        |labels: &[(String, Rect)]| labels.iter().find(|(s, _)| s == unit).unwrap().1.bottom();
    assert!(!has(&before, "Brake"));
    assert!(!has(&before, "Switch"));
    for expected in [true, false] {
        let tap = InputFrame {
            buttons: Buttons::SWITCH,
            ..Default::default()
        };
        game.step_frame(1. / 60., tap, glam::DVec2::ZERO, Default::default());
        let mut faded = false;
        for _ in 0..100 {
            ski(&mut game, 1);
            if game.hints.switch > 0. && game.hints.switch < 1. {
                faded = true;
            }
            assert!(game.hints.cue.is_none(), "{:?}", game.hints);
        }
        let labels = frame(&mut game);
        assert!(faded, "no intermediate opacity on switch={expected}");
        assert_eq!(has(&labels, "Switch"), expected, "{labels:?}");
        assert_eq!(speed_y(&before), speed_y(&labels));
        for label in [
            "Face forward",
            "Turn",
            "Brake",
            "Go",
            "Camera",
            "Pause",
            "Restart",
            "Pop",
        ] {
            assert!(!has(&labels, label), "{labels:?}");
        }
    }
}

#[test]
fn a_pin_confirmed_in_the_corner_replaces_the_drop_in_controls() {
    use firn_sim::input::{Buttons, InputFrame};
    let mut game = session();
    let ctx = egui::Context::default();
    game.settings.ui.ui_size = UiSize::Large;
    game.begin_drop_in();
    ski(&mut game, 20);
    game.step_frame(
        1. / 60.,
        InputFrame {
            buttons: Buttons::SET_PIN,
            ..Default::default()
        },
        glam::DVec2::ZERO,
        Default::default(),
    );
    ski(&mut game, 24);
    assert!(game.ride.pin().is_some());
    let frame = |game: &mut GameSession| painted(&ctx, game, vec2(960., 540.), vec![]).0;
    let rect = |t: &[(String, Rect)], label: &str| t.iter().find(|(s, _)| s == label).map(|e| e.1);
    let pin = frame(&mut game);
    let flag = rect(&pin, "Pin set").unwrap();
    let hold = rect(&pin, "Hold to return").unwrap();
    assert!(flag.top() > 460. && flag.right() < hold.left() && hold.right() < 960.);
    assert!(rect(&pin, "Brake").is_none());
    assert!(rect(&pin, "R").is_some());
    game.settings.ui.button_hints = false;
    let quiet = frame(&mut game);
    assert!(rect(&quiet, "Pin set").is_some());
    assert!(rect(&quiet, "Hold to return").is_none());
    game.settings.ui.button_hints = true;
    game.apply_command(UiCommand::RestartRun);
    ski(&mut game, 24);
    let again = frame(&mut game);
    for label in ["Pin set", "Hold to return", "Turn", "Brake"] {
        assert!(rect(&again, label).is_none(), "{again:?}");
    }
}

fn skiing_with_pin() -> GameSession {
    use firn_sim::input::{Buttons, InputFrame};

    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    game.begin_drop_in();
    ski(&mut game, 20);
    game.step_frame(
        1. / 60.,
        InputFrame {
            buttons: Buttons::SET_PIN,
            ..Default::default()
        },
        glam::DVec2::ZERO,
        Default::default(),
    );
    game
}

#[test]
fn pause_run_setup_cancels_without_losing_the_pin_or_applies_at_a_fresh_start() {
    let mut game = skiing_with_pin();
    ski(&mut game, 10);
    game.apply_command(UiCommand::Pause);
    let pin = game.ride.pin().unwrap();
    let before = game.ride.snapshot().clone();
    let settings = game.settings.clone();
    let setup = game.ride.sim().unwrap().setup;
    let snow = game.weather_presets[1].name.clone();
    let ctx = egui::Context::default();
    let click = |g: &mut GameSession, label| click_label(&ctx, g, vec2(960., 540.), label);
    for label in ["Skier", "Gear", "Skis", "Ski type"] {
        click(&mut game, label);
    }
    assert_eq!(game.screen, Screen::Overview);
    assert_eq!(game.menus.overview_tab, OverviewTab::GearAndLight);
    click(&mut game, SkiPreset::Powder.name());
    assert_eq!(game.settings.ski, SkiPreset::Powder);
    assert_eq!(game.ride.sim().unwrap().setup, setup);
    click(&mut game, "Cancel");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.settings, settings);
    assert_eq!(game.ride.snapshot(), &before);
    assert_eq!(game.ride.pin(), Some(pin));
    let edit = |g: &mut GameSession| {
        click(g, "Run setup");
        assert_eq!(g.screen, Screen::Overview);
        click(g, &snow);
        click(g, "Skis & light");
        click(g, SkiPreset::Powder.name());
        click(g, "Night");
        assert_eq!(g.ride.sim().unwrap().setup, setup);
    };
    edit(&mut game);
    click(&mut game, "Cancel");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.ride.snapshot(), &before);
    assert_eq!(game.ride.pin(), Some(pin));
    assert_eq!(game.settings, settings);
    click(&mut game, "Resume");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.ride.snapshot(), &before);

    game.apply_command(UiCommand::Pause);
    edit(&mut game);
    click(&mut game, "Apply & restart");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.ride.snapshot().tick, 0);
    assert_eq!(game.ride.pin(), Some(pin));
    assert_eq!(game.ride.sim().unwrap().setup.ski, SkiPreset::Powder);
    assert_eq!(game.settings.run.weather_index, 1);
    assert_eq!(game.settings.run.time_of_day, TimeOfDay::Night);
}

#[test]
fn pause_pin_shortcut_is_one_clickable_footer_action_and_keeps_restart_focused() {
    let mut game = skiing_with_pin();
    let pin = game.ride.pin().unwrap();
    game.apply_command(UiCommand::Pause);
    game.menus.pause_focus = 1;
    let tick = game.ride.snapshot().tick;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let frame = |g: &mut GameSession| painted(&ctx, g, size, vec![]).0;
    frame(&mut game);
    let labels = frame(&mut game);
    let remove: Vec<_> = labels
        .iter()
        .filter(|(text, _)| text == "Remove restart pin")
        .collect();
    assert_eq!(remove.len(), 1);
    let target = remove[0].1;
    assert!(target.top() > size.y * 0.88 && target.right() < size.x);
    assert!(labels.iter().any(|(t, _)| t == "Restart from pin"));
    assert!(!labels.iter().any(|(t, _)| t == "Clear pin"));
    game.apply_command(UiCommand::Ask(Confirm::Leave));
    assert_eq!(
        click_at(&ctx, &mut game, size, target.center()),
        UiCommand::None
    );
    assert_eq!(game.ride.pin(), Some(pin));
    game.step_frame(
        1. / 60.,
        Default::default(),
        glam::DVec2::ZERO,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    click_label(&ctx, &mut game, size, "Remove restart pin");
    assert_eq!(game.ride.pin(), None);
    assert!(frame(&mut game).iter().any(|(t, _)| t == "Restart run"));
    assert_eq!(
        game.pause_items()[game.menus.pause_focus].command,
        UiCommand::RestartRun
    );
    click_label(&ctx, &mut game, size, "Undo pin removal");
    assert_eq!(game.ride.pin(), Some(pin));
    assert_eq!(game.ride.snapshot().tick, tick);
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.menus.pause_focus, 1);
}

#[test]
fn long_next_song_fits_beside_the_results_with_or_without_a_countdown() {
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    game.begin_drop_in();
    let next = "A long ride through the quietest part of the forest and all the way to the river";
    game.finish_song(crate::game::Results {
        title: "First light".into(),
        artist: "Three chairs".into(),
        score: 12400,
        best: Some(9800),
        moves: 75,
        chain: 20,
        seconds: 180.,
        next: Some(next.into()),
        wait: 0.,
        countdown: Some(3.),
    });
    game.transition_t = 1.;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    painted(&ctx, &mut game, size, vec![]);
    for prefix in ["In 3 s", "A long ride"] {
        let labels = painted(&ctx, &mut game, size, vec![]).0;
        let bounds = |prefix: &str| {
            labels
                .iter()
                .find(|(s, _)| s.starts_with(prefix))
                .unwrap()
                .1
        };
        let detail = bounds(prefix);
        assert!(detail.right() <= size.x * 0.45);
        assert!(detail.top() > bounds("Next song").bottom());
        assert!(detail.bottom() < bounds("Choose a song").top());
        game.results.as_mut().unwrap().countdown = None;
    }
}

#[test]
fn pause_exits_fit_above_the_footer_and_main_menu_keeps_firn_open() {
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    game.begin_drop_in();
    game.focus_lost();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let click = |game: &mut GameSession, label| click_label(&ctx, game, size, label);
    painted(&ctx, &mut game, size, vec![]);
    let texts = painted(&ctx, &mut game, size, vec![]).0;
    let bounds = |label: &str| texts.iter().find(|(s, _)| s == label).unwrap().1;
    assert!(bounds("Main menu").bottom() < bounds("Quit Firn").top());
    assert!(bounds("Quit Firn").bottom() < bounds("Choose").top());

    click(&mut game, "Quit Firn");
    assert_eq!(game.confirm, Some(Confirm::Quit));
    assert!(Confirm::Quit.body(&game).contains("replay"));
    game.apply_command(UiCommand::GoOverview);
    assert_eq!(game.screen, Screen::Pause);
    click(&mut game, "Cancel");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(
        game.pause_items()[game.menus.pause_focus].label,
        "Quit Firn"
    );
    click(&mut game, "Main menu");
    assert_eq!(game.confirm, Some(Confirm::Leave));
    painted(&ctx, &mut game, size, vec![]);
    let button = painted(&ctx, &mut game, size, vec![])
        .0
        .into_iter()
        .find(|(s, r)| s == "Main menu" && r.left() > size.x * 0.5)
        .unwrap()
        .1;
    let command = click_at(&ctx, &mut game, size, button.center());
    game.apply_command(command);
    assert_eq!((game.screen, game.quit_requested), (Screen::Title, false));
    click(&mut game, "Quit Firn");
    assert_eq!(game.confirm, Some(Confirm::Quit));
    assert!(!Confirm::Quit.body(&game).contains("run"));
}

#[test]
fn pause_help_returns_to_same_row_and_preserves_the_run() {
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.begin_drop_in();
    ski(&mut game, 8);
    game.focus_lost();
    let tick = game.last_snapshot.tick;
    let alpha = game.hints.opacity;
    click_label(&ctx, &mut game, size, "Help");
    assert_eq!(game.menus.guide, Guide::Basics);
    click_label(&ctx, &mut game, size, "Camera & menus");
    ski(&mut game, 100);
    click_label(&ctx, &mut game, size, "Done");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(
        game.pause_items()[game.menus.pause_focus].command,
        UiCommand::OpenControls
    );
    assert_eq!(game.last_snapshot.tick, tick);
    assert_eq!(game.hints.opacity, alpha);
}

#[test]
fn replay_becoming_available_preserves_the_get_up_target() {
    use crate::ui::prompts::PadStyle;
    let mut game = session();
    game.begin_drop_in();
    game.last_snapshot.mode = SkierMode::Crashed;
    game.settings.ui.ui_size = UiSize::Large;
    game.settings.ui.button_hints = false;
    for (device, pad) in [
        (InputDevice::Gamepad, PadStyle::Xbox),
        (InputDevice::Gamepad, PadStyle::PlayStation),
        (InputDevice::KeyboardMouse, PadStyle::Xbox),
    ] {
        game.set_controller(Some("Pad"), pad);
        let ctx = egui::Context::default();
        let size = vec2(960., 540.);
        let frame = |game: &mut GameSession, age| {
            game.segment.crash_timer = age;
            painted_by(&ctx, game, size, vec![], |ctx, theme, game, scale| {
                draw_screen(ctx, theme, game, device, scale)
            })
            .0
        };
        let rect =
            |t: &[(String, Rect)], label: &str| t.iter().find(|(s, _)| s == label).map(|e| e.1);
        assert!(rect(&frame(&mut game, 0.34), "Get up").is_none());
        frame(&mut game, 0.4);
        let early = frame(&mut game, 0.5);
        let ready = frame(&mut game, 0.8);
        assert!(rect(&early, "Watch replay").is_none());
        let first = rect(&early, "Get up").unwrap();
        let added = rect(&ready, "Watch replay").unwrap();
        assert_eq!(first, rect(&ready, "Get up").unwrap());
        assert!(first.right() < added.left() && added.right() < size.x);
        assert!(rect(&ready, "Restart").unwrap().top() > first.bottom());
        assert!(rect(&ready, "Pause").unwrap().top() > added.bottom());
    }
}

#[test]
fn display_choices_keep_the_build_in_feedback_and_menus() {
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    let visible = |game: &mut GameSession, label: &str| {
        painted(&ctx, game, size, vec![])
            .0
            .iter()
            .any(|(t, _)| t == label)
    };
    let stamp = crate::version::SCREEN_LABEL.as_str();
    game.apply_command(UiCommand::OpenSettings);
    click(&mut game, "Display");
    click(&mut game, "Menus");
    click(&mut game, "Detailed");
    assert!(game.settings.ui.show_fps && !game.settings.ui.fps_only);
    click(&mut game, "FPS");
    assert!(game.settings.ui.show_fps && game.settings.ui.fps_only);
    assert!(visible(&mut game, stamp));
    click(&mut game, "Done");
    game.begin_drop_in();
    ski(&mut game, 80);
    game.fps = 120.;
    assert_eq!(game.screen, Screen::Skiing);
    assert!(visible(&mut game, "120 FPS"));
    assert!(!visible(&mut game, stamp));
    game.note_open = true;
    assert!(visible(&mut game, stamp));
    game.note_open = false;
    game.focus_lost();
    assert_eq!(game.screen, Screen::Pause);
    assert!(visible(&mut game, stamp));
    game.apply_command(UiCommand::EnterReplay);
    assert_eq!(game.screen, Screen::Replay);
    assert!(!visible(&mut game, stamp));
    game.note_open = true;
    assert!(visible(&mut game, stamp));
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
        game.settings.ui.ui_size = ui_size;
        for (up, label) in [(true, "Performance overlay"), (false, "Fullscreen")] {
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
            let focus = game.menus.options_focus;
            let id = game.menus.options_tab.options()[focus];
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
            click_label(&ctx, &mut game, size, "Reset section");
            assert_eq!(
                game.confirm,
                Some(Confirm::ResetOptions(OptionsTab::Display))
            );
            click_label(&ctx, &mut game, size, "Cancel");
            assert!(game.confirm.is_none());
            assert_eq!(game.menus.options_focus, focus);
            assert_eq!(game.settings.ui.ui_size, ui_size);
        }
    }
}

#[test]
fn settings_labels_and_preview_controls_fit_at_playing_sizes() {
    use crate::ui::prompts::PadStyle;
    let mut game = session();
    game.settings.ui.reduced_motion = false;
    game.settings.ui.show_fps = true;
    game.fps = 144.;
    #[cfg(not(target_arch = "wasm32"))]
    {
        game.settings.window.vsync = Some(false);
        game.pacing = Some(crate::pace::Report {
            goal: crate::pace::Goal {
                refresh: 1. / 540.,
                sync: false,
                limit: crate::settings::FrameRate::Display,
            },
            frame: 1. / 144.,
            work: [0.; 2],
            waited: 0.,
            room: 1. / 540.,
            size: 1.,
            held_by: None,
        });
    }
    game.apply_command(UiCommand::OpenSettings);
    game.transition_t = 1.;
    for (size, ui_size) in [
        (vec2(960., 540.), UiSize::Large),
        (vec2(1024., 768.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
        (vec2(1920., 1080.), UiSize::Small),
        (vec2(3440., 1440.), UiSize::Large),
        (vec2(3840., 2160.), UiSize::Normal),
    ] {
        game.settings.ui.ui_size = ui_size;
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        for (device, pad) in [
            (InputDevice::KeyboardMouse, PadStyle::Xbox),
            (InputDevice::Gamepad, PadStyle::Xbox),
            (InputDevice::Gamepad, PadStyle::PlayStation),
        ] {
            game.set_controller(Some("DualSense Wireless Controller"), pad);
            let ctx = egui::Context::default();
            let frame = |game: &mut GameSession| {
                painted_by(&ctx, game, size, vec![], |ctx, theme, game, s| {
                    draw_screen(ctx, theme, game, device, s)
                })
                .0
            };
            for tab in OptionsTab::ALL {
                game.apply_command(UiCommand::SelectOptionsTab(tab));
                for preview in [false, true] {
                    if preview && !tab.has_preview() {
                        continue;
                    }
                    game.settings_preview = preview;
                    frame(&mut game);
                    for (i, id) in tab.options().iter().enumerate() {
                        game.menus.options_focus = i;
                        let painted = frame(&mut game);
                        assert!(painted.iter().any(|(text, _)| text == id.label()), "{id:?}");
                        for (j, (text, bounds)) in painted.iter().enumerate() {
                            assert!(
                                screen.contains_rect(*bounds),
                                "{size:?} {id:?} {text} {bounds:?}"
                            );
                            // Ignore the letters and arrow shapes inside the keycaps.
                            if text.chars().count() < 3 {
                                continue;
                            }
                            for (other, area) in &painted[..j] {
                                assert!(
                                    other.chars().count() < 3
                                        || !bounds.shrink(1.).intersects(*area),
                                    "{size:?} {pad:?} {id:?} {text} {bounds:?} overlaps {other} {area:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn performance_overlay_distinguishes_fixed_scale_from_a_graphics_limit() {
    use crate::{
        pace::{Goal, Report},
        settings::FrameRate,
    };
    let mut game = session();
    game.fps = 120.;
    game.pacing = Some(Report {
        goal: Goal {
            refresh: 1. / 120.,
            sync: true,
            limit: FrameRate::Display,
        },
        frame: 1. / 120.,
        work: [0.; 2],
        waited: 0.,
        room: 1. / 120.,
        size: 0.75,
        held_by: Some("graphics chip"),
    });
    let (rate, detail) = fps_lines(&game);
    assert!(rate.contains("Target 120"));
    assert!(detail.unwrap().contains("GPU limit"));
    game.render_cfg.dynamic = false;
    assert_eq!(fps_lines(&game).1.as_deref(), Some("Scale  75%"));
    let goal = &mut game.pacing.as_mut().unwrap().goal;
    goal.limit = FrameRate::Fps(90);
    goal.sync = false;
    assert_eq!(fps_lines(&game).0, "120 FPS  ·  Target 90");
    game.settings.ui.fps_only = true;
    assert_eq!(fps_lines(&game), ("120 FPS".into(), None));
}

#[test]
fn settings_notifications_leave_the_preview_controls_clear() {
    let size = vec2(960., 540.);
    let ctx = egui::Context::default();
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Camera));
    game.apply_command(UiCommand::ResetOptions(OptionsTab::Camera));
    game.apply_command(UiCommand::ToggleSettingsPreview);
    for msg in ["Camera defaults restored", "Volume 85%"] {
        if msg.starts_with("Volume") {
            game.nudge_master_volume(-0.05);
        }
        painted(&ctx, &mut game, size, vec![]);
        let (texts, _) = painted(&ctx, &mut game, size, vec![]);
        let area = |label| texts.iter().find(|(t, _)| t == label).unwrap().1;
        let notice = area(msg);
        assert!(
            notice.top() > area("Settings").bottom(),
            "{msg} at {notice:?}"
        );
        assert!(notice.bottom() < size.y);
    }
}

#[test]
fn preview_keeps_the_chosen_row_on_the_way_to_the_button() {
    use crate::options::OptionId;
    let size = vec2(1280., 720.);
    let mut game = session();
    game.apply_command(UiCommand::OpenSettings);
    game.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Camera));
    let ctx = egui::Context::default();
    click_label(&ctx, &mut game, size, "Ski height");
    let (texts, _) = painted(&ctx, &mut game, size, vec![]);
    let center = |label| texts.iter().find(|(t, _)| t == label).unwrap().1.center();
    for step in 1..20 {
        let at = center("Ski height").lerp(center("Preview"), step as f32 / 20.);
        painted(&ctx, &mut game, size, vec![egui::Event::PointerMoved(at)]);
    }
    click_label(&ctx, &mut game, size, "Preview");
    let focused = |game: &GameSession| game.menus.options_tab.options()[game.menus.options_focus];
    assert_eq!(focused(&game), OptionId::Camera);
    painted(&ctx, &mut game, size, vec![]);
    let (texts, _) = painted(&ctx, &mut game, size, vec![]);
    let back = texts.iter().find(|(t, _)| t == "Settings").unwrap().1;
    for (offset, expected) in [(130., OptionId::FieldOfView), (174., OptionId::Camera)] {
        let cmd = click_at(
            &ctx,
            &mut game,
            size,
            back.right_center() - vec2(offset, 0.),
        );
        assert!(matches!(cmd, UiCommand::StepSetting { .. }));
        game.apply_command(cmd);
        assert_eq!(focused(&game), expected);
    }
    click_label(&ctx, &mut game, size, "Settings");
    assert!(!game.settings_preview);
    assert_eq!(focused(&game), OptionId::Camera);
}

#[test]
fn mouse_can_compare_lenses_and_scale_without_leaving_the_paused_run() {
    use crate::settings::{CameraPreset, Resolution};
    let size = vec2(960., 540.);
    let mut game = session();
    game.settings.ui.ui_size = UiSize::Large;
    game.apply_command(UiCommand::DropTestHill);
    ski(&mut game, 60);
    game.apply_command(UiCommand::Pause);
    let tick = game.last_snapshot.tick;
    let ctx = egui::Context::default();
    let click = |game: &mut GameSession, text| click_label(&ctx, game, size, text);
    click(&mut game, "Settings");
    click(&mut game, "Camera");
    click(&mut game, "Preview");
    assert!(game.settings_preview);
    let eye = game.view().eye;
    click(&mut game, "Helmet");
    assert_eq!(game.settings.view.camera, CameraPreset::First);
    assert_ne!(game.view().eye, eye);
    click(&mut game, "Drone");
    assert_eq!(game.camera.mode, CamMode::Drone);
    click(&mut game, "Settings");
    assert!(!game.settings_preview);
    assert_eq!(game.menus.options_focus, 0);
    let (texts, _) = painted(&ctx, &mut game, size, vec![]);
    let at = texts
        .iter()
        .find(|(t, _)| t == "Off with reduced motion")
        .unwrap()
        .1
        .center();
    assert_eq!(click_at(&ctx, &mut game, size, at), UiCommand::None);
    assert_eq!(game.menus.options_focus, 0);
    click(&mut game, "Reduced motion");
    assert!(!game.settings.ui.reduced_motion);
    click(&mut game, "Display");
    let scale = |g: &mut GameSession, fraction: f32| {
        let words = painted(&ctx, g, size, vec![]).0;
        let label = words.iter().find(|(t, _)| t == "Render scale").unwrap().1;
        let s = (size.x / 896.).min(size.y / 525.);
        let auto = words.iter().find(|(t, _)| t == "Auto").unwrap().1;
        let at = pos2(
            auto.center().x + (-405. + 286. * fraction) * s,
            label.center().y,
        );
        let start = at - vec2(48. * s, 0.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for event in [
            egui::Event::PointerMoved(start),
            button(start, true),
            egui::Event::PointerMoved(at),
            button(at, false),
        ] {
            let (_, cmd) = painted(&ctx, g, size, vec![event]);
            g.apply_command(cmd);
        }
    };
    scale(&mut game, 0.5);
    assert_eq!(game.settings.picture.resolution, Resolution::Percent(75));
    let (texts, _) = painted(&ctx, &mut game, size, vec![]);
    assert!(
        texts
            .iter()
            .any(|(t, _)| t.contains("720 × 405") && t.contains("960 × 540"))
    );
    click(&mut game, "Preview");
    scale(&mut game, 1.);
    assert_eq!(game.settings.picture.resolution, Resolution::Percent(100));
    click(&mut game, "Auto");
    assert!(game.render_cfg.dynamic);
    click(&mut game, "Settings");
    click(&mut game, "Graphics");
    click(&mut game, "Distant shadows");
    assert!(!game.render_cfg.far_shadows());
    click(&mut game, "Low");
    assert!(!game.render_cfg.shaded());
    click(&mut game, "Reset section");
    click(&mut game, "Reset");
    assert!(game.render_cfg.shaded() && game.render_cfg.far_shadows());
    assert_eq!(game.settings.view.camera, CameraPreset::Drone);
    assert_eq!(game.settings.ui.ui_size, UiSize::Large);
    click(&mut game, "Done");
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.last_snapshot.tick, tick);
}

#[test]
fn snow_label_comes_from_the_weighted_skis() {
    use firn_sim::snow::SurfaceKind;
    let mut game = session();
    game.begin_drop_in();
    let ctx = egui::Context::default();
    let frame = |game: &mut GameSession| {
        game.step_hints(0.02);
        painted(&ctx, game, vec2(1280., 720.), vec![]).0
    };
    let snap = &mut game.last_snapshot;
    snap.velocity = DVec3::Z * 18.;
    for ski in &mut snap.skis {
        ski.attached = true;
        ski.load = 370.;
        ski.surface = SurfaceKind::Ice;
        ski.edge_angle = 0.52;
        ski.slip_speed = 0.03;
        ski.grip_used = 0.63;
    }
    let names =
        |texts: &[(String, egui::Rect)], name: &str| texts.iter().any(|(label, _)| label == name);
    let ice = frame(&mut game);
    assert!(names(&ice, "Ice") && names(&ice, "Grip"), "{ice:?}");
    assert!(!names(&ice, &game.active_weather().name));
    let weak = &mut game.last_snapshot.skis[0];
    weak.surface = SurfaceKind::Powder;
    weak.load = 25.;
    weak.slip_speed = 9.;
    assert!(names(&frame(&mut game), "Ice"));
    for ski in &mut game.last_snapshot.skis {
        ski.surface = SurfaceKind::Powder;
        ski.slip_speed = -3.;
        ski.grip_used = 0.99;
    }
    for _ in 0..10 {
        game.step_hints(0.02);
    }
    let loose = frame(&mut game);
    assert!(
        names(&loose, "Powder") && names(&loose, "Skid"),
        "{loose:?}"
    );
    game.last_snapshot.mode = SkierMode::Airborne;
    let air = frame(&mut game);
    assert!(!names(&air, "Powder") && !names(&air, "Skid"));
    game.last_snapshot.mode = SkierMode::Skiing;
    assert!(names(&frame(&mut game), "Powder"));
    game.segment.slide = Some(Default::default());
    assert!(!names(&frame(&mut game), "Powder"));
    game.segment.slide = None;
    assert!(names(&frame(&mut game), "Powder"));
    game.last_snapshot.mode = SkierMode::Crashed;
    assert!(!names(&frame(&mut game), "Powder"));
}
