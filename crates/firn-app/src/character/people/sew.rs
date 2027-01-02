//! Pieces of a skier: corners with all that the shader wants to know, made
//! from the net of a field or a cage, or by hand for straps, rims, cords, locks
//! of hair and blocks.

use super::body::{Form, Hold};
use super::field::{mix, step};
use super::material::Slot;
use super::net::{Skin, settle, slope};
use crate::character::hair;
use crate::character::skeleton::Bone;
use crate::mesh::{EDGE_RANGE, SkinMesh, SkinVertex};
use glam::{Quat, Vec2, Vec3};

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub p: Vec3,
    pub n: Vec3,
    /// Metres round and along the cloth.
    pub cloth: Vec2,
    /// Metres into the second colour and into the trim, and from a seam.
    pub second: f32,
    pub trim: f32,
    pub seam: f32,
    /// How loose the cloth hangs, 0 to 1: small creases, and room to flutter.
    pub loose: f32,
    /// Light from around, 0 to 1.
    pub open: f32,
    pub snow: f32,
    pub slot: Slot,
    pub hold: Hold,
}

impl Corner {
    pub fn new(p: Vec3, n: Vec3, slot: Slot, hold: Hold) -> Self {
        Self {
            p,
            n,
            cloth: Vec2::new(p.x + p.z, p.y),
            second: -0.2,
            trim: -0.2,
            seam: 0.2,
            loose: 0.,
            open: 1.,
            snow: 0.5,
            slot,
            hold,
        }
    }

    /// Adds the numbers of another corner, for a mean of several.
    pub fn add(&mut self, other: &Self, by: f32) {
        self.p += other.p * by;
        self.cloth += other.cloth * by;
        self.second += other.second * by;
        self.trim += other.trim * by;
        self.seam += other.seam * by;
        self.loose += other.loose * by;
        self.open += other.open * by;
        self.snow += other.snow * by;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub corners: Vec<Corner>,
    pub tris: Vec<[u32; 3]>,
}

impl Piece {
    pub fn push(&mut self, c: Corner) -> u32 {
        self.corners.push(c);
        self.corners.len() as u32 - 1
    }

    pub fn add(&mut self, other: Self) {
        let base = self.corners.len() as u32;
        self.corners.extend(other.corners);
        self.tris
            .extend(other.tris.iter().map(|t| t.map(|i| i + base)));
    }

    /// From the 1.80 m skier to the size of this one.
    pub fn sized(mut self, form: &Form) -> Self {
        self.corners.iter_mut().for_each(|c| c.p = form.sized(c.p));
        self
    }

    /// The same for what sits on the head.
    pub fn sized_head(mut self, form: &Form) -> Self {
        (self.corners.iter_mut()).for_each(|c| c.p = form.sized_head(c.p));
        self
    }

    /// Takes away what a cover hides, 4 cm from its edge, and presses the rest of it
    /// under the cover, 2 mm at its edge and 6 mm farther in. `cover(p)` is how far
    /// outside of it a place is, `bare(p)` how far beyond its edge, below 0 where it
    /// covers.
    pub fn under(&mut self, cover: &impl Fn(Vec3) -> f32, bare: &impl Fn(Vec3) -> f32) {
        let past: Vec<f32> = self.corners.iter().map(|c| bare(c.p)).collect();
        (self.tris).retain(|t| t.iter().any(|&i| past[i as usize] > -0.040));
        for (c, past) in self.corners.iter_mut().zip(past) {
            if past < 0.004 {
                let deep = mix(0.002, 0.006, step(0., -0.015, past));
                // Twice, for lips and nose far outside of it.
                for _ in 0..2 {
                    let (d, n, _) = slope(cover, c.p, 0.002);
                    c.p -= n * (d + deep).max(0.) * mix(1., 0., (past / 0.004).max(0.));
                }
            }
        }
    }

    /// Doubles corners where the first cloth coordinate, which runs round the
    /// piece, comes back to its beginning after `round` metres.
    pub fn wrap(&mut self, round: f32) {
        for t in 0..self.tris.len() {
            let u = self.tris[t].map(|i| self.corners[i as usize].cloth.x);
            let high = u[0].max(u[1]).max(u[2]);
            for k in 0..3 {
                if high - u[k] > round * 0.5 {
                    let mut c = self.corners[self.tris[t][k] as usize];
                    c.cloth.x += round;
                    self.tris[t][k] = self.push(c);
                }
            }
        }
    }

    /// As [`Skin::thin`], for a piece that was not made from a field.
    pub fn thin(&mut self, target: usize, keep: impl Fn(Vec3) -> f32) {
        let mut skin = Skin {
            p: self.corners.iter().map(|c| c.p).collect(),
            n: self.corners.iter().map(|c| c.n).collect(),
            tris: std::mem::take(&mut self.tris),
        };
        let left = skin.thin(target, keep);
        self.corners = left.iter().map(|&i| self.corners[i as usize]).collect();
        self.tris = skin.tris;
    }

    /// Cloth from a net. `chart(p)` names the panel a corner lies on, `round`
    /// the metres after which the cloth of that panel meets itself.
    pub fn from_skin(
        skin: &Skin,
        chart: impl Fn(Vec3) -> usize,
        round: &[f32],
        corner: impl Fn(Vec3, Vec3, usize) -> Corner,
    ) -> Self {
        let mut out = Self::default();
        let charts: Vec<u8> = skin.p.iter().map(|&p| chart(p) as u8).collect();
        // Copies of each corner: (chart, turns), place, next copy.
        let mut first = vec![NONE; skin.p.len()];
        let mut copies: Vec<((u8, i8), u32, u32)> = vec![];
        for t in &skin.tris {
            let c = t.map(|i| charts[i as usize]);
            let own = if c[1] == c[2] { c[1] } else { c[0] };
            let wide = round[own as usize];
            let mut start = 0.;
            let tri = std::array::from_fn(|k| {
                let i = t[k] as usize;
                let find = |turns: i8| {
                    let mut at = first[i];
                    while at != NONE {
                        let (key, place, next) = copies[at as usize];
                        if key == (own, turns) {
                            return Some(place);
                        }
                        at = next;
                    }
                    None
                };
                let plain = find(0).unwrap_or(NONE);
                let plain = if plain == NONE {
                    let place = out.push(corner(skin.p[i], skin.n[i], own as usize));
                    copies.push(((own, 0), place, first[i]));
                    first[i] = copies.len() as u32 - 1;
                    place
                } else {
                    plain
                };
                let u = out.corners[plain as usize].cloth.x;
                if k == 0 {
                    start = u;
                    return plain;
                }
                let turns = ((start - u) / wide).round();
                if turns == 0. {
                    return plain;
                }
                let mut at = first[i];
                while at != NONE {
                    let (key, place, next) = copies[at as usize];
                    if key == (own, turns as i8) {
                        return place;
                    }
                    at = next;
                }
                let mut c = out.corners[plain as usize];
                c.cloth.x += turns * wide;
                let place = out.push(c);
                copies.push(((own, turns as i8), place, first[i]));
                first[i] = copies.len() as u32 - 1;
                place
            });
            out.tris.push(tri);
        }
        out
    }

    /// Turns the open edges of a net inward, so that cloth has a thickness and
    /// one looks into a sleeve and not through it. `out` is the field of the
    /// cut, `deep` how far in the lining goes.
    pub fn rim(
        &mut self,
        skin: &Skin,
        out: &impl Fn(Vec3) -> f32,
        [thick, deep]: [f32; 2],
        corner: impl Fn(Vec3, Vec3, bool) -> Corner,
    ) {
        for ring in edges(skin, out) {
            let base = self.corners.len() as u32;
            const ROWS: usize = 4;
            // From far off nobody sees how thick an edge is.
            let long =
                (ring.windows(2)).map(|w| skin.p[w[0] as usize].distance(skin.p[w[1] as usize]));
            let coarse = long.sum::<f32>() > 0.029 * ring.len() as f32;
            let rows = if coarse {
                vec![0, ROWS - 1]
            } else {
                (0..ROWS).collect()
            };
            for &i in &ring {
                let (p, n) = (skin.p[i as usize], skin.n[i as usize]);
                let (_, away, _) = slope(out, p, 0.001);
                let edge = (away - n * away.dot(n)).normalize_or(away);
                for &r in &rows {
                    let (q, m, lining) = match r {
                        0 => (p, n, false),
                        1 => (
                            p + edge * thick * 0.4 - n * thick * 0.35,
                            (n * 0.4 + edge).normalize(),
                            false,
                        ),
                        2 => (p - n * thick, (edge * 0.4 - n).normalize(), true),
                        _ => (p - n * (thick + 0.002) - edge * deep, -n, true),
                    };
                    let mut c = corner(q, m, lining);
                    if r == 3 {
                        c.open *= 0.4;
                    }
                    self.corners.push(c);
                }
            }
            let (count, rows) = (ring.len() as u32, rows.len() as u32);
            for k in 0..count {
                let (a, b) = (base + k * rows, base + (k + 1) % count * rows);
                for r in 0..rows - 1 {
                    // The ring runs with the outside on its left.
                    self.tris.push([b + r, a + r, a + r + 1]);
                    self.tris.push([b + r, a + r + 1, b + r + 1]);
                }
            }
        }
    }

    /// Closes a garment behind the lining of [`Self::rim`], as the snow skirt of a jacket
    /// does, so that nobody looks through it. `way` is where one looks in from, and the
    /// edge stays `off` the lining.
    pub fn close(
        &mut self,
        skin: &Skin,
        out: &impl Fn(Vec3) -> f32,
        [thick, deep, off]: [f32; 3],
        way: impl Fn(Vec3) -> Vec3,
        corner: impl Fn(Vec3, Vec3, bool) -> Corner,
    ) {
        for ring in edges(skin, out) {
            let base = self.corners.len();
            let mut middle = Vec3::ZERO;
            for &i in &ring {
                let (p, n) = (skin.p[i as usize], skin.n[i as usize]);
                let (_, away, _) = slope(out, p, 0.001);
                let edge = (away - n * away.dot(n)).normalize_or(away);
                // The lining goes on behind it.
                let mut c = corner(p - n * (thick + 0.002) - edge * deep * 0.75, -n, true);
                (c.n, c.open) = (way(p), 0.12);
                middle += c.p / ring.len() as f32;
                self.corners.push(c);
            }
            for c in &mut self.corners[base..] {
                let far = c.p.distance(middle);
                c.p = c.p.lerp(middle, off / far.max(0.02));
            }
            let base = base as u32;
            let mut c = corner(middle, way(middle), true);
            (c.p, c.open) = (middle, 0.12);
            let top = self.push(c);
            let count = ring.len() as u32;
            for k in 0..count {
                let (a, b) = (base + k, base + (k + 1) % count);
                self.tris.push([a, b, top]);
            }
        }
    }

    /// A band that lies on a surface along a path, such as a strap, a zip or a
    /// pocket. `half(s)` is half its width at a share of its length, `lift`
    /// how thick it is.
    pub fn band(
        &mut self,
        f: &impl Fn(Vec3) -> f32,
        path: &[Vec3],
        half: impl Fn(f32) -> f32,
        lift: f32,
        closed: bool,
        corner: impl Fn(Vec3, Vec3, Vec2) -> Corner,
    ) {
        // The sides go well into the cloth, which bends less finely.
        const ACROSS: [f32; 4] = [-1., -0.90, 0.90, 1.];
        let sunk = -0.010;
        let n = path.len();
        let mut settled: Vec<(Vec3, Vec3)> = path.iter().map(|&p| settle(f, p, 0.08)).collect();
        // A band is stiffer than the cloth: it spans the small hollows, and
        // padding also the large ones.
        let broad = half(0.5) > 0.014;
        // A round reaches further on a path with fewer points.
        let rounds = |n: f32| (n * (0.030 / path[0].distance(path[1])).powi(2).min(1.)).ceil();
        for _ in 0..if broad { rounds(6.) as usize } else { 2 } {
            let old = settled.clone();
            for i in 0..n {
                if !closed && (i == 0 || i == n - 1) {
                    continue;
                }
                let (a, b) = (old[(i + n - 1) % n], old[(i + 1) % n]);
                settled[i].0 = old[i].0 * 0.5 + (a.0 + b.0) * 0.25;
                settled[i].1 = (old[i].1 + (a.1 + b.1) * 0.5).normalize();
            }
        }
        // Nor does it roll over where a collar or a hood begins.
        for _ in 0..if broad { rounds(24.) as usize } else { 0 } {
            let old = settled.clone();
            for i in 1..n - 1 {
                settled[i].1 = (old[i].1 * 2. + old[i - 1].1 + old[i + 1].1).normalize();
            }
        }
        for (p, up) in &mut settled {
            *p += *up * (-f(*p)).max(0.);
        }
        let base = self.corners.len() as u32;
        let mut run = 0.;
        for i in 0..n {
            let (p, up) = settled[i];
            let (a, b) = if closed {
                (settled[(i + n - 1) % n].0, settled[(i + 1) % n].0)
            } else {
                (
                    settled[i.saturating_sub(1)].0,
                    settled[(i + 1).min(n - 1)].0,
                )
            };
            let ahead = (b - a).normalize_or(Vec3::Y);
            let side = up.cross(ahead).normalize_or(Vec3::X);
            if i > 0 {
                run += p.distance(settled[i - 1].0);
            }
            let s = i as f32 / (n - 1) as f32;
            let wide = half(s);
            let end = !closed && (i == 0 || i == n - 1);
            for (k, x) in ACROSS.into_iter().enumerate() {
                let flat = p + side * wide * x;
                // It bends across a little. A broad one does not climb a collar.
                let climb = if wide < 0.014 || p.y < 1.40 {
                    -0.02
                } else {
                    -0.004
                };
                let (q, m) = (flat - up * f(flat).clamp(climb, 0.02), up);
                let low = end || k == 0 || k == 3;
                let normal = (m + side * [-1.6, -0.35, 0.35, 1.6][k]).normalize();
                let high = if low { sunk } else { lift };
                let mut c = corner(q + m * high, normal, Vec2::new(x * wide, run));
                if low {
                    c.open *= 0.6;
                }
                self.corners.push(c);
            }
        }
        let w = ACROSS.len() as u32;
        for i in 0..if closed { n } else { n - 1 } as u32 {
            let (a, b) = (base + i * w, base + (i + 1) % n as u32 * w);
            for k in 0..w - 1 {
                self.tris.push([a + k, a + k + 1, b + k + 1]);
                self.tris.push([a + k, b + k + 1, b + k]);
            }
        }
    }

    /// A round thing along a path of `(point, radius)`. The ends are closed.
    pub fn cord(
        &mut self,
        path: &[(Vec3, f32)],
        cols: usize,
        corner: impl Fn(Vec3, Vec3, Vec2) -> Corner,
    ) {
        let n = path.len();
        let base = self.corners.len() as u32;
        let first = (path[1].0 - path[0].0).normalize_or(Vec3::Y);
        let mut side = first.any_orthonormal_vector();
        let mut run = 0.;
        for i in 0..n {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(n - 1)]);
            let ahead = (b.0 - a.0).normalize_or(first);
            side = (side - ahead * side.dot(ahead)).normalize_or(ahead.any_orthonormal_vector());
            let up = ahead.cross(side);
            let lean = (a.1 - b.1) / (b.0 - a.0).length().max(1e-4);
            if i > 0 {
                run += path[i].0.distance(path[i - 1].0);
            }
            for c in 0..=cols {
                let (s, co) = (c as f32 / cols as f32 * std::f32::consts::TAU).sin_cos();
                let way = side * co + up * s;
                let round = c as f32 / cols as f32 * path[i].1 * std::f32::consts::TAU;
                self.corners.push(corner(
                    path[i].0 + way * path[i].1,
                    (way + ahead * lean).normalize(),
                    Vec2::new(round, run),
                ));
            }
        }
        let w = cols as u32 + 1;
        for i in 0..n as u32 - 1 {
            for c in 0..w - 1 {
                let (a, b) = (base + i * w + c, base + (i + 1) * w + c);
                self.tris.push([a, a + 1, b + 1]);
                self.tris.push([a, b + 1, b]);
            }
        }
        for (row, way) in [
            (0, -first),
            (n - 1, (path[n - 1].0 - path[n - 2].0).normalize_or(first)),
        ] {
            let ring = base + row as u32 * w;
            let centre = self.push(corner(path[row].0, way, Vec2::new(0., 0.)));
            for c in 0..w - 1 {
                let (a, b) = (ring + c, ring + c + 1);
                self.tris.push(if row == 0 {
                    [centre, b, a]
                } else {
                    [centre, a, b]
                });
            }
        }
    }

    /// A box with bevelled edges.
    pub fn brick(
        &mut self,
        centre: Vec3,
        turn: Quat,
        half: Vec3,
        bevel: f32,
        corner: impl Fn(Vec3, Vec3) -> Corner,
    ) {
        let base = self.corners.len() as u32;
        // Three corners for each of the eight, one on each face.
        for i in 0..8 {
            let sign = Vec3::new(
                if i & 1 > 0 { 1. } else { -1. },
                if i & 2 > 0 { 1. } else { -1. },
                if i & 4 > 0 { 1. } else { -1. },
            );
            for a in 0..3 {
                let mut q = (half - bevel) * sign;
                q[a] = half[a] * sign[a];
                let mut n = sign * 0.12;
                n[a] = sign[a];
                self.corners
                    .push(corner(centre + turn * q, (turn * n).normalize()));
            }
        }
        let id = |i: usize, a: usize| base + (i * 3 + a) as u32;
        let mut face = |q: &[u32]| {
            let p = |i: u32| self.corners[i as usize].p;
            let n = (p(q[1]) - p(q[0])).cross(p(q[2]) - p(q[0]));
            let mid = q.iter().map(|&i| p(i)).sum::<Vec3>() / q.len() as f32;
            let flip = n.dot(mid - centre) < 0.;
            for k in 1..q.len() - 1 {
                let t = [q[0], q[k], q[k + 1]];
                self.tris.push(if flip { [t[0], t[2], t[1]] } else { t });
            }
        };
        for a in 0..3 {
            let (b, c) = (1 << ((a + 1) % 3), 1 << ((a + 2) % 3));
            for s in [0, 1 << a] {
                face(&[id(s, a), id(s | b, a), id(s | b | c, a), id(s | c, a)]);
            }
            // The four edges along this axis.
            let (e, f) = ((a + 1) % 3, (a + 2) % 3);
            for s in [0, b, c, b | c] {
                let t = s | 1 << a;
                face(&[id(s, e), id(t, e), id(t, f), id(s, f)]);
            }
        }
        for i in 0..8 {
            face(&[id(i, 0), id(i, 1), id(i, 2)]);
        }
    }

    /// A flat lock of hair along `(point, way out, half its width)`, `thick`
    /// against its width. Its edges go into the hair below.
    pub fn lock(
        &mut self,
        line: &[(Vec3, Vec3, f32)],
        thick: f32,
        corner: impl Fn(Vec3, Vec3, Vec2) -> Corner,
    ) {
        let base = self.corners.len() as u32;
        let n = line.len();
        let mut run = 0.;
        for (i, &(p, up, half)) in line.iter().enumerate() {
            let ahead = line[(i + 1).min(n - 1)].0 - line[i.saturating_sub(1)].0;
            let side = up.cross(ahead).normalize_or(Vec3::X);
            run += if i > 0 { p.distance(line[i - 1].0) } else { 0. };
            for (x, high) in [(-1., -thick), (-0.6, thick), (0.6, thick), (1., -thick)] {
                self.corners.push(corner(
                    p + side * x * half + up * high * half,
                    (up + side * x * 0.9).normalize(),
                    Vec2::new(x * half, run),
                ));
            }
        }
        for i in 0..n as u32 - 1 {
            for k in 0..3 {
                let (a, b) = (base + i * 4 + k, base + i * 4 + 4 + k);
                self.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
            }
        }
    }

    /// The piece as the graphics card reads it.
    pub fn written(&self) -> SkinMesh {
        let mut mesh = SkinMesh::default();
        let unit = |v: f32| (v.clamp(-1., 1.) * 32767.).round() as i16;
        for c in &self.corners {
            let (joints, weights) = c.hold.packed();
            let is = |low: Bone, high: Bone| (low as u8..=high as u8).contains(&joints[0]);
            // Keep the inside of the jacket out of view.
            let under_lens = joints[0] <= Bone::ClavicleL as u8
                || joints[0] == Bone::ClavicleR as u8
                || is(Bone::Pack, Bone::Hood)
                || (hair::FIRST..hair::END).contains(&usize::from(joints[0]));
            // Loose binding hardware fades with its own ski during retrieval.
            let hardware = |heel: Bone, brake: Bone| [heel as u8, brake as u8].contains(&joints[0]);
            let ski = if is(Bone::SkiL0, Bone::SkiL6) || hardware(Bone::HeelL, Bone::BrakeL) {
                1
            } else {
                2 * u8::from(is(Bone::SkiR0, Bone::SkiR6) || hardware(Bone::HeelR, Bone::BrakeR))
            };
            mesh.vertices.push(SkinVertex {
                position: c.p.to_array(),
                normal: [unit(c.n.x), unit(c.n.y), unit(c.n.z), unit(c.open)],
                cloth: c.cloth.to_array(),
                edge: [
                    unit(c.second / EDGE_RANGE),
                    unit(c.trim / EDGE_RANGE),
                    unit(c.seam / EDGE_RANGE),
                    unit(c.loose),
                ],
                slot: [
                    c.slot as u8,
                    (c.snow.clamp(0., 1.) * 255.) as u8,
                    u8::from(under_lens),
                    ski,
                ],
                joints,
                weights,
            });
        }
        for t in &self.tris {
            let [a, b, c] = t.map(|i| &self.corners[i as usize]);
            let face = (b.p - a.p).cross(c.p - a.p);
            if face.length_squared() == 0. {
                // Where cloth was cut two corners can end in one place.
                continue;
            }
            // Pieces made by hand need not think of the way round.
            let front = face.dot(a.n + b.n + c.n) >= 0.;
            let [i, j, k] = *t;
            mesh.indices
                .extend(if front { [i, j, k] } else { [i, k, j] });
        }
        mesh
    }
}

/// The open edges of a net that lie on the cut `out`.
fn edges(skin: &Skin, out: &impl Fn(Vec3) -> f32) -> impl Iterator<Item = Vec<u32>> {
    skin.loops().into_iter().filter(|ring| {
        let on_cut = ring
            .iter()
            .filter(|&&i| out(skin.p[i as usize]).abs() < 0.006);
        on_cut.count() * 2 >= ring.len()
    })
}

/// Points at even steps along a line through `stops`.
pub fn path(stops: &[Vec3], count: usize) -> Vec<Vec3> {
    let mut run = vec![0.];
    for w in stops.windows(2) {
        run.push(run[run.len() - 1] + w[0].distance(w[1]));
    }
    let whole = run[run.len() - 1];
    let line: Vec<[(f32, f32); 3]> = (stops.iter().zip(&run))
        .map(|(p, &r)| [(r, p.x), (r, p.y), (r, p.z)])
        .collect();
    let axis = |a: usize| line.iter().map(|l| l[a]).collect::<Vec<_>>();
    let axes = [axis(0), axis(1), axis(2)];
    (0..count)
        .map(|i| {
            let s = mix(0., whole, i as f32 / (count - 1) as f32);
            Vec3::from_array(std::array::from_fn(|a| super::field::curve(&axes[a], s)))
        })
        .collect()
}
