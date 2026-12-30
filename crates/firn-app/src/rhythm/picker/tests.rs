use super::*;
use crate::{game::UiCommand, settings::UiSize, ui::prompts::PadStyle};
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
            assert!(shown("Soundtrack") && shown("First Light") && shown("Next"));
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
        let focus = g.title_focus;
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
        assert_eq!(g.title_focus, focus);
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
    let focus = game.title_focus;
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
    assert_eq!(game.title_focus, focus);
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
        g.settings.ui_size = ui;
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
                "First Light",
                "Northern Crossing",
                "Paste",
                "Ride matching track",
                "Choose file…",
                "Back",
            ]
            .map(rect);
            assert!(rows.windows(2).all(|w| w[0].bottom() < w[1].top()));
            assert!(rect("Choose file…").right() < rect("Or drop an MP3 or 16-bit WAV").left());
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
        }
    }
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_drop_keeps_the_picker_ready_for_another_choice() {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    let mut r = Rhythm::default();
    r.drop_file(&mut g, PathBuf::from("unsupported.test"));
    assert!(g.afterglow_open && r.starting());
    let until = Instant::now() + Duration::from_secs(5);
    while r.loading.is_some() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(1));
        r.frame(&mut g, true, true);
    }
    assert!(!r.starting() && g.afterglow_open);
    assert_eq!(r.picker.error, Some("Use an MP3 or a 16-bit PCM WAV."));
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
