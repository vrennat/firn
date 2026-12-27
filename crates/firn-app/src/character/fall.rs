//! What the ragdoll does not carry: the poles, which swing from their straps.
use glam::DVec3;

/// How a pole swings from the hand during a fall.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strap {
    tip: DVec3,
    velocity: DVec3,
    hand: DVec3,
}

/// Longest step, s. A pole swings round in a third of a second.
const STEP: f64 = 1. / 240.;
/// Drag against the air the hand moves in, 1/s, and grip of the snow on the tip.
const AIR: f64 = 2.5;
const SNOW: f64 = 9.;
/// Room it keeps to the middle of the chest, m.
const CHEST: f64 = 0.27;

impl Strap {
    /// The pole as it is held until the fall.
    pub fn hold(&mut self, hand: DVec3, way: DVec3, length: f64, velocity: DVec3) {
        *self = Self {
            tip: hand + way * length,
            velocity,
            hand,
        };
    }

    /// Leave the basket in its print through the push. The grip can
    /// slide a few centimetres in the glove, just as in an edge change.
    pub fn brace(
        &self,
        grip: DVec3,
        length: f64,
        ground: &dyn Fn(f64, f64) -> f64,
        load: f64,
    ) -> (DVec3, f64) {
        let tip = self.tip.with_y(ground(self.tip.x, self.tip.z));
        let to_tip = tip - grip;
        let slide = (to_tip.length() - length).clamp(-0.045, 0.035);
        (to_tip.normalize_or(DVec3::NEG_Y), slide * load)
    }

    /// Lets it swing for `dt` seconds while the hand goes to `hand`. Returns the way
    /// from the hand to the tip.
    pub fn swing(
        &mut self,
        hand: DVec3,
        length: f64,
        chest: DVec3,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) -> DVec3 {
        let steps = (dt / STEP).ceil().clamp(1., 32.);
        let h = dt / steps;
        let pull = (hand - self.hand) / dt.max(1e-6);
        // A camera cut or a jump back in a replay is no swing.
        if pull.length() > 80. || !self.tip.is_finite() {
            let way = (self.tip - self.hand).normalize_or(DVec3::NEG_Y);
            self.hold(hand, way, length, DVec3::ZERO);
            return way;
        }
        for _ in 0..steps as usize {
            let before = (self.tip - self.hand).normalize_or(DVec3::NEG_Y);
            self.hand += pull * h;
            self.velocity.y -= 9.81 * h;
            self.velocity += (pull - self.velocity) * (AIR * h).min(1.);
            let old = self.tip;
            let mut tip = old + self.velocity * h;
            for _ in 0..3 {
                let floor = ground(tip.x, tip.z);
                if tip.y < floor {
                    tip.y = floor;
                    let slip = (tip - old).with_y(0.);
                    tip -= slip * (SNOW * h).min(1.);
                }
                // Out of the way of the body.
                let line = tip - self.hand;
                let t = ((chest - self.hand).dot(line) / line.length_squared().max(1e-6))
                    .clamp(0.15, 1.);
                let off = self.hand + line * t - chest;
                if off.length() < CHEST {
                    tip += off.normalize_or(DVec3::Y) * ((CHEST - off.length()) / t);
                }
                let line = (tip - self.hand).normalize_or(DVec3::NEG_Y);
                tip = self.hand + line * length;
            }
            // A trapped grip can sit inside the chest proxy. Repeated
            // corrections near that pivot must not launch the basket.
            let way = (tip - self.hand).normalize_or(before);
            tip = self.hand + super::plant::sweep(before, way, 15. * h) * length;
            self.velocity = ((tip - old) / h).clamp_length_max(60.);
            self.tip = tip;
        }
        self.hand = hand;
        (self.tip - hand).normalize_or(DVec3::NEG_Y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_basket_holds_when_a_braced_glove_moves_up_the_handle() {
        let mut strap = Strap::default();
        let axis = DVec3::new(0., -0.6, -0.8);
        strap.hold(-axis * 1.2, axis, 1.2, DVec3::ZERO);
        let hand = -axis * 1.23;
        let (dir, slide) = strap.brace(hand, 1.2, &|_, _| 0., 1.);
        assert!((hand + dir * (1.2 + slide)).length() < 1e-8);
    }

    #[test]
    fn a_pole_comes_to_lie_on_the_snow() {
        let mut strap = Strap::default();
        let hand = |t: f64| DVec3::new(0., 0.4 + 0.5 * (-t).exp(), 12. * (1. - (-t).exp()));
        strap.hold(hand(0.), DVec3::new(0., -0.6, -0.8), 1.15, DVec3::Z * 12.);
        let mut way = DVec3::ZERO;
        for i in 1..240 {
            let at = hand(f64::from(i) / 60.);
            way = strap.swing(at, 1.15, at + DVec3::X, &|_, _| 0., 1. / 60.);
            assert!((way.length() - 1.).abs() < 1e-9);
            assert!((at + way * 1.15).y > -0.03, "tip under the snow");
        }
        let end = hand(4.) + way * 1.15;
        assert!(end.y.abs() < 0.006, "it misses the snow at {end}");
    }
}
