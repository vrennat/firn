//! Continuous lens controls are independent of menu repeats and the chosen
//! ski layout. Only a fresh press of the shutter takes a picture.
use super::{Controls, PadSnapshot};
use winit::keyboard::KeyCode::{
    self, BracketLeft, BracketRight, Enter, KeyB, KeyE, KeyG, KeyH, KeyN, KeyQ, KeyR, KeyV, KeyZ,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PhotoInput {
    pub open: bool,
    pub pad_down: bool,
    pub focus_tools: bool,
    pub spot: bool,
    pub roll: i8,
    pub lens: i8,
    pub next_lens: bool,
    pub grid: bool,
    pub fine: bool,
    pub hide: bool,
    pub reset: bool,
    pub save: bool,
}

impl Controls {
    pub(crate) fn disarm_after_photo(
        &mut self,
        input: firn_sim::input::InputFrame,
        look: glam::DVec2,
    ) {
        self.disarm_after_modal();
        if self.active_pad.is_some() {
            self.photo_held = [
                input.steer() != 0. || input.stance() != 0.,
                look != glam::DVec2::ZERO,
                input.go() > 0.,
                input.slow() > 0.,
            ];
        }
    }

    /// Closing while orbiting must not scrub the replay or move its camera.
    /// Release each control separately so a drifting stick cannot block Back.
    pub(super) fn release_camera_axes(&mut self, pad: &mut PadSnapshot) {
        let [left, right, up, down] = &mut self.photo_held;
        for (held, x, y) in [
            (left, &mut pad.lx, &mut pad.ly),
            (right, &mut pad.rx, &mut pad.ry),
        ] {
            if *held {
                *held = x.hypot(*y) > 0.12;
                (*x, *y) = (0., 0.);
            }
        }
        for (held, trigger) in [(up, &mut pad.rt), (down, &mut pad.lt)] {
            if *held {
                *held = *trigger > 0.05;
                *trigger = 0.;
            }
        }
    }

    pub(super) fn photo_input(
        &self,
        pad: PadSnapshot,
        key: impl Fn(KeyCode) -> bool,
    ) -> PhotoInput {
        let held = |code| self.held_or_tapped(code);
        let old = self.prev_pad;
        let down = pad.dpad_down && !old.dpad_down;
        PhotoInput {
            open: key(KeyV),
            pad_down: down,
            focus_tools: key(KeyN) || pad.left_click && !old.left_click,
            spot: key(KeyB) || pad.right_click && !old.right_click,
            next_lens: key(KeyCode::KeyL) || pad.lb && pad.rb && !(old.lb && old.rb),
            roll: i8::from(held(KeyE) || pad.rb) - i8::from(held(KeyQ) || pad.lb),
            lens: i8::from(held(BracketRight) || pad.dpad_right)
                - i8::from(held(BracketLeft) || pad.dpad_left),
            grid: key(KeyG) || pad.dpad_up && !old.dpad_up,
            fine: key(KeyZ) || down,
            hide: key(KeyH) || pad.west && !old.west,
            reset: key(KeyR) || pad.start && !old.start,
            save: key(Enter) || pad.south && !old.south,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::{tests::test_controls, *};
    use crate::game::{GameSession, Screen, UiCommand};

    #[test]
    fn returning_from_orbit_does_not_scrub_or_move_the_replay() {
        let mut controls = test_controls(HashSet::new());
        let step = |c: &mut Controls, pad| {
            let pad = c.select_pad(&[(0, pad)]);
            c.frame_with_pad(pad, 1. / 60., InputOptions::default())
        };
        let held = PadSnapshot {
            lx: 1.,
            ry: 0.6,
            rt: 0.7,
            ..Default::default()
        };
        let (input, look, _) = step(&mut controls, PadSnapshot { east: true, ..held });
        assert!(input.steer() > 0.8 && input.go() > 0.5 && look.y > 0.4);
        controls.disarm_after_photo(input, look);
        for _ in 0..60 {
            let (input, look, actions) = step(&mut controls, held);
            assert!(!actions.right);
            assert_eq!((input.steer(), input.go(), look.y), (0., 0., 0.));
        }
        step(&mut controls, PadSnapshot { lx: 0., ..held });
        let (input, look, actions) = step(&mut controls, held);
        assert!(actions.right && input.steer() > 0.8);
        assert_eq!((input.go(), look.y), (0., 0.));
        step(&mut controls, Default::default());
        let (input, look, _) = step(&mut controls, held);
        assert!(input.go() > 0.5 && look.y > 0.4);
    }

    #[test]
    fn frame_keys_repeat_like_the_pad_and_ignore_held_orbit_motion() {
        let steps = |keyboard| {
            let mut controls = test_controls(HashSet::new());
            let mut ticks = vec![];
            for i in 0..60 {
                if keyboard && i == 5 {
                    controls.key_event(KeyCode::Period, true);
                }
                let raw = PadSnapshot {
                    lx: 0.9,
                    dpad_right: !keyboard && i >= 5,
                    ..Default::default()
                };
                let pad = controls.select_pad(&[(0, raw)]);
                let (_, _, a) = controls.frame_with_pad(pad, 1. / 60., Default::default());
                if a.frame_step == 1 {
                    ticks.push(i);
                }
            }
            ticks
        };
        let keys = steps(true);
        assert_eq!(keys, steps(false));
        assert!(keys.len() >= 5 && keys[0] == 5 && keys[1] > 20);
    }

    #[test]
    fn keyboard_and_pad_use_the_camera_even_in_advanced() {
        for keyboard in [true, false] {
            let mut c = test_controls(HashSet::new());
            let mut game = GameSession::new_sync(Default::default(), false).unwrap();
            game.apply_command(UiCommand::DropTestHill);
            let mut frame = |g: &mut GameSession, keys: &[KeyCode], pad: PadSnapshot| {
                for k in c.keys.clone() {
                    if !keys.contains(&k) {
                        c.key_event(k, false);
                    }
                }
                if keyboard {
                    for &k in keys {
                        c.key_event(k, true);
                    }
                }
                let pad = if keyboard {
                    PadSnapshot::default()
                } else {
                    c.select_pad(&[(0, pad)])
                };
                let options = InputOptions {
                    layout: SkiControls::Advanced,
                    riding: g.wants_active_haptics(),
                    framing: g.photo.is_some(),
                    ..Default::default()
                };
                let (input, look, a) = c.frame_with_pad(pad, 1. / 60., options);
                g.step_frame(1. / 60., input, look, a);
            };
            let still = PadSnapshot::default();
            for _ in 0..40 {
                frame(&mut game, &[], still);
            }
            frame(
                &mut game,
                &[Escape],
                PadSnapshot {
                    start: true,
                    ..still
                },
            );
            assert_eq!(game.screen, Screen::Pause);
            game.menus.pause_focus = game
                .pause_items()
                .iter()
                .position(|m| matches!(m.command, UiCommand::Photo(_)))
                .unwrap();
            let shutter = PadSnapshot {
                south: true,
                ..still
            };
            for _ in 0..4 {
                frame(&mut game, &[Enter], shutter);
            }
            assert!(!game.photo.as_ref().unwrap().shutter);
            let v = game.view();
            frame(
                &mut game,
                &[KeyW, ArrowRight, Space, KeyQ, BracketLeft],
                PadSnapshot {
                    ly: 0.7,
                    rx: 0.6,
                    rt: 0.8,
                    lb: true,
                    dpad_left: true,
                    ..still
                },
            );
            let after = game.view();
            assert_ne!(after.direction, v.direction);
            assert_ne!(after.eye, v.eye);
            assert!(after.roll < v.roll && after.fov < v.fov);
            assert!(!game.photo.as_ref().unwrap().shutter);
            frame(
                &mut game,
                &[KeyG, KeyZ, KeyO],
                PadSnapshot {
                    dpad_up: true,
                    dpad_down: true,
                    north: true,
                    ..still
                },
            );
            let p = game.photo.as_ref().unwrap();
            assert!(p.fine && p.grid && p.camera.orbit);
            // The same adjustments on the Focus page must leave framing alone.
            let camera = game.view();
            for _ in 0..2 {
                frame(
                    &mut game,
                    &[KeyN],
                    PadSnapshot {
                        left_click: true,
                        ..still
                    },
                );
            }
            assert!(game.view().shot.focus.peaking);
            let adjust = PadSnapshot {
                rb: true,
                dpad_right: true,
                ..still
            };
            for _ in 0..2 {
                frame(&mut game, &[KeyE, BracketRight], adjust);
            }
            let focused = game.view();
            assert_eq!((focused.fov, focused.roll), (camera.fov, camera.roll));
            assert!(focused.shot.focus.distance > camera.shot.focus.distance);
            assert_eq!(focused.shot.focus.aperture, 4.5);
            frame(
                &mut game,
                &[KeyB],
                PadSnapshot {
                    right_click: true,
                    ..still
                },
            );
            assert_eq!(game.photo.as_ref().unwrap().focus.pick, Some([0.5; 2]));
            frame(
                &mut game,
                &[KeyG, KeyO],
                PadSnapshot {
                    dpad_up: true,
                    north: true,
                    ..still
                },
            );
            let p = game.photo.as_ref().unwrap();
            assert!(p.grid && p.camera.orbit && p.focus.pick.is_none());
            assert!(!game.view().shot.focus.peaking);
            assert_eq!(game.view().shot.focus.distance, camera.shot.focus.distance);
            frame(
                &mut game,
                &[KeyH],
                PadSnapshot {
                    west: true,
                    ..still
                },
            );
            frame(&mut game, &[Enter], shutter);
            let p = game.photo.as_mut().unwrap();
            assert!(p.hidden && std::mem::take(&mut p.shutter));
            frame(&mut game, &[Enter], shutter);
            assert!(!game.photo.as_ref().unwrap().shutter);
            assert_eq!(game.view().eye, camera.eye, "shutter changed the plane");
            frame(
                &mut game,
                &[KeyR],
                PadSnapshot {
                    start: true,
                    ..still
                },
            );
            assert_eq!(game.view().eye, v.eye);
            frame(
                &mut game,
                &[Escape],
                PadSnapshot {
                    east: true,
                    ..still
                },
            );
            assert!(game.photo.is_none());
            assert_eq!(game.screen, Screen::Pause);
            game.enter_replay();
            frame(&mut game, &[Enter], shutter);
            frame(
                &mut game,
                &[Period],
                PadSnapshot {
                    dpad_right: true,
                    ..still
                },
            );
            let at = game.last_snapshot.time;
            assert!(at > 0.);
            frame(
                &mut game,
                &[KeyV],
                PadSnapshot {
                    dpad_down: true,
                    ..still
                },
            );
            assert!(game.photo.is_some());
            frame(
                &mut game,
                &[Escape],
                PadSnapshot {
                    east: true,
                    ..still
                },
            );
            assert_eq!(game.screen, Screen::Replay);
            assert!(game.replay.player.as_ref().unwrap().is_paused());
            assert_eq!(game.last_snapshot.time, at);
        }
    }

    #[test]
    fn camera_handoff_right_drag_tracks_distance_at_30_and_120_hz() {
        use crate::game::photo::Command;
        let aim = |frames: usize, orbit: bool| {
            let mut c = test_controls(HashSet::new());
            let mut g = GameSession::new_sync(Default::default(), false).unwrap();
            g.apply_command(UiCommand::DropTestHill);
            g.apply_command(UiCommand::Pause);
            g.apply_command(UiCommand::Photo(Command::Open));
            if orbit {
                g.apply_command(UiCommand::Photo(Command::Orbit));
            }
            let start = g.view().direction;
            let dt = 0.2 / frames as f64;
            for _ in 0..frames {
                c.add_mouse_look(3.6 / frames as f64, 0.);
                let opts = InputOptions {
                    framing: true,
                    ..Default::default()
                };
                let (input, look, a) = c.frame_with_pad(Default::default(), dt, opts);
                g.step_frame(dt, input, look, a);
            }
            start.angle_between(g.view().direction)
        };
        for orbit in [false, true] {
            let slow = aim(6, orbit);
            let fast = aim(24, orbit);
            assert!((slow - fast).abs() < 1e-5, "30 Hz {slow}, 120 Hz {fast}");
            assert!((0.25..1.2).contains(&slow));
        }
    }
}
