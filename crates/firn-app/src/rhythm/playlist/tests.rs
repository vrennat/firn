use super::*;
use crate::{game::UiCommand, settings::UiSize, ui::prompts::PadStyle};

fn session() -> GameSession {
    GameSession::new_sync(Default::default(), false).unwrap()
}

#[test]
fn opt_in_and_interruptions_preserve_the_players_choice() {
    let mut game = session();
    game.settings.volumes.master = 0.5;
    let mut r = Rhythm::default();
    assert_eq!(r.soundtrack_gain(&game, true), None);
    r.listening = true;
    assert_eq!(r.soundtrack_gain(&game, true), Some(0.16));
    assert_eq!(r.soundtrack_gain(&game, false), None);
    game.playback.clip = crate::game::playback::ClipState::Saving(0.5);
    assert_eq!(r.soundtrack_gain(&game, true), None);
    game.playback.clip = crate::game::playback::ClipState::Idle;
    assert_eq!(r.soundtrack_gain(&game, true), Some(0.16));
    game.note_open = true;
    assert_eq!(r.soundtrack_gain(&game, true), None);
    game.note_open = false;
    game.apply_command(UiCommand::DropTestHill);
    assert_eq!(r.soundtrack_gain(&game, true), Some(0.16));
    game.apply_command(UiCommand::Pause);
    assert_eq!(r.soundtrack_gain(&game, true), Some(0.16));
    game.apply_command(UiCommand::Photo(crate::game::photo::Command::Open));
    assert!(game.photo.is_some());
    assert_eq!(r.soundtrack_gain(&game, true), None);
    game.apply_command(UiCommand::Back);
    assert_eq!(r.soundtrack_gain(&game, true), Some(0.16));
    r.loading = Some(crate::rhythm::Import {
        task: std::thread::spawn(|| Err("synthetic load")),
        slot: None,
    });
    assert_eq!(r.soundtrack_gain(&game, true), None);
    r.stop();
    assert_eq!(r.soundtrack_gain(&game, true), Some(0.16));
    game.settings.volumes.master = 0.;
    assert_eq!(r.soundtrack_gain(&game, true), None);
}

#[test]
fn player_shortcuts_are_only_available_in_menu_and_defer_to_navigation() {
    let toggle = MenuActions {
        slow_mo: true,
        ..Default::default()
    };
    assert_eq!(Action::shortcut(toggle), Some(Action::Toggle));
    for other in [
        MenuActions {
            confirm: true,
            ..toggle
        },
        MenuActions {
            back: true,
            ..toggle
        },
        MenuActions {
            mountain_map: true,
            ..toggle
        },
        MenuActions {
            feedback: true,
            ..toggle
        },
        MenuActions {
            pause: true,
            ..toggle
        },
        MenuActions {
            action_y: true,
            ..toggle
        },
    ] {
        assert_eq!(Action::shortcut(other), None);
    }
    // The worker parks with a valid pair until volume is enabled.
    let tmp = std::env::temp_dir();
    // Resolve /var on macOS without turning a Windows drive into a verbatim path.
    #[cfg(unix)]
    let tmp = tmp.canonicalize().unwrap();
    let dir = tmp.join(format!("firn-menu-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("01.wav"), crate::rhythm::soundtrack::wav()).unwrap();
    std::fs::write(dir.join("01.txt"), b"Title\nArtist").unwrap();
    let mut game = session();
    let mut r = Rhythm::default();
    r.soundtrack_input(&game, toggle);
    assert!(!r.listening);
    r.soundtrack = Some(Soundtrack::new(dir.clone()));
    let start = std::time::Instant::now();
    while !r.menu_available(&game) {
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for (a, expected) in [
        (
            MenuActions {
                tab_next: true,
                ..Default::default()
            },
            Action::Next,
        ),
        (
            MenuActions {
                tab_prev: true,
                ..Default::default()
            },
            Action::Restart,
        ),
    ] {
        assert_eq!(Action::shortcut(a), Some(expected));
        r.soundtrack_input(&game, a);
        assert!(!r.listening);
    }
    r.soundtrack_input(&game, toggle);
    assert!(r.listening);
    game.apply_command(UiCommand::DropTestHill);
    r.soundtrack_input(&game, toggle);
    assert!(r.listening);
    game.apply_command(UiCommand::Pause);
    game.note_open = true;
    r.soundtrack_input(&game, toggle);
    assert!(r.listening);
    game.note_open = false;
    r.soundtrack_input(&game, toggle);
    assert!(!r.listening);
    // Don't leave a stuck Pause button or repeat the error after losing
    // an output device. Simulate this without opening a real device.
    r.soundtrack_input(&game, toggle);
    r.soundtrack.as_ref().unwrap().simulate_device_loss();
    r.sync_soundtrack(&mut game, true);
    let start = std::time::Instant::now();
    while r.listening {
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(1));
        r.sync_soundtrack(&mut game, true);
    }
    assert_eq!(
        game.status_banner.take().unwrap().0,
        "Soundtrack unavailable"
    );
    r.sync_soundtrack(&mut game, true);
    assert!(game.status_banner.is_none());
    drop(r);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn playback_and_credits_fit_beside_both_menus() {
    let mut g = session();
    g.settings.reduced_motion = true;
    g.settings.show_fps = true;
    let theme = UiTheme::load_embedded();
    let rhythm = Rhythm::default();
    for pause in [false, true] {
        if pause {
            g.apply_command(UiCommand::DropTestHill);
            g.apply_command(UiCommand::Pause);
        }
        for (size, ui) in [
            (vec2(800., 450.), UiSize::Small),
            (vec2(800., 450.), UiSize::Large),
            (vec2(1280., 800.), UiSize::Normal),
            (vec2(3840., 2160.), UiSize::Large),
        ] {
            g.settings.ui_size = ui;
            let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
            let scale = UiTheme::scale_for(screen, ui);
            for (device, pad) in [
                (InputDevice::KeyboardMouse, PadStyle::Xbox),
                (InputDevice::Gamepad, PadStyle::PlayStation),
                (InputDevice::Gamepad, PadStyle::Xbox),
            ] {
                g.set_controller(Some("Pad"), pad);
                let ctx = Context::default();
                let mut render = |events| {
                    let mut action = None;
                    let mut output = ctx.run_pass(
                        egui::RawInput {
                            events,
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ctx| {
                            theme.apply_to_ctx(ctx, scale);
                            assert_eq!(
                                crate::ui::screens::draw_screen(ctx, &theme, &mut g, device, scale),
                                UiCommand::None
                            );
                            rhythm.paint(ctx, &theme, &g);
                            action = panel(
                                ctx,
                                &theme,
                                &g,
                                device,
                                true,
                                Some((2, "Example", "Artist")),
                                98.,
                            );
                        },
                    );
                    output.textures_delta.clear();
                    let rect = |name: &str| {
                        output.shapes.iter().find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == name => {
                                Some(Rect::from_min_size(t.pos, t.galley.size()))
                            }
                            _ => None,
                        })
                    };
                    (
                        action,
                        [
                            "Restart",
                            "Next",
                            "Pause",
                            "Soundtrack",
                            if pause { "Vertical" } else { "Local music" },
                        ]
                        .map(rect),
                    )
                };
                render(vec![]);
                let (_, labels) = render(vec![]);
                let [prev, next, toggle, heading, below] = labels.map(Option::unwrap);
                assert!(prev.right() < next.left() && next.right() < toggle.left());
                assert!(toggle.bottom() < below.top() && screen.contains_rect(toggle));
                assert!(screen.contains_rect(heading) && heading.left() > screen.width() * 0.45);
                if device == InputDevice::KeyboardMouse {
                    for (r, expected) in [
                        (prev, Action::Restart),
                        (next, Action::Next),
                        (toggle, Action::Toggle),
                    ] {
                        let pos = r.center();
                        let event = |pressed| egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        };
                        render(vec![egui::Event::PointerMoved(pos)]);
                        render(vec![event(true)]);
                        assert_eq!(render(vec![event(false)]).0, Some(expected));
                    }
                }
            }
        }
    }
}

#[test]
fn music_fader_changes_the_song_without_turning_down_the_mountain() {
    use crate::settings::UserSettings;
    let mut game = session();
    let player = Rhythm {
        listening: true,
        ..Default::default()
    };
    game.settings = UserSettings::from_ron_recover("(volumes:(master:0.5, wind:0.4))");
    let effects = game.settings.volumes.to_mix(false);
    assert_eq!(player.soundtrack_gain(&game, true), Some(0.16));
    game.settings = UserSettings::from_ron_recover("(volumes:(master:0.5, music:0.25, wind:0.4))");
    assert_eq!(player.soundtrack_gain(&game, true), Some(0.04));
    assert_eq!(game.settings.volumes.to_mix(false), effects);
    for level in [0., -0.1, f32::NAN, f32::INFINITY] {
        game.settings.volumes.music = level;
        assert_eq!(player.soundtrack_gain(&game, true), None);
    }
    game.settings.volumes.music = 1.5;
    assert_eq!(player.soundtrack_gain(&game, true), Some(0.16));
}
