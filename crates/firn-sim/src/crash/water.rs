//! Falling into water. Every part of the body floats and drags for itself, so the
//! skier is stopped, goes under, comes up and lies on the water. How long that lasts
//! is a matter of the clock alone: a body that still bobs is carried ashore too.
use super::*;
use crate::terrain::Terrain;

/// Water no deeper than this is a puddle to slide through, m.
pub(crate) const WADE: f64 = 0.12;

/// How water takes a body. Every part is slowed alike for its mass, so that the
/// water does not pull at the joints.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterTuning {
    /// Share of the speed lost for every metre, 1/m: along the surface, and down.
    pub drag: [f64; 2],
    /// The same for every second, 1/s. Brings a floating body to rest.
    pub still: f64,
    /// The same on the way up, 1/s. The lift that carries the trunk high would
    /// otherwise throw it out of the water.
    pub rise: f64,
    /// Loss of spin, 1/s.
    pub turn: f64,
    /// Lift of a part that is under, as a share of its weight: the trunk and the
    /// head, the limbs, and the skis. Nobody can look into the water, so the
    /// trunk has to lie almost wholly on it to be seen.
    pub lift: [f64; 3],
    /// Nobody goes much deeper than this, m.
    pub deepest: f64,
    /// Seconds in the water until the skier is ashore, and the least if they ask.
    pub ashore: [f64; 2],
}

impl Default for WaterTuning {
    fn default() -> Self {
        Self {
            drag: [0.65, 1.3],
            still: 1.1,
            rise: 30.,
            turn: 2.5,
            lift: [7., 4., 2.],
            deepest: 2.2,
            ashore: [2.5, 1.0],
        }
    }
}

impl Ragdoll {
    /// Seconds since the body came into the water.
    pub fn in_water(&self) -> Option<f64> {
        self.wet.map(|(since, _)| self.elapsed - since)
    }

    /// Seconds until the skier stands on the shore.
    pub(crate) fn left_in_water(&self) -> Option<f64> {
        let [alone, asked] = self.tune.water.ashore;
        let least = if self.asked { asked } else { alone };
        self.in_water().map(|t| (least - t).max(0.))
    }

    /// The basin to leave, once the skier has been in it for long enough.
    pub(crate) fn ashore(&self) -> Option<u8> {
        let [alone, asked] = self.tune.water.ashore;
        let (since, basin) = self.wet?;
        let least = if self.asked { asked } else { alone };
        (self.elapsed - since >= least).then_some(basin)
    }

    /// Lift and drag of the water for one step. Calls `event` as the body goes in.
    pub(super) fn float(
        &mut self,
        terrain: &dyn Terrain,
        h: f64,
        event: &mut impl FnMut(SimEvent),
    ) {
        let t = self.tune.water;
        // A fall that ends in the shallows ends in the water too, sitting up or not.
        // Nobody can stand up and ski on from there.
        if self.wet.is_none() {
            let Some(pool) = self.bodies[..SKI]
                .iter()
                .zip(self.tune.radii)
                .find_map(|(b, r)| {
                    let at = b.com();
                    let pool = terrain.water(at.x, at.z)?;
                    (pool.depth > WADE && at.y - r < pool.level).then_some(pool)
                })
            else {
                return;
            };
            self.wet = Some((self.elapsed, pool.basin));
            let w = self.whole();
            let spine = self.bodies[2].pose.q * DVec3::Y;
            event(SimEvent::WaterEntry {
                position: w.com.with_y(pool.level),
                velocity: w.velocity,
                depth: pool.depth,
                flat: (1. - spine.y * spine.y).clamp(0., 1.),
            });
        }
        for i in self.order {
            let b = &mut self.bodies[i];
            let at = b.com();
            let Some(pool) = terrain.water(at.x, at.z) else {
                continue;
            };
            let r = self.tune.radii.get(i).copied().unwrap_or(0.05);
            let under = ((pool.level - at.y + r) / (2. * r)).clamp(0., 1.);
            if under == 0. {
                continue;
            }
            let share = match i {
                0..=3 | PACK => t.lift[0],
                SKI.. => t.lift[2],
                _ => t.lift[1],
            };
            let depth = pool.level - at.y;
            let deep = (depth - 0.5 * t.deepest).max(0.) / t.deepest;
            let lift = G * under * (share + 6. * deep);
            b.velocity.y += lift * h;
            let speed = b.velocity.length();
            // A part that just lies on the water is already nearly as wide there as one
            // that is under, and the width is what holds it back along the surface.
            let wide = crate::math::sqrt(under);
            let slow = |wet: f64, drag: f64| 1. + h * wet * (drag * speed + t.still);
            let along = slow(wide, t.drag[0]);
            let [up, down] = t.drag.map(|drag| slow(under, drag));
            b.velocity = DVec3::new(
                b.velocity.x / along,
                b.velocity.y
                    / if b.velocity.y < 0. {
                        down
                    } else {
                        up + h * under * t.rise
                    },
                b.velocity.z / along,
            );
            b.spin /= 1. + h * wide * t.turn;
            self.work += (b.mass * lift * b.velocity.y * h).max(0.);
        }
    }
}
