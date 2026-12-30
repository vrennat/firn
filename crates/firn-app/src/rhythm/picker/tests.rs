use super::*;
use crate::{game::UiCommand, settings::UiSize, ui::prompts::PadStyle};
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
fn installed_tracks_appear_before_play() {
    check_title_layout("picker", false);
}

#[test]
fn installed_tracks_fit_below_soundtrack_credits() {
    check_title_layout("picker-credits", true);
}

fn check_title_layout(name: &str, credits: bool) {
    let (dir, mut r) = fixture(name);
    if credits {
        r.soundtrack.as_ref().unwrap().simulate_loaded_credits();
    }
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    let theme = UiTheme::load_embedded();
    for (size, ui) in [
        (vec2(800., 450.), UiSize::Large),
        (vec2(1280., 720.), UiSize::Normal),
        (vec2(3840., 2160.), UiSize::Small),
    ] {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
        g.settings.ui_size = ui;
        for (device, style, keys) in [
            (InputDevice::Gamepad, PadStyle::Xbox, ["LT", "RT"]),
            (InputDevice::Gamepad, PadStyle::PlayStation, ["L2", "R2"]),
            (InputDevice::KeyboardMouse, PadStyle::Xbox, ["[", "]"]),
        ] {
            g.set_controller(Some("Pad"), style);
            let ctx = Context::default();
            let mut render = |events| {
                ctx.run_pass(
                    egui::RawInput {
                        events,
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        let scale = UiTheme::scale_for(screen, ui);
                        theme.apply_to_ctx(ctx, scale);
                        assert_eq!(
                            crate::ui::screens::draw_screen(ctx, &theme, &mut g, device, scale),
                            UiCommand::None
                        );
                        r.paint_windowed(ctx, &theme, &mut g, device, true, true);
                    },
                )
            };
            render(vec![]).textures_delta.clear();
            let mut frame = render(vec![]);
            frame.textures_delta.clear();
            let rect = |name: &str| {
                frame
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == name => {
                            Some(Rect::from_min_size(t.pos, t.galley.size()))
                        }
                        _ => None,
                    })
                    .max_by(|a, b| a.top().total_cmp(&b.top()))
                    .unwrap_or_else(|| panic!("missing {name}"))
            };
            let [first, second] = ["First Light", "Northern Crossing"].map(rect);
            let panel = |label: &str| {
                let center = rect(label).center();
                frame
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Rect(r)
                            if r.fill == theme.panel_bg() && r.rect.contains(center) =>
                        {
                            Some(r.rect)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let top = panel("Soundtrack");
            let bottom = panel("Choose a track");
            assert!(screen.contains_rect(top) && screen.contains_rect(bottom));
            assert!(top.bottom() < bottom.top());
            assert!(top.contains_rect(rect("Play")));
            if credits {
                assert!(top.contains_rect(rect("Restart")) && top.contains_rect(rect("Next")));
                assert!(frame.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text() == "First Light" && top.contains(t.pos))));
            }
            assert!(bottom.contains_rect(first) && bottom.contains_rect(second));
            assert!(first.bottom() < second.top());
            for (row, key) in [first, second].into_iter().zip(keys) {
                assert!(screen.contains_rect(row) && row.left() > screen.width() * 0.45);
                assert!(rect(key).right() < row.left());
            }
            assert!(frame.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("Example Artist"))));
            assert!(!r.listening && r.loading.is_none() && r.song.is_none());
        }
    }
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_a_fresh_solo_title_choice_can_load_and_cancel() {
    let (dir, mut r) = fixture("pick-guards");
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    assert!(Rhythm::default().choices(&game).iter().all(Option::is_none));
    let first = MenuActions {
        outfit_prev: true,
        ..Default::default()
    };
    let second = MenuActions {
        outfit_next: true,
        ..Default::default()
    };
    for a in [
        MenuActions {
            confirm: true,
            ..first
        },
        MenuActions {
            back: true,
            ..first
        },
        MenuActions {
            feedback: true,
            ..first
        },
        MenuActions {
            down: true,
            ..first
        },
        MenuActions {
            tab_next: true,
            ..first
        },
        MenuActions {
            slow_mo: true,
            ..first
        },
        MenuActions {
            outfit_next: true,
            ..first
        },
    ] {
        r.picker_input(&mut game, a);
        assert!(r.loading.is_none());
    }
    game.note_open = true;
    r.picker_input(&mut game, first);
    game.note_open = false;
    game.confirm = Some(crate::game::Confirm::Quit);
    r.picker_input(&mut game, second);
    game.confirm = None;
    game.apply_command(UiCommand::OpenSettings);
    r.picker_input(&mut game, first);
    game.apply_command(UiCommand::Back);
    assert!(r.loading.is_none());
    assert_eq!(game.screen, Screen::Title);
    for (slot, pick, other) in [(1, first, second), (2, second, first)] {
        r.picker_input(&mut game, pick);
        assert_eq!(r.selected(), Some(slot));
        assert!(!r.starting() && !r.listening);
        r.picker_input(&mut game, other);
        assert_eq!(r.selected(), Some(slot));
        game.note_open = true;
        r.picker_input(&mut game, pick);
        assert!(!r.cancel.stopped());
        game.note_open = false;
        r.picker_input(&mut game, pick);
        assert!(r.cancel.stopped());
        let start = Instant::now();
        while r.loading.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
            r.frame(&mut game, true, true);
        }
        assert!(r.song.is_none() && r.installed.is_none());
        assert_eq!(game.screen, Screen::Title);
    }
    drop(r);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_click_imports_the_displayed_slot_and_cannot_change_the_title_focus() {
    for (slot, title) in [(1, "First Light"), (2, "Northern Crossing")] {
        let (dir, mut r) = fixture("picker-click");
        let mut g = GameSession::new_sync(Default::default(), false).unwrap();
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
                    assert_eq!(
                        crate::ui::screens::draw_screen(ctx, &theme, &mut g, device, 1.),
                        UiCommand::None
                    );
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
        assert_eq!(r.selected(), Some(slot));
        assert_eq!(g.title_focus, focus);
        assert_eq!(g.screen, Screen::Title);
        r.key(&mut g, winit::keyboard::KeyCode::KeyJ);
        assert!(r.cancel.stopped());
        assert!(r.loading.take().unwrap().task.join().unwrap().is_err());
        drop(r);
        fs::remove_dir_all(dir).unwrap();
    }
}
