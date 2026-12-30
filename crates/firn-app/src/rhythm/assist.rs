//! Steering and stance share their axes with spins and flips. Keep a
//! carve over a lip from turning into a trick without a fresh push.
use super::Slope;
use crate::ride::Ride;
use firn_sim::{
    grind::Mode,
    input::{Buttons, InputFrame},
};

#[derive(Default)]
pub(super) struct Assist {
    approach: [f64; 2],
}

impl Assist {
    pub fn guide(&mut self, _hill: &Slope, ride: &Ride, request: InputFrame) -> InputFrame {
        // Use the same contact as the trick solver. The public takeoff
        // event waits for 120 ms of air to rule out a bouncing ski.
        let air = ride.sim().is_some_and(|sim| {
            let skier = &sim.skier;
            skier.control.flight.air > 0.
                && skier.grind.mode != Mode::On
                && !skier.grind.touching()
                && skier.skis.iter().all(|ski| ski.report.load <= 20.)
        });
        self.controls(air, request)
    }

    fn controls(&mut self, air: bool, mut hand: InputFrame) -> InputFrame {
        let axes = [hand.steer(), hand.stance()];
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
}
