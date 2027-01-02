//! A curved bowl with hips that roll into a bypass on either side.
//! Evaluate the same height and two first derivatives for skis and rendering.
use super::{Bends, Chart, Flight, Fork, Knot, SurfacePoint, Timing, Variety, WIDE, off, sample};

const STEP: f64 = 96.;
// Leave the steepest part at 19 m from the bend. Spread the climb
// over a longer run so crossing it does not kick the skis out of a turn.
const FLAT_HALF: f64 = 9.;
const BANK_RUN: f64 = 20.;

pub(super) struct Banks {
    walls: Vec<[f64; 2]>,
    drifts: Vec<Drift>,
}

// Wind rolls the snow into broad crowns with shallow saddles between.
// The skier can carry speed off a high point or carve through a saddle.
struct Drift {
    x: f64,
    z: f64,
    height: f64,
}

impl Drift {
    const HALF: f64 = 34.;
    const SPAN: f64 = 120.;
    // A fast tuck can carry past the downslope of a tall crown.
    const RUNOUT: f64 = 84.;

    fn nearest(&self, x: f64) -> f64 {
        self.x + Self::SPAN * ((x - self.x) / Self::SPAN).round()
    }

    fn apply(&self, x: f64, z: f64, p: &mut SurfacePoint) {
        let q = (z - self.z) / Self::HALF;
        let u = 1. - q * q;
        if u <= 0. {
            return;
        }
        let d = x - self.nearest(x);
        let (fall, slope) = ramp((d.abs() - 7.) / 49.);
        let h = self.height * (1. - 0.88 * fall);
        // Height, grade and curvature match the bed at both ends.
        p.height += h * u * u * u;
        p.dhdx -= self.height * 0.88 * slope * d.signum() / 49. * u * u * u;
        p.dhdz -= 6. * h * q * u * u / Self::HALF;
    }
}

impl Banks {
    pub fn new(
        chart: &Chart,
        length: f64,
        variety: &mut Variety,
        flights: &[Flight],
        forks: &[Fork],
        timing: &Timing,
    ) -> Self {
        let arc = variety.arc;
        let first = (3. * variety.rolls.unit()) as usize;
        let walls = (0..=(length / STEP).ceil() as usize + 1)
            .map(|i| {
                let z = STEP * i as f64;
                let energy = chart.light(timing.time_at(z));
                // Even the loudest section keeps the peak cross-slope
                // grade below 35% (the ramp peaks at 1.875).
                let rise = 2.7 + 0.75 * f64::from(energy.section);
                // More snow on the outside of the bend.
                let shoulder = (z * arc.frequency).cos() * 0.2 * arc.width.signum();
                [rise + shoulder, rise - shoulder]
            })
            .collect();
        let mut drifts = Vec::new();
        let mut after = 110.;
        for beat in chart.beats.windows(3) {
            let z = timing.distance_at(beat[1]);
            if z < after || z + Drift::RUNOUT > length || beat[2] - beat[0] > 2.1 {
                continue;
            }
            let e = chart.light(beat[1]);
            let jump = flights.partition_point(|f| {
                let clearance = if f.size > super::BIG_AIR { 125. } else { 82. };
                f.catch + clearance < z
            });
            let rail = forks.partition_point(|f| f.end + 55. < z);
            // Keep the approach to a box open for an edge change.
            // A rising kicker compresses the landing. Give it only
            // a low roll until a full flight can land on downhill snow.
            let room = flights
                .get(jump)
                .map_or(f64::INFINITY, |f| f.lip - super::RUN_IN - z);
            if e.presence < 0.6
                || e.level < 0.1
                || room < 14.
                || forks.get(rail).is_some_and(|f| f.lip - z < 150.)
            {
                continue;
            }
            let (open, _) = ramp((room - 42.) / 52.);
            drifts.push(Drift {
                x: arc.x(z) + ((first + drifts.len()) % 3) as f64 * Drift::SPAN / 3.,
                z,
                height: variety.rolls.range(1.9, 2.2) + open * (0.6 + 0.5 * f64::from(e.section)),
            });
            after = z + variety.rolls.range(175., 235.);
        }
        Self { walls, drifts }
    }

    fn drift(&self, z: f64) -> Option<&Drift> {
        let i = self.drifts.partition_point(|d| d.z + Drift::RUNOUT < z);
        self.drifts.get(i)
    }

    #[cfg(test)]
    pub fn nearest_crown(&self, z: f64, x: f64) -> f64 {
        self.drift(z).unwrap().nearest(x)
    }

    pub fn crosses_drift(&self, low: f64, high: f64, z: f64) -> bool {
        // Test the crown nearest the middle of the whole approach.
        // Leave the low saddle available for a slalom turn.
        self.drift(z).is_some_and(|d| {
            let x = d.nearest((low + high) * 0.5);
            d.z - z < 22. && (x - x.clamp(low, high)).abs() < 39.
        })
    }

    pub fn apply(&self, arc: Bends, x: f64, z: f64, p: &mut SurfacePoint) {
        if let Some(d) = self.drift(z) {
            d.apply(x, z, p);
        }
        let across = off(x, arc.x(z));
        let dist = across.abs();
        if dist <= FLAT_HALF {
            return;
        }
        let side = usize::from(across > 0.);
        let row = z / STEP;
        let i = (row.floor() as usize).min(self.walls.len() - 2);
        let (along, dz) = ramp(row - i as f64);
        // One wall is higher than the other. On the crown between two valleys
        // they meet at the same height.
        let foot = FLAT_HALF + BANK_RUN;
        let (meet, join) = ramp((dist - foot) / (0.5 * WIDE - foot));
        let level = |w: [f64; 2]| {
            (
                w[side] + meet * 0.5 * (w[1 - side] - w[side]),
                0.5 * (w[1 - side] - w[side]),
            )
        };
        let (a, da) = level(self.walls[i]);
        let (b, db) = level(self.walls[i + 1]);
        let rise = a + (b - a) * along;
        let (wall, slope) = ramp((dist - FLAT_HALF) / BANK_RUN);
        let crown = (da + (db - da) * along) * join / (0.5 * WIDE - foot);
        let dx = (rise * slope / BANK_RUN + crown) * across.signum();
        p.height += rise * wall;
        p.dhdx += dx;
        p.dhdz += (b - a) * dz * wall / STEP - dx * arc.tangent(z);
    }
}

impl Flight {
    pub(super) fn new(
        start: Knot,
        lip: Knot,
        catch: Knot,
        out: Knot,
        size: f64,
        i: usize,
        arc: Bends,
    ) -> Self {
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
            // Go half the way with a wide bend. A straight glide and a rider
            // who follows the valley both reach the kicker.
            center: (0.5 * arc.x(lip.z)
                + arc.width.signum() * if i.is_multiple_of(2) { 1.5 } else { -6. })
            .clamp(-9., 9.),
            bypass: [start, shoulder, out],
        }
    }

    /// The middle of its copy nearest to `x`.
    pub(crate) fn near(&self, x: f64) -> f64 {
        x - off(x, self.center)
    }

    pub fn kicker(&self, x: f64) -> f64 {
        1. - self.shoulder(x).0
    }

    fn shoulder(&self, x: f64) -> (f64, f64) {
        let across = off(x, self.center);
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
