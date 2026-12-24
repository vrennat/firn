//! Dye sprayed on the snow of a park, so that lips and landings can be read in
//! flat light: along both sides of a takeoff and across its lip, across the top
//! of the landing, and on both sides of the place to come down.

use super::line::{Feature, Sort};
use super::{Park, Track};
use firn_sim::math::fmin;

/// Spacing of the cells, m.
pub const CELL: f64 = 0.25;
/// Distances up to this fit in a cell, m.
pub const REACH: f64 = 0.8;

/// How far inside or outside of the paint every cell is.
pub struct Paint {
    /// Cells along each side of the place.
    pub side: usize,
    /// For the dye of lips and for that of cliffs: 0 is `REACH` outside, 128 on
    /// the edge and 255 `REACH` inside.
    pub cells: Vec<[u8; 2]>,
}

/// A stripe between two distances down the hill, m, and two to the left of the
/// middle of the lane.
struct Stripe {
    down: [f64; 2],
    across: [f64; 2],
}

impl Stripe {
    /// Metres inside the stripe, less than 0 outside.
    fn inside(&self, z: f64, u: f64) -> f64 {
        let within = |p: f64, [a, b]: [f64; 2]| fmin(p - a, b - p);
        fmin(within(z, self.down), within(u, self.across))
    }
}

/// Widths of the stripes across a lip, along its sides and on a landing, m.
const LIP: f64 = 1.1;
const SIDE: f64 = 0.45;
const LINE: f64 = 0.6;

fn stripes(track: &Track, f: &Feature) -> Vec<Stripe> {
    let mut all = Vec::new();
    // On both sides of the middle of the part.
    let mut pair = |down: [f64; 2], [near, far]: [f64; 2]| {
        for across in [[near, far], [-far, -near]] {
            let across = across.map(|u| u + f.side);
            all.push(Stripe { down, across });
        }
    };
    let up = 0.7 * (f.at - f.start);
    match &f.sort {
        Sort::Jump(jump) => {
            pair([f.at - LIP, f.at], [0.0, f.half]);
            if jump.cliff {
                return all;
            }
            pair([f.at - up, f.at], [f.half - SIDE, f.half]);
            let wide = track.plan.half - 1.0;
            let top = f.at + jump.landing[0];
            pair([top, top + LINE], [0.0, wide]);
            let sweet = f.at + jump.distance;
            pair([sweet - 1.0, sweet + 1.0], [0.55 * wide, wide]);
        }
        Sort::Hit { .. } | Sort::Wall { .. } => {
            pair([f.at - LIP, f.at], [0.0, f.half]);
            pair([f.at - up, f.at], [f.half - SIDE, f.half]);
        }
        Sort::Pipe { half, .. } => {
            pair([f.at, f.end - 20.0], [half - 0.5 * LINE, half + 0.5 * LINE])
        }
        Sort::Rollers | Sort::Turns { .. } | Sort::Garden => {}
    }
    all
}

impl Park {
    pub fn paint(&self) -> Paint {
        let side = ((self.across - 1) as f64 * super::PATCH / CELL) as usize + 1;
        let mut cells = vec![[0; 2]; side * side];
        for track in &self.tracks {
            for f in &track.line.features {
                let cliff = matches!(&f.sort, Sort::Jump(jump) if jump.cliff);
                for stripe in stripes(track, f) {
                    let span = |[a, b]: [f64; 2]| {
                        let cell = |p: f64| (p / CELL).clamp(0.0, (side - 1) as f64) as usize;
                        cell(a - REACH)..=cell(b + REACH) + 1
                    };
                    for j in span(stripe.down) {
                        let z = j as f64 * CELL;
                        let middle = track.middle(z);
                        for i in span(stripe.across.map(|u| u + middle)) {
                            let inside = stripe.inside(z, i as f64 * CELL - middle);
                            let level = 128.0 + 127.0 * (inside / REACH).clamp(-1.0, 1.0);
                            if let Some(cell) = cells.get_mut(j * side + i) {
                                let dye = &mut cell[usize::from(cliff)];
                                *dye = (*dye).max(level as u8);
                            }
                        }
                    }
                }
            }
        }
        Paint { side, cells }
    }
}
