//! Centre lines shared by the close mesh and hard contacts. Only the
//! upright foot extends through the snow. Leave the gaps between forks open.
use super::*;

pub const PINES: usize = 2;
pub const BIRCHES: usize = 3;
pub const ELBOW: f64 = 0.22;
pub const FORK: DVec3 = DVec3::new(0.004, 0.26, -0.006);

pub struct Pine {
    pub spine: [(DVec3, f64); 7],
    pub arms: [(usize, DVec3, f64); 4],
}

pub fn pine(rng: &mut Pcg32) -> Pine {
    let angle = rng.range(-0.32, 0.32);
    let wind = DVec3::new(cos(angle), 0., sin(angle));
    let side = wind.cross(DVec3::Y);
    let at = |x: f64, y: f64, z: f64| wind * x + DVec3::Y * y + side * z;
    Pine {
        spine: [
            (at(0., -0.12, 0.), 0.037),
            (at(0.003, ELBOW, 0.), 0.031),
            (at(0.12, 0.37, 0.028), 0.027),
            (at(0.075, 0.52, 0.052), 0.023),
            (at(0.238, 0.69, -0.011), 0.018),
            (at(0.30, 0.81, -0.038), 0.014),
            (at(0.26, 0.94, 0.), 0.007),
        ],
        arms: [
            (1, at(-0.12, 0.36, -0.055), 0.135),
            (3, at(-0.075, 0.62, 0.11), 0.205),
            (4, at(0.415, 0.77, 0.082), 0.192),
            (4, at(0.14, 0.835, -0.19), 0.166),
        ],
    }
}

pub fn bend(start: DVec3, crown: DVec3) -> DVec3 {
    start.lerp(crown, 0.64) - DVec3::Y * 0.028
}

pub struct Stem {
    pub out: DVec3,
    pub knee: DVec3,
    pub split: DVec3,
    pub top: DVec3,
}

pub fn birch(rng: &mut Pcg32) -> [Stem; 3] {
    let turn = rng.range(-0.35, 0.35);
    [(0., 0.36, 0.82), (2.85, 0.32, 0.90), (4.64, 0.25, 1.)].map(|(a, spread, high)| {
        let angle = a + turn + rng.range(-0.15, 0.15);
        let dir = DVec3::new(cos(angle), 0., sin(angle));
        let out = dir * (spread * rng.range(0.92, 1.08));
        Stem {
            out,
            knee: out * 0.29 + DVec3::Y * (high - 0.36),
            split: out * 0.58 + DVec3::Y * (high - 0.17) + dir.cross(DVec3::Y) * 0.034,
            top: out * 0.71 + DVec3::Y * high,
        }
    })
}
