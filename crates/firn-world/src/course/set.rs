//! The figures of a course setter, and the line through them.

use super::{Plan, Way};
use firn_sim::math::{clamp, fmax};
use serde::Deserialize;

/// A few gates in a row. `step` is metres down the hill from one turn to the next,
/// `swing` metres across. Turns go left and right in turn unless it says otherwise.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Figure {
    /// Gates across the hill, the usual ones.
    Open {
        count: usize,
        step: f64,
        swing: f64,
        /// Metres to the left that the course moves from gate to gate.
        #[serde(default)]
        drift: f64,
    },
    /// Gates in line with the hill, skied through from side to side in quick turns.
    /// Two make a hairpin, three or more a flush.
    /// The two poles of each stand `long` metres apart down the hill and `across`
    /// metres apart sideways, so that the way through is open to the eye.
    Flush {
        count: usize,
        step: f64,
        long: f64,
        #[serde(default)]
        across: f64,
    },
    /// A gate on the same side as the one before, `out` metres from the middle: the
    /// way across has to be held until under it.
    Delay { step: f64, out: f64 },
}

/// Two poles to ski between.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    /// Where they stand, as (x, z): the one that skiers turn around, and the other.
    pub poles: [(f64, f64); 2],
    /// Metres down the course to the first of them and to the last, and how far
    /// left of the middle they are.
    pub at: f64,
    pub end: f64,
    pub side: [f64; 2],
    /// Which way a skier turns there: 1 left, -1 right.
    pub turn: f64,
    /// Red or blue, in turn.
    pub red: bool,
}

impl Gate {
    pub(super) fn widest(&self) -> f64 {
        fmax(self.side[0].abs(), self.side[1].abs())
    }
}

/// Room between a pole and the feet of a skier who leans over it, m.
pub const ROOM: f64 = 0.6;

struct Setter<'a> {
    plan: &'a Plan,
    way: &'a Way,
    gates: Vec<Gate>,
    /// Where a tidy skier's feet turn: metres down and left.
    turns: Vec<(f64, f64)>,
    /// Which side the next turn is on: 1 left.
    side: f64,
}

impl Setter<'_> {
    fn stand(&mut self, [a, b]: [(f64, f64); 2], turn: f64) {
        self.gates.push(Gate {
            poles: [self.way.at(a.0, a.1), self.way.at(b.0, b.1)],
            at: a.0.min(b.0),
            end: a.0.max(b.0),
            side: [a.1, b.1],
            turn,
            red: self.gates.len().is_multiple_of(2),
        });
    }
    /// A gate across the hill on the side where the next turn is.
    fn open(&mut self, s: f64, middle: f64, out: f64) {
        let side = self.side;
        let u = middle + side * out;
        self.stand([(s, u), (s, u + side * self.plan.gate)], -side);
        self.turns.push((s, u + side * ROOM));
        self.side = -side;
    }
}

/// Stands the gates of a course from `from` metres down. Also returns where a tidy
/// skier turns.
pub(super) fn gates(plan: &Plan, way: &Way, from: f64) -> (Vec<Gate>, Vec<(f64, f64)>) {
    let mut setter = Setter {
        plan,
        way,
        gates: Vec::new(),
        turns: Vec::new(),
        side: 1.0,
    };
    // Where the last turn was, how far left the figure is, and how far it is to the
    // next turn if nobody says.
    let (mut s, mut middle, mut usual) = (from, 0.0, 0.0);
    for figure in &plan.set {
        match *figure {
            Figure::Open {
                count,
                step,
                swing,
                drift,
            } => {
                for _ in 0..count {
                    s += if setter.gates.is_empty() { 0.0 } else { step };
                    middle += drift;
                    setter.open(s, middle, 0.5 * swing);
                }
                usual = step;
            }
            Figure::Flush {
                count,
                step,
                long,
                across,
            } => {
                // Some room to get in line first.
                s += fmax(usual, step);
                // Far enough out to clear the poles of both gates beside a turn.
                let half = clamp(0.5 + 0.5 * long / step, 0.5, 0.95);
                let share = 2.0 * half * half * (3.0 - 2.0 * half) - 1.0;
                let out = 0.75 * ROOM / share;
                setter.turns.push((s, middle + setter.side * out));
                for _ in 0..count {
                    let side = setter.side;
                    let (top, foot) = (s + 0.5 * (step - long), s + 0.5 * (step + long));
                    // The upper pole stands where the way leads to.
                    let to = 0.5 * across * side;
                    setter.stand([(foot, middle + to), (top, middle - to)], side);
                    s += step;
                    setter.turns.push((s, middle - side * out));
                    setter.side = -side;
                }
                setter.side = -setter.side;
            }
            Figure::Delay { step, out } => {
                setter.side = -setter.side;
                s += step;
                setter.open(s, middle, out);
            }
        }
    }
    (setter.gates, setter.turns)
}

/// The way of a tidy skier's feet: metres left of the middle all the way down.
#[derive(Clone, Debug)]
pub struct Line {
    /// Metres down, metres left, and left per metre down.
    knots: Vec<[f64; 3]>,
}

impl Line {
    pub(super) fn through(wand: f64, turns: &[(f64, f64)], finish: f64) -> Self {
        let ends = |s: f64| [s, 0.0, 0.0];
        let mut knots = vec![ends(0.0), ends(wand)];
        knots.extend(turns.iter().map(|&(s, u)| [s, u, 0.0]));
        knots.push(ends(finish));
        // Where the way goes on to the same side it does not point down the hill.
        for i in 1..knots.len() - 1 {
            let [before, after] = [i - 1, i].map(|k| {
                let (a, b) = (knots[k], knots[k + 1]);
                (b[1] - a[1]) / (b[0] - a[0])
            });
            if before * after > 0.0 {
                knots[i][2] = 2.0 * before * after / (before + after);
            }
        }
        Self { knots }
    }

    /// The first turn below `s`: its number, and how far down and left it is. The
    /// finish counts as the last.
    pub fn turn(&self, s: f64) -> (usize, (f64, f64)) {
        let k = self.knots.partition_point(|k| k[0] <= s).max(2);
        let k = k.min(self.knots.len() - 1);
        (k, (self.knots[k][0], self.knots[k][1]))
    }

    /// Metres left of the middle at `s`, and the change of it per metre.
    pub fn at(&self, s: f64) -> (f64, f64) {
        let k = self.knots.partition_point(|k| k[0] <= s);
        let k = k.clamp(1, self.knots.len() - 1);
        let ([a, ua, sa], [b, ub, sb]) = (self.knots[k - 1], self.knots[k]);
        let h = b - a;
        let t = clamp((s - a) / h, 0.0, 1.0);
        let (t2, t3) = (t * t, t * t * t);
        let u = ua * (2.0 * t3 - 3.0 * t2 + 1.0)
            + sa * h * (t3 - 2.0 * t2 + t)
            + ub * (3.0 * t2 - 2.0 * t3)
            + sb * h * (t3 - t2);
        let du = (ua - ub) * (6.0 * t2 - 6.0 * t) / h
            + sa * (3.0 * t2 - 4.0 * t + 1.0)
            + sb * (3.0 * t2 - 2.0 * t);
        (u, du)
    }
}
