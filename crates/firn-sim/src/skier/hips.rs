//! How far a leg can swing at the hip.
//!
//! The muscles of the hip give way when the boot asks for more than they have. On
//! the snow the ground holds the boot. In the air nothing does, so bone and
//! tendon have to stop a leg that was knocked aside before it goes over the head.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::math::{asin, atan2, clamp, fmax, sqrt};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HipTuning {
    /// How far a leg swings in past the other one and out to its own side, rad.
    pub side: [f64; 2],
    /// How far it swings back and to the front, rad.
    pub fore: [f64; 2],
    /// Structure behind the stops, N·m/rad and N·m·s/rad.
    pub stop: [f64; 2],
}

impl Default for HipTuning {
    fn default() -> Self {
        // Every run logged on 24 December stays within -17 to 26 and -37 to 78
        // degrees for 99.9 % of the time on the snow.
        Self {
            side: [-0.5, 0.75],
            fore: [-0.85, 1.75],
            stop: [900.0, 60.0],
        }
    }
}

impl HipTuning {
    /// Turning force on a leg about its hip where it is past a stop, N·m. All in
    /// the frame of the pelvis: `leg` runs from hip to ankle, `speed` is how fast
    /// the ankle moves, and `out` is 1 for the left leg and -1 for the right.
    pub(super) fn hold(&self, leg: DVec3, speed: DVec3, out: f64) -> DVec3 {
        let length = leg.length();
        let down = leg / length;
        let turning = down.cross(speed) / length;
        let side = asin(clamp(out * down.x, -1.0, 1.0));
        let fore = atan2(down.z, -down.y);
        // Straight out to the side a leg points neither forward nor back.
        let flat = sqrt(fmax(1.0 - down.x * down.x, 0.0));
        let outward = down.cross(DVec3::X * out).normalize_or_zero();
        let forward = DVec3::NEG_X;
        outward * self.back(side, turning.dot(outward), self.side)
            + forward * (self.back(fore, turning.dot(forward), self.fore) * flat)
    }

    fn back(&self, at: f64, rate: f64, [least, most]: [f64; 2]) -> f64 {
        let [k, c] = self.stop;
        if at > most {
            -fmax(k * (at - most) + c * rate, 0.0)
        } else if at < least {
            fmax(k * (least - at) - c * rate, 0.0)
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stops_push_a_leg_back_from_every_side() {
        let hips = HipTuning::default();
        for out in [1.0, -1.0] {
            for (leg, astray) in [
                (DVec3::new(0.0, -1.0, 0.3), false),
                (DVec3::new(0.4 * out, -1.0, 0.0), false),
                (DVec3::new(1.5 * out, -1.0, 0.0), true),
                (DVec3::new(-0.8 * out, -1.0, 0.0), true),
                (DVec3::new(0.0, 0.5, 1.0), true),
                (DVec3::new(0.0, -0.5, -1.0), true),
            ] {
                let torque = hips.hold(leg, DVec3::ZERO, out);
                assert_eq!(torque.length() > 1.0, astray, "{leg}");
                // The way the ankle is sent brings it nearer to straight down.
                let sent = torque.cross(leg);
                assert!(
                    !astray || sent.dot(DVec3::NEG_Y + DVec3::Z * 0.4) > 0.0,
                    "{leg}"
                );
            }
        }
    }
}
