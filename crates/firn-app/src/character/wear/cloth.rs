//! Pieces of cloth, plastic and skin: grids of points sewn together, smoothed
//! and turned into triangles. Every part of the skier is made with these.

use super::material::Slot;
use crate::character::skeleton::Bone;
use crate::mesh::{EDGE_RANGE, SkinMesh, SkinVertex};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// How much each of up to four bones moves a point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    bone: [u8; 4],
    share: [f32; 4],
}

impl Hold {
    pub fn one(bone: Bone) -> Self {
        Self {
            bone: [bone as u8, 0, 0, 0],
            share: [1., 0., 0., 0.],
        }
    }

    /// Shares need not sum to 1, and a bone may be named twice.
    pub fn of(pairs: &[(Bone, f32)]) -> Self {
        let mut all = Pull::default();
        for &(bone, share) in pairs {
            all.add(bone as u8, share.max(0.));
        }
        all.strongest()
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let mut all = Pull::default();
        all.add_hold(&self, 1. - t);
        all.add_hold(&other, t);
        all.strongest()
    }

    /// The bones, by their place in the skeleton, and their shares.
    pub fn shares(&self) -> impl Iterator<Item = (usize, f32)> {
        let all = self.bone.into_iter().zip(self.share);
        all.filter(|s| s.1 > 0.).map(|(b, s)| (usize::from(b), s))
    }

    /// Bones and shares out of 255, which sum to exactly 255.
    pub(super) fn packed(&self) -> ([u8; 4], [u8; 4]) {
        let mut share = self.share.map(|s| (s * 255.).round() as i32);
        share[0] += 255 - share.iter().sum::<i32>();
        (self.bone, share.map(|s| s.clamp(0, 255) as u8))
    }
}

/// The sum of several holds. A handful of bones meet in one place at most.
#[derive(Default)]
struct Pull {
    bone: [u8; 12],
    share: [f32; 12],
    count: usize,
}

impl Pull {
    fn add(&mut self, bone: u8, share: f32) {
        if share <= 0. {
            return;
        }
        match self.bone[..self.count].iter().position(|&b| b == bone) {
            Some(i) => self.share[i] += share,
            None if self.count < self.bone.len() => {
                self.bone[self.count] = bone;
                self.share[self.count] = share;
                self.count += 1;
            }
            None => {}
        }
    }

    fn add_hold(&mut self, hold: &Hold, by: f32) {
        for i in 0..4 {
            self.add(hold.bone[i], hold.share[i] * by);
        }
    }

    /// The four that pull hardest, made to sum to 1.
    fn strongest(&self) -> Hold {
        let mut out = Hold::default();
        for (&bone, &share) in self.bone.iter().zip(&self.share).take(self.count) {
            if share > out.share[3] {
                let mut i = 3;
                while i > 0 && share > out.share[i - 1] {
                    out.bone[i] = out.bone[i - 1];
                    out.share[i] = out.share[i - 1];
                    i -= 1;
                }
                out.bone[i] = bone;
                out.share[i] = share;
            }
        }
        let sum: f32 = out.share.iter().sum();
        if sum <= 1e-6 {
            return Hold::one(Bone::Pelvis);
        }
        out.share = out.share.map(|s| s / sum);
        out
    }
}

/// One point of a piece.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub p: Vec3,
    /// Metres around and along the piece.
    pub cloth: Vec2,
    /// Signed distances into the second colour and into the trim, m.
    pub second: f32,
    pub trim: f32,
    /// Distance from the nearest seam or zip, m. Either sign.
    pub seam: f32,
    /// How much small folds show, 0 to 1.
    pub crease: f32,
    /// How readily snow sticks, 0 to 1.
    pub snow: f32,
    /// Light that reaches the spot from around, 0 to 1.
    pub open: f32,
    pub slot: Slot,
    pub hold: Hold,
}

impl Node {
    pub fn new(p: Vec3, slot: Slot, hold: Hold) -> Self {
        Self {
            p,
            cloth: Vec2::ZERO,
            second: -EDGE_RANGE,
            trim: -EDGE_RANGE,
            seam: EDGE_RANGE,
            crease: 0.,
            snow: 0.4,
            open: 1.,
            slot,
            hold,
        }
    }
    pub fn cloth(mut self, around: f32, along: f32) -> Self {
        self.cloth = Vec2::new(around, along);
        self
    }
    pub fn panels(mut self, second: f32, trim: f32) -> Self {
        (self.second, self.trim) = (second, trim);
        self
    }
    pub fn seam(mut self, d: f32) -> Self {
        self.seam = d;
        self
    }
    pub fn crease(mut self, amount: f32) -> Self {
        self.crease = amount;
        self
    }
    pub fn snow(mut self, amount: f32) -> Self {
        self.snow = amount;
        self
    }
    pub fn open(mut self, amount: f32) -> Self {
        self.open = amount;
        self
    }
}

/// Rows of points inside a [`Surface`].
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    first: usize,
    pub rows: usize,
    /// Points in a row. In a tube the last lies on the first.
    pub cols: usize,
}

impl Grid {
    pub fn at(&self, row: usize, col: usize) -> usize {
        debug_assert!(row < self.rows && col < self.cols);
        self.first + row * self.cols + col
    }
    pub fn row(&self, row: usize) -> impl Iterator<Item = usize> + use<> {
        let start = self.first + row * self.cols;
        start..start + self.cols
    }
}

#[derive(Clone, Default)]
pub struct Surface {
    pub nodes: Vec<Node>,
    /// The point that this one is welded to for shape and shading. Welded
    /// points may differ in cloth coordinates and colour.
    twin: Vec<u32>,
    /// Corners in order. A triangle names its last corner twice.
    quads: Vec<[u32; 4]>,
}

impl Surface {
    pub fn add(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.twin.push(self.twin.len() as u32);
        self.nodes.len() - 1
    }

    /// A copy of a point, welded to it.
    pub fn copy(&mut self, of: usize) -> usize {
        self.nodes.push(self.nodes[of]);
        self.twin.push(self.twin[of]);
        self.nodes.len() - 1
    }

    /// Takes in another piece, which stays separate in shape and shading.
    pub fn join(&mut self, other: &Self) {
        let base = self.nodes.len() as u32;
        self.nodes.extend_from_slice(&other.nodes);
        self.twin.extend(other.twin.iter().map(|t| t + base));
        (self.quads).extend(other.quads.iter().map(|q| q.map(|i| i + base)));
    }

    /// Moves a point, and all that are sewn to it, to `p`.
    pub fn pull(&mut self, i: usize, p: Vec3) {
        let root = self.twin[i];
        for (node, _) in (self.nodes.iter_mut().zip(&self.twin)).filter(|(_, t)| **t == root) {
            node.p = p;
        }
    }

    pub fn weld(&mut self, a: usize, b: usize) {
        self.twin[a] = self.twin[b];
    }

    pub fn quad(&mut self, corners: [usize; 4]) {
        self.quads.push(corners.map(|c| c as u32));
    }

    /// Fills the space between the rows of a grid. `skip(row, col)` leaves holes.
    fn fill(&mut self, grid: Grid, skip: impl Fn(usize, usize) -> bool) {
        for r in 0..grid.rows - 1 {
            for c in 0..grid.cols - 1 {
                if !skip(r, c) {
                    self.quad([
                        grid.at(r, c),
                        grid.at(r, c + 1),
                        grid.at(r + 1, c + 1),
                        grid.at(r + 1, c),
                    ]);
                }
            }
        }
    }

    /// Turns the quads added since `from` so that they face `out(centre)`.
    fn face(&mut self, from: usize, out: impl Fn(Vec3) -> Vec3) {
        let sum: f32 = self.quads[from..]
            .iter()
            .map(|q| {
                let [a, b, c, d] = q.map(|i| self.nodes[i as usize].p);
                (c - a).cross(d - b).dot(out((a + b + c + d) * 0.25))
            })
            .sum();
        if sum < 0. {
            for q in &mut self.quads[from..] {
                q.reverse();
            }
        }
    }

    /// A closed tube. `f(row, angle)` gives the points, angle 0 to 2 pi. The
    /// middle of a row must lie inside the tube.
    pub fn tube(&mut self, rows: usize, cols: usize, f: impl FnMut(usize, f32) -> Node) -> Grid {
        self.tube_with_holes(rows, cols, f, |_, _| false)
    }

    pub fn tube_with_holes(
        &mut self,
        rows: usize,
        cols: usize,
        mut f: impl FnMut(usize, f32) -> Node,
        hole: impl Fn(usize, usize) -> bool,
    ) -> Grid {
        let grid = Grid {
            first: self.nodes.len(),
            rows,
            cols: cols + 1,
        };
        let from = self.quads.len();
        let mut middles = Vec::with_capacity(rows);
        for r in 0..rows {
            let mut middle = Vec3::ZERO;
            for c in 0..=cols {
                let node = f(r, TAU * c as f32 / cols as f32);
                let id = self.add(node);
                if c < cols {
                    middle += node.p / cols as f32;
                } else {
                    self.nodes[id].p = self.nodes[grid.at(r, 0)].p;
                    self.weld(id, grid.at(r, 0));
                }
            }
            middles.push(middle);
        }
        self.fill(grid, hole);
        // Each face looks away from the middle of the nearest row.
        self.face(from, |p| {
            let near = (middles.iter())
                .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)));
            p - *near.unwrap()
        });
        grid
    }

    /// An open sheet that looks toward `facing`.
    pub fn sheet(
        &mut self,
        rows: usize,
        cols: usize,
        facing: Vec3,
        mut f: impl FnMut(usize, usize) -> Node,
    ) -> Grid {
        let grid = Grid {
            first: self.nodes.len(),
            rows,
            cols,
        };
        let from = self.quads.len();
        for r in 0..rows {
            for c in 0..cols {
                self.add(f(r, c));
            }
        }
        self.fill(grid, |_, _| false);
        self.face(from, |_| facing);
        grid
    }

    /// Closes the ring of points with a fan to one in the middle, moved out
    /// by `bulge` along `out`.
    pub fn cap(&mut self, ring: &[usize], out: Vec3, bulge: f32) {
        let from = self.quads.len();
        let mut middle = self.nodes[ring[0]];
        middle.p = ring.iter().map(|&i| self.nodes[i].p).sum::<Vec3>() / ring.len() as f32
            + out.normalize_or_zero() * bulge;
        let middle = self.add(middle);
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if a != b {
                self.quad([middle, a, b, b]);
            }
        }
        self.face(from, |_| out);
    }

    /// Turns an open edge in on itself: a crisp lip, then cloth that goes back
    /// inside by `depth` along `inward`. Returns the edge inside the garment.
    pub fn lip(
        &mut self,
        ring: &[usize],
        inward: Vec3,
        depth: f32,
        thick: f32,
        slot: Slot,
    ) -> Vec<usize> {
        let middle = ring.iter().map(|&i| self.nodes[i].p).sum::<Vec3>() / ring.len() as f32;
        let mut rows = [(); 3].map(|()| Vec::with_capacity(ring.len()));
        for (k, &(along, narrow, open)) in
            [(0., 0., 0.75), (0., thick, 0.5), (depth, thick * 2., 0.12)]
                .iter()
                .enumerate()
        {
            for (i, &id) in ring.iter().enumerate() {
                let mut node = self.nodes[id];
                let to = middle - node.p;
                let to = to - inward * to.dot(inward);
                node.p += to.normalize_or_zero() * narrow.min(to.length() * 0.8) + inward * along;
                node.open *= open;
                node.snow = 0.;
                if k > 0 {
                    node.slot = slot;
                }
                let new = self.add(node);
                if i > 0 && self.twin[ring[i]] == self.twin[ring[0]] {
                    self.weld(new, rows[k][0]);
                }
                rows[k].push(new);
            }
        }
        for k in 0..2 {
            let from = self.quads.len();
            for i in 0..ring.len() - 1 {
                self.quad([
                    rows[k][i],
                    rows[k][i + 1],
                    rows[k + 1][i + 1],
                    rows[k + 1][i],
                ]);
            }
            if k == 0 {
                self.face(from, |_| -inward);
            } else {
                self.face(from, |p| middle + inward * depth * 0.5 - p);
            }
        }
        let [_, _, inner] = rows;
        inner
    }

    /// A rounded lump: 0.3 is nearly a box, 1 an ellipsoid.
    pub fn lump(
        &mut self,
        centre: Vec3,
        turn: Quat,
        half: Vec3,
        square: f32,
        [rows, cols]: [usize; 2],
        node: impl Fn(Vec3) -> Node,
    ) -> Grid {
        let bend = |v: f32| v.signum() * v.abs().powf(square);
        let from = self.quads.len();
        let grid = Grid {
            first: self.nodes.len(),
            rows,
            cols: cols + 1,
        };
        for r in 0..rows {
            // The first and last rows are small rings, closed by the fan below.
            let lat = PI * ((r as f32 + 0.25) / (rows as f32 - 0.5) - 0.5);
            for c in 0..=cols {
                let around = TAU * (c as f32 + 0.5) / cols as f32;
                let unit = Vec3::new(
                    bend(lat.cos()) * bend(around.sin()),
                    bend(lat.sin()),
                    bend(lat.cos()) * bend(around.cos()),
                );
                let mut n = node(unit);
                n.p = centre + turn * (unit * half);
                let id = self.add(n);
                if c == cols {
                    self.nodes[id].p = self.nodes[grid.at(r, 0)].p;
                    self.weld(id, grid.at(r, 0));
                }
            }
        }
        self.fill(grid, |_, _| false);
        self.face(from, |p| p - centre);
        let up = turn * Vec3::Y;
        let bottom: Vec<_> = grid.row(0).take(cols).collect();
        let top: Vec<_> = grid.row(rows - 1).take(cols).collect();
        self.cap(&bottom, -up, 0.);
        self.cap(&top, up, 0.);
        grid
    }

    /// A tube along a path of `(place, radius)`, closed at both ends. `flat`
    /// squeezes it along `side`, which is carried along the path.
    pub fn cord(
        &mut self,
        path: &[(Vec3, f32)],
        side: Vec3,
        flat: f32,
        cols: usize,
        mut node: impl FnMut(usize, f32) -> Node,
    ) -> Grid {
        let frames = frames(path.iter().map(|p| p.0), side);
        let grid = self.tube(path.len(), cols, |r, a| {
            let (x, y, _) = frames[r];
            let (p, radius) = path[r];
            let mut n = node(r, a);
            n.p = p + (x * a.sin() * flat + y * a.cos()) * radius;
            n
        });
        let (first, last) = (frames[0].2, frames[path.len() - 1].2);
        let bottom: Vec<_> = grid.row(0).take(cols).collect();
        let top: Vec<_> = grid.row(path.len() - 1).take(cols).collect();
        self.cap(&bottom, -first, path[0].1 * 0.35);
        self.cap(&top, last, path[path.len() - 1].1 * 0.35);
        grid
    }

    /// Grows a limb from the ring of points `from`: `shape(row, angle)` gives
    /// the wanted points, `angle` 0 along `up` and a quarter turn along
    /// `across`. `reach[row]` is how far a row has left the ring behind, 0 to 1.
    pub fn branch(
        &mut self,
        from: &[usize],
        [up, across]: [Vec3; 2],
        reach: &[f32],
        shape: impl Fn(usize, f32) -> Vec3,
        node: impl Fn(usize, f32, Vec3) -> Node,
    ) -> Grid {
        let n = from.len();
        let ring: Vec<Vec3> = from.iter().map(|&i| self.nodes[i].p).collect();
        let middle = ring.iter().sum::<Vec3>() / n as f32;
        let mut angles: Vec<f32> = (ring.iter())
            .map(|&p| (p - middle).dot(across).atan2((p - middle).dot(up)))
            .collect();
        // Unwind, so that they run on around the ring, in either direction.
        for i in 1..n {
            let d = angles[i] - angles[i - 1];
            angles[i] -= (d / TAU).round() * TAU;
        }
        let turn = (angles[n - 1] - angles[0]).signum();
        let even = |i: usize| angles[0] + turn * TAU * i as f32 / n as f32;
        let mean = (0..n).map(|i| angles[i] - even(i)).sum::<f32>() / n as f32;
        let grid = Grid {
            first: self.nodes.len(),
            rows: reach.len() + 1,
            cols: n + 1,
        };
        let start = self.quads.len();
        let mut middles = vec![];
        for r in 0..=reach.len() {
            let mut sum = Vec3::ZERO;
            for i in 0..=n {
                let k = i % n;
                let whole = if i == n { turn * TAU } else { 0. };
                if r == 0 {
                    let id = self.copy(from[k]);
                    let p = self.nodes[id].p;
                    self.nodes[id] = Node {
                        p,
                        hold: self.nodes[id].hold,
                        ..node(0, angles[k] + whole, p)
                    };
                    sum += p;
                    continue;
                }
                let t = reach[r - 1];
                let angle = mix(angles[k], even(k) + mean, step(0.3, 1., t));
                let p = ring[k].lerp(shape(r - 1, angle), t);
                let id = self.add(node(r, angle + whole, p));
                self.nodes[id].p = p;
                sum += p;
                if i == n {
                    self.weld(id, grid.at(r, 0));
                }
            }
            middles.push(sum / (n + 1) as f32);
        }
        self.fill(grid, |_, _| false);
        self.face(start, |p| {
            let near = (middles.iter())
                .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)));
            p - *near.unwrap()
        });
        grid
    }

    /// A flat strap along `(place, outward)` points with crisp edges.
    pub fn strap(
        &mut self,
        path: &[(Vec3, Vec3)],
        width: impl Fn(f32) -> f32,
        thick: f32,
        mut node: impl FnMut(usize) -> Node,
    ) {
        let n = path.len();
        let mut along = 0.;
        let mut rows = Vec::with_capacity(n);
        for r in 0..n {
            let ahead = path[(r + 1).min(n - 1)].0 - path[r.saturating_sub(1)].0;
            let (p, out) = path[r];
            let out = (out - ahead * out.dot(ahead) / ahead.length_squared().max(1e-9))
                .normalize_or(Vec3::Z);
            let side = ahead.cross(out).normalize_or(Vec3::X);
            if r > 0 {
                along += p.distance(path[r - 1].0);
            }
            rows.push((p, side, out, along, node(r)));
        }
        let half = |r: usize| width(r as f32 / (n - 1) as f32) * 0.5;
        // Top, then the two sides. The bottom is never seen.
        for (from, to) in [
            (Vec2::new(-1., 1.), Vec2::new(1., 1.)),
            (Vec2::new(1., 1.), Vec2::new(1., -1.)),
            (Vec2::new(-1., -1.), Vec2::new(-1., 1.)),
        ] {
            let middle = (from + to) * 0.5;
            let start = self.quads.len();
            let grid = Grid {
                first: self.nodes.len(),
                rows: n,
                cols: 2,
            };
            for (r, &(p, side, out, along, base)) in rows.iter().enumerate() {
                for at in [from, to] {
                    let mut node = base;
                    node.p = p + side * at.x * half(r) + out * at.y.max(-0.5) * thick;
                    node.cloth = Vec2::new(at.x * half(r), along);
                    if middle.y > 0. {
                        node.seam = 0.004 - half(r).min(0.004) + node.seam.min(EDGE_RANGE);
                    }
                    self.add(node);
                }
            }
            self.fill(grid, |_, _| false);
            let (_, side, out, _, _) = rows[n / 2];
            self.face(start, |_| side * middle.x + out * middle.y);
        }
    }

    /// Sum of the neighbours of every weld and their number.
    fn neighbours(&self) -> Vec<(Vec3, f32)> {
        let mut out = vec![(Vec3::ZERO, 0.); self.nodes.len()];
        for q in &self.quads {
            for i in 0..4 {
                let (a, b) = (q[i], q[(i + 1) % 4]);
                if a != b {
                    let (a, b) = (self.twin[a as usize], self.twin[b as usize]);
                    out[a as usize].0 += self.nodes[b as usize].p;
                    out[a as usize].1 += 1.;
                    out[b as usize].0 += self.nodes[a as usize].p;
                    out[b as usize].1 += 1.;
                }
            }
        }
        out
    }

    /// Relaxes the shape. `amount(node)` is 0 to 1, 0 holds the point still.
    pub fn smooth(&mut self, times: usize, amount: impl Fn(&Node) -> f32) {
        let amounts: Vec<f32> = self.nodes.iter().map(&amount).collect();
        for _ in 0..times {
            let near = self.neighbours();
            for i in 0..self.nodes.len() {
                let root = self.twin[i] as usize;
                let (sum, n) = near[root];
                if root == i && n > 0. {
                    self.nodes[i].p = self.nodes[i].p.lerp(sum / n, amounts[i]);
                }
            }
            self.gather();
        }
    }

    /// Lets every point be held a little more like its neighbours.
    pub fn soften_hold(&mut self, times: usize, amount: impl Fn(&Node) -> f32) {
        let amounts: Vec<f32> = self.nodes.iter().map(&amount).collect();
        for _ in 0..times {
            let mut all: Vec<Pull> = Vec::new();
            all.resize_with(self.nodes.len(), Pull::default);
            for q in &self.quads {
                for i in 0..4 {
                    let (a, b) = (q[i], q[(i + 1) % 4]);
                    if a == b {
                        continue;
                    }
                    let (a, b) = (
                        self.twin[a as usize] as usize,
                        self.twin[b as usize] as usize,
                    );
                    for (to, from) in [(a, b), (b, a)] {
                        if amounts[to] > 0. {
                            all[to].add_hold(&self.nodes[from].hold, 1.);
                        }
                    }
                }
            }
            for (i, sum) in all.into_iter().enumerate() {
                if sum.count > 0 {
                    self.nodes[i].hold = self.nodes[i].hold.mix(sum.strongest(), amounts[i]);
                }
            }
            for i in 0..self.nodes.len() {
                self.nodes[i].hold = self.nodes[self.twin[i] as usize].hold;
            }
        }
    }

    /// Puts welded points back on top of each other.
    fn gather(&mut self) {
        for i in 0..self.nodes.len() {
            self.nodes[i].p = self.nodes[self.twin[i] as usize].p;
        }
    }

    pub fn normals(&self) -> Vec<Vec3> {
        let mut sum = vec![Vec3::ZERO; self.nodes.len()];
        for q in &self.quads {
            let [a, b, c, d] = q.map(|i| self.nodes[i as usize].p);
            let n = (c - a).cross(d - b);
            for i in q {
                sum[self.twin[*i as usize] as usize] += n;
            }
        }
        (0..self.nodes.len())
            .map(|i| sum[self.twin[i] as usize].normalize_or(Vec3::Y))
            .collect()
    }

    /// Pushes points out along their normals by `f(node)`, m.
    pub fn puff(&mut self, f: impl Fn(&Node, Vec3) -> f32) {
        let normals = self.normals();
        for i in 0..self.nodes.len() {
            if self.twin[i] as usize == i {
                let by = f(&self.nodes[i], normals[i]);
                self.nodes[i].p += normals[i] * by;
            }
        }
        self.gather();
    }

    /// Adds the triangles to a mesh. Quads bend along their shorter diagonal.
    pub fn sew(&self, mesh: &mut SkinMesh) {
        let base = mesh.vertices.len() as u32;
        let normals = self.normals();
        let unit = |v: f32| (v.clamp(-1., 1.) * 32767.).round() as i16;
        for (node, n) in self.nodes.iter().zip(&normals) {
            let (joints, weights) = node.hold.packed();
            // A jacket and its sleeves share a material. Use the binding
            // to keep the arms, gloves and poles in a chest camera.
            let under_lens = joints[0] <= Bone::ClavicleL as u8
                || joints[0] == Bone::ClavicleR as u8
                || joints[0] >= Bone::Pack as u8
                || matches!(
                    node.slot,
                    Slot::Pack | Slot::PackTrim | Slot::Scarf | Slot::Hood
                );
            mesh.vertices.push(SkinVertex {
                position: node.p.to_array(),
                normal: [unit(n.x), unit(n.y), unit(n.z), unit(node.open)],
                cloth: node.cloth.to_array(),
                edge: [
                    unit(node.second / EDGE_RANGE),
                    unit(node.trim / EDGE_RANGE),
                    unit(node.seam / EDGE_RANGE),
                    unit(node.crease),
                ],
                slot: [
                    node.slot as u8,
                    (node.snow.clamp(0., 1.) * 255.) as u8,
                    u8::from(under_lens),
                    if (Bone::SkiL0 as u8..=Bone::SkiL6 as u8).contains(&joints[0]) {
                        1
                    } else if (Bone::SkiR0 as u8..=Bone::SkiR6 as u8).contains(&joints[0]) {
                        2
                    } else {
                        0
                    },
                ],
                joints,
                weights,
            });
        }
        for q in &self.quads {
            // A face is of one stuff, which its corners must agree on.
            let slot = q
                .iter()
                .map(|&i| self.nodes[i as usize].slot as u8)
                .max()
                .unwrap_or(0);
            let [a, b, c, d] = q.map(|i| {
                let mut vertex = mesh.vertices[(i + base) as usize];
                if vertex.slot[0] == slot {
                    return i + base;
                }
                vertex.slot[0] = slot;
                mesh.vertices.push(vertex);
                mesh.vertices.len() as u32 - 1
            });
            if c == d {
                mesh.indices.extend([a, b, c]);
                continue;
            }
            let p = q.map(|i| self.nodes[i as usize].p);
            if p[0].distance_squared(p[2]) <= p[1].distance_squared(p[3]) {
                mesh.indices.extend([a, b, c, a, c, d]);
            } else {
                mesh.indices.extend([a, b, d, b, c, d]);
            }
        }
    }
}

/// Side, up and forward of every point of a path, turned as little as possible
/// from one to the next.
pub fn frames(path: impl Iterator<Item = Vec3>, side: Vec3) -> Vec<(Vec3, Vec3, Vec3)> {
    let path: Vec<Vec3> = path.collect();
    let n = path.len();
    let mut side = side;
    (0..n)
        .map(|i| {
            let ahead =
                (path[(i + 1).min(n - 1)] - path[i.saturating_sub(1)]).normalize_or(Vec3::Y);
            side = (side - ahead * side.dot(ahead)).normalize_or(ahead.any_orthonormal_vector());
            (side, ahead.cross(side), ahead)
        })
        .collect()
}

pub fn step(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Smooth noise from 0 to 1 with features about 1 apart.
pub fn noise(p: Vec2) -> f32 {
    let hash = |x: i32, y: i32| {
        let mut h = (x as u32)
            .wrapping_mul(0x8da6_b343)
            .wrapping_add((y as u32).wrapping_mul(0xd816_3841));
        h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec2::splat(3.) - f * 2.);
    let (x, y) = (i.x as i32, i.y as i32);
    mix(
        mix(hash(x, y), hash(x + 1, y), u.x),
        mix(hash(x, y + 1), hash(x + 1, y + 1), u.x),
        u.y,
    )
}

/// Loose cloth around a limb, from about -0.5 to 0.5: coherent circumferential
/// compression pleats that wrap smoothly around `at.x` and stack along `at.y`,
/// avoiding high-frequency triangle faceting on coarse meshes.
pub fn gather(at: Vec2) -> f32 {
    let phase =
        at.y * 26. + 2.2 * (at.x * 4.5).sin() + 1.6 * noise(Vec2::new(at.x * 2.2, at.y * 5.5));
    let pleat = phase.sin();
    let second = (phase * 1.85 + 1.1).sin();
    let mod_env = 0.55 + 0.45 * noise(Vec2::new(at.x * 2.8 + 4., at.y * 6.2 + 2.));
    (0.68 * pleat + 0.24 * second * second - 0.12) * mod_env * 0.65
}

/// The value at `x` of a smooth line through `(place, value)` points.
pub fn curve(points: &[(f32, f32)], x: f32) -> f32 {
    let n = points.len();
    let i = (1..n - 1).find(|&i| x < points[i].0).unwrap_or(n - 1);
    let (x0, y0) = points[i - 1];
    let (x1, y1) = points[i];
    let t = ((x - x0) / (x1 - x0)).clamp(0., 1.);
    let slope = |i: usize| {
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(n - 1)]);
        (b.1 - a.1) / (b.0 - a.0)
    };
    let (m0, m1) = (slope(i - 1) * (x1 - x0), slope(i) * (x1 - x0));
    let (t2, t3) = (t * t, t * t * t);
    (2. * t3 - 3. * t2 + 1.) * y0
        + (t3 - 2. * t2 + t) * m0
        + (3. * t2 - 2. * t3) * y1
        + (t3 - t2) * m1
}
