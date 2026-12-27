//! Distances to soft shapes. Inside is negative. Limbs and garments are tubes:
//! a table of radii round an axis, into which folds are pressed one by one, so
//! that a sleeve with forty folds costs no more to sample than a smooth one.

use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 at `from`, 1 at `to`, smooth between. `from` may be the larger one.
pub fn step(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// 1 at 0, 0 from 1 on, flat at both ends.
pub fn bump(x: f32) -> f32 {
    let k = (1. - x * x).max(0.);
    k * k
}

/// The smaller of two distances, with a fillet about `k` wide.
pub fn blend(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.) / k;
    a.min(b) - h * h * k * 0.25
}

/// What is in `a` and not in `b`, with a rounded edge.
pub fn carve(a: f32, b: f32, k: f32) -> f32 {
    -blend(-a, b, k)
}

/// A smooth line through points sorted by their first number.
pub fn curve(points: &[(f32, f32)], x: f32) -> f32 {
    let last = points.len() - 1;
    if x <= points[0].0 {
        return points[0].1;
    }
    if x >= points[last].0 {
        return points[last].1;
    }
    let i = points.iter().position(|p| p.0 > x).unwrap_or(last) - 1;
    let slope = |i: usize| {
        if i == 0 || i == last {
            return 0.;
        }
        let rise = |a: usize| (points[a + 1].1 - points[a].1) / (points[a + 1].0 - points[a].0);
        let (a, b) = (rise(i - 1), rise(i));
        // No overshoot at a high or a low.
        if a * b <= 0. {
            0.
        } else {
            2. * a * b / (a + b)
        }
    };
    let (p, q) = (points[i], points[i + 1]);
    let w = q.0 - p.0;
    let t = (x - p.0) / w;
    let (t2, t3) = (t * t, t * t * t);
    p.1 * (2. * t3 - 3. * t2 + 1.)
        + slope(i) * w * (t3 - 2. * t2 + t)
        + q.1 * (3. * t2 - 2. * t3)
        + slope(i + 1) * w * (t3 - t2)
}

pub fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32
}

/// Smooth noise from 0 to 1.
pub fn noise(p: Vec2) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let u = f * f * (Vec2::splat(3.) - 2. * f);
    let at = |x: f32, y: f32| {
        let (i, j) = ((cell.x + x) as i32, (cell.y + y) as i32);
        hash((i.wrapping_mul(7919) ^ j.wrapping_mul(104_729)) as u32)
    };
    mix(
        mix(at(0., 0.), at(1., 0.), u.x),
        mix(at(0., 1.), at(1., 1.), u.x),
        u.y,
    )
}

pub fn noise3(p: Vec3) -> f32 {
    let low = p.z.floor();
    let t = p.z - low;
    let at = |z: f32| noise(Vec2::new(p.x + z * 37.3, p.y + z * 17.7));
    mix(at(low), at(low + 1.), t * t * (3. - 2. * t))
}

/// A line from `a` to `b`, `ra` thick at one end and `rb` at the other.
pub fn limb(p: Vec3, a: Vec3, b: Vec3, ra: f32, rb: f32) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0., 1.);
    (p - a - ab * t).length() - mix(ra, rb, t)
}

pub fn egg(p: Vec3, centre: Vec3, half: Vec3) -> f32 {
    let q = (p - centre) / half;
    let k = q.length();
    if k < 1e-3 {
        return -half.min_element();
    }
    k * (k - 1.) / (q / half).length()
}

/// A box with edges `round` round, in its own frame.
pub fn block(q: Vec3, half: Vec3, round: f32) -> f32 {
    let d = q.abs() - half + round;
    d.max(Vec3::ZERO).length() + d.max_element().min(0.) - round
}

/// Angle of a direction as a share of a full turn, from 0 to 1. Good to a
/// thousandth, which is finer than the tables.
fn turn(x: f32, y: f32) -> f32 {
    let (a, b) = (x.abs(), y.abs());
    let (low, high) = (a.min(b), a.max(b).max(1e-9));
    let t = low / high;
    let mut r = t * (0.125 + 0.043_45 * (1. - t));
    if a > b {
        r = 0.25 - r;
    }
    if y < 0. {
        r = 0.5 - r;
    }
    if x < 0. { 1. - r } else { r }
}

/// Columns of every table.
const COLS: usize = 96;

/// Where a point is on a tube: along it and round it.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Metres from the start of the axis.
    pub along: f32,
    /// Radians: 0 in front, a quarter on the outer (or left) side.
    pub angle: f32,
}

/// Radii round an axis that is straight but for small shifts.
#[derive(Clone, Debug)]
pub struct Tube {
    from: Vec3,
    axis: Vec3,
    front: Vec3,
    side: Vec3,
    pub length: f32,
    rows: usize,
    shift: Vec<Vec2>,
    radii: Vec<f32>,
    /// Mean radius, which turns angles into metres of cloth.
    pub girth: f32,
    round_start: bool,
    /// Half the angle in front where cloth is stiff and folds fade.
    stiff: f32,
}

/// One fold: from where the cloth is held, to where it runs out.
#[derive(Clone, Copy, Debug)]
pub struct Fold {
    /// Angle in degrees and metres along the tube.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// How far the middle bows to the side, m.
    pub bow: f32,
    /// Half width and height at both ends, m.
    pub wide: (f32, f32),
    pub high: (f32, f32),
}

impl Fold {
    /// The same, `much` times as deep.
    pub fn by(mut self, much: f32) -> Self {
        self.high = (self.high.0 * much, self.high.1 * much);
        self
    }
}

impl Tube {
    /// `shift` moves the axis forward and to the side at a distance along it,
    /// `radius(along, angle)` is the cut of the piece.
    pub fn new(
        [from, to]: [Vec3; 2],
        [front, side]: [Vec3; 2],
        rows: usize,
        shift: impl Fn(f32) -> Vec2,
        radius: impl Fn(f32, f32) -> f32,
    ) -> Self {
        let length = (to - from).length();
        let axis = (to - from) / length;
        let front = (front - axis * front.dot(axis)).normalize();
        let across = axis.cross(front);
        let side = across * across.dot(side).signum();
        let mut radii = Vec::with_capacity(rows * COLS);
        let mut shifts = Vec::with_capacity(rows);
        for r in 0..rows {
            let along = length * r as f32 / (rows - 1) as f32;
            shifts.push(shift(along));
            for c in 0..COLS {
                radii.push(radius(along, c as f32 / COLS as f32 * TAU));
            }
        }
        let girth = radii.iter().sum::<f32>() / radii.len() as f32;
        Self {
            from,
            axis,
            front,
            side,
            length,
            rows,
            shift: shifts,
            radii,
            girth,
            round_start: false,
            stiff: 0.,
        }
    }

    /// A stiff strip in front, such as a zip under its flap.
    pub fn stiff(mut self, half: f32) -> Self {
        self.stiff = half;
        self
    }

    /// Slow waves in the cloth, `high` from crest to hollow and about `wide`
    /// apart, so that no outline is drawn with a ruler.
    pub fn slack(&mut self, high: f32, wide: f32, seed: f32) {
        let girth = self.girth;
        let calm = self.stiff;
        self.shape(|along, angle, r| {
            // Meets itself behind.
            let (s, c) = angle.sin_cos();
            let q = Vec3::new(s * girth, c * girth, along * 0.7) / wide;
            let near = step(calm, calm * 2.5 + 0.01, between(angle, 0.).abs());
            r + high * (noise3(q + seed) - 0.5) * mix(0.3, 1., near)
        });
    }

    /// Closes the start with a dome, as a shoulder.
    pub fn domed(mut self) -> Self {
        self.round_start = true;
        self
    }

    /// Presses a fold into the cloth: a crest with a hollow on both sides, so
    /// that the cloth keeps about its length.
    pub fn fold(&mut self, fold: &Fold, seed: u32) {
        let col = TAU * self.girth / COLS as f32;
        let row = self.length / (self.rows - 1) as f32;
        let metres = |(deg, along): (f32, f32)| Vec2::new(deg.to_radians() * self.girth, along);
        let (a, b) = (metres(fold.from), metres(fold.to));
        let line = b - a;
        let long = line.length().max(1e-4);
        let (way, across) = (line / long, Vec2::new(-line.y, line.x) / long);
        let reach = 2.2 * fold.wide.0.max(fold.wide.1) + fold.bow.abs();
        let (low, high) = (a.min(b) - reach, a.max(b) + reach);
        let rows = ((low.y / row).floor().max(0.) as usize)
            ..=((high.y / row).ceil().max(0.) as usize).min(self.rows - 1);
        let cols = (low.x / col).floor() as i32..=(high.x / col).ceil() as i32;
        let wobble = hash(seed) * 40.;
        for r in rows {
            for c in cols.clone() {
                let q = Vec2::new(c as f32 * col, r as f32 * row) - a;
                let s = q.dot(way) / long;
                if !(0. ..=1.).contains(&s) {
                    continue;
                }
                let wide = mix(fold.wide.0, fold.wide.1, s);
                let bend = fold.bow * 4. * s * (1. - s)
                    + (noise(Vec2::new(s * long * 14. + wobble, wobble)) - 0.5) * wide * 1.1;
                let d = (q.dot(across) - bend) / wide;
                if d.abs() >= 2.2 {
                    continue;
                }
                let ends = step(0., 0.22, s) * step(1., 0.55, s);
                let high = mix(fold.high.0, fold.high.1, s) * ends;
                // The crest leans, and is sharper than the hollows.
                let lean = if d > 0. { d * 0.82 } else { d * 1.2 };
                let crest = (1. - lean.abs()).max(0.);
                let crest = crest * crest * (3. - 2. * crest);
                let mut press = high * (crest * 1.15 - 0.5 * bump(d / 2.2));
                if self.stiff > 0. {
                    let angle = between(c as f32 * TAU / COLS as f32, 0.).abs();
                    press *= step(self.stiff * 0.7, self.stiff * 2.4, angle);
                }
                let at = r * COLS + c.rem_euclid(COLS as i32) as usize;
                self.radii[at] += press;
            }
        }
    }

    /// Changes every radius: `(along, angle, radius)` to a new radius.
    pub fn shape(&mut self, f: impl Fn(f32, f32, f32) -> f32) {
        for r in 0..self.rows {
            let along = self.length * r as f32 / (self.rows - 1) as f32;
            for c in 0..COLS {
                let v = &mut self.radii[r * COLS + c];
                *v = f(along, c as f32 / COLS as f32 * TAU, *v);
            }
        }
    }

    fn local(&self, p: Vec3) -> (f32, f32, f32, usize, f32) {
        let q = p - self.from;
        let along = q.dot(self.axis);
        let at = (along / self.length).clamp(0., 1.) * (self.rows - 1) as f32;
        let row = (at as usize).min(self.rows - 2);
        let t = at - row as f32;
        let shift = self.shift[row].lerp(self.shift[row + 1], t);
        let ahead = q.dot(self.front) - shift.x;
        let aside = q.dot(self.side) - shift.y;
        (along, ahead, aside, row, t)
    }

    pub fn spot(&self, p: Vec3) -> Spot {
        let (along, ahead, aside, ..) = self.local(p);
        Spot {
            along,
            angle: turn(aside, ahead) * TAU,
        }
    }

    pub fn radius(&self, along: f32, angle: f32) -> f32 {
        let at = (along / self.length).clamp(0., 1.) * (self.rows - 1) as f32;
        let row = (at as usize).min(self.rows - 2);
        self.sample(row, at - row as f32, (angle / TAU).rem_euclid(1.))
    }

    #[inline]
    fn sample(&self, row: usize, t: f32, turn: f32) -> f32 {
        let at = turn * COLS as f32;
        let c = (at as usize).min(COLS - 1);
        let s = at - c as f32;
        let next = if c + 1 == COLS { 0 } else { c + 1 };
        let rows = &self.radii[row * COLS..(row + 2) * COLS];
        let low = mix(rows[c], rows[next], s);
        let high = mix(rows[COLS + c], rows[COLS + next], s);
        mix(low, high, t)
    }

    /// The point on the piece at a distance along it and an angle.
    pub fn point(&self, along: f32, angle: f32) -> Vec3 {
        let at = (along / self.length).clamp(0., 1.) * (self.rows - 1) as f32;
        let row = (at as usize).min(self.rows - 2);
        let shift = self.shift[row].lerp(self.shift[row + 1], at - row as f32);
        let r = self.radius(along, angle);
        self.from
            + self.axis * along
            + self.front * (shift.x + r * angle.cos())
            + self.side * (shift.y + r * angle.sin())
    }

    #[inline]
    pub fn away(&self, p: Vec3) -> f32 {
        let (along, ahead, aside, row, t) = self.local(p);
        let r = self.sample(row, t, turn(aside, ahead));
        let mut out = (ahead * ahead + aside * aside).sqrt();
        if along < 0. {
            if self.round_start {
                out = out.hypot(along);
            } else {
                return (out - r).max(-along);
            }
        }
        (out - r) * 0.9
    }
}

/// Difference of two angles, from minus half a turn to half a turn.
pub fn between(a: f32, b: f32) -> f32 {
    (a - b + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quick_angle_is_near_the_real_one() {
        for i in 0..720 {
            let a = i as f32 / 720. * TAU;
            let off = turn(a.sin() * 0.3, a.cos() * 0.3) * TAU - a;
            assert!(between(off, 0.).abs() < 0.008, "{a}: {off}");
        }
    }

    #[test]
    fn a_plain_tube_is_as_far_as_its_radius() {
        let tube = Tube::new(
            [Vec3::Y, Vec3::ZERO],
            [Vec3::Z, Vec3::X],
            9,
            |_| Vec2::ZERO,
            |_, _| 0.2,
        );
        assert!(tube.away(Vec3::new(0.2, 0.5, 0.)).abs() < 1e-4);
        assert!(tube.away(Vec3::new(0., 0.5, 0.1)) < 0.);
        assert!((tube.spot(Vec3::new(0.3, 0.4, 0.)).angle - PI / 2.).abs() < 0.01);
        assert!((tube.spot(Vec3::new(0.3, 0.4, 0.)).along - 0.6).abs() < 1e-4);
    }
}
