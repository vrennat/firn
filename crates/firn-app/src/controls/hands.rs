//! The bumpers belong to the hands from the lip through touchdown.
//! A camera tap has to wait briefly to find out which side of the lip it was on.
use super::{InputOptions, PadSnapshot, SkiControls};
use firn_sim::{
    input::Buttons,
    skier::GrabHand,
    snapshot::{SkierMode, Snapshot},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Surface {
    #[default]
    Snow,
    Rail,
    Air,
}

impl Surface {
    pub fn at(s: &Snapshot) -> Self {
        if s.grind.on {
            Self::Rail
        } else if s.mode == SkierMode::Airborne
            || s.mode == SkierMode::Skiing
                && s.grind.stance == 0.
                && s.skis.iter().all(|k| k.load < 1.)
        {
            Self::Air
        } else {
            Self::Snow
        }
    }
}

#[derive(Default)]
struct Bumper {
    down: bool,
    age: f64,
    taken: bool,
    grabbing: bool,
}

#[derive(Default)]
pub(super) struct Hands {
    buttons: [Bumper; 2],
    camera: bool,
}

impl Hands {
    pub fn read(&mut self, pad: &mut PadSnapshot, dt: f64, o: InputOptions) -> (Buttons, bool) {
        const LIP: f64 = 0.15;
        if !o.riding {
            *self = Self::default();
            return (Buttons::default(), false);
        }
        let mut grab = Buttons::default();
        let mut cycle = false;
        for (i, button) in [&mut pad.lb, &mut pad.rb].into_iter().enumerate() {
            let b = &mut self.buttons[i];
            let down = *button;
            let fresh = down && !b.down;
            b.age = if fresh { 0. } else { b.age + dt };
            b.down = down;
            // A moment with both skis light need not become a grab. Only
            // lock out the ground action if the skier took the request.
            let hand = [GrabHand::Left, GrabHand::Right][i];
            b.taken |= b.grabbing && o.grab_hand == Some(hand);
            if o.surface == Surface::Rail && fresh {
                b.taken = true;
            }
            b.grabbing =
                down && o.surface == Surface::Air && (b.grabbing || !b.taken && b.age <= LIP);
            if b.grabbing {
                grab = grab.with([Buttons::GRAB_LEFT, Buttons::GRAB_RIGHT][i]);
            }
            if b.taken || b.grabbing || o.surface == Surface::Rail {
                *button = false;
            }
            if i == 1 && o.layout == SkiControls::Classic {
                *button = false;
                self.camera |= fresh;
                if b.taken || o.surface != Surface::Snow {
                    self.camera = false;
                }
                if self.camera && (!down || b.age > LIP) {
                    cycle = true;
                    self.camera = false;
                }
            }
            if !down {
                *b = Bumper::default();
            }
        }
        (grab, cycle)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::controls::tests::test_controls;
    use std::collections::HashSet;

    #[test]
    fn bumpers_belong_to_one_action_until_release() {
        for layout in [SkiControls::Classic, SkiControls::Advanced] {
            for left in [false, true] {
                let request = if left {
                    Buttons::GRAB_LEFT
                } else {
                    Buttons::GRAB_RIGHT
                };
                for (place, lead, want) in [
                    (Surface::Air, 0., true),
                    (Surface::Snow, 0.14, true),
                    (Surface::Snow, 0.16, false),
                    (Surface::Rail, 0.04, false),
                ] {
                    let mut c = test_controls(HashSet::new());
                    let mut sample = |surface, pressed, elapsed, grab_hand| {
                        let pad = PadSnapshot {
                            lb: left && pressed,
                            rb: !left && pressed,
                            rx: 1.,
                            ..Default::default()
                        };
                        c.live_frame(
                            pad,
                            elapsed,
                            InputOptions {
                                layout,
                                riding: true,
                                aloft: surface == Surface::Air,
                                surface,
                                grab_hand,
                                ..Default::default()
                            },
                        )
                    };
                    if lead != 0. {
                        let (f, look, act) = sample(place, true, 0.01, None);
                        if place == Surface::Rail {
                            assert_eq!(f.slow, 0);
                            assert_eq!(look.x, 0.);
                        }
                        assert!(!act.camera_cycle);
                    }
                    let (f, look, act) = sample(Surface::Air, true, lead, None);
                    assert_eq!(
                        f.buttons.has(request) && !f.buttons.has(Buttons::NO_GRAB),
                        want
                    );
                    assert_eq!(look.x > 0., left && place == Surface::Snow && !want);
                    assert!(!act.camera_cycle);
                    if want {
                        let hand = if left {
                            GrabHand::Left
                        } else {
                            GrabHand::Right
                        };
                        sample(Surface::Air, true, 0.25, Some(hand));
                        let (f, look, act) = sample(Surface::Snow, true, 0.03, None);
                        assert_eq!(f.slow, 0);
                        assert_eq!(look.x, 0.);
                        assert!(!act.camera_cycle);
                    }
                    assert!(!sample(Surface::Snow, false, 0.01, None).2.camera_cycle);
                    let (f, look, _) = sample(Surface::Snow, true, 0.01, None);
                    if left {
                        assert!(look.x > 0.);
                    } else if layout == SkiControls::Advanced {
                        assert_eq!(f.slow(), 1.);
                    } else {
                        assert!(sample(Surface::Snow, false, 0.01, None).2.camera_cycle);
                    }
                    let (free, _, _) = sample(Surface::Air, false, 0.01, None);
                    assert!(free.buttons.has(Buttons::NO_GRAB));
                }
            }
        }
    }

    #[test]
    fn bumpers_survive_a_short_hop_without_a_grab() {
        for layout in [SkiControls::Classic, SkiControls::Advanced] {
            for left in [true, false] {
                for frames in [100, 10] {
                    let mut c = test_controls(HashSet::new());
                    let mut sample = |surface| {
                        c.live_frame(
                            PadSnapshot {
                                lb: left,
                                rb: !left,
                                rx: 1.,
                                ..Default::default()
                            },
                            0.01,
                            InputOptions {
                                layout,
                                riding: true,
                                aloft: surface == Surface::Air,
                                surface,
                                ..Default::default()
                            },
                        )
                    };
                    for _ in 0..frames {
                        sample(Surface::Snow);
                    }
                    for _ in 0..5 {
                        let (f, look, act) = sample(Surface::Air);
                        if frames == 100 {
                            if !left && layout == SkiControls::Advanced {
                                assert_eq!(f.slow(), 1.);
                            }
                            assert_eq!(look.x > 0., left);
                            assert_eq!(
                                f.buttons.has(Buttons::GRAB_LEFT),
                                f.buttons.has(Buttons::GRAB_RIGHT)
                            );
                        }
                        assert!(!act.camera_cycle);
                    }
                    let (f, look, act) = sample(Surface::Snow);
                    assert_eq!(look.x > 0., left);
                    if !left && layout == SkiControls::Advanced {
                        assert_eq!(f.slow(), 1.);
                    }
                    assert!(!act.camera_cycle);
                }
            }
        }
    }
}
