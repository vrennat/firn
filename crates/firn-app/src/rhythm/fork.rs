//! A box shares its musical phrase with a side hit and an open snow line.
//! All three are parts of the same surface. Edge choice is continuous.
use super::slope::Bends;
use firn_sim::{grind::Rail, terrain::SurfacePoint};

pub(super) const LIP_HALF: f64 = 1.8;

#[derive(Clone, Copy)]
pub(super) struct Fork {
    pub lip: f64,
    pub end: f64,
    // Positive to the skier's right.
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
}

// The height and its derivative both join the existing snow smoothly.
fn ramp(t: f64, length: f64) -> (f64, f64) {
    let v = t.clamp(0., 1.);
    (v * v * (3. - 2. * v), 6. * v * (1. - v) / length)
}
