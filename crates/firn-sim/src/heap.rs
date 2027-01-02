//! A heap of loose snow to dive into. It is no ground: skis and bodies go into it and
//! it slows them down. Its height adds to the snow below, so it may lie on any slope.
use crate::math::{atan2, clamp, fmax, fmin, hypot, sin, smoothstep};
use crate::ski::Body;
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// Half the length along the way in and half the width, m.
const HALF: [f64; 2] = [5., 6.];
/// How much a limb is slowed: for each m/s of speed, 1/m, and always, 1/s.
const LIMB: [f64; 2] = [0.3, 6.];
/// The same for somebody on their feet: m/s² at a walk, and how it grows with the
/// square of the speed, 1/m.
const FEET: [f64; 2] = [12., 0.08];
/// Faster than this the skis dig in and the skier goes over, m/s.
const TRIPS: f64 = 12.5;
/// How much of the legs has to be in the snow for that.
const KNEES: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heap {
    /// The middle, and the unit way in. In plan.
    pub at: DVec2,
    pub way: DVec2,
}

impl Heap {
    /// The height of its middle over the snow, m.
    pub const HIGH: f64 = 2.6;
    /// No part of it lies further out, m.
    pub const REACH: f64 = 7.;

    /// The heap behind a finish at `arch`, which is left along `way`. Whoever is through
    /// has 20 m before the snow begins.
    pub fn behind(arch: DVec2, way: DVec2) -> Self {
        Self {
            at: arch + way * (20. + HALF[0]),
            way,
        }
    }

    /// How thick it lies on the snow here, m.
    pub fn depth(&self, x: f64, z: f64) -> f64 {
        let d = DVec2::new(x, z) - self.at;
        if d.length_squared() > Self::REACH * Self::REACH {
            return 0.;
        }
        let along = d.dot(self.way) / HALF[0];
        let across = d.perp_dot(self.way) / HALF[1];
        let turn = atan2(across, along);
        // Nobody tips out a round heap.
        let edge = 1. + 0.07 * sin(3. * turn + 1.) + 0.04 * sin(5. * turn + 2.);
        Self::HIGH * smoothstep(1., 0.5, hypot(along, across) / edge)
    }

    /// Slows one limb in the heap for `h` seconds. `ground` is the snow below it.
    pub(crate) fn plough(&self, b: &mut Body, r: f64, ground: f64, h: f64) {
        let at = b.com();
        let top = ground + self.depth(at.x, at.z);
        let under = clamp((top - at.y + r) / (2. * r), 0., 1.);
        if under == 0. || top <= ground {
            return;
        }
        let slow = 1. + h * under * (LIMB[0] * b.velocity.length() + LIMB[1]);
        b.velocity /= slow;
        b.spin /= slow;
    }

    /// What the heap does in `h` seconds to somebody on their feet at `feet`: the change
    /// of velocity, and whether they go over.
    pub(crate) fn wade(&self, feet: DVec3, ground: f64, v: DVec3, h: f64) -> (DVec3, bool) {
        let top = ground + self.depth(feet.x, feet.z);
        let legs = clamp((top - fmax(feet.y, ground)) / 1.6, 0., 1.);
        let speed = v.length();
        if legs == 0. || speed < 1e-6 {
            return (DVec3::ZERO, false);
        }
        let holds = FEET[0] * fmin(speed / 0.2, 1.);
        let loss = fmin(h * legs * (holds + FEET[1] * speed * speed), speed);
        (-v * (loss / speed), legs > KNEES && speed > TRIPS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_ends_smoothly_within_its_reach() {
        let heap = Heap {
            at: DVec2::new(30., -20.),
            way: DVec2::new(0.6, 0.8),
        };
        assert!((heap.depth(30., -20.) - Heap::HIGH).abs() < 1e-9);
        for i in 0..360 {
            let out = DVec2::from_angle(f64::from(i).to_radians());
            let on = |r: f64| {
                let p = heap.at + out * r;
                heap.depth(p.x, p.y)
            };
            assert_eq!(on(Heap::REACH - 0.01), 0., "{i}");
            for k in 0..140 {
                let r = f64::from(k) * 0.05;
                assert!((on(r) - on(r + 0.05)).abs() < 0.16, "{i} at {r}");
            }
        }
    }
}
