//! How long the legs should be. A pop or a stretch makes them longer. A brake, a tuck
//! or a crouch bends them, and bracing on a skid keeps them bent. On a curved wall
//! `ride` has the last word. `hang` stretches them for a landing on top of this.

use super::slowing::Slowing;
use super::sticks::Asked;
use super::{Sense, ease};
use crate::math::{fmax, lerp};
use crate::skier::Skier;

pub(super) struct Length {
    /// Wanted leg length, m, and how much of it is more than when standing relaxed.
    pub leg: f64,
    pub extension: f64,
    /// How quickly the legs stretch, 0 to 1.
    pub extend: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Reach {
    leg: f64,
}

impl Reach {
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        asked: &Asked,
        slowing: &Slowing,
        dt: f64,
    ) -> Length {
        let extend = asked.legs.extend;
        // Slowing down shortens the legs, which takes weight off the skis and lets
        // them slip or swing. A tuck or a crouch only bends them.
        let down = fmax(slowing.bend, fmax(slowing.tuck, asked.legs.crouch)) * (1.0 - extend);
        let [low, rest, high] = s.tune.leg;
        let wanted = if f.ground() < 0.5 {
            lerp(rest, high, 0.5)
        } else {
            let raised = rest + (high - rest) * extend - (rest - low) * down;
            lerp(raised, low + (rest - low) * 0.32 * extend, slowing.bracing)
        };
        // On a curved wall the legs also work with the bend.
        let (wanted, extend) = match s.ride.legs {
            Some([length, brisk]) => (
                fmax(length, wanted * f64::from(extend > 0.5)),
                fmax(extend, brisk),
            ),
            None => (wanted, extend),
        };
        self.leg += (wanted - self.leg) * ease(dt, 0.05);
        if self.leg < 0.3 {
            self.leg = wanted;
        }
        Length {
            leg: self.leg,
            extension: fmax(self.leg - rest, 0.0),
            extend,
        }
    }
}
