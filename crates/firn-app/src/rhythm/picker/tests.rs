use super::*;
use crate::{
    game::{Encore, Results, UiCommand},
    settings::UiSize,
    ui::prompts::PadStyle,
};
use egui::{Rect, vec2};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

fn fixture(name: &str) -> (PathBuf, Rhythm) {
    let tmp = std::env::temp_dir();
    #[cfg(unix)]
    let tmp = tmp.canonicalize().unwrap();
    let dir = tmp.join(format!("firn-{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (slot, title) in [("01", "First Light"), ("02", "Northern Crossing")] {
        fs::write(
            dir.join(format!("{slot}.wav")),
            crate::rhythm::soundtrack::wav(),
        )
        .unwrap();
        fs::write(
            dir.join(format!("{slot}.txt")),
            format!("{title}\nExample Artist"),
        )
        .unwrap();
    }
    let music = Soundtrack::new(dir.clone());
    let start = Instant::now();
    while !music.available() || music.choices().iter().any(Option::is_none) {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    (
        dir,
        Rhythm {
            soundtrack: Some(music),
            ..Default::default()
        },
    )
}

#[test]
fn title_keeps_soundtrack_controls_without_the_old_picker() {
    let (dir, mut r) = fixture("picker-title");
    r.soundtrack.as_ref().unwrap().simulate_loaded_credits();
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    let theme = UiTheme::load_embedded();
    let ctx = Context::default();
    for pass in 0..2 {
        let mut out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 450.))),
                ..Default::default()
            },
            |ctx| {
                theme.apply_to_ctx(ctx, 1.);
                r.paint_windowed(ctx, &theme, &mut g, InputDevice::KeyboardMouse, true, true);
            },
        );
        out.textures_delta.clear();
        if pass == 1 {
            let shown = |name| {
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text()==name))
            };
            assert!(shown("First Light") && shown("Restart") && shown("Next") && shown("Play"));
            assert!(!shown("Soundtrack") && !shown("01"));
            assert!(!shown("Northern Crossing") && !shown("Paste"));
        }
    }
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_click_imports_the_displayed_slot_and_cannot_change_the_title_focus() {
    for (slot, title) in [(1, "First Light"), (2, "Northern Crossing")] {
        let (dir, mut r) = fixture("picker-click");
        let mut g = GameSession::new_sync(Default::default(), false).unwrap();
        g.apply_command(UiCommand::OpenAfterglow);
        let focus = g.menus.title_focus;
        let theme = UiTheme::load_embedded();
        let ctx = Context::default();
        let mut render = |events| {
            let mut out = ctx.run_pass(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280., 720.))),
                    ..Default::default()
                },
                |ctx| {
                    theme.apply_to_ctx(ctx, 1.);
                    let device = InputDevice::KeyboardMouse;
                    r.paint_windowed(ctx, &theme, &mut g, device, true, true);
                },
            );
            out.textures_delta.clear();
            out.shapes
        };
        render(vec![]);
        let pos = render(vec![])
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == title => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap();
        render(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        assert_eq!(r.loading.as_ref().and_then(|job| job.slot), Some(slot));
        assert_eq!(g.menus.title_focus, focus);
        assert_eq!(g.screen, Screen::Title);
        assert!(r.starting());
        r.picker_input(
            &mut g,
            MenuActions {
                back: true,
                ..Default::default()
            },
        );
        assert!(r.cancel.stopped());
        assert!(r.loading.take().unwrap().task.join().unwrap().is_err());
        drop(r);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn back_owns_the_frame_and_cancels_launch_even_when_confirm_is_down() {
    let (dir, mut r) = fixture("picker-pad");
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    let confirm = MenuActions {
        confirm: true,
        ..Default::default()
    };
    r.picker_input(&mut game, confirm);
    assert!(r.loading.is_none());
    game.note_open = true;
    game.apply_command(UiCommand::OpenAfterglow);
    assert!(!game.afterglow_open);
    game.note_open = false;
    game.apply_command(UiCommand::OpenAfterglow);
    let focus = game.menus.title_focus;
    r.soundtrack_input(
        &game,
        MenuActions {
            slow_mo: true,
            ..Default::default()
        },
    );
    assert!(!r.listening);
    r.picker_input(
        &mut game,
        MenuActions {
            down: true,
            ..Default::default()
        },
    );
    r.picker_input(&mut game, confirm);
    assert_eq!(r.loading.as_ref().unwrap().slot, Some(2));
    assert!(r.starting());
    r.picker_input(
        &mut game,
        MenuActions {
            back: true,
            ..confirm
        },
    );
    assert!(!r.starting() && r.cancel.stopped());
    assert_eq!(game.screen, Screen::Title);
    assert!(!game.afterglow_open && game.confirm.is_none());
    assert_eq!(game.menus.title_focus, focus);
    assert!(r.loading.take().unwrap().task.join().unwrap().is_err());
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn panel_fits_and_paste_never_echoes_unrelated_clipboard_text() {
    let (dir, mut r) = fixture("picker-size");
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::OpenAfterglow);
    let theme = UiTheme::load_embedded();
    for (size, ui) in [
        (vec2(800., 450.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
    ] {
        g.settings.ui.ui_size = ui;
        let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
        for (device, pad) in [
            (InputDevice::Gamepad, PadStyle::Xbox),
            (InputDevice::Gamepad, PadStyle::PlayStation),
            (InputDevice::KeyboardMouse, PadStyle::Xbox),
        ] {
            let ctx = Context::default();
            g.set_controller(Some("Pad"), pad);
            let mut render = |r: &mut Rhythm, events| {
                let mut out = ctx.run_pass(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        theme.apply_to_ctx(ctx, UiTheme::scale_for(screen, ui));
                        r.paint_windowed(ctx, &theme, &mut g, device, true, true);
                    },
                );
                out.textures_delta.clear();
                out.shapes
                    .into_iter()
                    .filter_map(|s| match s.shape {
                        egui::Shape::Text(t) => Some((
                            t.galley.text().to_owned(),
                            Rect::from_min_size(t.pos, t.galley.size()),
                        )),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            render(&mut r, vec![]);
            let labels = render(&mut r, vec![egui::Event::Paste("private clipboard".into())]);
            assert!(r.picker.text.is_empty());
            assert!(
                labels
                    .iter()
                    .all(|(label, rect)| !label.contains("private clipboard")
                        && screen.contains_rect(*rect)),
                "{labels:?}"
            );
            let rect = |name: &str| {
                labels
                    .iter()
                    .find(|(label, _)| label == name)
                    .unwrap_or_else(|| panic!("missing {name}: {labels:?}"))
                    .1
            };
            let rows = [
                "Track history",
                "First Light",
                "Northern Crossing",
                "Choose file…",
                "Paste",
                "Back",
            ]
            .map(rect);
            assert!(rows.windows(2).all(|w| w[0].bottom() < w[1].top()));
            assert!(rect("Choose file…").right() < rect(panel::DROP_HINT).left());
            assert!(rect("Paste").right() < rect("Match").left());
            assert!((rect("https://youtu.be/…").center().y - rect("Paste").center().y).abs() < 2.);
            assert!(rect("Match").bottom() < rect("Back").top());
            render(
                &mut r,
                vec![egui::Event::Paste(
                    "https://youtu.be/aB_-1234567?si=discard".into(),
                )],
            );
            assert_eq!(r.picker.text, "https://youtu.be/aB_-1234567");
            assert!(r.picker.focus == Some(Row::Match));
            r.picker.failed(link::MISSING);
            let labels = render(&mut r, vec![]);
            assert!(
                labels
                    .iter()
                    .any(|(name, _)| name == "Choose matching file…")
            );
            assert!(r.picker.focus == Some(Row::Browse));
            let bounds = |text: &str| labels.iter().find(|(label, _)| label == text).unwrap().1;
            assert!(bounds("Choose matching file…").right() < bounds("Add to playlist").left());
            // The row of the playlist must fit as well.
            r.queue = vec![Track::File {
                path: "/a/song.wav".into(),
                video: None,
            }];
            r.picker.focus = None;
            let labels = render(&mut r, vec![]);
            let bounds = |text: &str| labels.iter().find(|(label, _)| label == text).unwrap().1;
            assert!(labels.iter().all(|(_, rect)| screen.contains_rect(*rect)));
            assert!(bounds("Play playlist").right() < bounds("1 song").left());
            assert!(bounds("1 song").right() < bounds("Clear").left());
            assert!(bounds("Play playlist").bottom() < bounds("First Light").top());
            r.queue.clear();
            r.picker = Default::default();
        }
    }
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_file_row_leads_when_no_soundtrack_is_available() {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::OpenAfterglow);
    let mut r = Rhythm::default();
    assert_eq!(
        r.rows(),
        [Row::Browse, Row::Paste, Row::Match, Row::Back, Row::History]
    );
    r.picker_input(
        &mut g,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(r.picker.browse);
    assert_eq!(r.picker.focus, Some(Row::Browse));
}

#[test]
fn a_failed_drop_keeps_the_picker_ready_for_another_choice() {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    let mut r = Rhythm::default();
    r.drop_file(PathBuf::from("unsupported.test"));
    r.take_dropped(&mut g);
    assert!(g.afterglow_open && r.starting());
    let until = Instant::now() + Duration::from_secs(5);
    while r.loading.is_some() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1));
        r.frame(&mut g, true, true);
    }
    assert!(!r.starting() && g.afterglow_open);
    assert_eq!(r.picker.error, Some(crate::rhythm::decode::INVALID));
    r.picker.paste("https://youtu.be/aB_-1234567");
    assert!(r.picker.error.is_none());
    r.picker_input(
        &mut g,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    assert!(!g.afterglow_open && r.picker.text.is_empty());
}

#[test]
fn recent_tracks_use_the_same_picker_and_a_stale_choice_cannot_play_another_song() {
    let (dir, mut r) = fixture("recent");
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::OpenAfterglow);
    for i in 0..5 {
        r.history.remember(Track::File {
            path: dir.join(format!("local-{i}.wav")),
            video: None,
        });
    }
    r.history.remember(Track::Installed {
        slot: 1,
        title: "Previous song".into(),
        artist: "First Press".into(),
    });
    r.activate(&mut g, Row::History);
    assert_eq!(r.picker.focus, Some(Row::Recent(0)));
    r.picker_input(
        &mut g,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(r.loading.is_none() && r.picker.error.is_some());
    let ctx = Context::default();
    let theme = UiTheme::load_embedded();
    let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 450.));
    for pass in 0..2 {
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                theme.apply_to_ctx(ctx, UiTheme::scale_for(screen, UiSize::Large));
                r.paint_windowed(ctx, &theme, &mut g, InputDevice::Gamepad, true, true);
            },
        );
        output.textures_delta.clear();
        let mut shown = 0;
        for shape in output.shapes {
            if let egui::Shape::Text(t) = shape.shape {
                let text = t.galley.text();
                assert!(!text.contains("firn-recent"));
                assert!(
                    screen.contains_rect(Rect::from_min_size(t.pos, t.galley.size())),
                    "{text}"
                );
                if text.starts_with("local-") || text.starts_with("Previous") {
                    shown += 1;
                }
            }
        }
        if pass == 1 {
            assert_eq!(shown, 6);
        }
    }
    r.picker_input(
        &mut g,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    assert!(g.afterglow_open && !r.picker.recent);
    r.activate(&mut g, Row::History);
    r.activate(&mut g, Row::Clear);
    assert!(r.history.tracks.is_empty());
    for action in [
        MenuActions {
            up: true,
            ..Default::default()
        },
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    ] {
        r.picker_input(&mut g, action);
    }
    assert!(r.picker.recent);
    assert_eq!(r.rows(), [Row::Back]);
    assert_eq!(r.picker.focus, Some(Row::Back));
    r.picker_input(
        &mut g,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(!r.picker.recent && g.afterglow_open);
    assert_eq!(r.picker.focus, Some(Row::History));
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn choosing_a_match_remembers_only_the_video_id_while_the_file_is_recent() {
    use super::super::recent::History;
    use crate::settings::{MemoryStorage, Storage};
    let storage = MemoryStorage::default();
    let mut picker = Picker::default();
    picker.paste("https://www.youtube.com/watch?v=aB_-1234567&list=discard");
    assert_eq!(picker.matching_video(), None);
    picker.failed(link::MISSING);
    let video = picker.matching_video();
    assert_eq!(video.as_deref(), Some("aB_-1234567"));
    let path = PathBuf::from("selected.wav");
    let mut h = History::default();
    h.remember(Track::File {
        path: path.clone(),
        video: video.clone(),
    });
    h.remember(Track::File {
        path: path.clone(),
        video: None,
    });
    h.flush(&storage).unwrap();
    let saved = storage.load("afterglow-recent.ron").unwrap();
    assert!(!saved.contains("discard") && !saved.contains("youtube"));
    let mut h = History::open(&storage);
    assert_eq!(h.tracks.len(), 1);
    assert_eq!(h.paired("aB_-1234567"), Some(path));
    assert_eq!(h.paired("ab_-1234567"), None);
    let replacement = PathBuf::from("replacement.mp3");
    h.remember(Track::File {
        path: replacement.clone(),
        video,
    });
    assert_eq!(h.paired("aB_-1234567"), Some(replacement));
    h.clear();
    assert_eq!(h.paired("aB_-1234567"), None);
}

#[test]
fn a_finished_song_waits_for_the_player_and_then_offers_the_next() {
    let (dir, mut r) = fixture("picker-finish");
    let mut settings = crate::settings::UserSettings::default();
    settings.choose_place(crate::settings::TEST_HILL);
    let mut g = GameSession::new_sync(settings, false).unwrap();
    g.begin_drop_in();
    let credit = |r: &Rhythm, i: usize| {
        let (slot, title, artist) = r.choices()[i].unwrap().credit.clone();
        Track::Installed {
            slot,
            title,
            artist,
        }
    };
    r.track = Some(credit(&r, 0));
    assert_eq!(r.next_track(), Some(credit(&r, 1)));
    let results = Results {
        title: "First Light".into(),
        artist: "Example Artist".into(),
        score: 300,
        best: None,
        moves: 1,
        chain: 1,
        seconds: 60.,
        next: r.next_track().map(|t| t.label().0.to_owned()),
        wait: Results::WAIT,
        countdown: None,
    };
    let press = |g: &mut GameSession, a: MenuActions| {
        g.step_frame(0.05, Default::default(), Default::default(), a);
    };
    let confirm = MenuActions {
        confirm: true,
        ..Default::default()
    };
    let back = MenuActions {
        back: true,
        ..Default::default()
    };
    g.finish_song(results.clone());
    for _ in 0..4 {
        press(&mut g, confirm);
        press(&mut g, back);
    }
    assert!(g.screen == Screen::Pause && g.encore.is_none());
    for _ in 0..4 {
        press(&mut g, Default::default());
    }
    press(&mut g, confirm);
    let encore = g.encore.take().unwrap();
    assert_eq!(encore, Encore::Next);
    r.encore(&mut g, encore);
    assert_eq!(r.loading.as_ref().and_then(|job| job.slot), Some(2));
    assert!(r.starting());
    r.cancel.stop();
    assert!(r.loading.take().unwrap().task.join().unwrap().is_err());

    // The picker closes again without losing the results. Back leaves them.
    g.apply_command(UiCommand::OpenAfterglow);
    assert!(g.afterglow_open);
    r.picker_input(&mut g, back);
    assert!(!g.afterglow_open && g.results.is_some());
    press(&mut g, back);
    assert_eq!(g.screen, Screen::Title);
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_button_puts_a_song_on_the_playlist_and_takes_it_off_again() {
    let (dir, mut r) = fixture("picker-playlist");
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    let file = |path: &str| Track::File {
        path: path.into(),
        video: None,
    };
    r.history.tracks = vec![file("/a/song.wav"), file("/b/song.wav")];
    g.apply_command(UiCommand::OpenAfterglow);
    let add = MenuActions {
        action_y: true,
        ..Default::default()
    };
    let down = MenuActions {
        down: true,
        ..Default::default()
    };
    r.picker_input(&mut g, add);
    r.picker_input(&mut g, down);
    r.picker_input(&mut g, add);
    let installed = r.choices().map(|c| Track::from(c.unwrap()));
    assert_eq!(r.queue, installed);

    // Two files of one name are different songs.
    r.activate(&mut g, Row::History);
    r.picker_input(&mut g, down);
    r.picker_input(&mut g, add);
    assert!(r.queue[2].same(&r.history.tracks[1]));
    assert!(r.picker.focus == Some(Row::Recent(1)));

    // The playlist comes before the order of the picker.
    r.track = Some(installed[0].clone());
    r.activate(&mut g, Row::ListTrack(installed_slot(&installed[0])));
    assert_eq!(r.next_track().as_ref(), Some(&installed[1]));
    r.activate(&mut g, Row::Clear);
    assert_eq!(r.queue, installed[1..]);
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

fn installed_slot(track: &Track) -> usize {
    match track {
        Track::Installed { slot, .. } => *slot,
        Track::File { .. } => panic!("not installed"),
    }
}

#[test]
fn several_dropped_files_go_on_the_playlist_and_start_from_its_row() {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    let mut r = Rhythm::default();
    let drop = |r: &mut Rhythm, g: &mut GameSession, names: &[&str]| {
        for name in names {
            r.drop_file(name.into());
        }
        r.take_dropped(g);
    };
    drop(&mut r, &mut g, &["/a/cover.jpg", "/a/notes.txt"]);
    assert!(g.afterglow_open && r.queue.is_empty());
    assert_eq!(r.picker.error, Some(crate::rhythm::decode::INVALID));

    drop(
        &mut r,
        &mut g,
        &["/a/1.mp3", "/a/cover.jpg", "/a/2.WAV", "/a/1.mp3"],
    );
    let names: Vec<_> = r.queue.iter().map(|t| t.label().0).collect();
    assert_eq!(names, ["1", "2"]);
    assert!(r.picker.focus == Some(Row::Playlist) && r.picker.error.is_none());
    assert!(!r.starting() && r.rows()[0] == Row::Playlist);

    // Confirm plays the first. It is taken off even if it cannot be read.
    r.picker_input(
        &mut g,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert!(r.starting() && r.queue.len() == 1);
    r.cancel.stop();
    assert!(r.loading.take().unwrap().task.join().unwrap().is_err());
    let list = MenuActions {
        action_y: true,
        ..Default::default()
    };
    r.picker.focus = Some(Row::Playlist);
    r.picker_input(&mut g, list);
    assert!(r.queue.is_empty() && r.rows()[0] == Row::Browse);

    // On the file row the same button opens the dialog for the playlist.
    r.picker_input(&mut g, list);
    assert!(r.picker.browse && r.picker.adding);
}

#[test]
fn the_list_shows_the_best_score_of_each_song_that_has_one() {
    let (dir, mut r) = fixture("picker-best");
    let first: Track = r.choices()[0].unwrap().into();
    r.bests.ridden(&first, 60., 4200);
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::OpenAfterglow);
    let theme = UiTheme::load_embedded();
    let ctx = Context::default();
    let mut words = Vec::new();
    for _ in 0..2 {
        let mut out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 450.))),
                ..Default::default()
            },
            |ctx| {
                theme.apply_to_ctx(ctx, 1.);
                r.paint_windowed(ctx, &theme, &mut g, InputDevice::Gamepad, true, true);
            },
        );
        out.textures_delta.clear();
        words = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
    }
    let bests: Vec<_> = words.iter().filter(|w| w.starts_with("Best")).collect();
    assert_eq!(bests, ["Best 4200"]);
    std::fs::remove_dir_all(dir).unwrap();
}
