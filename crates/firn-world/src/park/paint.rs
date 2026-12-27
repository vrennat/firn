//! Dye sprayed on the snow of a park, so that lips and landings can be read in
//! flat light: along both sides of a takeoff and across its lip, across the top
//! of the landing, down both sides of it from where a skier who glides comes down,
//! and at the way up to every rail.

use super::line::{Feature, Sort};
use super::{Park, Track};
use crate::rails::Placed;
use firn_sim::math::fmin;
use glam::DVec2;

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

impl Paint {
    /// A round spot of the blue dye with this radius, m.
    pub(crate) fn spot(&mut self, at: DVec2, radius: f64) {
        let last = (self.side - 1) as f64;
        let span = |p: f64| {
            let cell = |p: f64| (p / CELL).clamp(0.0, last) as usize;
            cell(p - REACH)..=cell(p + REACH) + 1
        };
        for j in span(at.y) {
            for i in span(at.x) {
                let cell = DVec2::new(i as f64, j as f64) * CELL;
                let level = level(radius - cell.distance(at));
                if i < self.side && j < self.side {
                    let dye = &mut self.cells[j * self.side + i][0];
                    *dye = (*dye).max(level);
                }
            }
        }
    }
}

/// What a cell holds that is this far inside the dye, m.
fn level(inside: f64) -> u8 {
    (128.0 + 127.0 * (inside / REACH).clamp(-1.0, 1.0)) as u8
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
    let mut add = |down: [f64; 2], [from, to]: [f64; 2]| {
        let across = [f.side + from, f.side + to];
        all.push(Stripe { down, across });
    };
    let up = 0.7 * (f.at - f.start);
    match &f.sort {
        Sort::Jump(jump) => {
            add([f.at - LIP, f.at], [-f.half, f.half]);
            if jump.cliff {
                return all;
            }
            let wide = track.plan.half - 1.0;
            // Most of it before the crest, to be seen from the lip.
            let top = f.at + jump.landing[0];
            add([top - 0.06 * jump.landing[0], top + LINE], [-wide, wide]);
            let sweet = f.at + jump.distance;
            for side in [-1.0, 1.0] {
                add([f.at - up, f.at], to_side(side, f.half - SIDE, f.half));
                add([sweet - 1.0, sweet + 1.0], to_side(side, 0.55 * wide, wide));
                add(
                    [sweet, f.at + jump.landing[1]],
                    to_side(side, wide - SIDE, wide),
                );
            }
        }
        Sort::Hit { .. } | Sort::Wall { .. } => {
            add([f.at - LIP, f.at], [-f.half, f.half]);
            for side in [-1.0, 1.0] {
                add([f.at - up, f.at], to_side(side, f.half - SIDE, f.half));
            }
        }
        Sort::Pipe { half, .. } => {
            for side in [-1.0, 1.0] {
                let edge = to_side(side, half - 0.5 * LINE, half + 0.5 * LINE);
                add([f.at, f.end - 20.0], edge);
            }
        }
        Sort::Rollers | Sort::Turns { .. } | Sort::Garden => {}
    }
    all
}

/// The same for the small heap of snow in front of a rail: its edge and the last
/// metres of its sides.
fn before_a_rail(track: &Track, spot: &Placed) -> [Stripe; 3] {
    let lip = &spot.rail.lip;
    let edge = spot.at.1 - lip.gap;
    let u = spot.at.0 - track.middle(edge);
    let side = [edge - 0.45 * lip.run, edge];
    [
        ([edge - 0.5 * LIP, edge], [-lip.half, lip.half]),
        (side, [-lip.half, 0.7 * SIDE - lip.half]),
        (side, [lip.half - 0.7 * SIDE, lip.half]),
    ]
    .map(|(down, across)| Stripe {
        down,
        across: across.map(|v| u + v),
    })
}

/// From `near` to `far` on one side of the middle: 1 for left, -1 for right.
fn to_side(side: f64, near: f64, far: f64) -> [f64; 2] {
    if side > 0.0 {
        [near, far]
    } else {
        [-far, -near]
    }
}

impl Park {
    pub fn paint(&self) -> Paint {
        let side = ((self.across - 1) as f64 * super::PATCH / CELL) as usize + 1;
        let mut cells = vec![[0; 2]; side * side];
        for track in &self.tracks {
            let lanes = track.line.features.iter().map(|f| {
                let cliff = matches!(&f.sort, Sort::Jump(jump) if jump.cliff);
                (cliff, stripes(track, f))
            });
            let rails = (track.rails().iter()).map(|r| (false, before_a_rail(track, r).into()));
            for (cliff, stripes) in lanes.chain(rails) {
                for stripe in stripes {
                    let span = |[a, b]: [f64; 2]| {
                        let cell = |p: f64| (p / CELL).clamp(0.0, (side - 1) as f64) as usize;
                        cell(a - REACH)..=cell(b + REACH) + 1
                    };
                    for j in span(stripe.down) {
                        let z = j as f64 * CELL;
                        let middle = track.middle(z);
                        for i in span(stripe.across.map(|u| u + middle)) {
                            let inside = stripe.inside(z, i as f64 * CELL - middle);
                            if let Some(cell) = cells.get_mut(j * side + i) {
                                let dye = &mut cell[usize::from(cliff)];
                                *dye = (*dye).max(level(inside));
                            }
                        }
                    }
                }
            }
        }
        Paint { side, cells }
    }
}
