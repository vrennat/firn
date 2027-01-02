//! What the ragdoll does not carry: the poles, which swing from their straps.
use glam::DVec3;

/// How a pole swings from the hand during a fall.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strap {
    tip: DVec3,
    velocity: DVec3,
    hand: DVec3,
    /// The tip was in the snow a step ago.
    dragged: bool,
}

/// Longest step, s. A pole swings round in a third of a second.
const STEP: f64 = 1. / 240.;
/// Drag of the strap and the air on the tip, 1/s, and more for every m/s that it
/// moves past the hand. Snow that catches the tip flips it up. This stops the
/// flip before the pole goes over the hand and round again.
const DRAG: [f64; 2] = [1.5, 0.5];
/// Grip of the snow on the tip, 1/s.
const SNOW: f64 = 9.;
/// How fast a tip comes out of the snow, past the hand, m/s. The snow drags it round
/// behind the skier at any speed but does not throw it: it skips and trails.
const SKIP: f64 = 2.5;
/// Room it keeps to the middle of the chest, m.
const CHEST: f64 = 0.27;

impl Strap {
    /// The pole as it is held until the fall.
    pub fn hold(&mut self, hand: DVec3, way: DVec3, length: f64, velocity: DVec3) {
        *self = Self {
            tip: hand + way * length,
            velocity,
            hand,
            dragged: false,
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
            let past = pull - self.velocity;
            self.velocity += past * ((DRAG[0] + DRAG[1] * past.length()) * h).min(1.);
            let old = self.tip;
            let mut tip = old + self.velocity * h;
            let mut dragged = false;
            for _ in 0..3 {
                let floor = ground(tip.x, tip.z);
                if tip.y < floor {
                    tip.y = floor;
                    dragged = true;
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
            if self.dragged && !dragged {
                self.velocity = pull + (self.velocity - pull).clamp_length_max(SKIP);
            }
            self.dragged = dragged;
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

    #[test]
    fn a_pole_that_catches_the_snow_does_not_go_round_over_the_hand() {
        use std::f64::consts::PI;
        // A fallen skier bounces down a slope with one hand in the air: the
        // steepness, the height of the hand and how fast it bobs.
        for (steep, high, bob) in [(0.7, 0.8, 6.), (1.48, 0.4, 9.)] {
            let ground = |_: f64, z: f64| -steep * z;
            let down = DVec3::new(0., -steep, 1.).normalize();
            let hand = |t: f64| {
                let height = high + 0.45 * f64::sin(bob * t);
                down * (20. * t - 2.5 * t * t)
                    + DVec3::Y * (height * f64::hypot(1., steep))
                    + DVec3::X * (0.1 * f64::sin(9. * t))
            };
            for hz in [30, 60, 120] {
                let dt = 1. / f64::from(hz);
                let mut strap = Strap::default();
                strap.hold(hand(0.), -down, 1.15, down * 20.);
                let (mut last, mut round) = (-down, 0f64);
                for i in 1..hz * 12 / 5 {
                    let at = hand(f64::from(i) * dt);
                    let way = strap.swing(at, 1.15, at - DVec3::X, &ground, dt);
                    round += last.cross(way).x.atan2(last.dot(way));
                    assert!(round.abs() < PI, "{steep}, {hz} Hz: {round} at {i}");
                    last = way;
                }
            }
        }
    }

    /// On a steep face the hill rises behind the skier, and a pole that hangs from a
    /// raised hand reaches it again and again.
    #[test]
    fn a_pole_trails_up_the_hill_behind_a_fast_slide() {
        use std::f64::consts::PI;
        let steep = 1.5;
        let ground = |_: f64, z: f64| -steep * z;
        let down = DVec3::new(0., -steep, 1.).normalize();
        for (speed, high) in [(20., 1.), (34., 1.1), (34., 0.8), (45., 1.15)] {
            let hand = |t: f64| down * (speed * t) + DVec3::Y * (high + 0.05 * f64::sin(5. * t));
            for hz in [30, 60, 120, 240] {
                let dt = 1. / f64::from(hz);
                let mut strap = Strap::default();
                strap.hold(hand(0.), DVec3::NEG_Y, 1.24, down * speed);
                let (mut last, mut round) = (DVec3::NEG_Y, 0_f64);
                for i in 1..hz * 6 {
                    let at = hand(f64::from(i) * dt);
                    let way = strap.swing(at, 1.24, at - DVec3::X, &ground, dt);
                    round += last.cross(way).x.atan2(last.dot(way));
                    assert!(round.abs() < PI, "{speed} m/s, {hz} Hz: {round} at {i}");
                    last = way;
                }
                let tip = hand(6. - dt) + last * 1.24;
                let gap = tip.y - ground(0., tip.z);
                assert!(
                    gap < 0.1 && last.dot(down) < 0.,
                    "{speed} m/s, {hz} Hz: {gap}"
                );
            }
        }
    }
}
