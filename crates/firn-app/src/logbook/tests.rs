use super::*;
use crate::{
    controls::{MenuActions, test_controls},
    game::UiCommand,
    pace::{Goal, Report},
    settings::{FrameRate, UserSettings},
    ui::theme::UiTheme,
};
use firn_sim::input::InputFrame;
use std::fs;
use winit::keyboard::KeyCode::*;

fn trial(name: &str) -> (PathBuf, GameSession, Logbook) {
    let root = std::env::temp_dir().join(format!(
        "firn-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let book = Logbook::open(root.clone(), &game, String::new());
    (root, game, book)
}

fn cost(book: &mut Logbook, game: &mut GameSession) {
    game.pacing = Some(Report {
        goal: Goal {
            refresh: 1. / 120.,
            sync: true,
            limit: FrameRate::Display,
        },
        frame: 1. / 120.,
        work: [0.002, 0.007],
        waited: 0.,
        room: 1. / 120.,
        size: 0.85,
        held_by: None,
    });
    let mut samples = [0.; 5];
    for sample in &mut samples {
        let start = Instant::now();
        for _ in 0..20000 {
            book.before_drawable(0.);
            book.wait = book.clock.elapsed().as_secs_f32() * 1e3;
            book.acquired = Some(book.sink.ms());
            book.before_present();
            let frame = Frame {
                present: book.clock.elapsed().as_secs_f32() * 1e3,
                sim: 0.8,
                stages: [0.3; 4],
                ..Default::default()
            };
            book.record(std::hint::black_box(game), false, frame);
        }
        *sample = start.elapsed().as_secs_f64() * 1000. / 20000.;
        book.sink.flush();
    }
    println!("main thread ms/frame (5 x 20000): {samples:?}");
    assert!(samples.iter().sum::<f64>() / 5. < 0.05);
}

#[test]
fn note_keeps_the_press_blocks_keys_and_survives_an_unclean_end() {
    let (root, mut game, mut book) = trial("note");
    cost(&mut book, &mut game);
    game.apply_command(UiCommand::DropTestHill);
    game.step_frame(
        0.02,
        InputFrame::default(),
        Default::default(),
        MenuActions::default(),
    );
    let frozen = game.ride.snapshot().clone();
    let mut controls = test_controls(Default::default());
    let ctx = egui::Context::default();
    let theme = UiTheme::default();
    let clicks = std::cell::Cell::new(0);
    let save = std::cell::Cell::new(egui::Rect::NOTHING);
    let dismiss = std::cell::Cell::new(egui::Rect::NOTHING);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 720.));
    let draw = |book: &mut Logbook, game: &mut GameSession, events, pad| {
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::Area::new(egui::Id::unique("behind"))
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(ctx, |ui| {
                        if ui.allocate_rect(screen, egui::Sense::click()).clicked() {
                            clicks.set(clicks.get() + 1);
                        }
                    });
                book.show(
                    ctx,
                    &theme,
                    game,
                    crate::controls::InputDevice::KeyboardMouse,
                    pad,
                    None,
                );
            },
        );
        output.textures_delta.clear();
        save.set(egui::Rect::NOTHING);
        dismiss.set(egui::Rect::NOTHING);
        for shape in output.shapes {
            if let egui::Shape::Text(t) = shape.shape {
                let area = egui::Rect::from_min_size(t.pos, t.galley.size());
                match t.galley.text() {
                    "Save" => save.set(area),
                    "Cancel" => dismiss.set(area),
                    _ => {}
                }
            }
        }
    };
    controls.key_event(KeyF, true);
    let (_, _, mut actions) = controls.poll_frame(0.016, Default::default());
    assert!(actions.feedback);
    let size = [1280, 720];
    book.input(&mut game, &controls, &mut actions, size, None);
    let ms = book.note.as_ref().unwrap().ms;
    assert!(game.note_open);
    for _ in 0..2 {
        let repeat = egui::Event::Text("f".into());
        draw(&mut book, &mut game, vec![repeat], Default::default());
    }
    assert!((350.0..420.0).contains(&save.get().top()));
    assert_eq!(save.get().top(), dismiss.get().top());
    assert!(save.get().right() < dismiss.get().left());
    controls.key_event(KeyF, false);
    book.input(&mut game, &controls, &mut actions, size, None);
    let keys = [KeyS, KeyR, KeyC, KeyD, KeyP, KeyO, Space, Enter];
    for key in keys {
        controls.key_event(key, true);
    }
    let press = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    let words = "srdpcof — élan 🎿";
    draw(
        &mut book,
        &mut game,
        vec![egui::Event::Paste(words.into()), press(egui::Key::Enter)],
        Default::default(),
    );
    assert!(!game.note_open);
    controls.disarm_after_modal();
    for key in keys {
        controls.key_event(key, true);
    }
    let (frame, _, actions) = controls.poll_frame(0.016, Default::default());
    assert_eq!(frame, InputFrame::default());
    assert_eq!(actions, MenuActions::default());
    assert_eq!(game.ride.snapshot().tick, frozen.tick);
    assert_eq!(game.ride.snapshot().com, frozen.com);
    for key in keys {
        controls.key_event(key, false);
    }
    controls.key_event(KeyF, true);
    assert!(controls.poll_frame(0.016, Default::default()).2.feedback);
    for cancel in [true, false] {
        book.begin_note(&mut game, size, None);
        draw(&mut book, &mut game, vec![], Default::default());
        if cancel {
            draw(
                &mut book,
                &mut game,
                vec![egui::Event::Paste("W".repeat(500))],
                Default::default(),
            );
            let pos = egui::pos2(100., 100.);
            for pressed in [true, false, true, false] {
                draw(
                    &mut book,
                    &mut game,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    Default::default(),
                );
            }
            assert_eq!(clicks.get(), 0);
            let edit = ctx
                .read_response(egui::Id::unique("feedback_note_input"))
                .unwrap();
            for label in [save.get(), dismiss.get()] {
                assert!(edit.rect.bottom() < label.top() && label.bottom() < 700.);
            }
        }
        let pad = MenuActions {
            confirm: !cancel,
            ..Default::default()
        };
        let events = if cancel {
            vec![press(egui::Key::Escape)]
        } else {
            vec![]
        };
        draw(&mut book, &mut game, events, pad);
        assert!(!game.note_open);
    }
    book.sink.flush();
    book.input(
        &mut game,
        &controls,
        &mut MenuActions::default(),
        size,
        None,
    );
    assert_eq!(game.status_banner.as_ref().unwrap().0, "Noted");
    drop(book);
    let text = fs::read_to_string(root.join("notes.log")).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(
        text.contains(&format!("text={words:?}"))
            && text.contains(&format!("tick={}", frozen.tick))
            && text.starts_with(&format!("{ms} note ")),
        "{text}"
    );
    assert!(root.join("sessions/running").exists());
    let mut next = Logbook::open(root.clone(), &game, String::new());
    // Force a failed append, then retry with the original text intact.
    let notes = root.join("notes.log");
    fs::rename(&notes, root.join("saved.log")).unwrap();
    fs::create_dir(&notes).unwrap();
    next.begin_note(&mut game, size, None);
    draw(&mut next, &mut game, vec![], Default::default());
    let enter = press(egui::Key::Enter);
    let save = vec![egui::Event::Paste("retry me".into()), enter.clone()];
    draw(&mut next, &mut game, save, Default::default());
    next.sink.flush();
    next.input(
        &mut game,
        &controls,
        &mut MenuActions::default(),
        size,
        None,
    );
    assert!(game.note_open);
    fs::remove_dir(&notes).unwrap();
    draw(&mut next, &mut game, vec![], Default::default());
    draw(&mut next, &mut game, vec![enter], Default::default());
    next.begin_note(&mut game, size, None);
    draw(&mut next, &mut game, vec![], Default::default());
    let draft = "too slow @ the lip 👩‍👩‍👦";
    let paste = egui::Event::Paste(draft.into());
    draw(&mut next, &mut game, vec![paste], Default::default());
    next.shutdown();
    next.shutdown();
    // Quitting passes on what the player saved, not the draft still open.
    assert_eq!(next.noted.len(), 1);
    let saved = fs::read_to_string(notes).unwrap();
    assert!(saved.contains("retry me"));
    assert_eq!(saved.matches(draft).count(), 1, "{saved}");
    assert!(!root.join("sessions/running").exists());
    assert!(fs::read_dir(root.join("sessions")).unwrap().any(|f| {
        fs::read_to_string(f.unwrap().path())
            .unwrap()
            .contains("prev_session status=unclean")
    }));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn privacy() {
    let (root, mut game, mut book) = trial("privacy");
    game.set_controller(
        Some("Alice’s Pad"),
        crate::ui::prompts::PadStyle::PlayStation,
    );
    let delay: crate::net::pretend::Delay = std::rc::Rc::new(|_| 0.);
    let [link, _] = crate::net::pretend::pair(&Default::default(), &delay);
    let mut net = crate::net::Net::new(Box::new(link), "Waiting for a friend at 192.0.2.1".into());
    assert!(net.frame(&game, 0.).line.contains("192.0.2.1"));
    assert_eq!(game.controller_name(), Some("Alice’s Pad"));
    book.begin_note(&mut game, [1280, 720], None);
    assert_eq!(net.frame(&game, 0.016).line, "Waiting for a friend");
    assert_eq!(game.controller_name(), Some("Controller"));
    game.settings.controls.ski_controls = crate::settings::SkiControls::Advanced;
    book.watch(&game, true);
    book.shutdown();
    let mut sessions = fs::read_dir(root.join("sessions")).unwrap();
    let file = sessions.next().unwrap().unwrap();
    let text = fs::read_to_string(file.path()).unwrap();
    assert!(text.contains("key=ski_controls value=Classic"));
    assert!(text.contains("key=ski_controls value=Advanced prev=Classic"));
    assert!(text.contains("key=controller value=true") && !text.contains("Alice"));
    assert_eq!(
        format::private_text(
            "/Users/alice/w /home/bob/x 192.0.2.1:9 [::1]:55 ski.local 0xabc abc@test.dev\n"
        ),
        "~/w ~/x [private] [private] [private] [private] [private] "
    );
    for (typed, kept) in [
        (r"C:\Users\John Smith\Desktop\x.png", r"~\Desktop\x.png"),
        (r"see c:\users\john\x, then stop", r"see ~\x, then stop"),
        ("D:/Users/john/x", "~/x"),
        (r"on \\host\Users\john\x", r"on ~\x"),
        (
            r"c:\users\bob then it froze at the lip and again at 10:30",
            "~ then it froze at the lip and again at 10:30",
        ),
        (
            "/Users/alice near ice and/or snow",
            "~ near ice and/or snow",
        ),
    ] {
        assert_eq!(format::private_text(typed), kept);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn offscreen_errors_are_fatal() {
    let gpu = pollster::block_on(crate::render::Gpu::new(&wgpu::Instance::default(), None));
    let invalid = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl("bad shader".into()),
            });
    }));
    assert!(invalid.is_err());
    // Only the live game installs this handler. Even a lost device must
    // return a readback error without killing the thread saving notes.
    attach_wgpu(&gpu.device);
    let tex = crate::render::texture(
        &gpu.device,
        "lost",
        2,
        2,
        1,
        wgpu::TextureFormat::Rgba8Unorm,
        1,
        wgpu::TextureUsages::COPY_SRC,
    );
    gpu.device.destroy();
    assert!(crate::capture::try_read_pixels(&gpu, &tex, tex.size(), || true).is_err());
}

#[test]
fn ridge_feedback_uses_the_skier_on_screen_without_linking_the_previous_run() {
    let (root, mut game, mut book) = trial("ridge-note");
    let controls = test_controls(Default::default());
    let size = [1280, 720];
    for screen in [Screen::Skiing, Screen::Pause] {
        game.screen = screen;
        let mut ridge = game.last_snapshot.clone();
        ridge.tick = 4321;
        ridge.com.x = -13.;
        ridge.control.stick = 0.61;
        let mut keys = MenuActions {
            feedback: true,
            ..Default::default()
        };
        book.input(&mut game, &controls, &mut keys, size, Some((&ridge, 2.821)));
        let line = book
            .note
            .take()
            .unwrap()
            .line("test", "unbundled", "previous.csv", "slow:0/1");
        assert!(line.contains("run=none tick=none"), "{line}");
        assert!(
            line.contains("place=afterglow drop=none ridge_tick=4321 music_s=2.821 pos=-13.0,")
        );
        assert!(line.contains("camera=Afterglow steer=0.610"));
        game.note_open = false;
        book.begin_note(&mut game, size, None);
        let mountain =
            book.note
                .take()
                .unwrap()
                .line("test", "unbundled", "previous.csv", "slow:0/1");
        assert!(mountain.contains("run=previous.csv tick="));
        assert!(!mountain.contains("ridge_tick="));
        game.note_open = false;
    }
    book.shutdown();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_replay_note_marks_the_visible_time_and_lens_not_the_last_live_frame() {
    let (root, mut game, mut book) = trial("replay-note");
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..90 {
        game.step_frame(
            1. / 60.,
            Default::default(),
            Default::default(),
            Default::default(),
        );
    }
    let live = game.last_snapshot.tick;
    game.apply_command(UiCommand::EnterReplay);
    let start = game.replay.player.as_ref().unwrap().clip().start_time();
    game.apply_command(UiCommand::ReplayScrub(start + 0.375));
    let mut controls = test_controls(Default::default());
    let size = [1280, 720];
    for mode in ["Director", "FreeOrbit"] {
        if mode == "FreeOrbit" {
            game.apply_command(UiCommand::ReplayToggleOrbit);
        }
        let tick = game.last_snapshot.tick;
        assert!(tick < live);
        let eye = game.view().eye;
        controls.key_event(KeyF, true);
        let mut actions = controls.poll_frame(0.016, Default::default()).2;
        book.input(&mut game, &controls, &mut actions, size, None);
        assert!(game.note_open);
        let line = book
            .note
            .take()
            .unwrap()
            .line("test", "unbundled", "current.csv", "");
        assert!(
            line.contains(&format!("run=current.csv tick={tick} ")),
            "{line}"
        );
        assert!(line.contains(&format!("camera={mode} ")), "{line}");
        assert!(line.contains("replay_s=0.375 "), "{line}");
        assert!(line.contains(&format!("eye={:.3},{:.3},{:.3}", eye.x, eye.y, eye.z)));
        assert_eq!(
            game.replay.player.as_ref().unwrap().replay_time(),
            start + 0.375
        );
        game.note_open = false;
        let ridge = game.last_snapshot.clone();
        book.begin_note(&mut game, size, Some((&ridge, 0.25)));
        let line = book
            .note
            .take()
            .unwrap()
            .line("test", "unbundled", "previous.csv", "");
        assert!(line.contains("run=none tick=none"), "{line}");
        assert!(line.contains("music_s=0.250 "), "{line}");
        assert!(line.contains("replay_s=0.375 "), "{line}");
        assert!(line.contains(&format!("camera={mode} ")), "{line}");
        game.note_open = false;
        controls.key_event(KeyF, false);
        controls.poll_frame(0.016, Default::default());
    }
    book.shutdown();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn first_ski_frame_must_not_link_the_previous_run() {
    let (root, mut game, mut book) = trial("first-run");
    let runs = root.join("runs");
    fs::create_dir_all(&runs).unwrap();
    fs::write(runs.join("run-100000.csv"), "unrelated").unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let mut log = crate::runlog::RunLog::new(runs.clone());
    // The UI starts skiing one frame before the recorder sees the new start.
    book.watch(&game, false);
    book.watch_run(&game, &log);
    assert_eq!(log.recording(game.ride.start().0), None);
    game.step_frame(
        0.02,
        InputFrame::default(),
        Default::default(),
        MenuActions::default(),
    );
    log.frame(&game, |_| glam::DVec3::ZERO);
    let stamp = log.recording(game.ride.start().0).unwrap();
    assert!(runs.join(format!("run-{stamp}.csv")).is_file());
    // A concurrent writer cannot change which file this note belongs to.
    fs::write(runs.join(format!("run-{}.csv", stamp + 1)), "other").unwrap();
    book.watch_run(&game, &log);
    book.watch_run(&game, &log);
    drop(log);
    game.apply_command(UiCommand::DropTestHill);
    let no_file = crate::runlog::RunLog::new(runs);
    book.watch_run(&game, &no_file);
    book.shutdown();
    let log = fs::read_dir(root.join("sessions"))
        .unwrap()
        .flatten()
        .map(|f| fs::read_to_string(f.path()).unwrap())
        .collect::<String>();
    fs::remove_dir_all(root).unwrap();
    let links: Vec<_> = log.lines().filter(|l| l.contains(" run file=")).collect();
    assert_eq!(links.len(), 2, "{log}");
    assert!(
        links[0].contains(&format!("run file=run-{stamp}.csv ")),
        "{log}"
    );
    assert!(links[1].contains("run file=none "), "{log}");
}

#[test]
fn tape_feedback_cannot_claim_the_live_run() {
    let (root, mut game, mut book) = trial("tape-note");
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording().unwrap();
    game.step_frame(
        0.05,
        InputFrame::default(),
        Default::default(),
        MenuActions::default(),
    );
    let mut runs = crate::runlog::RunLog::new(root.join("runs"));
    runs.frame(&game, |_| glam::DVec3::ZERO);
    let stamp = runs.recording(game.ride.start().0).unwrap();
    book.watch_run(&game, &runs);

    let tape = game.ride.stop_recording().unwrap();
    game.start_playback(tape).unwrap();
    game.step_frame(
        0.01,
        InputFrame::default(),
        Default::default(),
        MenuActions::default(),
    );
    assert!(game.ride.is_playing_back());
    runs.frame(&game, |_| glam::DVec3::ZERO);
    book.watch_run(&game, &runs);
    game.settings.controls.ski_controls = crate::settings::SkiControls::Advanced;
    book.begin_note(&mut game, [1280, 720], None);
    game.settings.controls.ski_controls = crate::settings::SkiControls::Classic;
    book.save_note(false);
    book.shutdown();
    drop(runs);
    let text = fs::read_to_string(root.join("notes.log")).unwrap();
    let linked = root.join(format!("marks/runs/run-{stamp}.csv")).exists();
    fs::remove_dir_all(root).unwrap();
    assert!(text.contains("run=none tick=none") && !linked, "{text}");
    assert!(text.contains("ski_controls=Advanced"), "{text}");
    assert!(text.contains("commit="), "{text}");
}

#[test]
fn notes_keep_the_actual_layout_and_only_reference_available_runs() {
    use crate::settings::SkiControls;
    let (root, mut game, mut book) = trial("note-sources");
    game.apply_command(UiCommand::DropTestHill);
    let runs = root.join("runs");
    fs::create_dir_all(&runs).unwrap();
    fs::write(runs.join("run-7.csv"), "tick,frame_ms\n2,8\n").unwrap();
    // Force a retention failure while the source file is still available.
    fs::write(runs.join("run-9.csv"), "tick,frame_ms\n2,8\n").unwrap();
    fs::create_dir_all(root.join("marks/runs/run-9.csv")).unwrap();
    for (stamp, layout) in [
        (7, SkiControls::Advanced),
        (7, SkiControls::Classic),
        (8, SkiControls::Advanced),
        (9, SkiControls::Classic),
    ] {
        book.sink.send(Msg::Run(0, Some(stamp), String::new()));
        game.settings.controls.ski_controls = layout;
        book.begin_note(&mut game, [1280, 720], None);
        game.settings.controls.ski_controls = SkiControls::Classic;
        book.save_note(false);
        game.note_open = false;
    }
    book.shutdown();
    let text = fs::read_to_string(root.join("notes.log")).unwrap();
    let linked = root.join("marks/runs/run-7.csv").is_file();
    let session = fs::read_dir(root.join("sessions"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let session = fs::read_to_string(session.path()).unwrap();
    fs::remove_dir_all(root).unwrap();
    let commit = session
        .lines()
        .next()
        .unwrap()
        .split_ascii_whitespace()
        .find(|s| s.starts_with("commit="))
        .unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(session.contains("error source=run_missing"));
    assert_eq!(session.matches("error source=run_link").count(), 1);
    assert!(
        linked && lines[..2].iter().all(|l| l.contains("run=run-7.csv ")),
        "{text}"
    );
    assert!(lines[2].contains("run=none "), "{text}");
    assert!(lines[3].contains("run=run-9.csv "), "{text}");
    for (line, layout) in lines
        .iter()
        .zip(["Advanced", "Classic", "Advanced", "Classic"])
    {
        assert!(line.contains(commit) && session.contains(line), "{line}");
        assert!(line.contains(&format!("ski_controls={layout} ")), "{line}");
        assert!(
            line.contains(&format!("version={} ", crate::version::release())),
            "{line}"
        );
    }
}

#[test]
fn stopping_a_tape_while_paused_does_not_reuse_the_prior_run() {
    check_tape_exit(true);
}

#[test]
fn finishing_a_tape_does_not_link_the_tail_of_the_recording() {
    check_tape_exit(false);
}

fn check_tape_exit(paused: bool) {
    let (root, mut game, mut book) = trial(if paused { "tape-stop" } else { "tape-end" });
    let mut runs = crate::runlog::RunLog::new(root.join("runs"));
    game.apply_command(UiCommand::DropTestHill);
    game.start_recording().unwrap();
    let step = |game: &mut GameSession, dt, pause| {
        game.step_frame(
            dt,
            InputFrame::default(),
            Default::default(),
            MenuActions {
                pause,
                ..Default::default()
            },
        );
    };
    let frame = |book: &mut Logbook, runs: &mut crate::runlog::RunLog, game: &GameSession| {
        runs.frame(game, |_| glam::DVec3::ZERO);
        book.watch_run(game, runs);
    };
    step(&mut game, 0.05, false);
    if paused {
        frame(&mut book, &mut runs, &game);
        assert!(runs.recording(game.ride.start().0).is_some());
    }
    let tape = game.ride.stop_recording().unwrap();
    game.start_playback(tape).unwrap();
    step(&mut game, 0.04, false);
    assert!(game.ride.is_playing_back());
    frame(&mut book, &mut runs, &game);
    step(&mut game, 0.01, paused);
    runs.frame(&game, |_| glam::DVec3::ZERO);
    if paused {
        assert_eq!(game.screen, Screen::Pause);
        // Stop Play is applied by the tuning panel before watch_run.
        game.end_input_session();
    } else {
        // The tape ended in this frame. Its last ten ticks cannot start a new run.
        assert_eq!(game.last_snapshot.tick, 50);
        assert!(runs.recording(game.ride.start().0).is_none());
    }
    assert!(!game.ride.is_playing_back());
    book.watch_run(&game, &runs);
    assert_eq!(book.recording, (game.ride.start().0, None));
    let mark = |book: &mut Logbook, game: &mut GameSession| {
        book.begin_note(game, [1280, 720], None);
        book.save_note(false);
        game.note_open = false;
    };
    mark(&mut book, &mut game);
    game.apply_command(UiCommand::RestartRun);
    step(&mut game, 0.01, false);
    frame(&mut book, &mut runs, &game);
    mark(&mut book, &mut game);
    book.sink.flush();
    // Isolate the next recording even if the clock has not advanced a millisecond.
    drop(runs);
    if paused {
        fs::rename(root.join("runs"), root.join("previous")).unwrap();
    } else {
        assert!(!root.join("runs").exists());
    }
    let mut runs = crate::runlog::RunLog::new(root.join("runs"));
    // Record starts at the tape position. Keeping that private through the
    // recording protects the tape tail even when the previous CSV is gone.
    game.start_recording().unwrap();
    step(&mut game, 0.02, false);
    frame(&mut book, &mut runs, &game);
    assert!(game.ride.is_recording());
    assert!(game.ride.began_with_playback());
    assert!(runs.recording(game.ride.start().0).is_none());
    mark(&mut book, &mut game);
    game.end_input_session();
    game.apply_command(UiCommand::DropTestHill);
    assert!(!game.ride.began_with_playback());
    step(&mut game, 0.02, false);
    frame(&mut book, &mut runs, &game);
    let stamp = runs.recording(game.ride.start().0).unwrap();
    mark(&mut book, &mut game);
    book.shutdown();
    drop(runs);
    let notes = fs::read_to_string(root.join("notes.log")).unwrap();
    fs::remove_dir_all(root).unwrap();
    let lines: Vec<_> = notes.lines().collect();
    assert_eq!(lines.len(), 4);
    for line in &lines[..3] {
        assert!(line.contains("run=none tick=none"), "{line}");
    }
    assert!(
        lines[3].contains(&format!("run=run-{stamp}.csv tick=20 ")),
        "{}",
        lines[3]
    );
}

#[test]
fn lobby_feedback_cannot_take_a_hex_digit_or_a_pad_press_from_the_keypad() {
    use crate::game::lobby::{Action, HAS_INTERNET};
    let (root, mut game, mut book) = trial("lobby-feedback");
    let mut controls = test_controls(Default::default());
    let size = [960, 540];
    game.apply_command(UiCommand::OpenTogether);
    if HAS_INTERNET {
        game.apply_command(UiCommand::Together(Action::InternetJoin));
        controls.key_event(KeyF, true);
        let (_, _, mut actions) = controls.poll_frame(0.016, Default::default());
        assert!(actions.feedback);
        book.input(&mut game, &controls, &mut actions, size, None);
        assert!(!game.note_open && book.note.is_none(), "F opened Feedback");
        game.step_frame(0.016, Default::default(), Default::default(), actions);
        // The same physical key is also delivered to egui as text.
        let ctx = egui::Context::default();
        let mut output = ctx.run_pass(
            egui::RawInput {
                events: vec![
                    egui::Event::Text("F".into()),
                    egui::Event::Text("eDaBcF0123456789".into()),
                ],
                ..Default::default()
            },
            |ctx| {
                crate::ui::screens::draw_screen(
                    ctx,
                    &UiTheme::default(),
                    &mut game,
                    crate::controls::InputDevice::KeyboardMouse,
                    1.,
                );
            },
        );
        output.textures_delta.clear();
        assert_eq!(
            game.lobby.invite_entry.as_deref(),
            Some("fedabcf0123456789")
        );
        controls.key_event(KeyF, false);
        game.apply_command(UiCommand::Back);
    }
    game.apply_command(UiCommand::Together(Action::Address));
    let mut actions = MenuActions {
        feedback: true,
        back: true,
        ..Default::default()
    };
    book.input(&mut game, &controls, &mut actions, size, None);
    assert!(!game.note_open && actions.back);
    game.step_frame(0.016, Default::default(), Default::default(), actions);
    assert!(!game.lobby.entering);
    game.apply_command(UiCommand::Back);
    controls.key_event(KeyF, true);
    let (_, _, mut actions) = controls.poll_frame(0.016, Default::default());
    book.input(&mut game, &controls, &mut actions, size, None);
    assert!(game.note_open && book.note.is_some());

    // A late save failure may restore an earlier draft, but not until
    // the keypad has finished consuming all of the player's text.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let draft = book.note.take().unwrap();
    book.saved.push_back((draft, rx));
    game.note_open = false;
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Address));
    tx.send(false).unwrap();
    book.input(&mut game, &controls, &mut actions, size, None);
    assert!(!game.note_open && book.note.is_none());
    game.apply_command(UiCommand::Back);
    book.input(&mut game, &controls, &mut actions, size, None);
    assert!(game.note_open && book.note.is_some());
    book.shutdown();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn lobby_feedback_scrubs_pasted_codes_and_endpoints_from_note_text() {
    let code = "a2B3CdfF".repeat(4);
    let text = format!("invite=({code}) LAN:192.0.2.77:5555. near ice");
    assert_eq!(format::private_text(&text), "[private] [private] near ice");
}

/// The Quit question and the feedback box, drawn one over the other as in a window.
#[test]
fn feedback_lies_over_quit_and_each_closes_alone() {
    use crate::{controls::InputDevice, game::Confirm, ui::screens::draw_screen};
    use egui::{Event, Key, Rect, Shape, pos2, vec2};
    let (root, mut game, mut book) = trial("over-quit");
    let (ctx, theme) = (egui::Context::default(), UiTheme::default());
    let screen = Rect::from_min_size(pos2(0., 0.), vec2(1280., 720.));
    // Everything painted, bottom to top: the words with their place, and solid cards without.
    let draw = |book: &mut Logbook, game: &mut GameSession, events: Vec<Event>, pad| {
        let mut command = UiCommand::None;
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_pass(raw, |ctx| {
            command = draw_screen(ctx, &theme, game, InputDevice::KeyboardMouse, 1.);
            book.show(ctx, &theme, game, InputDevice::KeyboardMouse, pad, None);
        });
        output.textures_delta.clear();
        game.apply_command(command);
        let mut painted = vec![];
        for shape in output.shapes {
            match shape.shape {
                Shape::Text(t) => painted.push((
                    t.galley.text().to_owned(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                )),
                Shape::Rect(r) if r.fill == theme.panel_solid() && r.rect.width() > 400. => {
                    painted.push((String::new(), r.rect));
                }
                _ => {}
            }
        }
        painted
    };
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    let click = |book: &mut Logbook, game: &mut GameSession, pos| {
        for pressed in [true, false] {
            let button = Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let events = vec![Event::PointerMoved(pos), button];
            draw(book, game, events, Default::default());
        }
    };
    let last = |painted: &[(String, Rect)], word: &str| {
        (painted.iter().rposition(|(t, _)| t == word))
            .unwrap_or_else(|| panic!("{word} is not drawn: {painted:?}"))
    };
    let size = [1280, 720];
    let title = Confirm::Quit.prompt(&game).0;
    for round in 0..4 {
        game.confirm = Some(Confirm::Quit);
        for _ in 0..3 {
            draw(&mut book, &mut game, vec![], Default::default());
        }
        book.begin_note(&mut game, size, None);
        for _ in 0..3 {
            draw(&mut book, &mut game, vec![], Default::default());
        }
        let typed = vec![Event::Text("hi".into())];
        draw(&mut book, &mut game, typed, Default::default());
        let painted = draw(&mut book, &mut game, vec![], Default::default());
        let card = last(&painted, "");
        assert!(
            last(&painted, title) < card && card < last(&painted, "Feedback"),
            "round {round}: the card of the feedback box does not cover Quit: {painted:?}"
        );
        assert!(card < last(&painted, "hi"));
        // The buttons of Quit end lower than the box and do not hear a click there.
        for x in (400..900).step_by(50) {
            click(&mut book, &mut game, pos2(x as f32, 430.));
        }
        assert!(game.note_open && game.confirm.is_some());
        match round {
            0 => drop(draw(
                &mut book,
                &mut game,
                vec![key(Key::Escape)],
                Default::default(),
            )),
            1 => drop(draw(
                &mut book,
                &mut game,
                vec![key(Key::Enter)],
                Default::default(),
            )),
            2 => {
                let back = MenuActions {
                    back: true,
                    ..Default::default()
                };
                drop(draw(&mut book, &mut game, vec![], back));
            }
            _ => {
                let at = painted[last(&painted, "Save")].1.center();
                click(&mut book, &mut game, at);
            }
        }
        assert!(!game.note_open && !game.quit_requested, "round {round}");
        assert_eq!(game.confirm, Some(Confirm::Quit), "round {round}");
        // The question still answers, to the mouse and to the keys.
        draw(&mut book, &mut game, vec![], Default::default());
        let painted = draw(&mut book, &mut game, vec![], Default::default());
        if round % 2 == 0 {
            // The bar at the foot of the screen says it once more.
            let button = (painted.iter().skip(last(&painted, title)))
                .find(|(t, _)| t == "Cancel")
                .unwrap();
            click(&mut book, &mut game, button.1.center());
        } else {
            let back = MenuActions {
                back: true,
                ..Default::default()
            };
            game.step_frame(0.02, InputFrame::default(), Default::default(), back);
        }
        assert_eq!(
            (game.confirm, game.quit_requested),
            (None, false),
            "round {round}"
        );
    }
    // The other way round: the box takes every key, so Quit cannot open behind it.
    book.begin_note(&mut game, size, None);
    let mut actions = MenuActions {
        confirm: true,
        back: true,
        ..Default::default()
    };
    let mut controls = test_controls(Default::default());
    controls.key_event(Enter, true);
    book.input(&mut game, &controls, &mut actions, size, None);
    assert_eq!(actions, MenuActions::default());
    drop(book);
    fs::remove_dir_all(root).unwrap();
}
