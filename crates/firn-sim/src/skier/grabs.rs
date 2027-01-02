//! Grabs. A bumper picks the hand, the stick picks the reach. Keys can ask for a pose directly.
//!
//! The simulated skier has no arms. What it does have goes along for real: the legs
//! fold and the chest and hips bend until a hand can be there, which also makes a turn
//! faster. A skier who still holds on at the snow lands folded up and without any help
//! for the balance. The arm itself is drawn, to the ski as it is.

use serde::{Deserialize, Serialize};

use crate::input::Buttons;
use crate::math::{clamp, fabs, fmax};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrabHand {
    Left,
    Right,
}

impl GrabHand {
    fn pick(self, side: f64, body: f64, threshold: f64) -> Grab {
        if fmax(fabs(side), fabs(body)) < threshold {
            return Grab::Safety;
        }
        if fabs(body) >= fabs(side) {
            if body > 0. {
                Grab::TruckDriver
            } else {
                Grab::Tail
            }
        } else if (side > 0.) == (self == Self::Left) {
            Grab::Mute
        } else {
            Grab::Safety
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grab {
    /// A hand on the ski of its own side, by the boot.
    Safety,
    /// A hand across to the opposite ski, with the skis crossed.
    Mute,
    /// A hand behind the back on the tail.
    Tail,
    /// Both hands on the skis ahead of the boots, legs out in front.
    TruckDriver,
}

impl Grab {
    pub fn name(self) -> &'static str {
        match self {
            Self::Safety => "safety",
            Self::Mute => "mute",
            Self::Tail => "tail",
            Self::TruckDriver => "truck driver",
        }
    }

    /// `side` and `body` are the right stick, right and up positive.
    fn asked(side: f64, body: f64) -> Self {
        match (fabs(side) > fabs(body), side > 0.0, body > 0.0) {
            (true, true, _) => Self::Tail,
            (true, false, _) => Self::Mute,
            (_, _, true) => Self::TruckDriver,
            _ => Self::Safety,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrabTuning {
    /// A stick past the first grabs, and back inside the second lets go.
    pub stick: [f64; 2],
    /// None begins with less time to the snow, s.
    pub room: f64,
    /// Held this long it has a name, s.
    pub least: f64,
    /// How quickly the body folds up for it and opens again, 1/s.
    pub quick: f64,
    /// Length of the legs, m, and bend of the chest and hips, rad, for safety, mute,
    /// tail and truck driver.
    pub shape: [[f64; 3]; 4],
    /// Inertia of the chest about its long axis with one arm down there, kg·m².
    pub arms: f64,
    /// Whoever lands with a hand on a ski finds no balance for so long, s.
    pub caught: f64,
    /// What is left of the push of the legs then, and how quickly the body opens on the
    /// snow, 1/s.
    pub legs: f64,
    pub opens: f64,
}

impl Default for GrabTuning {
    fn default() -> Self {
        super::SkierTuning::default().tricks.grab
    }
}

/// The hands in one flight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hands {
    /// The stick was near the middle since the skier left the snow or let go.
    ready: bool,
    pub now: Option<Grab>,
    pub hand: Option<GrabHand>,
    held: f64,
    /// The one held longest so far, and how long, s.
    best: Option<(Grab, f64)>,
    /// How far the body is folded up for it, 0 to 1, and for which.
    pub folded: f64,
    pub shape: Option<Grab>,
}

impl Hands {
    /// A pop rolled straight into a side grab. The stick need not cross
    /// centre on that path, but holding the flick up alone is not a grab.
    pub(super) fn roll(&mut self, t: &GrabTuning, [side, body]: [f64; 2]) {
        if self.now.is_none() && fabs(side) > t.stick[0] && fabs(body) < t.stick[1] {
            self.ready = true;
        }
    }

    /// The grab of this flight so far.
    pub fn done(&self) -> Option<Grab> {
        self.best.map(|(grab, _)| grab)
    }

    /// `air` is the time to come in the air, s, or None on the snow. Gives the grab of a
    /// flight that is over.
    pub fn step(
        &mut self,
        t: &GrabTuning,
        [side, body]: [f64; 2],
        buttons: Buttons,
        air: Option<f64>,
        dt: f64,
    ) -> Option<Grab> {
        let to = f64::from(self.now.is_some() && air.is_some());
        let quick = if air.is_some() { t.quick } else { t.opens };
        self.folded += clamp(to - self.folded, -quick * dt, quick * dt);
        let Some(left) = air else {
            let done = self.done();
            *self = Self {
                folded: self.folded,
                shape: self.shape,
                ..Self::default()
            };
            return done;
        };
        let hand = match (
            buttons.has(Buttons::GRAB_LEFT),
            buttons.has(Buttons::GRAB_RIGHT),
        ) {
            (true, false) => Some(GrabHand::Left),
            (false, true) => Some(GrabHand::Right),
            _ => None,
        };
        let push = fmax(fabs(side), fabs(body));
        let free = buttons.has(Buttons::NO_GRAB);
        if self.hand != hand || free || hand.is_none() && push < t.stick[1] {
            self.ready = true;
            self.hand = None;
            self.now = None;
        }
        if !free && self.ready && left > t.room && (hand.is_some() || push > t.stick[0]) {
            self.ready = false;
            self.hand = hand;
            self.now = Some(hand.map_or_else(
                || Grab::asked(side, body),
                |h| h.pick(side, body, t.stick[0]),
            ));
            self.shape = self.now;
            self.held = 0.;
        }
        if let Some(grab) = self.now {
            self.held += dt;
            if self.held > self.best.map_or(t.least, |(_, held)| held) {
                self.best = Some((grab, self.held));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fly(secs: f64, stick: impl Fn(f64) -> [f64; 2]) -> Option<Grab> {
        let (t, dt) = (GrabTuning::default(), 0.01);
        let mut hands = Hands::default();
        for i in 0..(secs / dt) as usize {
            let time = i as f64 * dt;
            hands.step(&t, stick(time), Buttons::default(), Some(secs - time), dt);
        }
        hands.step(&t, [0.0; 2], Buttons::default(), None, dt)
    }

    #[test]
    fn every_way_of_the_stick_is_a_grab() {
        for (stick, grab) in [
            ([0.0, -1.0], Grab::Safety),
            ([0.0, 1.0], Grab::TruckDriver),
            ([-1.0, 0.3], Grab::Mute),
            ([1.0, -0.3], Grab::Tail),
        ] {
            let done = fly(2.0, |t| if t < 0.3 { [0.0; 2] } else { stick });
            assert_eq!(done, Some(grab));
        }
    }

    #[test]
    fn the_flick_of_the_pop_a_crouch_held_on_and_a_tap_are_none() {
        assert_eq!(fly(2.0, |_| [0.0, 1.0]), None);
        assert_eq!(fly(2.0, |_| [0.0, -1.0]), None);
        let tap = |t: f64| [0.0, if (0.3..0.4).contains(&t) { -1.0 } else { 0.0 }];
        assert_eq!(fly(2.0, tap), None);
    }

    #[test]
    fn bumpers_select_the_grabbing_hand_and_keep_it_through_a_shifty() {
        let tuning = GrabTuning::default();
        for (hand, button, across) in [
            (GrabHand::Left, Buttons::GRAB_LEFT, 1.),
            (GrabHand::Right, Buttons::GRAB_RIGHT, -1.),
        ] {
            let mut hands = Hands::default();
            for (stick, kind) in [
                ([0., 0.], Grab::Safety),
                ([-across, 0.], Grab::Safety),
                ([across, 0.], Grab::Mute),
                ([0., -1.], Grab::Tail),
                ([0., 1.], Grab::TruckDriver),
            ] {
                hands.step(&tuning, stick, button, Some(2.), 0.01);
                assert_eq!((hands.now, hands.hand), (Some(kind), Some(hand)));
                hands.step(&tuning, [across, 0.], button, Some(2.), 0.01);
                assert_eq!(hands.now, Some(kind));
                hands.step(&tuning, stick, Buttons::NO_GRAB, Some(2.), 0.01);
                assert!(hands.now.is_none());
            }
        }
    }
}
