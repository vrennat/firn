use super::*;
use crate::game::UiCommand;
use crate::settings::UserSettings;
use firn_sim::{input::InputFrame, skier::Trick};
use glam::DVec2;

/// The checks of `reports/report.ts`, so that a change here shows at once.
fn accepted(text: &str) -> bool {
    let fields = |name: &str| {
        Some(match name {
            "device" => 9,
            "controls" => 3,
            "time" => 8,
            "run" => 6,
            "fall" => 8,
            "trick" => 5,
            "fault" => 2,
            "mark" => 8,
            _ => return None,
        })
    };
    let mut last = 0;
    let lines: Vec<_> = text.lines().collect();
    let count = |name: &str| {
        let is = |l: &&&str| l.split(' ').nth(1) == Some(name);
        lines.iter().filter(is).count()
    };
    text.ends_with('\n')
        && text.len() <= 64 * 1024
        && lines.len() <= 4096
        && count("device") == 1
        && count("time") == 1
        && lines.iter().all(|line| {
            let mut words = line.split(' ');
            let ms: u64 = words.next().unwrap().parse().unwrap();
            let name = words.next().unwrap();
            let values: Vec<_> = words.collect();
            let ordered = ms >= last && ms <= 86_400_000;
            last = ms;
            ordered
                && line.len() <= 192
                && fields(name) == Some(values.len())
                && values.iter().all(|v| {
                    v.parse::<i32>()
                        .is_ok_and(|n| n.to_string() == **v && n > i32::MIN)
                })
        })
}

fn skiing() -> GameSession {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.settings.run.skier_name = "SECRET".into();
    game.apply_command(UiCommand::DropTestHill);
    game
}

fn rows<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let named = |l: &&str| l.split(' ').nth(1) == Some(name);
    text.lines().filter(named).collect()
}

#[test]
fn a_session_becomes_numbers_that_the_receiver_takes() {
    let mut game = skiing();
    let mut stats = Stats::new(Device {
        backend: 1,
        hardware: 1,
        size: [1280, 720],
    });
    let mut ms = 0;
    stats.frame(ms, 0., &game, true, false);
    for i in 0..240 {
        let dt = if i == 100 { 0.06 } else { 0.016 };
        ms += 16;
        game.step_frame(dt, InputFrame::default(), DVec2::ZERO, Default::default());
        if i == 60 {
            let trick = Trick {
                spins: -2,
                flips: 1,
                grab: Some(Grab::Mute),
            };
            let landed = Landed::Clean;
            game.last_snapshot.events = vec![SimEvent::Trick { trick, landed }];
        }
        if i == 90 {
            game.last_snapshot.events = vec![
                SimEvent::Landing { speed: 4. },
                SimEvent::Crash { energy: 1. },
            ];
        }
        stats.frame(ms, dt, &game, true, false);
        // The same tick drawn twice is not a second fall.
        stats.frame(ms, 0., &game, true, false);
        if i == 120 {
            game.apply_command(UiCommand::RestartRun);
        }
    }
    let text = stats.finish(ms);
    assert!(accepted(&text), "{text}");
    assert!(!text.contains("SECRET"));
    assert_eq!(rows(&text, "run").len(), 2, "{text}");
    assert_eq!(rows(&text, "fall").len(), 1, "{text}");
    let trick = rows(&text, "trick");
    assert_eq!(trick.len(), 1, "{text}");
    assert!(trick[0].ends_with("trick 1 1 -360 1 2"), "{text}");
    let time: Vec<_> = rows(&text, "time")[0].split(' ').collect();
    assert_eq!(time[8..], ["1", "1"], "one slow frame: {text}");
    assert!(rows(&text, "device")[0].starts_with("0 device 1 1 "));
}

#[test]
fn a_run_under_way_at_the_yes_is_not_counted() {
    let mut game = skiing();
    let mut stats = Stats::new(Device::default());
    for i in 0..60 {
        game.step_frame(
            0.016,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        if i > 20 {
            stats.frame(i * 16, 0.016, &game, false, false);
        }
        if i == 40 {
            game.apply_command(UiCommand::RestartRun);
        }
    }
    let text = stats.finish(1000);
    assert_eq!(rows(&text, "run").len(), 1, "only the second: {text}");
}

#[test]
fn a_long_session_stays_within_what_the_receiver_takes() {
    let game = skiing();
    let mut stats = Stats::new(Device::default());
    stats.frame(1, 0.016, &game, false, false);
    for i in 0..20_000 {
        stats.fault(i * 10_000, 1, 2);
    }
    let text = stats.finish(u64::MAX);
    assert!(accepted(&text), "{} bytes", text.len());
}

#[test]
fn places_have_numbers_and_never_names() {
    assert_eq!(place(TEST_HILL), -2);
    assert_eq!(place("SECRET"), -1);
    assert_eq!(place(firn_world::HOME), 0);
}
