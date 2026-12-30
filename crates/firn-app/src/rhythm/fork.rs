//! A box shares its musical phrase with a side hit and an open snow line.
//! All three are parts of the same surface. Edge choice is continuous.
use super::slope::{Bends, PACE};
use firn_sim::{grind::Rail, terrain::SurfacePoint};

pub(super) const LIP_HALF: f64 = 1.8;

#[derive(Clone, Copy)]
pub(super) struct Fork {
    pub lip: f64,
    pub end: f64,
    // Positive to the skier's right, as for the slalom.
    pub side: f64,
}

impl Fork {
    pub fn new(i: usize, rail: &Rail) -> Self {
        Self {
            lip: rail.lip().top.z,
            end: rail.at(rail.length()).p.z,
            side: if i.is_multiple_of(2) { -1. } else { 1. },
        }
    }

    pub fn terrain(&self, arc: Bends, x: f64, z: f64, point: &mut SurfacePoint) {
        let along = z - self.lip;
        if !(-12. ..24.).contains(&along) {
            return;
        }
        let across = (arc.x(z) - x) * self.side;
        let (side, ds) = ramp((across - 2.8) / 3.1, 3.1);
        let (h, dz) = if along <= 8. {
            ramp((along + 12.) / 20., 20.)
        } else {
            ramp((24. - along) / 16., -16.)
        };
        // Differentiate the curved takeoff in world coordinates too.
        let height = 1.45;
        let dx = -height * ds * h * self.side;
        point.height += height * h * side;
        point.dhdx += dx;
        point.dhdz += height * dz * side - arc.tangent(z) * dx;
    }

    // A small updraft only over the crest. Riders on open snow
    // keep contact and those over the rail still use its real lip.
    pub fn lift(&self, z: f64, x: f64) -> f64 {
        let along = z - self.lip;
        let (side, _) = ramp((-x * self.side - 3.6) / 2.3, 2.3);
        10. * side * ((along - 2.) / 2.).clamp(0., 1.) * ((16. - along) / 2.).clamp(0., 1.)
    }

    /// Round the nose with the line the player has chosen. An outside
    /// ski can still carve all the way up the bank, but a fast reversal
    /// cannot catch the vertical side of a box halfway down its length.
    pub fn divide(&self, z: f64, x: f64, vx: f64, speed: f64) -> f64 {
        let ease =
            ((z - self.lip + 21.) / 6.).clamp(0., 1.) * ((self.end + 7. - z) / 5.).clamp(0., 1.);
        let ahead = x + 0.14 * vx;
        // An edge already carrying us out can still clear the lip.
        // Count only outward travel, reserving the last
        // quarter second to round the nose or square up on the box.
        let room = ((self.lip - z) / PACE - 0.25).clamp(0., 0.3);
        let clearance = ahead.abs() + room * (speed * ahead.signum()).clamp(0., 3.);
        let safe = if clearance < LIP_HALF {
            (-x * 6.4).clamp(-8., 8.)
        } else {
            let sign = ahead.signum();
            sign * (speed * sign).max((4.2 - x * sign) * 4.).min(9.)
        };
        speed + (safe - speed) * ease
    }
}

// The height and its derivative both join the existing snow smoothly.
fn ramp(t: f64, length: f64) -> (f64, f64) {
    let v = t.clamp(0., 1.);
    (v * v * (3. - 2. * v), 6. * v * (1. - v) / length)
}
