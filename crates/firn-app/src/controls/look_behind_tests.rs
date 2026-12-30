use super::{tests::test_controls, *};
use crate::{
    camera::Mode,
    game::{GameSession, Screen, UiCommand},
    settings::CameraPreset,
};
use glam::DVec3;

const DT: f64 = 1. / 60.;

fn ski() -> GameSession {
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.apply_command(UiCommand::DropTestHill);
    g.take_camera_cut();
    g
}

fn step(c: &mut Controls, g: &mut GameSession, pad: PadSnapshot) -> MenuActions {
    let pad = c.select_pad(&[(0, pad)]);
    let options = InputOptions {
        riding: g.wants_active_haptics(),
        framing: g.photo.is_some(),
        aloft: g.aloft(),
        ..Default::default()
    };
    let (input, look, actions) = c.frame_with_pad(pad, DT, options);
    g.step_frame(DT, input, look, actions);
    actions
}

#[test]
fn clicking_does_not_change_turns_pop_grabs_or_manual_look() {
    for layout in [
        SkiControls::Classic,
        SkiControls::TriggerTurns,
        SkiControls::TwoFeet,
    ] {
        let mut held = test_controls(HashSet::new());
        let mut plain = test_controls(HashSet::new());
        for (aloft, ry, lb) in [
            (false, -1., false),
            (false, 1., false),
            (true, 0.6, false),
            (true, 0.6, true),
        ] {
            let options = InputOptions {
                layout,
                riding: true,
                aloft,
                ..Default::default()
            };
            let sample = |c: &mut Controls, right_click| {
                let p = c.select_pad(&[(
                    0,
                    PadSnapshot {
                        lx: 0.8,
                        ly: 0.4,
                        rx: -0.6,
                        ry,
                        rt: 0.6,
                        lb,
                        right_click,
                        ..Default::default()
                    },
                )]);
                let (input, look, _) = c.frame_with_pad(p, DT, options);
                (input, look)
            };
            assert_eq!(sample(&mut held, true), sample(&mut plain, false));
        }
    }
}

#[test]
fn every_lens_cuts_both_ways_and_resumes_the_moving_camera() {
    let (mut g, mut reference) = (ski(), ski());
    let mut controls = test_controls(HashSet::new());
    for preset in CameraPreset::ALL {
        let mode = Mode::from_preset(preset);
        for game in [&mut g, &mut reference] {
            game.camera.set_mode(mode);
        }
        for (held, cut) in [(true, true), (true, false), (true, false), (false, true)] {
            let pad = PadSnapshot {
                right_click: held,
                ..Default::default()
            };
            step(&mut controls, &mut g, pad);
            reference.step_frame(
                DT,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
            assert_eq!(g.take_camera_cut(), cut);
            assert_eq!(g.last_snapshot, reference.last_snapshot);
            assert_eq!(g.camera.mode, mode);
            let view = g.view();
            let forward = reference.view();
            assert_eq!(view.direction, g.last_view.direction);
            assert_eq!(view.fov, forward.fov);
            assert_eq!(view.shot, forward.shot);
            if held {
                let at = g.last_snapshot.com;
                let travel = g.last_snapshot.pelvis.forward().with_y(0.).normalize();
                assert!(view.direction.dot(travel) < -0.8, "{preset:?}");
                assert!(view.eye.y > g.ride.hill.height(view.eye.x, view.eye.z));
                assert_eq!(view.roll, 0.);
                let (u, v) = view
                    .project_uv(at - travel * 8. + DVec3::Y * 1.4, 16. / 9.)
                    .unwrap();
                assert!((0.1..0.9).contains(&u) && (0.1..0.9).contains(&v));
                assert!(view.project_uv(at + travel * 8., 16. / 9.).is_none());
            } else {
                assert_eq!(view.eye, forward.eye);
                assert_eq!(view.direction, forward.direction);
                assert_eq!(view.roll, forward.roll);
            }
        }
    }
}

#[test]
fn held_click_cannot_leak_through_pause_map_photo_or_replay() {
    let mut g = ski();
    let mut c = test_controls(HashSet::new());
    let idle = PadSnapshot::default();
    let held = PadSnapshot {
        right_click: true,
        ..idle
    };
    let forward = g.last_view.direction;
    for command in [
        UiCommand::Pause,
        UiCommand::EnterMountainMap,
        UiCommand::EnterReplay,
    ] {
        for _ in 0..30 {
            step(&mut c, &mut g, idle);
        }
        step(&mut c, &mut g, held);
        assert!(g.last_view.direction.dot(forward) < -0.6);
        g.apply_command(command);
        assert_ne!(g.screen, Screen::Skiing);
        let actions = step(&mut c, &mut g, held);
        assert!(!actions.map_start && !g.playback.exporting());
        if g.screen == Screen::Pause {
            c.key_event(KeyV, true);
            step(&mut c, &mut g, held);
            c.key_event(KeyV, false);
            assert!(g.photo.is_some());
            assert!(g.view().direction.dot(forward) > 0.7);
            g.apply_command(UiCommand::Back);
        }
        g.apply_command(UiCommand::Back);
        assert_eq!(g.screen, Screen::Skiing);
        assert!(g.view().direction.dot(forward) > 0.7);
        step(&mut c, &mut g, held);
        assert!(g.view().direction.dot(forward) > 0.7);
    }
    g.apply_command(UiCommand::EnterReplay);
    step(&mut c, &mut g, idle);
    assert!(step(&mut c, &mut g, held).map_start);
    assert!(g.playback.exporting());
}

#[test]
fn keyboard_hold_and_scout_are_separate() {
    let mut g = ski();
    let mut c = test_controls(HashSet::new());
    let idle = PadSnapshot::default();
    let forward = g.last_view.direction;
    for down in [true, true, false] {
        c.key_event(KeyB, down);
        step(&mut c, &mut g, idle);
        assert_eq!(g.last_view.direction.dot(forward) < 0., down);
    }
    g.camera.snap_scout_to(g.last_snapshot.com, DVec3::X);
    let actions = step(
        &mut c,
        &mut g,
        PadSnapshot {
            right_click: true,
            ..idle
        },
    );
    assert!(!actions.look_behind && !actions.look_behind_held);
    assert!(g.view().direction.dot(DVec3::X) > 0.9);
}
