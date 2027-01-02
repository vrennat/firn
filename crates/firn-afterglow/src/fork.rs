//! A box shares its musical phrase with a side hit and an open snow line.
//! All three are parts of the same surface. Edge choice is continuous.
use super::slope::Bends;
use firn_sim::{grind::Rail, terrain::SurfacePoint};

pub const LIP_HALF: f64 = 1.8;
/// How far out from the box the side hit begins to run out, and is gone, m.
pub const SIDE: [f64; 2] = [14., 26.];

/// The snow beside a box: level this far from its middle, gone that far out, its
/// height just under the deck, and how far it runs out past the end, m.
const BANK: [f64; 4] = [1.5, 7.5, 0.32, 6.5];
/// It is at its height this far behind the lip, and rises over this length, m.
/// Later, and a skier who crosses near the front trips on the side of the box.
const NOSE: [f64; 2] = [4., 5.];
/// About as high as the snow of a lip gets, m.
const LIP: f64 = 0.5;

#[derive(Clone, Copy)]
pub struct Fork {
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
        let across = -super::slope::off(x, arc.x(z)) * self.side;
        let (near, dn) = ramp((across - 2.8) / 3.1, 3.1);
        // It runs out before the next valley.
        let (far, df) = ramp((across - SIDE[0]) / (SIDE[1] - SIDE[0]), SIDE[1] - SIDE[0]);
        let (side, ds) = (near * (1. - far), dn * (1. - far) - near * df);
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

impl Fork {
    /// Snow banked up to both edges of the box and past its end, so that a
    /// skier who crosses the valley slides over it and does not trip on its side.
    /// Where the lip already lifts the snow there is that much less of it.
    pub fn bank(&self, arc: Bends, x: f64, z: f64, lip: SurfacePoint, point: &mut SurfacePoint) {
        let [flat, out, high, ends] = BANK;
        let first = self.lip + NOSE[0] - NOSE[1];
        if z <= first || z >= self.end + ends {
            return;
        }
        let across = super::slope::off(x, arc.x(z));
        let (down, slope) = ramp((across.abs() - flat) / (out - flat), out - flat);
        let (from, df) = ramp((z - first) / NOSE[1], NOSE[1]);
        let (to, dt) = ramp((self.end + ends - z) / ends, -ends);
        let height = high * (1. - down) * from * to;
        let dx = -high * slope * across.signum() * from * to;
        let dz = high * (1. - down) * (df * to + from * dt) - arc.tangent(z) * dx;
        let left = 1. - lip.height / LIP;
        point.height += height * left;
        point.dhdx += dx * left - height * lip.dhdx / LIP;
        point.dhdz += dz * left - height * lip.dhdz / LIP;
    }
}

// The height and its derivative both join the existing snow smoothly.
fn ramp(t: f64, length: f64) -> (f64, f64) {
    let v = t.clamp(0., 1.);
    (v * v * (3. - 2. * v), 6. * v * (1. - v) / length)
}
