//! Device test stays muted. It supplies its own short clicks and never
//! opens the player's settings or playlist.
use super::*;
use crate::rhythm::{Rhythm, decode::open};
use crate::settings::TEST_HILL;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use winit::keyboard::KeyCode;

fn wave(out: &Path, silent: bool) -> PathBuf {
    let Song { rate, mut frames } = Run::Carve.clicks();
    if silent {
        frames.fill([0; 2]);
    }
    let file = out.join(if silent { "silence.wav" } else { "accents.wav" });
    let bytes = frames.len() as u32 * 4;
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(bytes + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(b"\x04\0\x10\0data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    for [l, r] in frames {
        wav.extend_from_slice(&l.to_le_bytes());
        wav.extend_from_slice(&r.to_le_bytes());
    }
    use std::io::Write;
    std::fs::File::create_new(&file)
        .unwrap()
        .write_all(&wav)
        .unwrap();
    file
}

fn wait_loading(r: &mut Rhythm, g: &mut GameSession) {
    let until = Instant::now() + Duration::from_secs(8);
    while r.loading.is_some() {
        assert!(Instant::now() < until, "import timed out");
        std::thread::sleep(Duration::from_millis(10));
        r.frame(g, true, true);
    }
}

#[test]
#[ignore = "requires a default audio output and an empty test folder"]
fn installed_ridge_waits_for_drop_in() {
    use crate::{controls::MenuActions, game::Screen, rhythm::Soundtrack};
    let out = PathBuf::from(std::env::var_os("FIRN_RHYTHM_OUT").expect("set FIRN_RHYTHM_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let out = out.join("installed");
    std::fs::create_dir(&out).unwrap();
    #[cfg(unix)]
    let out = out.canonicalize().unwrap();
    let clicks = wave(&out, false);
    for slot in ["01", "02"] {
        std::fs::copy(&clicks, out.join(format!("{slot}.wav"))).unwrap();
        std::fs::write(
            out.join(format!("{slot}.txt")),
            format!("Test {slot}\nFixture"),
        )
        .unwrap();
    }
    let mut g = GameSession::new_sync(UserSettings::default(), false).unwrap();
    g.settings.volumes.master = 0.;
    let music = Soundtrack::new(out);
    let start = Instant::now();
    while !music.available() || music.choices().iter().any(Option::is_none) {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut r = Rhythm {
        soundtrack: Some(music),
        ..Default::default()
    };
    for slot in 1..=2 {
        let pick = MenuActions {
            outfit_prev: slot == 1,
            outfit_next: slot == 2,
            ..Default::default()
        };
        r.picker_input(&mut g, pick);
        wait_loading(&mut r, &mut g);
        assert_eq!(g.screen, Screen::Title);
        assert!(r.stage.is_some() && !r.listening && !r.starting());
        assert_eq!(r.installed, Some(slot));
        assert_eq!(r.song.as_ref().unwrap().1.time().unwrap(), -LEAD);
        if slot == 1 {
            r.picker_input(&mut g, pick);
            assert!(r.song.is_none() && r.installed.is_none());
        }
    }
    g.drop_in_sync().unwrap();
    assert!(r.stage(&g).is_some());
    r.key(&mut g, KeyCode::KeyJ);
    assert!(r.stage(&g).is_none() && r.installed.is_none());
}

#[test]
#[ignore = "requires a default audio output, ffmpeg, and an empty test folder"]
fn local_drop() {
    let out = PathBuf::from(std::env::var_os("FIRN_RHYTHM_OUT").expect("set FIRN_RHYTHM_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let clicks = wave(&out, false);
    let silence = wave(&out, true);
    let mp3 = out.join("accents.mp3");
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-n", "-i"])
        .arg(&clicks)
        .args(["-c:a", "libmp3lame", "-b:a", "192k"])
        .arg(&mp3)
        .status()
        .unwrap();
    assert!(status.success());
    for input in [&clicks, &mp3] {
        let song = open(input).unwrap();
        let chart = Chart::read(&song);
        let expected = Run::Carve.ticks();
        assert_eq!(chart.accents.len(), expected.len());
        let offsets: Vec<_> = expected
            .iter()
            .zip(&chart.accents)
            .map(|(t, a)| ((a.at + LEAD - t) * 1000.).round() as i64)
            .collect();
        println!("offsets in ms {offsets:?}");
        assert!(offsets.iter().all(|&n| n.abs() <= 40));
    }

    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    settings.volumes.master = 0.;
    let mut g = GameSession::new_sync(settings, false).unwrap();
    let mut r = Rhythm::default();
    r.file(&mut g, mp3);
    wait_loading(&mut r, &mut g);
    assert!(r.stage.is_some(), "a drop on the title builds a ridge");
    let check_g_ignored = |r: &mut Rhythm, g: &mut GameSession| {
        let banner = g.status_banner.clone();
        let reduced = g.settings.reduced_motion;
        r.key(g, KeyCode::KeyG);
        assert_eq!(g.status_banner, banner);
        assert_eq!(g.settings.reduced_motion, reduced);
        assert!(r.song.is_some());
    };
    check_g_ignored(&mut r, &mut g);
    let clock = |r: &Rhythm| r.song.as_ref().expect("output stream").1.time().unwrap();
    std::thread::sleep(Duration::from_millis(160));
    assert_eq!(clock(&r), -LEAD);
    g.drop_in_sync().unwrap();
    let original = (
        g.ride.ground(),
        g.ride.frame(),
        g.last_snapshot.tick,
        g.last_snapshot.com,
        g.ride.pin(),
    );
    let advance = |r: &mut Rhythm, g: &mut GameSession, duration| {
        let until = Instant::now() + Duration::from_millis(duration);
        while Instant::now() < until {
            let taking_over = r.drive(g, InputFrame::default(), false, 0.012);
            assert_eq!(taking_over, g.screen == crate::game::Screen::Skiing);
            r.frame(g, true, true);
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    advance(&mut r, &mut g, 2050);
    let start = clock(&r);
    println!("muted stream after 2.05s {start:.3}");
    assert!(start > 0.02 && start < 0.68);
    assert!(r.stage(&g).unwrap().snap.com.z > 50.);
    check_g_ignored(&mut r, &mut g);
    g.focus_lost();
    advance(&mut r, &mut g, 260);
    let paused = clock(&r);
    let at = r.stage(&g).unwrap().snap.tick;
    advance(&mut r, &mut g, 215);
    assert_eq!(clock(&r), paused);
    assert_eq!(r.stage(&g).unwrap().snap.tick, at);
    r.file(&mut g, silence);
    wait_loading(&mut r, &mut g);
    assert_eq!(clock(&r), paused);
    assert!(g.status_banner.as_ref().unwrap().0.contains("silent"));
    g.settings.reduced_motion = true;
    check_g_ignored(&mut r, &mut g);
    g.settings.reduced_motion = false;
    check_g_ignored(&mut r, &mut g);
    g.apply_command(crate::game::UiCommand::Resume);
    advance(&mut r, &mut g, 230);
    assert!(clock(&r) > paused + 0.05);
    assert!(r.stage(&g).unwrap().snap.tick > at);
    assert!(r.drive(&mut g, InputFrame::default(), true, 0.012));
    assert_eq!(g.screen, crate::game::Screen::Pause);
    g.apply_command(crate::game::UiCommand::Resume);
    assert_eq!(
        original,
        (
            g.ride.ground(),
            g.ride.frame(),
            g.last_snapshot.tick,
            g.last_snapshot.com,
            g.ride.pin()
        )
    );
    r.key(&mut g, KeyCode::KeyJ);
    assert!(r.song.is_none() && r.stage.is_none());
    assert!(!r.drive(&mut g, InputFrame::default(), false, 0.012));
    r.file(&mut g, clicks.clone());
    r.key(&mut g, KeyCode::KeyJ);
    wait_loading(&mut r, &mut g);
    assert!(r.song.is_none());
    r.file(&mut g, clicks.clone());
    wait_loading(&mut r, &mut g);
    assert!(
        r.song.is_some() && r.stage.is_none(),
        "a drop while skiing uses the existing hill"
    );
    check_g_ignored(&mut r, &mut g);
    r.frame(&mut g, true, false);
    assert!(r.song.is_none(), "joining another skier");
    r.file(&mut g, clicks.clone());
    assert!(r.loading.is_some());
    g.apply_command(crate::game::UiCommand::QuitToTitle);
    wait_loading(&mut r, &mut g);
    assert!(r.song.is_none(), "quit while importing");

    r.start(&mut g, clicks.clone());
    r.key(&mut g, KeyCode::KeyJ);
    wait_loading(&mut r, &mut g);
    assert!(!r.starting() && r.stage.is_none());
    assert_eq!(g.screen, crate::game::Screen::Title);

    r.start(&mut g, clicks);
    assert!(r.starting());
    wait_loading(&mut r, &mut g);
    assert!(r.song.is_some() && !r.starting());
    assert!(r.stage(&g).is_some(), "direct start enters the ridge");
    let start = Instant::now();
    while r.song.is_some() {
        assert!(start.elapsed().as_secs() < 16);
        r.frame(&mut g, true, true);
        std::thread::sleep(Duration::from_millis(12));
    }
    assert!(start.elapsed().as_secs_f64() >= 10.9);
    assert_eq!(g.screen, crate::game::Screen::Skiing);
    assert!(g.status_banner.as_ref().unwrap().0.contains("Best chain"));
}

#[test]
fn the_photo_camera_can_take_over_the_paused_ridge() {
    use crate::game::{UiCommand, photo};
    let mut game = session();
    let song = Run::Carve.clicks();
    let (stage, _) = crate::rhythm::Stage::course(
        Chart::read(&song),
        song.frames.len() as f64 / f64::from(song.rate),
    );
    let rhythm = Rhythm {
        stage: Some(Box::new(stage)),
        ..Rhythm::default()
    };
    assert!(rhythm.stage(&game).is_some());
    game.apply_command(UiCommand::Pause);
    assert!(rhythm.stage(&game).is_some());
    game.apply_command(UiCommand::Photo(photo::Command::Open));
    assert!(game.photo.is_some());
    assert!(
        rhythm.stage(&game).is_none(),
        "The paused ridge still covers the photo camera"
    );
}

#[test]
fn a_ridge_built_while_paused_starts_with_the_skier_in_view() {
    let song = Run::Carve.clicks();
    let (stage, _) = crate::rhythm::Stage::course(
        Chart::read(&song),
        song.frames.len() as f64 / f64::from(song.rate),
    );
    let to_rider = stage.snap.com - stage.view.eye;
    assert!(
        to_rider.length() < 30.,
        "skier is {:.2} m from camera",
        to_rider.length()
    );
    assert!(to_rider.normalize().dot(stage.view.direction) > 0.9);
}
