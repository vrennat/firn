//! The transport at real window sizes, on every input device.
use super::*;
use crate::{game::playback::ClipState, settings::UiSize};

const DEVICES: [(InputDevice, PadStyle); 3] = [
    (InputDevice::KeyboardMouse, PadStyle::Xbox),
    (InputDevice::Gamepad, PadStyle::Xbox),
    (InputDevice::Gamepad, PadStyle::PlayStation),
];
const SIZES: [egui::Vec2; 5] = [
    vec2(800., 450.),
    vec2(960., 540.),
    vec2(1280., 800.),
    vec2(3440., 1440.),
    vec2(3840., 2160.),
];

/// Paused on a slowed frame, 0.375 s in.
fn paused() -> GameSession {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.settings.ui.reduced_motion = true;
    // The build stamp is not part of the transport.
    g.settings.ui.build_label_menus_only = true;
    g.apply_command(UiCommand::DropTestHill);
    for _ in 0..90 {
        g.step_frame(
            1. / 60.,
            Default::default(),
            Default::default(),
            Default::default(),
        );
    }
    g.apply_command(UiCommand::EnterReplay);
    let start = g.replay.player.as_ref().unwrap().clip().start_time();
    g.apply_command(UiCommand::ReplayScrub(start + 0.375));
    g.apply_command(UiCommand::ReplayToggleSlowMo);
    g
}

fn frame(
    ctx: &egui::Context,
    g: &mut GameSession,
    size: egui::Vec2,
    device: InputDevice,
) -> Vec<(String, Rect)> {
    let mut draw = || {
        painted_by(ctx, g, size, vec![], |ctx, theme, g, s| {
            draw_screen(ctx, theme, g, device, s)
        })
        .0
    };
    // The first pass measures a new area.
    draw();
    draw()
}

fn find(texts: &[(String, Rect)], what: &str) -> Rect {
    texts
        .iter()
        .find(|(t, _)| t.contains(what))
        .unwrap_or_else(|| panic!("missing {what} in {texts:?}"))
        .1
}

#[test]
fn friend_view_names_the_subject_and_keeps_save_on_the_local_run() {
    let mut g = paused();
    g.apply_command(UiCommand::ExitReplay);
    let pose = g.ride.snapshot().clone();
    g.record_friend(Some((&pose, g.settings.look)));
    g.apply_command(UiCommand::EnterReplay);
    g.apply_command(UiCommand::ReplayScrub(g.replay_buffer.record_time()));
    g.settings.ui.ui_size = UiSize::Large;
    let size = SIZES[0];
    let draw =
        |game: &mut GameSession| frame(&egui::Context::default(), game, size, InputDevice::Gamepad);
    let texts = draw(&mut g);
    assert!(texts.iter().any(|(label, _)| label == "Friend"));
    g.apply_command(UiCommand::ReplayNextView);
    let texts = draw(&mut g);
    let owner = find(&texts, "Your skier only");
    assert!(find(&texts, "Friend   /   Chase").right() < owner.left());
    assert!(owner.right() < find(&texts, "Save run").left());
    g.apply_command(UiCommand::ReplayScrub(0.));
    let texts = draw(&mut g);
    assert!(find(&texts, "Friend out of view").right() < find(&texts, "Your skier only").left());
}

#[test]
fn every_readout_and_control_fits_at_playing_sizes() {
    for jump in [true, false] {
        let mut g = paused();
        // The longest camera name, with the skier just off the lip.
        g.replay.frame.as_mut().unwrap().shot_kind = ShotKind::LandingFromBelow;
        let now = g.replay.player.as_ref().unwrap().replay_time();
        g.replay.playback.moments = if jump {
            vec![
                Moment::Jump {
                    takeoff: now - 0.1,
                    landing: now + 0.4,
                },
                Moment::Fall(now + 0.4),
            ]
        } else {
            vec![]
        };
        for orbit in [false, true] {
            for size in SIZES {
                for ui_size in [UiSize::Normal, UiSize::Large] {
                    for (device, pad) in DEVICES {
                        g.settings.ui.ui_size = ui_size;
                        g.set_controller(Some("Gamepad"), pad);
                        let texts = frame(&egui::Context::default(), &mut g, size, device);
                        let screen = Rect::from_min_size(Pos2::ZERO, size);
                        for (text, r) in &texts {
                            assert!(screen.contains_rect(*r), "{text} at {r:?} in {size:?}");
                        }
                        let shot = if orbit {
                            "Free orbit"
                        } else {
                            "Landing from below"
                        };
                        let mode = if jump { "Jump" } else { "Replay" };
                        let title =
                            find(&texts, &format!("{mode}   /   {shot}   /   Paused  0.30×"));
                        let time = find(&texts, "0.375 / ");
                        let save = find(&texts, if jump { "Save jump" } else { "Save run" });
                        let span = find(
                            &texts,
                            if jump {
                                "Jump at 1×"
                            } else {
                                "At replay speed"
                            },
                        );
                        let full = find(&texts, "Save full replay");
                        let file = find(&texts, "MP4   ·   Pictures/Firn");
                        let binding = match (device, pad) {
                            (InputDevice::KeyboardMouse, _) => "G",
                            (_, PadStyle::Xbox) => "RS",
                            (_, PadStyle::PlayStation) => "R3",
                        };
                        let key = texts.iter().find(|(t, _)| t == binding).unwrap().1;
                        assert!(
                            title.bottom() <= time.top() + 1.,
                            "{title:?} {time:?} {size:?}"
                        );
                        assert!(full.bottom() <= file.top() + 1.);
                        assert!(title.right() < full.left());
                        assert!(time.right() < file.left());
                        assert!(
                            file.right() < span.left()
                                && full.right() < key.left()
                                && key.right() < save.left()
                        );
                        assert!(save.bottom() <= span.top() + 1.);
                        let at = Layout::new(screen, UiTheme::scale_for(screen, ui_size));
                        assert!(title.bottom() <= at.track.top() + at.s);
                        for label in [
                            "Play",
                            "Auto speed",
                            "View",
                            "Frame",
                            "Photo",
                            "Note",
                            "Exit",
                        ] {
                            let r = texts.iter().find(|(t, _)| t == label).unwrap().1;
                            assert!(at.actions.contains_rect(r), "{label} in {size:?}");
                        }
                        // Leave the middle of the scene to the skier.
                        assert!(at.panel.top() > size.y * 0.75, "{size:?}");
                        assert!(screen.contains_rect(at.panel));
                    }
                }
            }
            g.apply_command(UiCommand::ReplayToggleOrbit);
        }
    }
}

#[test]
fn quick_volume_never_covers_orbit_controls() {
    let mut g = paused();
    g.settings.ui.ui_size = UiSize::Large;
    g.apply_command(UiCommand::ReplayToggleOrbit);
    g.nudge_master_volume(0.1);
    let texts = frame(
        &egui::Context::default(),
        &mut g,
        SIZES[0],
        InputDevice::KeyboardMouse,
    );
    let banner = find(&texts, "Volume");
    for label in ["Pan", "Orbit", "Zoom", "Center"] {
        assert!(find(&texts, label).top() > banner.bottom() + 10.);
    }
}

#[test]
fn a_pointer_can_mark_a_replay_without_moving_it() {
    for size in SIZES {
        let mut g = paused();
        let ctx = egui::Context::default();
        for playing in [false, true] {
            if playing {
                g.apply_command(UiCommand::ReplayTogglePause);
            }
            let time = g.replay.player.as_ref().unwrap().replay_time();
            let labels = frame(&ctx, &mut g, size, InputDevice::KeyboardMouse);
            let at = find(&labels, "Note").center();
            let command = click_at(&ctx, &mut g, size, at);
            assert_eq!(command, UiCommand::ReplayNote);
            g.apply_command(command);
            assert!(std::mem::take(&mut g.replay.playback.note_requested));
            let player = g.replay.player.as_ref().unwrap();
            assert_eq!(player.replay_time(), time);
            assert_eq!(player.is_paused(), !playing);
        }
    }
}

#[test]
fn a_tap_near_a_marker_goes_to_the_recorded_moment() {
    let mut g = paused();
    let ctx = egui::Context::default();
    let size = vec2(1280., 720.);
    let clip = g.replay.player.as_ref().unwrap().clip();
    let (start, end) = (clip.start_time(), clip.end_time());
    let (takeoff, landing) = (start + 0.4, start + 0.9);
    g.replay.playback.moments = vec![
        Moment::Jump { takeoff, landing },
        // This jump ended in a crash.
        Moment::Fall(landing),
    ];
    frame(&ctx, &mut g, size, InputDevice::KeyboardMouse);
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let at = Layout::new(screen, UiTheme::scale_for(screen, g.settings.ui.ui_size));
    let x = |t: f64| at.track.left() + at.track.width() * ((t - start) / (end - start)) as f32;
    let y = at.track.center().y;
    for time in [takeoff, landing] {
        for off in [-3., 3.] {
            let command = click_at(&ctx, &mut g, size, pos2(x(time) + off, y));
            assert_eq!(command, UiCommand::ReplayScrub(time));
        }
    }
    let label = |g: &mut GameSession, t: f64| {
        let moved = egui::Event::PointerMoved(pos2(x(t), y));
        painted(&ctx, g, size, vec![moved]);
        frame(&ctx, g, size, InputDevice::KeyboardMouse)
    };
    find(&label(&mut g, takeoff), "Takeoff   0.40 s");
    find(&label(&mut g, start + 0.65), "Jump   0.65 s");
    find(&label(&mut g, landing), "Fall   0.90 s");
    // Anywhere else goes to the time under the pointer.
    let UiCommand::ReplayScrub(free) = click_at(&ctx, &mut g, size, pos2(x(start + 0.65), y))
    else {
        panic!("expected a seek");
    };
    assert!((free - start - 0.65).abs() < 0.01);
}

#[test]
fn one_click_saves_and_the_export_offers_only_progress_a_note_and_cancel() {
    let mut g = paused();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let at = g.replay.player.as_ref().unwrap().replay_time();
    for orbit in [false, true] {
        click_label(&ctx, &mut g, size, "Save run");
        assert_eq!(g.replay.playback.clip, ClipState::Requested);
        for (state, expected) in [
            (ClipState::Requested, vec!["Preparing clip", "Cancel"]),
            (
                ClipState::Saving(0.426),
                vec!["Saving clip", "42%", "Cancel"],
            ),
            (ClipState::Saving(7.), vec!["Saving clip", "100%", "Cancel"]),
            (ClipState::Saving(f32::NAN), vec!["Saving clip", "Cancel"]),
        ] {
            g.replay.playback.clip = state;
            for (device, pad) in DEVICES {
                g.set_controller(Some("Gamepad"), pad);
                let texts = frame(&ctx, &mut g, size, device);
                for text in expected.iter().copied().chain(["Note"]) {
                    let r = find(&texts, text);
                    assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(r));
                }
                for gone in ["Save run", "Play", "Free orbit", "Follow", "Pan", "Exit"] {
                    assert!(!texts.iter().any(|(t, _)| t == gone), "{gone}");
                }
            }
        }
        // A note neither stops the clip nor moves the replay.
        g.replay.playback.clip = ClipState::Saving(0.4);
        click_label(&ctx, &mut g, size, "Note");
        assert!(std::mem::take(&mut g.replay.playback.note_requested));
        assert_eq!(g.replay.playback.clip, ClipState::Saving(0.4));
        click_label(&ctx, &mut g, size, "Cancel");
        assert_eq!(g.replay.playback.clip, ClipState::Cancel);
        let texts = frame(&ctx, &mut g, size, InputDevice::KeyboardMouse);
        find(&texts, "Cancelling");
        assert!(!texts.iter().any(|(t, _)| t == "Cancel"));
        let player = g.replay.player.as_ref().unwrap();
        assert!(player.is_paused());
        assert_eq!(player.is_free_orbit(), orbit);
        assert_eq!(player.replay_time(), at);
        g.replay.playback.clip = ClipState::Idle;
        if !orbit {
            click_label(&ctx, &mut g, size, "Free orbit");
        }
    }
}

#[test]
fn a_result_stays_on_screen_beside_the_skier_and_leaves_save_available() {
    let mut g = paused();
    let long = "Could not save the clip: the disk holding Pictures/Firn is full. \
                Free some space, then try again.";
    for size in SIZES {
        for ui_size in [UiSize::Normal, UiSize::Large] {
            g.settings.ui.ui_size = ui_size;
            for state in [
                ClipState::Saved("Saved to Pictures/Firn/Firn-123.mp4".into()),
                ClipState::Failed(long.into()),
            ] {
                let ctx = egui::Context::default();
                g.replay.playback.clip = state.clone();
                let (ClipState::Saved(message) | ClipState::Failed(message)) = &state else {
                    unreachable!()
                };
                let texts = frame(&ctx, &mut g, size, InputDevice::KeyboardMouse);
                let screen = Rect::from_min_size(Pos2::ZERO, size);
                let at = Layout::new(screen, UiTheme::scale_for(screen, ui_size));
                let note = find(&texts, message);
                assert!(screen.contains_rect(note));
                let plate_left = note.left() - 34. * at.s;
                assert!(
                    plate_left >= at.panel.right() - at.panel.width() * 0.41,
                    "{message} in {size:?}"
                );
                assert!(note.bottom() < at.panel.top());
                // The time under the pointer and the result never overlap.
                let over = egui::Event::PointerMoved(at.track.right_center() - vec2(60., 0.));
                painted(&ctx, &mut g, size, vec![over]);
                let texts = frame(&ctx, &mut g, size, InputDevice::KeyboardMouse);
                let note = find(&texts, message);
                let hover = texts
                    .iter()
                    .find(|(t, r)| t.ends_with(" s") && r.bottom() < at.panel.top())
                    .expect("time under the pointer")
                    .1;
                assert!(!note.intersects(hover), "{size:?}");
                click_label(&ctx, &mut g, size, "Save run");
                assert_eq!(g.replay.playback.clip, ClipState::Requested);
            }
        }
    }
}

#[test]
fn clicking_a_saved_notice_only_requests_the_gallery() {
    let mut game = paused();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.replay.playback.clip = ClipState::Saved("Saved to Pictures/Firn/Firn-123.mp4".into());
    let action = if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in folder"
    };
    click_label(&ctx, &mut game, size, action);
    assert!(game.replay.playback.show_clip);
    assert!(matches!(game.replay.playback.clip, ClipState::Saved(_)));
    assert!(game.replay.player.as_ref().unwrap().is_paused());
}

#[test]
fn jump_save_action_is_explicit_on_a_small_screen() {
    let mut g = paused();
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    let t = g.replay.player.as_ref().unwrap().replay_time();
    g.replay.playback.moments = vec![Moment::Jump {
        takeoff: t - 0.2,
        landing: t + 0.3,
    }];
    for (device, pad) in DEVICES {
        g.set_controller(Some("Gamepad"), pad);
        let words = frame(&ctx, &mut g, size, device);
        let button = find(&words, "Save jump");
        let hint = find(&words, "Jump at 1×");
        assert!(hint.top() >= button.bottom() - 1.);
        assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(button.union(hint)));
    }
    click_label(&ctx, &mut g, size, "Save jump");
    assert_eq!(g.replay.playback.clip, ClipState::Requested);
}

#[test]
fn trim_controls_follow_the_marks_and_save_the_selection() {
    let mut g = paused();
    let ctx = egui::Context::default();
    let size = SIZES[0];
    let t = g.replay.player.as_ref().unwrap().replay_time();
    for (button, save) in [
        ("Start trim", "Save run"),
        ("End trim", "Mark end"),
        ("Clear trim", "Save trim"),
    ] {
        for (device, pad) in DEVICES {
            g.set_controller(Some("Gamepad"), pad);
            let words = frame(&ctx, &mut g, size, device);
            let action = find(&words, button);
            let save = find(&words, save);
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(action.union(save)));
            assert!(action.top() > save.bottom());
        }
        if button == "Clear trim" {
            break;
        }
        click_label(&ctx, &mut g, size, button);
        g.apply_command(UiCommand::ReplayScrub(t + 0.5));
    }
    click_label(&ctx, &mut g, size, "Save trim");
    assert_eq!(g.replay.playback.clip, ClipState::Requested);
}
