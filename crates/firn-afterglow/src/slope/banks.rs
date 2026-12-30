//! A curved bowl with hips that roll into a bypass on either side.
//! Evaluate the same height and two first derivatives for skis and rendering.
use super::{Bends, Chart, Flight, Knot, LEAD, PACE, SurfacePoint, sample};

const STEP: f64 = 96.;

pub(super) struct Banks {
    walls: Vec<[f64; 2]>,
}

impl Banks {
    pub fn new(chart: &Chart, length: f64, arc: Bends) -> Self {
        let walls = (0..=(length / STEP).ceil() as usize + 1)
            .map(|i| {
                let z = STEP * i as f64;
                let energy = chart.light(z / PACE - LEAD);
                let rise = 3.7 + 1.9 * f64::from(energy.section);
                // More snow on the outside of the bend.
                let shoulder = (z * arc.frequency).cos() * 1.1;
                [rise + shoulder, rise - shoulder]
            })
            .collect();
        Self { walls }
    }

    pub fn apply(&self, arc: Bends, x: f64, z: f64, p: &mut SurfacePoint) {
        let across = x - arc.x(z);
        let dist = across.abs();
        if dist <= 10. {
            return;
        }
        let side = usize::from(across > 0.);
        let row = z / STEP;
        let i = (row.floor() as usize).min(self.walls.len() - 2);
        let (along, dz) = ramp(row - i as f64);
        let a = self.walls[i][side];
        let b = self.walls[i + 1][side];
        let rise = a + (b - a) * along;
        let (wall, slope) = ramp((dist - 10.) / 18.);
        let dx = rise * slope * across.signum() / 18.;
        p.height += rise * wall;
        p.dhdx += dx;
        p.dhdz += (b - a) * dz * wall / STEP - dx * arc.tangent(z);
    }
}

impl Flight {
    pub(super) fn new(start: Knot, lip: Knot, catch: Knot, out: Knot, size: f64, i: usize) -> Self {
        // The main hip is about two ski lengths higher than the shoulder.
        // The connecting line runs out at exactly the same height and grade.
        let shoulder = Knot {
            z: lip.z - 12.,
            y: lip.y - 4.2 - 2.8 * size,
            grade: -0.045,
        };
        Self {
            lip: lip.z,
            catch: catch.z,
            size,
            center: if i.is_multiple_of(2) { 5.5 } else { -3. },
            bypass: [start, shoulder, out],
        }
    }

    pub fn kicker(&self, x: f64) -> f64 {
        1. - self.shoulder(x).0
    }

    fn shoulder(&self, x: f64) -> (f64, f64) {
        let across = x - self.center;
        let width = 20. + 6. * self.size;
        let (mix, d) = ramp((across.abs() - 10. - 2. * self.size) / width);
        (mix, d * across.signum() / width)
    }

    pub(super) fn blend(&self, x: f64, z: f64, point: &mut SurfacePoint) {
        let (mix, dx) = self.shoulder(x);
        if mix == 0. || z < self.bypass[0].z {
            return;
        }
        let path = sample(&self.bypass, z);
        let height = path.y - point.height;
        point.height += mix * height;
        point.dhdx += dx * height;
        point.dhdz += mix * (path.grade - point.dhdz);
    }
}

// Quintic smoothstep gives continuous curvature at both joins.
fn ramp(t: f64) -> (f64, f64) {
    let v = t.clamp(0., 1.);
    (
        v * v * v * (10. + v * (-15. + 6. * v)),
        30. * v * v * (1. - v) * (1. - v),
    )
}
