//! Crouch and pop: legs that were bent throw the skier up when the stick is flicked
//! up. Letting go of a crouch only stands up again.

use serde::{Deserialize, Serialize};

use crate::math::{fmax, fmin};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopTuning {
    /// The least a pop is worth, for a quick tap, and seconds of crouching to a full
    /// one.
    pub least: f64,
    pub fill: f64,
    /// Seconds the legs may push, how hard on top of the weight, g, and how fast the
    /// body leaves its feet after a full crouch, m/s.
    pub push: f64,
    pub strength: f64,
    pub speed: f64,
    /// A stick past the first is a crouch, and back inside the second lets it go.
    pub stick: [f64; 2],
    /// A stick past the first is a flick up. A stick that springs back swings a
    /// little past the middle, and that is none. Seconds after a crouch in which it
    /// still pops, and seconds after the lip in which a crouch still counts.
    ///
    /// Runs from before 24 December have no such numbers. There letting go popped.
    #[serde(default = "no_flick")]
    pub flick: [f64; 3],
}

fn no_flick() -> [f64; 3] {
    [0.0; 3]
}

impl Default for PopTuning {
    fn default() -> Self {
        Self {
            least: 0.55,
            fill: 0.35,
            push: 0.3,
            strength: 3.5,
            speed: 4.4,
            stick: [0.5, 0.3],
            flick: [0.4, 0.25, 0.1],
        }
    }
}

/// What the legs are asked to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Legs {
    /// 0 to 1, and quickly.
    pub extend: f64,
    pub crouch: f64,
    /// Of a pop, 0 when there is none.
    pub pop: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pop {
    /// What a flick now would be worth.
    loaded: f64,
    /// Time left for it after the crouch, and after the snow, s.
    wait: f64,
    late: f64,
    /// Of the pop under way, and seconds left of it.
    worth: f64,
    left: f64,
    /// It began in this tick.
    begun: bool,
    /// The stick is still up from the flick, which asks for nothing more.
    spent: bool,
}

impl Pop {
    /// `body` is the right stick, up positive. A crouch counts only with something to
    /// push against.
    pub fn step(&mut self, t: &PopTuning, body: f64, grounded: bool, dt: f64) -> Legs {
        let [up, soon, late] = t.flick;
        let crouch = fmax(-body, 0.0);
        self.left = fmax(self.left - dt, 0.0);
        self.wait = fmax(self.wait - dt, 0.0);
        self.late = if grounded {
            late
        } else {
            fmax(self.late - dt, 0.0)
        };
        self.begun = false;
        self.spent &= body > 0.5 * up;
        let flicks = up > 0.0;
        if !grounded && self.late == 0.0 {
            self.loaded = 0.0;
        } else if crouch > t.stick[0] {
            if grounded {
                let more = (1.0 - t.least) * dt / t.fill;
                self.loaded = fmin(fmax(self.loaded, t.least) + more, 1.0);
            }
            self.wait = soon;
        } else if self.loaded > 0.0 && (flicks && body > up || !flicks && crouch < t.stick[1]) {
            self.worth = self.loaded;
            self.left = t.push;
            self.loaded = 0.0;
            self.begun = true;
            self.spent = flicks;
        } else if flicks && crouch > t.stick[1] {
            self.wait = soon;
        } else if flicks && self.wait == 0.0 {
            self.loaded = 0.0;
        }
        let popping = if self.left > 0.0 { self.worth } else { 0.0 };
        let tall = if self.spent { 0.0 } else { fmax(body, 0.0) };
        Legs {
            extend: fmax(tall, popping),
            crouch: if popping > 0.0 { 0.0 } else { crouch },
            pop: popping,
        }
    }

    /// The legs began to push in this tick.
    pub fn begun(&self) -> bool {
        self.begun
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: impl Fn(usize) -> f64, grounded: impl Fn(usize) -> bool) -> f64 {
        run_with(&PopTuning::default(), body, grounded)
    }

    /// The hardest push in a second.
    fn run_with(
        t: &PopTuning,
        body: impl Fn(usize) -> f64,
        grounded: impl Fn(usize) -> bool,
    ) -> f64 {
        let mut pop = Pop::default();
        (0..1000)
            .map(|i| pop.step(t, body(i), grounded(i), 1.0e-3).pop)
            .fold(0.0, fmax)
    }

    /// Down for `ms`, `pause` in the middle, and up.
    fn flick(ms: usize, pause: usize) -> impl Fn(usize) -> f64 {
        move |i| match i {
            _ if i < ms => -1.0,
            _ if i < ms + pause => 0.0,
            _ if i < ms + pause + 80 => 1.0,
            _ => 0.0,
        }
    }

    #[test]
    fn a_longer_crouch_pops_higher_and_a_tap_still_pops() {
        let (tap, full) = (run(flick(60, 20), |_| true), run(flick(500, 20), |_| true));
        assert!(tap > 0.5 && tap < 0.75, "{tap}");
        assert!((full - 1.0).abs() < 1e-9, "{full}");
    }

    #[test]
    fn only_a_flick_soon_after_the_crouch_pops() {
        let on = |_| true;
        // Let go, and a stick that swings past the middle by a third.
        assert_eq!(run(|i| if i < 400 { -1.0 } else { 0.0 }, on), 0.0);
        let swing = |i| match i {
            0..400 => -1.0,
            400..430 => 0.35,
            _ => 0.0,
        };
        assert_eq!(run(swing, on), 0.0);
        assert!(run(flick(400, 200), on) > 0.9);
        assert_eq!(run(flick(400, 300), on), 0.0);
        assert_eq!(run(|_| 1.0, on), 0.0, "up alone stands tall");
    }

    #[test]
    fn a_partly_released_stick_can_hold_a_charge_but_cannot_start_one() {
        let t = PopTuning::default();
        let [down, release] = t.stick;
        let between = (down + release) * 0.5;
        let ask = |load: f64, hold: f64, up| {
            run_with(
                &t,
                |i| match i {
                    0..60 => -load,
                    60..500 => -hold, // Longer than the time allowed after release.
                    _ => up,
                },
                |_| true,
            )
        };
        assert!(ask(1.0, between, 1.0) > 0.0);
        assert_eq!(ask(down, between, 1.0), 0.0);
        assert_eq!(ask(1.0, release, 1.0), 0.0);
        assert_eq!(ask(1.0, between, t.flick[0]), 0.0);
    }

    #[test]
    fn a_single_push_takes_precedence_over_crouching_again() {
        let (t, mut pop) = (PopTuning::default(), Pop::default());
        let mut step = |body| {
            let legs = pop.step(&t, body, true, t.push / 2.0);
            (pop.begun(), legs)
        };
        let (begun, loading) = step(-1.0);
        assert!(!begun && loading.crouch > 0.0);
        let (begun, push) = step(1.0);
        assert!(begun && push.pop > 0.0);
        let (begun, pushing) = step(-1.0);
        assert!(!begun && pushing.pop == push.pop && pushing.crouch == 0.0);
        let (begun, back) = step(-1.0);
        assert!(!begun && back.pop == 0.0 && back.crouch > 0.0);
    }

    #[test]
    fn a_crouch_held_does_nothing_and_none_starts_in_the_air() {
        assert_eq!(run(|_| -1.0, |_| true), 0.0);
        assert_eq!(run(flick(300, 20), |_| false), 0.0);
        // Crouched on the snow and flicked just after the lip, and too late.
        assert!(run(flick(300, 20), |i| i < 260) > 0.5);
        assert_eq!(run(flick(300, 20), |i| i < 200), 0.0);
    }

    /// The stick is still up when the skier leaves the snow.
    #[test]
    fn the_flick_itself_stretches_nothing_after_the_pop() {
        let (t, mut pop) = (PopTuning::default(), Pop::default());
        let mut step = |body| pop.step(&t, body, true, 1.0e-3);
        for i in 0..800 {
            step(if i < 400 { -1.0 } else { 1.0 });
        }
        assert_eq!(step(1.0).extend, 0.0);
        assert_eq!(step(t.flick[0]).extend, 0.0);
        let released = t.flick[0] / 2.0;
        assert_eq!(step(released).extend, released);
        step(0.0);
        assert_eq!(step(1.0).extend, 1.0);
    }

    #[test]
    fn old_runs_pop_as_they_did() {
        use serde::de::value::{Error, MapDeserializer};

        // A recorded tuning from before flicks. Rails recognise it by the zero threshold.
        let fields = MapDeserializer::<_, Error>::new([("push", 0.3)].into_iter());
        let old = PopTuning::deserialize(fields).unwrap();
        assert_eq!(old.flick[0], 0.0);
        let let_go = |i| if i < 400 { -1.0 } else { 0.0 };
        assert!(run_with(&old, let_go, |_| true) > 0.9);
        assert_eq!(run_with(&old, let_go, |i| i < 390), 0.0);
        let hold = |i| if i < 400 { -1.0 } else { -old.stick[1] };
        assert_eq!(run_with(&old, hold, |_| true), 0.0);
    }
}
