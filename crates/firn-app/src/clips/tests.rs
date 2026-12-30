use super::*;

#[test]
fn movie_is_full_resolution_and_chroma_aligned() {
    assert_eq!(movie_size([960, 540]), [1920, 1080]);
    assert_eq!(movie_size([3840, 2160]), [1920, 1080]);
    assert_eq!(movie_size([1600, 1000]), [1728, 1080]);
    assert_eq!(movie_size([900, 1440]), [676, 1080]);
    assert_eq!(movie_size([1, 4000]), [2, 1080]);
}

use crate::{
    game::UiCommand,
    replay::{
        ReplayBuffer, ReplayConfig, ReplayPlayer, player::enter_free_orbit, scrub, toggle_pause,
        toggle_slow_motion,
    },
};

#[test]
fn movie_window_is_centered_and_cannot_wrap_across_a_restart() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let mut snapshot = game.last_snapshot.clone();
    let cfg = ReplayConfig::default();
    let mut tape = ReplayBuffer::new(&cfg);
    for i in 0..=12_000 {
        snapshot.time = f64::from(i) * 0.001;
        tape.record(&snapshot, &[], &[]);
    }
    for i in 0..=1_000 {
        snapshot.time = f64::from(i) * 0.001;
        tape.record(&snapshot, &[], &[]);
    }
    let mut p = ReplayPlayer::new(tape.freeze_clip(), &*game.ride.hill, cfg);
    toggle_slow_motion(&mut p);
    toggle_pause(&mut p);
    scrub(&mut p, 7.);
    let (start, count) = p.movie_range(FPS, HIGHLIGHT_SECONDS).unwrap();
    assert_eq!(count, 720);
    assert!((start - 5.2).abs() < 0.02, "{start}");
    scrub(&mut p, 11.95);
    let (start, count) = p.movie_range(FPS, HIGHLIGHT_SECONDS).unwrap();
    assert_eq!(count, 720);
    assert!((start - 8.4).abs() < 0.03, "{start}");
    scrub(&mut p, 12.25);
    let (start, count) = p.movie_range(FPS, HIGHLIGHT_SECONDS).unwrap();
    assert!((start - 12.).abs() < 0.03, "{start}");
    assert!((194..=202).contains(&count), "{count}");
    assert!(p.is_paused());
    assert_eq!(p.replay_time(), 12.25);
}

#[test]
fn full_movie_uses_the_entire_tape_at_one_times_speed_and_stops_at_the_end() {
    use firn_sim::{snapshot::Snapshot, test_hill::TestHill};
    let cfg = ReplayConfig::default();
    let mut tape = ReplayBuffer::for_skiing(&cfg);
    let mut sample = Snapshot::default();
    for i in 0..=6_000 {
        sample.time = f64::from(i) / 120.;
        tape.record(&sample, &[], &[]);
    }
    // The timer resets on the other side of a cut. The movie clock must not.
    for i in 0..=2_400 {
        sample.time = f64::from(i) / 120.;
        tape.record(&sample, &[], &[]);
    }
    let hill = TestHill::default();
    let mut p = ReplayPlayer::new(tape.freeze_through(&sample), &hill, cfg);
    scrub(&mut p, 40.);
    toggle_slow_motion(&mut p);
    let saved = p.clone();
    assert!(std::ptr::eq(saved.clip(), p.clip()));
    let end = p.clip().end_time();
    let (start, count) = p.full_movie_range(FPS).unwrap();
    assert_eq!(start, p.clip().start_time());
    assert_eq!(count, 3_600);
    assert!((end - start - 60.).abs() < 0.009);
    assert_eq!(p.movie_range(FPS, HIGHLIGHT_SECONDS).unwrap().1, 720);

    p.use_full_movie_clock();
    scrub(&mut p, start);
    let frame_dt = 1. / f64::from(FPS);
    let first = p.step(0., &hill).unwrap();
    assert_eq!((first.replay_time, first.playback_speed), (start, 1.));
    let mut crossed_restart = false;
    let mut last = first;
    for index in 1..count {
        let frame = p.step(frame_dt, &hill).unwrap();
        assert!((frame.replay_time - start - index as f64 * frame_dt).abs() < 1e-8);
        assert_eq!(frame.playback_speed, 1.);
        if frame.snapshot.time < last.snapshot.time {
            assert!(frame.cut);
            crossed_restart = true;
        }
        last = frame;
    }
    assert!(crossed_restart);
    assert!((0. ..=frame_dt + 1e-8).contains(&(end - last.replay_time)));
    assert_eq!(p.step(0.1, &hill).unwrap().replay_time, end);
    assert_eq!(saved.replay_time(), 40.);
    assert!(saved.manual_slow_motion());
}

fn jump() -> GameSession {
    use firn_sim::sim::Sim;
    use firn_world::park::stunt::{Robot, Stunt};
    let mut game = GameSession::new_sync(
        crate::settings::UserSettings {
            place: "park".into(),
            weather_index: 0,
            ..Default::default()
        },
        true,
    )
    .unwrap();
    game.drop_in_sync().unwrap();
    let world = game.ride.hill.world().unwrap();
    let (track, index) = world
        .park()
        .unwrap()
        .tracks()
        .iter()
        .find_map(|track| {
            let i = track
                .features()
                .iter()
                .position(|f| f.name == "Extra large table")?;
            Some((track, i))
        })
        .unwrap();
    let mut pilot = Robot::new(
        track,
        index,
        Stunt {
            spin: 1.,
            pop: true,
            pace: 1.,
            push: 0.05,
            until: 0.75,
            ..Default::default()
        },
    );
    let mut sim = Sim::new(world, pilot.spawn(track, index), Default::default());
    let cfg = ReplayConfig::default();
    let mut tape = ReplayBuffer::new(&cfg);
    for _ in 0..5_000 {
        let control = pilot.drive(sim.snapshot());
        sim.step(world, &control);
        tape.record(sim.snapshot(), &[], &[]);
    }
    let mut player = ReplayPlayer::new(tape.freeze_clip(), world, cfg);
    enter_free_orbit(&mut player);
    toggle_slow_motion(&mut player);
    toggle_pause(&mut player);
    scrub(&mut player, 2.4);
    game.replay_player = Some(player);
    game.screen = Screen::Replay;
    game.step_movie(0.);
    game
}

/// Exercise an actual GPU and the system video encoder. Set FIRN_MOVIE_EVIDENCE
/// to a new directory to keep a full 1080p clip for playback inspection.
#[test]
#[ignore = "requires an offscreen graphics device and a native H.264 encoder"]
fn export_jump() {
    use std::{
        fs,
        time::{Duration, Instant},
    };
    let keep = std::env::var_os("FIRN_MOVIE_EVIDENCE").map(PathBuf::from);
    let out = keep.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("firn-clip-test-{}", std::process::id()))
    });
    fs::create_dir(&out).unwrap();
    let mut game = jump();
    let gpu = pollster::block_on(Gpu::new(&wgpu::Instance::default(), None));
    let format = TextureFormat::Bgra8UnormSrgb;
    let mut renderer = Renderer::new(&gpu, format);
    renderer.wear(&game.settings.look);
    let screen = [640, 360];
    let size = if keep.is_some() {
        movie_size(screen)
    } else {
        screen
    };
    let surface = texture(
        &gpu.device,
        "movie test",
        screen[0],
        screen[1],
        1,
        format,
        1,
        TextureUsages::RENDER_ATTACHMENT,
    );
    let target = surface.create_view(&Default::default());
    let pose = |game: &GameSession| {
        let player = game.replay_player.as_ref().unwrap();
        (
            player.replay_time(),
            player.is_paused(),
            player.is_free_orbit(),
            player.manual_slow_motion(),
            game.last_snapshot.time,
            game.last_view.eye,
            game.ride.snapshot().time,
        )
    };
    let before = pose(&game);
    let mut clips = Clips::default();
    for cancel in [true, false] {
        game.apply_command(UiCommand::ReplaySaveClip);
        assert_eq!(game.playback.clip, ClipState::Requested);
        clips
            .start(
                &gpu,
                &mut game,
                format,
                size,
                out.clone(),
                HIGHLIGHT_SECONDS,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(300);
        let mut last: Option<f64> = None;
        let mut frames = 0;
        while let Some(job) = &clips.job {
            assert!(Instant::now() < deadline);
            if job.pending.is_some() {
                let t = game.replay_player.as_ref().unwrap().replay_time();
                if let Some(old) = last {
                    assert!((t - old - 0.005_f64).abs() < 1e-9);
                }
                last = Some(t);
                frames += 1;
                if game.take_camera_cut() {
                    renderer.camera_cut();
                }
                let (d, a) = game.focus();
                renderer.set_dof(d, a);
                let view = game.view();
                let marks = game.take_pending_marks();
                let (clear, spray) = game.take_pending_spray();
                renderer.emit_spray(&gpu, &*game.ride.hill, clear, &spray);
                clips.draw(&gpu, &mut renderer, &target, screen, |r, image, size| {
                    r.draw_with_snow(
                        &gpu,
                        image,
                        size,
                        &mut game.ride,
                        &game.last_snapshot,
                        view,
                        Some(marks),
                        game.replay_tiles.as_mut(),
                    );
                });
            } else {
                std::thread::sleep(Duration::from_millis(1));
            }
            if cancel && frames >= 2 {
                game.apply_command(UiCommand::ReplayCancelClip);
            }
            gpu.device.poll(wgpu::PollType::Poll).unwrap();
            clips.advance(&gpu, &mut game, format, screen);
        }
        assert_eq!(pose(&game), before);
        if cancel {
            assert_eq!(game.playback.clip, ClipState::Idle);
        } else {
            assert!(
                matches!(game.playback.clip, ClipState::Saved(_)),
                "{:?}",
                game.playback.clip
            );
            assert_eq!(frames, 720);
        }
    }
    // A forced screen transition can occur between a request and advance.
    game.playback.clip = ClipState::Requested;
    game.playback.show_clip = true;
    game.screen = Screen::Title;
    clips.advance(&gpu, &mut game, format, screen);
    assert!(!game.playback.exporting());
    assert!(!game.playback.show_clip);
    let entries = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].extension().unwrap(), "mp4");
    assert!(fs::metadata(&entries[0]).unwrap().len() > 1000);
    if keep.is_none() {
        fs::remove_file(&entries[0]).unwrap();
        fs::remove_dir(out).unwrap();
    }
}

/// Exercise the native writer itself past the highlight boundary, without
/// needing a graphics device or a saved replay.
#[cfg(any(windows, target_os = "macos"))]
#[test]
#[ignore = "requires a native encoder and FIRN_TEST_MP4_DIR pointing at a new folder"]
fn encode_full_minute() {
    let folder = PathBuf::from(std::env::var_os("FIRN_TEST_MP4_DIR").unwrap());
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("minute.mp4");
    let mut encoder = Encoder::new(&path, 160, 96, FPS).unwrap();
    let mut rgba = vec![0; 160 * 96 * 4];
    let mut pcm = [0; foley::SAMPLES];
    assert!(encoder.push(&rgba, &[]).is_err());
    // Matching flashes and clicks one second from either end make a
    // constant offset distinguishable from drift in the decoded tracks.
    for frame in 0..60 * FPS {
        let marker = frame == FPS || frame == 59 * FPS;
        rgba.fill(if marker { 255 } else { 0 });
        pcm[..2].fill(if marker { 24_000 } else { 0 });
        encoder
            .push(&rgba, &pcm)
            .unwrap_or_else(|e| panic!("frame {}: {e}", frame + 1));
    }
    assert!(encoder.push(&rgba, &pcm).is_err());
    encoder.finish().unwrap();
    let mp4 = std::fs::read(path).unwrap();
    for track in [b"avc1", b"mp4a"] {
        assert!(mp4.windows(4).any(|bytes| bytes == track));
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn effects_follow_the_movie_clock_and_ignore_the_live_mix() {
    use crate::audio::{DEFAULT_SAMPLE_RATE, Synth};
    use firn_sim::snapshot::{SimEvent, Snapshot};

    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    let cfg = ReplayConfig::default();
    let mut tape = ReplayBuffer::new(&cfg);
    let mut s = Snapshot::default();
    s.velocity.z = 21.;
    for i in 0..=120 {
        s.time = f64::from(i) / 120.;
        s.events.clear();
        if i == 11 {
            s.events.push(SimEvent::Landing { speed: 9. });
        }
        tape.record(&s, &[], &[]);
    }
    let mut player = ReplayPlayer::new(tape.freeze_clip(), &*game.ride.hill, cfg);
    toggle_slow_motion(&mut player);
    toggle_pause(&mut player);
    game.replay_player = Some(player);
    game.screen = Screen::Replay;
    const FRAMES: usize = 30;
    let mut render = |full, omit_landing, volume| {
        game.settings.volumes.master = volume;
        game.playback.clip = if full {
            ClipState::RequestedFull
        } else {
            ClipState::Requested
        };
        let saved = Bookmark::start(&mut game, 0.).unwrap();
        let mut synth = Synth::new(DEFAULT_SAMPLE_RATE, Default::default());
        let mut output = Vec::new();
        for frame in 0..FRAMES {
            if frame > 0 {
                game.step_movie(1. / f64::from(FPS));
            }
            if omit_landing {
                game.last_snapshot.events.clear();
            }
            output.push(Cues::at(&game).render(&mut synth, frame, FRAMES));
        }
        saved.restore(&mut game);
        output
    };
    // The event at 11/120 s crosses frame 6 at 1x and frame 19 at 0.3x.
    for (full, expected) in [(true, 6), (false, 19)] {
        let take = render(full, false, 1.);
        let muted = render(full, false, 0.);
        let wind = render(full, true, 1.);
        assert!(take == muted);
        assert!(wind.iter().flatten().any(|s| s.unsigned_abs() > 100));
        assert_eq!(
            take.iter().zip(&wind).position(|(a, b)| a != b),
            Some(expected)
        );
        assert_eq!(take.len() * foley::SAMPLES, 48_000);
        assert_eq!(&take[0][..2], &[0, 0]);
        assert_eq!(&take[FRAMES - 1][foley::SAMPLES - 2..], &[0, 0]);
    }
}
