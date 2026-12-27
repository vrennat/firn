//! Cages: few points joined by four-sided faces, written down as data and
//! smoothed by Catmull-Clark. All numbers that a corner carries are smoothed
//! with it. A cage is of one stuff.

use super::sew::{Corner, Piece};
use glam::Vec3;

/// Points and faces. Faces turn anticlockwise seen from outside.
#[derive(Clone, Debug, Default)]
pub struct Cage {
    pub points: Vec<Corner>,
    pub faces: Vec<[u32; 4]>,
    /// Edges that stay sharp for the first round of smoothing.
    sharp: Vec<[u32; 2]>,
}

/// How the faces of a cage meet.
struct Edges {
    /// Ends of each edge, its faces (the second is `NONE` at a border), and
    /// whether it is sharp.
    all: Vec<([u32; 2], [u32; 2], bool)>,
    /// The edge from each corner of each face to the next.
    of: Vec<[u32; 4]>,
}

const NONE: u32 = u32::MAX;

impl Cage {
    pub fn push(&mut self, point: Corner) -> u32 {
        self.points.push(point);
        self.points.len() as u32 - 1
    }

    /// Faces between two rings of points.
    pub fn band(&mut self, low: &[u32], high: &[u32]) {
        let n = low.len();
        for i in 0..n {
            let j = (i + 1) % n;
            self.faces.push([low[i], low[j], high[j], high[i]]);
        }
    }

    /// Closes a ring of an even number of points: opposite halves are joined.
    pub fn close(&mut self, ring: &[u32]) {
        let n = ring.len();
        for i in 0..n / 2 - 1 {
            self.faces
                .push([ring[i], ring[i + 1], ring[n - 2 - i], ring[n - 1 - i]]);
        }
    }

    /// Closes a ring of `4 n` points with `n` by `n` faces, which begin at its
    /// first point. `inner(u, v)` gives the points between, both from 0 to 1.
    pub fn dome(&mut self, ring: &[u32], inner: impl Fn(f32, f32) -> Corner) {
        let n = ring.len() / 4;
        let mut ids = vec![vec![0u32; n + 1]; n + 1];
        for r in 0..=n {
            for c in 0..=n {
                ids[r][c] = if r == 0 {
                    ring[c]
                } else if c == n {
                    ring[n + r]
                } else if r == n {
                    ring[3 * n - c]
                } else if c == 0 {
                    ring[4 * n - r]
                } else {
                    self.push(inner(c as f32 / n as f32, r as f32 / n as f32))
                };
            }
        }
        for r in 0..n {
            for c in 0..n {
                self.faces
                    .push([ids[r][c], ids[r][c + 1], ids[r + 1][c + 1], ids[r + 1][c]]);
            }
        }
    }

    /// Keeps a ring of edges sharp.
    pub fn crease(&mut self, ring: &[u32]) {
        for i in 0..ring.len() {
            self.sharp.push([ring[i], ring[(i + 1) % ring.len()]]);
        }
    }

    fn edges(&self) -> Edges {
        let mut half: Vec<(u64, u32)> = Vec::with_capacity(self.faces.len() * 4);
        for (f, face) in self.faces.iter().enumerate() {
            for k in 0..4 {
                let (a, b) = (face[k], face[(k + 1) % 4]);
                let key = u64::from(a.min(b)) << 32 | u64::from(a.max(b));
                half.push((key, (f * 4 + k) as u32));
            }
        }
        half.sort_unstable();
        let mut all: Vec<([u32; 2], [u32; 2], bool)> = Vec::with_capacity(half.len() / 2 + 8);
        let mut of = vec![[0; 4]; self.faces.len()];
        let mut last = u64::MAX;
        for (key, at) in half {
            if key != last {
                all.push(([(key >> 32) as u32, key as u32], [at / 4, NONE], false));
                last = key;
            } else if let Some(edge) = all.last_mut() {
                edge.1[1] = at / 4;
            }
            of[at as usize / 4][at as usize % 4] = all.len() as u32 - 1;
        }
        for &[a, b] in &self.sharp {
            let key = [a.min(b), a.max(b)];
            if let Ok(i) = all.binary_search_by_key(&key, |e| e.0) {
                all[i].2 = true;
            }
        }
        Edges { all, of }
    }

    /// One round of Catmull-Clark. The points keep their places in the list.
    /// Face `f` becomes `4f` to `4f + 3`, turned the same way.
    pub fn smoothed(&self) -> Self {
        let edges = self.edges();
        let (v, e, f) = (self.points.len(), edges.all.len(), self.faces.len());
        let mut nothing = self.points[0];
        let own = nothing;
        nothing.add(&own, -1.);
        let mut points = vec![nothing; v + e + f];
        let (old, rest) = points.split_at_mut(v);
        let (middles, centres) = rest.split_at_mut(e);
        for (centre, face) in centres.iter_mut().zip(&self.faces) {
            for &i in face {
                centre.add(&self.points[i as usize], 0.25);
            }
        }
        // For each old point: faces that meet there, sharp edges, and the sum of
        // the ends of those.
        let mut meet = vec![(0u16, 0u16, Vec3::ZERO); v];
        for (middle, &([a, b], [left, right], sharp)) in middles.iter_mut().zip(&edges.all) {
            let ends = [a as usize, b as usize];
            let hard = right == NONE || sharp;
            for i in ends {
                middle.add(&self.points[i], if hard { 0.5 } else { 0.25 });
            }
            if hard {
                for (i, j) in [(ends[0], ends[1]), (ends[1], ends[0])] {
                    meet[i].1 += 1;
                    meet[i].2 += self.points[j].p;
                }
            } else {
                middle.add(&centres[left as usize], 0.25);
                middle.add(&centres[right as usize], 0.25);
            }
        }
        for &i in self.faces.iter().flatten() {
            meet[i as usize].0 += 1;
        }
        let part = |i: usize, n: u16| (i, 1. / f32::from(n).powi(2));
        for (centre, face) in centres.iter().zip(&self.faces) {
            for &i in face {
                let (i, by) = part(i as usize, meet[i as usize].0);
                old[i].add(centre, by);
            }
        }
        for &([a, b], _, _) in &edges.all {
            for (i, j) in [(a, b), (b, a)] {
                let (i, by) = part(i as usize, meet[i as usize].0);
                old[i].add(&self.points[i], by);
                old[i].add(&self.points[j as usize], by);
            }
        }
        for (i, &(n, hard, line)) in meet.iter().enumerate() {
            let own = &self.points[i];
            if hard == 0 {
                old[i].add(own, (f32::from(n) - 3.) / f32::from(n));
                continue;
            }
            // On a border or a crease only the line counts, at a corner only the
            // point.
            old[i] = *own;
            if hard == 2 {
                old[i].p = own.p * 0.75 + line * 0.125;
            }
        }
        let mut faces = Vec::with_capacity(f * 4);
        for (i, (&[a, b, c, d], of)) in self.faces.iter().zip(&edges.of).enumerate() {
            let [ab, bc, cd, da] = of.map(|k| k + v as u32);
            let m = (v + e + i) as u32;
            faces.extend([
                [a, ab, m, da],
                [ab, b, bc, m],
                [m, bc, c, cd],
                [da, m, cd, d],
            ]);
        }
        Self {
            points,
            faces,
            sharp: vec![],
        }
    }

    /// Moves the points out so that the smooth surface goes through where they
    /// were.
    pub fn fit(&mut self) {
        let wanted: Vec<Vec3> = self.points.iter().map(|c| c.p).collect();
        let edges = self.edges();
        let mut p = wanted.clone();
        for _ in 0..4 {
            let mut sum = vec![(Vec3::ZERO, 0., Vec3::ZERO, 0); p.len()];
            for &([a, b], [_, right], sharp) in &edges.all {
                for (i, j) in [(a as usize, b as usize), (b as usize, a as usize)] {
                    sum[i].0 += p[j] * 4.;
                    if right == NONE || sharp {
                        sum[i].2 += p[j];
                        sum[i].3 += 1;
                    }
                }
            }
            for face in &self.faces {
                for k in 0..4 {
                    sum[face[k] as usize].0 += p[face[(k + 2) % 4] as usize];
                    sum[face[k] as usize].1 += 1.;
                }
            }
            for i in 0..p.len() {
                let (near, n, line, hard) = sum[i];
                let limit = match hard {
                    0 if n > 0. => (p[i] * n * n + near) / (n * (n + 5.)),
                    2 => (p[i] * 4. + line) / 6.,
                    _ => p[i],
                };
                p[i] += wanted[i] - limit;
            }
        }
        for (point, p) in self.points.iter_mut().zip(p) {
            point.p = p;
        }
    }

    /// Evens out dents and creases: points move in and out toward their neighbours, as far
    /// as `much` says for each, 0 to 1.
    pub fn relax(&mut self, rounds: usize, much: impl Fn(&Corner) -> f32) {
        let much: Vec<f32> = self.points.iter().map(much).collect();
        for _ in 0..rounds {
            self.face_out();
            let mut near = vec![(Vec3::ZERO, 0.); self.points.len()];
            for face in &self.faces {
                for k in 0..4 {
                    let (a, b) = (face[k] as usize, face[(k + 1) % 4] as usize);
                    for (i, j) in [(a, b), (b, a)] {
                        near[i].0 += self.points[j].p;
                        near[i].1 += 1.;
                    }
                }
            }
            for ((c, (sum, n)), much) in self.points.iter_mut().zip(near).zip(&much) {
                if *much > 0. && n > 0. {
                    c.p += c.n * (sum / n - c.p).dot(c.n) * *much;
                }
            }
        }
    }

    /// Gives every point the way out of the surface.
    pub fn face_out(&mut self) {
        let mut out = vec![Vec3::ZERO; self.points.len()];
        for face in &self.faces {
            let [a, b, c, d] = face.map(|i| self.points[i as usize].p);
            let n = (c - a).cross(d - b);
            for &i in face {
                out[i as usize] += n;
            }
        }
        for (point, n) in self.points.iter_mut().zip(out) {
            point.n = n.normalize_or(Vec3::Y);
        }
    }

    /// The smoothed cage as a piece, with less light in its hollows.
    pub fn piece(mut self) -> Piece {
        self.face_out();
        let mut soft: Vec<Vec3> = self.points.iter().map(|c| c.p).collect();
        for _ in 0..3 {
            let mut sum = vec![(Vec3::ZERO, 0.); soft.len()];
            for face in &self.faces {
                for k in 0..4 {
                    let (a, b) = (face[k] as usize, face[(k + 1) % 4] as usize);
                    sum[a].0 += soft[b];
                    sum[a].1 += 1.;
                    sum[b].0 += soft[a];
                    sum[b].1 += 1.;
                }
            }
            for (p, (sum, n)) in soft.iter_mut().zip(sum) {
                *p = p.lerp(sum / f32::max(n, 1.), 0.7);
            }
        }
        for (c, soft) in self.points.iter_mut().zip(soft) {
            c.open *= 1. - ((soft - c.p).dot(c.n) * 110.).clamp(0., 0.65);
        }
        let halves = |&[a, b, c, d]: &[u32; 4]| [[a, b, c], [a, c, d]];
        Piece {
            tris: self.faces.iter().flat_map(halves).collect(),
            corners: self.points,
        }
    }
}
