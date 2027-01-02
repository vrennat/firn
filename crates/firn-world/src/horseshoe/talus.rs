//! Snow bridges narrow grooves at the feet of steep rock faces. The
//! marked lines and the engineered cuts keep their surveyed grade.
use super::Mountainside;
use crate::generate::{BUILT, GROOM, TRAIL};
use firn_sim::math::smoothstep as ease;

pub(super) fn pack(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    let mut keep = vec![false; m * m];
    // The shaped park banks, lift benches and two larger bowls are
    // deliberate. Neither bowl drains across the adjacent run.
    for (i, cell) in keep.iter_mut().enumerate() {
        let (x, z) = ((i % m) * 4, (i / m) * 4);
        *cell = (x <= 1080 && (1000..=2680).contains(&z))
            || ((3080..=3320).contains(&x) && (2090..=2340).contains(&z));
    }
    for d in 0..side.mountain.drops.len() {
        for (x, z) in side.mountain.route(d) {
            let (i, j) = ((x / 4.).round() as usize, (z / 4.).round() as usize);
            for a in j.saturating_sub(5)..=(j + 5).min(m - 1) {
                for b in i.saturating_sub(5)..=(i + 5).min(m - 1) {
                    if a.abs_diff(j).pow(2) + b.abs_diff(i).pow(2) <= 25 {
                        keep[a * m + b] = true;
                    }
                }
            }
        }
    }
    // A steep face within twelve metres can shed snow into this
    // cell. Leave lakes, station pads and the prepared pistes alone.
    let h = &mut side.ground;
    let mut apron = Vec::new();
    for j in 6..n - 6 {
        for i in 6..n - 6 {
            let k = j * n + i;
            let cell = j.div_ceil(2) * m + i.div_ceil(2);
            if h[k] < 1830. || keep[cell] || side.mask[cell] & (BUILT | GROOM | TRAIL) != 0 {
                continue;
            }
            let high = [6, 6 * n, 4 * n - 4, 4 * n + 4]
                .into_iter()
                .map(|d| h[k - d].max(h[k + d]))
                .fold(h[k], f32::max);
            if high > h[k] + 11. {
                let weight = ease(11., 19., f64::from(high - h[k])) as f32;
                apron.push((k, weight, h[k] + 16.));
            }
        }
    }
    // Relax concave toes only. The 12 cm allowance preserves gentle
    // hollows. Use the same previous surface for every cell on a pass.
    let mut row = Vec::with_capacity(apron.len());
    for _ in 0..32 {
        for &(k, weight, cap) in &apron {
            let mean = (h[k - 1] + h[k + 1] + h[k - n] + h[k + n]) * 0.25;
            row.push((h[k] + weight * (mean - 0.12 - h[k]).max(0.)).min(cap));
        }
        for (&(k, _, _), &new) in apron.iter().zip(&row) {
            h[k] = new;
        }
        row.clear();
    }
    spill(h, n, |k| {
        let cell = (k / n).div_ceil(2) * m + (k % n).div_ceil(2);
        keep[cell] || side.mask[cell] & (BUILT | GROOM | TRAIL) != 0
    });
    exits(side);
}

// These aprons sit between lines with different grades. Carry the
// floor down to the lower run rather than up the bank of the other.
fn exits(side: &mut Mountainside) {
    let n = side.n();
    // The west shoulder of The Perch runs out alongside the landing.
    for z in (1674..=1768).step_by(2) {
        for x in (2590..=2678).step_by(2) {
            let dx = x as f64 - 2648.;
            let dz = z as f64 - 1716.;
            let cross = dz + 0.86 * dx;
            let w = ease(2590., 2622., x as f64)
                * ease(2678., 2662., x as f64)
                * ease(1674., 1692., z as f64)
                * ease(1768., 1744., z as f64)
                * ease(26., 12., cross.abs());
            let y = 2788.3 + 0.201 * dx - 0.138 * dz;
            let h = &mut side.ground[z / 2 * n + x / 2];
            *h += (w * (y - f64::from(*h)).max(0.)) as f32;
        }
    }
    // Carry the shed snow right across the joint with the piste.
    // The rise fades where the two grades meet below the wall.
    for z in (614..=748).step_by(2) {
        let row = z / 2 * n;
        let edge = f64::from(side.ground[row + 1404]);
        let spread = ease(614., 658., z as f64) * ease(748., 700., z as f64);
        let rise = 0.31 * ease(722., 684., z as f64);
        for x in (2750..=2808).step_by(2) {
            let t = (2808 - x) as f64;
            let edge_room = 2794. + (z as f64 - 614.) * (24. / 136.) - x as f64;
            let w = spread * ease(2750., 2782., x as f64) * ease(0., 4., edge_room);
            let y = edge - rise * t * ease(0., 12., t);
            let h = &mut side.ground[row + x / 2];
            *h = firn_sim::math::lerp(f64::from(*h), y, w) as f32;
        }
    }
}

// Drain a small blind pocket over its lowest saddle. The uphill side
// receives more snow than the spillway. Larger basins and any pocket
// that reaches a prepared run retain their surveyed shape.
fn spill(h: &mut [f32], n: usize, protect: impl Fn(usize) -> bool) {
    use std::{cmp::Reverse, collections::BinaryHeap};
    let mut heap = BinaryHeap::new();
    let mut basin = Vec::new();
    let mut seen = vec![false; h.len()];
    let mut touched = Vec::new();
    let neighbours = |i: usize| {
        [
            i - 1,
            i + 1,
            i - n,
            i + n,
            i - n - 1,
            i - n + 1,
            i + n - 1,
            i + n + 1,
        ]
    };
    for i in n..h.len() - n {
        let y = h[i];
        if y < 1821.
            || i.is_multiple_of(n)
            || i % n == n - 1
            || neighbours(i)
                .iter()
                .any(|&j| h[j] < y || (h[j] == y && j < i))
            || protect(i)
        {
            continue;
        }
        heap.push(Reverse((y.to_bits(), i)));
        seen[i] = true;
        touched.push(i);
        let mut crest = y;
        let mut outlet = None;
        let mut open = false;
        while let Some(Reverse((_, k))) = heap.pop() {
            if h[k] < y {
                open = true;
                break;
            }
            if h[k] - y > 15.
                || basin.len() >= 400
                || k < n
                || k >= h.len() - n
                || k.is_multiple_of(n)
                || k % n == n - 1
                || protect(k)
            {
                break;
            }
            if h[k] >= crest {
                crest = h[k];
                outlet = Some(k);
            }
            basin.push(k);
            for j in neighbours(k) {
                if !seen[j] {
                    heap.push(Reverse((h[j].to_bits(), j)));
                    seen[j] = true;
                    touched.push(j);
                }
            }
        }
        if let Some(k) = outlet
            && crest - y > 0.3
            && open
        {
            for &j in &basin {
                let metres = 2.
                    * firn_sim::math::hypot(
                        (j % n).abs_diff(k % n) as f64,
                        (j / n).abs_diff(k / n) as f64,
                    );
                h[j] = h[j].max(crest + (0.065 * metres).min(1.8) as f32);
            }
        }
        heap.clear();
        basin.clear();
        for j in touched.drain(..) {
            seen[j] = false
        }
    }
}
