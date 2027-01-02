//! From a field of distances to triangles: surface nets on a grid whose lines
//! may lie closer where there is more to see, every corner then moved onto the
//! surface; a cut along any other field; and thinning, which leaves the
//! corners where the surface bends.

use glam::Vec3;
use std::collections::BTreeMap;

const NONE: u32 = u32::MAX;
/// Cells of a block that is skipped as a whole when it is far from the surface.
const BLOCK: usize = 4;

#[derive(Clone, Debug, Default)]
pub struct Skin {
    pub p: Vec<Vec3>,
    pub n: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
}

/// Lines of a grid from `from` to `to`, `gap(x)` apart.
pub fn lines(from: f32, to: f32, gap: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut out = vec![from];
    let mut x = from;
    while x < to {
        x += gap(x);
        out.push(x);
    }
    out
}

/// Value and unit slope of a field from four samples round a point.
#[inline]
pub fn slope(f: &impl Fn(Vec3) -> f32, p: Vec3, e: f32) -> (f32, Vec3, f32) {
    const K: [Vec3; 4] = [
        Vec3::new(1., -1., -1.),
        Vec3::new(-1., -1., 1.),
        Vec3::new(-1., 1., -1.),
        Vec3::new(1., 1., 1.),
    ];
    let mut n = Vec3::ZERO;
    let mut mean = 0.;
    for k in K {
        let v = f(p + k * e);
        n += k * v;
        mean += v * 0.25;
    }
    let long = n.length().max(1e-9);
    (mean, n / long, long / (4. * e))
}

/// Moves a point onto the surface, by at most `most`.
pub fn settle(f: &impl Fn(Vec3) -> f32, p: Vec3, most: f32) -> (Vec3, Vec3) {
    let fine = (most * 0.22).clamp(0.0007, 0.0025);
    let (d, n, steep) = slope(f, p, fine * 1.6);
    let q = p - n * (d / steep.max(0.35)).clamp(-most, most);
    let (d, n, steep) = slope(f, q, fine);
    (q - n * (d / steep.max(0.35)).clamp(-most, most), n)
}

impl Skin {
    pub fn net(axes: [&[f32]; 3], f: &impl Fn(Vec3) -> f32) -> Self {
        let n = axes.map(|a| a.len());
        let at = |i: usize, j: usize, k: usize| (k * n[1] + j) * n[0] + i;
        let mut value = vec![f32::NAN; n[0] * n[1] * n[2]];
        let mut cell = vec![NONE; value.len()];
        let corner = |c: [usize; 3]| Vec3::new(axes[0][c[0]], axes[1][c[1]], axes[2][c[2]]);
        let mut todo = vec![];
        let blocks = n.map(|n| (n - 1).div_ceil(BLOCK));
        for bk in 0..blocks[2] {
            for bj in 0..blocks[1] {
                for bi in 0..blocks[0] {
                    let low = [bi * BLOCK, bj * BLOCK, bk * BLOCK];
                    let high: [usize; 3] = std::array::from_fn(|a| (low[a] + BLOCK).min(n[a] - 1));
                    let (a, b) = (corner(low), corner(high));
                    let reach = (b - a).length() * 0.5;
                    if f((a + b) * 0.5).abs() > reach * 1.25 + 0.004 {
                        continue;
                    }
                    // The same once more for each eighth of the block. Its
                    // middle is a corner of the net, so nothing is wasted.
                    for part in 0..8 {
                        let low: [usize; 3] =
                            std::array::from_fn(|a| low[a] + (part >> a & 1) * (BLOCK / 2));
                        let high: [usize; 3] =
                            std::array::from_fn(|a| (low[a] + BLOCK / 2).min(high[a]));
                        if (0..3).any(|a| low[a] >= high[a]) {
                            continue;
                        }
                        let mid: [usize; 3] = std::array::from_fn(|a| (low[a] + 1).min(high[a]));
                        let v = &mut value[at(mid[0], mid[1], mid[2])];
                        if v.is_nan() {
                            *v = f(corner(mid));
                        }
                        let reach = (0..8)
                            .map(|c| {
                                let end = std::array::from_fn(|a| {
                                    if c >> a & 1 > 0 { high[a] } else { low[a] }
                                });
                                corner(end).distance(corner(mid))
                            })
                            .fold(0f32, f32::max);
                        if v.abs() > reach * 1.25 + 0.003 {
                            continue;
                        }
                        for k in low[2]..high[2] {
                            for j in low[1]..high[1] {
                                todo.extend((low[0]..high[0]).map(|i| [i, j, k]));
                            }
                        }
                    }
                }
            }
        }
        let mut out = Self::default();
        let mut cells = vec![];
        let mut next = 0;
        while let Some(&[i, j, k]) = todo.get(next) {
            next += 1;
            if cell[at(i, j, k)] != NONE {
                continue;
            }
            let v: [f32; 8] = std::array::from_fn(|c| {
                let c = [i + (c & 1), j + (c >> 1 & 1), k + (c >> 2)];
                let v = &mut value[at(c[0], c[1], c[2])];
                if v.is_nan() {
                    *v = f(corner(c));
                }
                *v
            });
            let inside = v.iter().filter(|v| **v < 0.).count();
            if inside == 0 || inside == 8 {
                continue;
            }
            let (mut sum, mut count) = (Vec3::ZERO, 0.);
            for a in 0..3 {
                for c in (0..8).filter(|c| c >> a & 1 == 0) {
                    let d = c | 1 << a;
                    if (v[c] < 0.) != (v[d] < 0.) {
                        let mut q = Vec3::new((c & 1) as f32, (c >> 1 & 1) as f32, (c >> 2) as f32);
                        q[a] = v[c] / (v[c] - v[d]);
                        sum += q;
                        count += 1.;
                    }
                }
            }
            let q = sum / count;
            let along = |a: usize, i: usize| axes[a][i] + (axes[a][i + 1] - axes[a][i]) * q[a];
            let p = Vec3::new(along(0, i), along(1, j), along(2, k));
            let most = (axes[0][i + 1] - axes[0][i])
                .max(axes[1][j + 1] - axes[1][j])
                .max(axes[2][k + 1] - axes[2][k]);
            // One step here. What thinning leaves takes the rest.
            let (d, normal, steep) = slope(f, p, (most * 0.13).clamp(0.0007, 0.0025));
            let most = most * 0.6;
            let p = p - normal * (d / steep.max(0.35)).clamp(-most, most);
            cell[at(i, j, k)] = out.p.len() as u32;
            out.p.push(p);
            out.n.push(normal);
            cells.push([i, j, k]);
            // Where a fold is steep the field says more than the distance, and a block
            // was skipped too soon. The surface leads there through a side of this cell.
            for a in 0..3 {
                for up in 0..2 {
                    let mut on = [i, j, k];
                    on[a] = (on[a] + 2 * up).wrapping_sub(1);
                    if on[a] >= n[a] - 1 || cell[at(on[0], on[1], on[2])] != NONE {
                        continue;
                    }
                    let side = (0..8).filter(|c| c >> a & 1 == up);
                    let inside = side.filter(|&c| v[c] < 0.).count();
                    if inside % 4 != 0 {
                        todo.push(on);
                    }
                }
            }
        }
        let skip = [1, n[0], n[0] * n[1]];
        for c in cells {
            let here = at(c[0], c[1], c[2]);
            for a in 0..3 {
                let (b, d) = ((a + 1) % 3, (a + 2) % 3);
                if c[b] == 0 || c[d] == 0 {
                    continue;
                }
                let (from, to) = (value[here], value[here + skip[a]]);
                if (from < 0.) == (to < 0.) {
                    continue;
                }
                let q = [
                    here,
                    here - skip[b],
                    here - skip[b] - skip[d],
                    here - skip[d],
                ];
                let mut q = q.map(|i| cell[i]);
                if q.contains(&NONE) {
                    continue;
                }
                if from >= 0. {
                    q.reverse();
                }
                let far = |i: usize, j: usize| {
                    let (i, j) = (q[i] as usize, q[j] as usize);
                    out.p[i].distance_squared(out.p[j]) * (2. - out.n[i].dot(out.n[j]))
                };
                if far(0, 2) <= far(1, 3) {
                    out.tris.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
                } else {
                    out.tris.extend([[q[0], q[1], q[3]], [q[1], q[2], q[3]]]);
                }
            }
        }
        out
    }

    /// Puts the corners that are left exactly on the surface. Those of an open
    /// edge stay on their line.
    pub fn rest(&mut self, f: &impl Fn(Vec3) -> f32) {
        let mut open = vec![false; self.p.len()];
        for i in self.loops().into_iter().flatten() {
            open[i as usize] = true;
        }
        for (i, (p, n)) in self.p.iter_mut().zip(&mut self.n).enumerate() {
            let (q, m) = settle(f, *p, 0.005);
            *n = m;
            if !open[i] {
                *p = q;
            }
        }
    }

    /// Ways out as they are over a stretch of `reach` to all sides, for cloth
    /// whose folds are finer than its triangles: light then runs over them softly.
    pub fn soften(&mut self, f: &impl Fn(Vec3) -> f32, reach: f32) {
        for (p, n) in self.p.iter().zip(&mut self.n) {
            *n = slope(f, *p, reach * 0.58).1;
        }
    }

    /// The same over a share of the edges that meet at each corner, `most` at the most: no
    /// fold is too fine for the triangles that show it, and none of these seems flat.
    pub fn soften_by(&mut self, f: &impl Fn(Vec3) -> f32, share: f32, most: f32) {
        let mut edges = vec![(0f32, 0f32); self.p.len()];
        for t in &self.tris {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let long = self.p[a as usize].distance(self.p[b as usize]);
                for i in [a, b] {
                    let e = &mut edges[i as usize];
                    *e = (e.0 + long, e.1 + 1.);
                }
            }
        }
        for ((p, n), (long, count)) in self.p.iter().zip(&mut self.n).zip(edges) {
            *n = slope(f, *p, (long / count.max(1.) * share).clamp(0.003, most)).1;
        }
    }

    /// Triangles round every corner, as starts into one list.
    fn fans(&self) -> (Vec<u32>, Vec<u32>) {
        let mut start = vec![0u32; self.p.len() + 1];
        for t in &self.tris {
            for &i in t {
                start[i as usize + 1] += 1;
            }
        }
        for i in 0..self.p.len() {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut list = vec![0; self.tris.len() * 3];
        for (t, tri) in self.tris.iter().enumerate() {
            for &i in tri {
                list[fill[i as usize] as usize] = t as u32;
                fill[i as usize] += 1;
            }
        }
        (start, list)
    }

    /// Open edges put end to end, each loop once. No opening of a garment is so small
    /// as those left out.
    pub fn loops(&self) -> Vec<Vec<u32>> {
        let mut rings = self.rings();
        rings.retain(|r| r.len() > 5);
        rings
    }

    /// The same with the smallest, which are holes.
    pub fn rings(&self) -> Vec<Vec<u32>> {
        let mut edges = std::collections::BTreeSet::new();
        for t in &self.tris {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if !edges.remove(&(b, a)) {
                    edges.insert((a, b));
                }
            }
        }
        let mut out = vec![];
        while let Some(&(first, _)) = edges.first() {
            let mut ring = vec![];
            let mut i = first;
            // Where two loops touch, more than one edge goes on.
            while let Some(&(_, j)) = edges.range((i, 0)..=(i, u32::MAX)).next() {
                edges.remove(&(i, j));
                ring.push(i);
                i = j;
            }
            out.push(ring);
        }
        out
    }

    /// Takes away what lies where `out` is positive and moves the new edge
    /// onto the line where it is 0.
    pub fn cut(&mut self, f: &impl Fn(Vec3) -> f32, out: &impl Fn(Vec3) -> f32) {
        let side: Vec<f32> = self.p.iter().map(|&p| out(p)).collect();
        self.tris.retain(|t| {
            let d = t.map(|i| side[i as usize]);
            d[0] + d[1] + d[2] < 0.
        });
        let mut open = vec![false; self.p.len()];
        for ring in self.loops() {
            for i in ring {
                open[i as usize] = true;
            }
        }
        for i in 0..self.p.len() {
            // Only edges that this cut has made.
            if !open[i] || side[i].abs() > 0.05 {
                continue;
            }
            let mut p = self.p[i];
            for _ in 0..3 {
                let (d, n, steep) = slope(out, p, 0.001);
                p -= n * (d / steep.max(0.3));
                let (d, n, steep) = slope(f, p, 0.0025);
                p -= n * (d / steep.max(0.35)).clamp(-0.01, 0.01);
                self.n[i] = n;
            }
            self.p[i] = p;
        }
        self.pack();
    }

    /// Puts an edge wherever `along` is 0, so that what bends there, as the
    /// distance to a line does, stays true inside of every triangle.
    pub fn crease(&mut self, along: &impl Fn(Vec3) -> f32) {
        // A corner this close counts as on the line, or slivers would come of it.
        const ON: f32 = 0.002;
        let mut side: Vec<f32> = (self.p.iter())
            .map(|&p| along(p))
            .map(|d| if d.abs() < ON { 0. } else { d })
            .collect();
        let mut between = BTreeMap::new();
        for t in std::mem::take(&mut self.tris) {
            // Each triangle as a loop of corners, with new ones where it crosses.
            let mut halves = [vec![], vec![]];
            for k in 0..3 {
                let (i, j) = (t[k], t[(k + 1) % 3]);
                let (a, b) = (side[i as usize], side[j as usize]);
                if a >= 0. {
                    halves[0].push(i);
                }
                if a <= 0. {
                    halves[1].push(i);
                }
                if a * b < 0. {
                    let mid = *between.entry((i.min(j), i.max(j))).or_insert_with(|| {
                        let part = a / (a - b);
                        let [i, j] = [i, j].map(|i| i as usize);
                        self.p.push(self.p[i].lerp(self.p[j], part));
                        self.n
                            .push(self.n[i].lerp(self.n[j], part).normalize_or(self.n[i]));
                        side.push(0.);
                        self.p.len() as u32 - 1
                    });
                    halves[0].push(mid);
                    halves[1].push(mid);
                }
            }
            if t.iter().all(|&i| side[i as usize] == 0.) {
                self.tris.push(t);
                continue;
            }
            for half in halves {
                for k in 2..half.len() {
                    self.tris.push([half[0], half[k - 1], half[k]]);
                }
            }
        }
    }

    /// Forgets corners that no triangle uses. Gives the old places of the rest.
    fn pack(&mut self) -> Vec<u32> {
        let mut to = vec![NONE; self.p.len()];
        let mut left = vec![];
        let (mut p, mut n) = (vec![], vec![]);
        for t in &mut self.tris {
            for i in t {
                let old = *i as usize;
                if to[old] == NONE {
                    to[old] = p.len() as u32;
                    left.push(*i);
                    p.push(self.p[old]);
                    n.push(self.n[old]);
                }
                *i = to[old];
            }
        }
        (self.p, self.n) = (p, n);
        left
    }

    /// Takes corners away until about `target` triangles are left, those on
    /// flat ground first. `keep(p)` over 1 holds on to a place for longer. Gives
    /// the old places of the corners that are left.
    pub fn thin(&mut self, target: usize, keep: impl Fn(Vec3) -> f32) -> Vec<u32> {
        if self.tris.len() <= target {
            return self.pack();
        }
        let mut open = vec![false; self.p.len()];
        for ring in self.loops() {
            for i in ring {
                open[i as usize] = true;
            }
        }
        // Squared distance to all planes met so far, as ten numbers.
        let plane = |n: Vec3, p: Vec3, w: f32| -> [f32; 10] {
            let d = -n.dot(p);
            [
                n.x * n.x,
                n.x * n.y,
                n.x * n.z,
                n.x * d,
                n.y * n.y,
                n.y * n.z,
                n.y * d,
                n.z * n.z,
                n.z * d,
                d * d,
            ]
            .map(|v| v * w)
        };
        let add = |a: &mut [f32; 10], b: &[f32; 10]| a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
        // Around a middle near by, so that single precision will do.
        let middle = self.p.iter().sum::<Vec3>() / self.p.len() as f32;
        let mut quadric: Vec<[f32; 10]> = (self.p.iter().zip(&self.n))
            .map(|(&p, &n)| plane(n, p - middle, 1.))
            .collect();
        for t in &self.tris {
            let [a, b, c] = t.map(|i| self.p[i as usize]);
            let n = (b - a).cross(c - a).normalize_or_zero();
            for &i in t {
                add(&mut quadric[i as usize], &plane(n, a - middle, 0.33));
            }
        }
        let weight: Vec<f32> = self.p.iter().map(|&p| keep(p)).collect();
        let mut limit = 2e-8;
        for _ in 0..22 {
            let (start, list) = self.fans();
            let mut held = open.clone();
            let mut left = self.tris.len();
            let mut dead = vec![false; self.tris.len()];
            let mut ring: Vec<u32> = vec![];
            let mut other: Vec<u32> = vec![];
            for v in 0..self.p.len() as u32 {
                let fan = &list[start[v as usize] as usize..start[v as usize + 1] as usize];
                if held[v as usize] || fan.is_empty() || left <= target {
                    continue;
                }
                ring.clear();
                for &t in fan {
                    for i in self.tris[t as usize] {
                        if i != v && !ring.contains(&i) {
                            ring.push(i);
                        }
                    }
                }
                let p = self.p[v as usize];
                let mut best = (f32::MAX, NONE);
                for &u in &ring {
                    let q = self.p[u as usize];
                    let e = q - middle;
                    let k = &quadric[v as usize];
                    let bent = k[0] * e.x * e.x
                        + 2. * (k[1] * e.x * e.y + k[2] * e.x * e.z + k[3] * e.x)
                        + k[4] * e.y * e.y
                        + 2. * (k[5] * e.y * e.z + k[6] * e.y)
                        + k[7] * e.z * e.z
                        + 2. * k[8] * e.z
                        + k[9];
                    let long = p.distance_squared(q);
                    let turned = 1. - self.n[v as usize].dot(self.n[u as usize]);
                    let cost = (bent.abs() + long * (0.0025 + 0.04 * turned)) * weight[v as usize];
                    if cost < best.0 {
                        best = (cost, u);
                    }
                }
                let (cost, u) = best;
                if cost > limit || held[u as usize] && !open[u as usize] {
                    continue;
                }
                // One ring must stay one ring.
                other.clear();
                for &t in &list[start[u as usize] as usize..start[u as usize + 1] as usize] {
                    if !dead[t as usize] {
                        other.extend(self.tris[t as usize].iter().filter(|i| **i != u));
                    }
                }
                if ring.iter().filter(|i| other.contains(i)).count() != 2 {
                    continue;
                }
                let q = self.p[u as usize];
                let fine = fan.iter().all(|&t| {
                    let tri = self.tris[t as usize];
                    if tri.contains(&u) {
                        return true;
                    }
                    let old = tri.map(|i| self.p[i as usize]);
                    let new = tri.map(|i| if i == v { q } else { self.p[i as usize] });
                    let face = |c: [Vec3; 3]| (c[1] - c[0]).cross(c[2] - c[0]);
                    let (a, b) = (face(old), face(new));
                    let edge = (new[1] - new[0])
                        .length_squared()
                        .max((new[2] - new[1]).length_squared())
                        .max((new[0] - new[2]).length_squared());
                    let area = b.length();
                    // It still faces the way the surface does at its corners.
                    let faces = tri
                        .iter()
                        .all(|&i| b.dot(self.n[if i == v { u } else { i } as usize]) > 0.2 * area);
                    a.dot(b) > 0.5 * a.length() * area && area > 0.18 * edge && faces
                });
                if !fine {
                    continue;
                }
                for &t in fan {
                    let tri = &mut self.tris[t as usize];
                    if tri.contains(&u) {
                        dead[t as usize] = true;
                        left -= 1;
                    } else {
                        tri.iter_mut().filter(|i| **i == v).for_each(|i| *i = u);
                    }
                }
                let sum = quadric[v as usize];
                add(&mut quadric[u as usize], &sum);
                held[u as usize] = true;
                ring.iter().for_each(|&i| held[i as usize] = true);
            }
            let mut dead = dead.into_iter();
            self.tris.retain(|_| !dead.next().unwrap_or(false));
            if left <= target {
                break;
            }
            limit *= 2.2;
        }
        self.pack()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ball(p: Vec3) -> f32 {
        p.length() - 0.2
    }

    #[test]
    fn a_ball_is_round_and_closed() {
        let axis = lines(-0.25, 0.25, |_| 0.02);
        let mut skin = Skin::net([&axis, &axis, &axis], &ball);
        assert!(skin.rings().is_empty());
        let all = skin.tris.len();
        skin.thin(all / 2, |_| 1.);
        assert!(skin.rings().is_empty() && skin.tris.len() < all * 11 / 20);
        for (p, n) in skin.p.iter().zip(&skin.n) {
            assert!((p.length() - 0.2).abs() < 5e-4 && n.dot(p.normalize()) > 0.99);
        }
        for t in &skin.tris {
            let [a, b, c] = t.map(|i| skin.p[i as usize]);
            assert!((b - a).cross(c - a).dot(a) > 0.);
        }
    }

    #[test]
    fn a_steep_fold_leaves_no_hole() {
        let axis = lines(-0.25, 0.25, |_| 0.0165);
        let deep = |p: Vec3| ball(p) * 2.4 + 0.02 * (p.y * 90.).sin();
        let skin = Skin::net([&axis, &axis, &axis], &deep);
        assert!(!skin.tris.is_empty() && skin.rings().is_empty());
    }

    #[test]
    fn a_cut_leaves_one_edge_on_its_line() {
        let axis = lines(-0.25, 0.25, |_| 0.02);
        let mut skin = Skin::net([&axis, &axis, &axis], &ball);
        skin.cut(&ball, &|p| p.y - 0.05);
        let loops = skin.loops();
        assert_eq!(loops.len(), 1);
        for &i in &loops[0] {
            assert!((skin.p[i as usize].y - 0.05).abs() < 2e-3);
        }
    }
}
