//! Steering and stance share their axes with spins and flips. Keep a
//! carve over a lip from turning into a trick without a fresh push.
use firn_sim::sim::{Sim, TICK};
use firn_sim::{
    grind::Mode,
    input::{Buttons, InputFrame},
};

#[derive(Default)]
pub struct Assist {
    approach: [f64; 2],
    flick: [Flick; 2],
}

// The last bit of ski flex can keep the bases loaded for a few frames
// beyond a visible lip. Carry a short *released* throw over that gap.
#[derive(Default)]
struct Flick {
    pressed: f64,
    direction: f64,
    waiting: f64,
    remaining: f64,
}

impl Flick {
    fn sample(&mut self, air: bool, axis: f64) -> Option<i16> {
        if axis.abs() >= 0.2 {
            self.remaining = 0.;
            self.waiting = 0.;
            if air || axis.abs() < 0.4 {
                self.pressed = 0.;
            } else {
                if axis.signum() != self.direction {
                    self.pressed = 0.;
                }
                self.direction = axis.signum();
                self.pressed += TICK;
            }
        } else if !air {
            self.remaining = 0.;
            if (0.035..0.14).contains(&self.pressed) {
                self.waiting = 0.085;
            }
            self.pressed = 0.;
            self.waiting -= TICK;
        } else {
            if self.waiting > 0. || (0.035..0.14).contains(&self.pressed) {
                self.remaining = 0.115;
            }
            self.pressed = 0.;
            self.waiting = 0.;
            if self.remaining > 0. {
                self.remaining -= TICK;
                return Some((self.direction * f64::from(i16::MAX)) as i16);
            }
        }
        None
    }
}

impl Assist {
    pub fn guide(&mut self, sim: Option<&Sim>, request: InputFrame) -> InputFrame {
        // Use the same contact as the trick solver. The public takeoff
        // event waits for 120 ms of air to rule out a bouncing ski.
        let air = sim.is_some_and(|sim| {
            let skier = &sim.skier;
            skier.control.flight.air > 0.
                && skier.grind.mode != Mode::On
                && !skier.grind.touching()
                && skier.skis.iter().all(|ski| ski.report.load <= 20.)
        });
        // Do not convert a direction change over chatter into a
        // buffered trick. A direct request always reaches the solver.
        if air && sim.is_some_and(|s| s.skier.control.flight.left < 0.55) {
            self.flick = Default::default();
        }
        self.controls(air, request)
    }

    fn controls(&mut self, air: bool, mut hand: InputFrame) -> InputFrame {
        let axes = [hand.steer(), hand.stance()];
        if air && (axes.iter().any(|v| v.abs() >= 0.2) || hand.buttons.has(Buttons::AIR_SPIN)) {
            self.flick = Default::default();
        }
        for (i, axis) in [&mut hand.steer, &mut hand.stance].into_iter().enumerate() {
            if let Some(flick) = self.flick[i].sample(air, axes[i]) {
                *axis = flick;
            }
        }
        if !air {
            self.approach = axes;
            return hand;
        }

        // An independent spin button already distinguishes the two.
        if hand.buttons.has(Buttons::AIR_SPIN) {
            self.approach[0] = 0.;
        }
        for (i, axis) in [&mut hand.steer, &mut hand.stance].into_iter().enumerate() {
            // Let go, reverse, or punch through a light turn. Once free,
            // the player can trim, open and brake until actual contact.
            let held = self.approach[i];
            let push = axes[i];
            if held.abs() < 0.2
                || push * held.signum() < 0.2
                || (held.abs() < 0.6 && push.abs() > 0.8)
            {
                self.approach[i] = 0.;
            } else {
                *axis = 0;
            }
        }
        if hand.steer != 0 {
            hand.buttons = hand.buttons.with(Buttons::AIR_SPIN);
        }
        hand
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_carve_is_not_a_spin_and_new_air_inputs_release_immediately() {
        let mut assist = Assist::default();
        let stick = |x, y| InputFrame::from_axes(x, y, 0., 0., Buttons::default());
        let approach = stick(1., 0.9);
        assist.controls(false, approach);
        assert_eq!(assist.controls(true, approach), InputFrame::default());
        let flip = stick(1., -1.).with_body(0., 1.);
        assert_eq!(
            assist.controls(true, flip),
            stick(0., -1.).with_body(0., 1.)
        );
        let reverse = assist.controls(true, stick(-0.8, 0.));
        assert!(reverse.buttons.has(Buttons::AIR_SPIN));
        assert_eq!(reverse.steer, stick(-0.8, 0.).steer);
        assert_eq!(
            assist.controls(true, InputFrame::default()),
            InputFrame::default()
        );
        assert_eq!(assist.controls(false, approach), approach);
    }

    #[test]
    fn buffered_throws_expire_and_yield_to_a_fresh_axis() {
        let turn = InputFrame::from_axes(0.52, 0., 0., 0., Buttons::default());
        let rest = InputFrame::default();
        for (ticks, wait, buffered) in [
            (25, 0, false),
            (60, 45, true),
            (60, 90, false),
            (180, 0, false),
        ] {
            let mut assist = Assist::default();
            for _ in 0..ticks {
                assert_eq!(assist.controls(false, turn), turn);
            }
            for _ in 0..wait {
                assert_eq!(assist.controls(false, rest), rest);
            }
            assert_eq!(assist.controls(true, rest).steer > 0, buffered);
            let flip = InputFrame::from_axes(0., -0.8, 0., 0., Buttons::default());
            assert_eq!(assist.controls(true, flip), flip);
            assert_eq!(assist.controls(true, rest), rest);
        }
    }
}
