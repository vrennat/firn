//! Continuous lens controls are independent of menu repeats and the chosen
//! ski layout. Only a fresh press of the shutter takes a picture.
use super::{Controls, PadSnapshot};
use winit::keyboard::KeyCode::{
    self, BracketLeft, BracketRight, Enter, KeyE, KeyG, KeyH, KeyQ, KeyR, KeyV, KeyZ,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PhotoInput {
    pub open: bool,
    pub pad_down: bool,
    pub roll: i8,
    pub lens: i8,
    pub grid: bool,
    pub fine: bool,
    pub hide: bool,
    pub reset: bool,
    pub save: bool,
}

impl Controls {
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
    fn keyboard_and_pad_use_the_camera_even_in_two_feet() {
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
                    layout: SkiControls::TwoFeet,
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
            game.pause_focus = game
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
            assert!(game.replay_player.as_ref().unwrap().is_paused());
            assert_eq!(game.last_snapshot.time, at);
        }
    }
}
