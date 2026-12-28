//! Race courses: gates down a groomed run, and the clock. A place lists them in
//! `courses`, see `docs/courses.md`.
//!
//! [`set`] turns a course setter's figures into gates and the line a tidy skier
//! takes through them. [`clock`] watches a skier: which gates were passed, the
//! splits and the time. [`poles`] bend when they are hit. [`racer`] holds robots
//! that ski a course with a steady hand, [`player`] robots that ski it like a
//! person: full stick from side to side, and late.

pub mod clock;
pub(crate) mod dye;
pub mod fixtures;
pub mod player;
pub mod poles;
pub mod racer;
pub mod set;

use crate::Mountain;
use firn_sim::math::{clamp, fmin, lerp, sqrt};
use firn_sim::sim::Spawn;
use glam::DVec3;
use serde::Deserialize;
use set::{Figure, Gate, Line};

/// Length of the fenced area beyond the clock, m.
pub const RUNOUT: f64 = 64.;
/// Half the opening at the start hut, m.
const WAND: f64 = 1.7;

/// A course as its place's file describes it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Best times are kept under this and the id of the place.
    pub id: String,
    /// The drop whose line it follows, counted from 0.
    pub drop: usize,
    pub style: Style,
    /// Metres from the start of the drop to the wand that starts the clock, from
    /// there to the first gate, and from the last gate to the finish.
    pub wand: f64,
    pub first: f64,
    pub last: f64,
    /// Metres between the two poles of a gate.
    pub gate: f64,
    /// Half the width of the run that gates may stand on, m.
    pub half: f64,
    pub set: Vec<Figure>,
    /// Seconds added for a missed gate.
    pub penalty: f64,
    /// Numbers of the gates after which the time is taken on the way.
    #[serde(default)]
    pub splits: Vec<usize>,
    /// The piste continues to other runs beyond the clock. Leave the
    /// back of the finish corral open and stop offering race restarts there.
    #[serde(default)]
    pub through: bool,
}

/// What stands at the gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Style {
    /// Single poles.
    Slalom,
    /// Two poles with a panel between them on each side.
    Giant,
}

impl Style {}

/// The middle of a run, metre by metre.
#[derive(Clone, Debug)]
pub struct Way {
    points: Vec<(f64, f64)>,
}

impl Way {
    fn new(place: &Mountain, drop: usize) -> Self {
        let mut points = vec![place.drops[drop].at];
        points.extend(place.route(drop));
        // Corners become bends, so that nothing beside them jumps.
        let near = 12.min(points.len() / 4);
        let smooth = (0..points.len()).map(|i| {
            let reach = near.min(i).min(points.len() - 1 - i);
            let part = &points[i - reach..=i + reach];
            let n = part.len() as f64;
            let sum = part.iter().fold((0., 0.), |a, p| (a.0 + p.0, a.1 + p.1));
            (sum.0 / n, sum.1 / n)
        });
        Self {
            points: smooth.collect(),
        }
    }

    pub fn length(&self) -> f64 {
        (self.points.len() - 1) as f64
    }

    /// How far down the course a point is, wherever that is.
    pub fn nearest(&self, (x, z): (f64, f64)) -> (f64, f64) {
        let far = |p: &(f64, f64)| (p.0 - x) * (p.0 - x) + (p.1 - z) * (p.1 - z);
        let all = self.points.iter().enumerate();
        let near = all.min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
        self.find((x, z), near.map_or(0.0, |n| n.0 as f64))
    }

    /// The place `s` metres down the middle, and the direction there.
    fn step(&self, s: f64) -> ((f64, f64), (f64, f64)) {
        let i = (clamp(s, 0.0, self.length()) as usize).min(self.points.len() - 2);
        let (a, b) = (self.points[i], self.points[i + 1]);
        let t = s - i as f64;
        let (dx, dz) = (b.0 - a.0, b.1 - a.1);
        let length = sqrt(dx * dx + dz * dz);
        (
            (lerp(a.0, b.0, t), lerp(a.1, b.1, t)),
            (dx / length, dz / length),
        )
    }

    /// The direction down the course, level, as (x, z).
    pub fn along(&self, s: f64) -> (f64, f64) {
        self.step(s).1
    }

    /// The place `s` metres down the course and `u` to the skier's left.
    pub fn at(&self, s: f64, u: f64) -> (f64, f64) {
        let ((x, z), (dx, dz)) = self.step(s);
        (x + dz * u, z - dx * u)
    }

    /// The other way round, looking around `near` metres down.
    pub fn find(&self, (x, z): (f64, f64), near: f64) -> (f64, f64) {
        let mut s = near;
        let mut u = 0.0;
        for _ in 0..8 {
            let ((mx, mz), (dx, dz)) = self.step(s);
            let ahead = (x - mx) * dx + (z - mz) * dz;
            u = (x - mx) * dz - (z - mz) * dx;
            s = clamp(s + ahead, 0.0, self.length());
            if ahead.abs() < 1.0e-3 {
                break;
            }
        }
        (s, u)
    }
}

/// A course standing on its hill. Distances down it start at the start of the drop.
#[derive(Clone, Debug)]
pub struct Course {
    /// Place and course: what the best time is kept under.
    pub id: String,
    pub name: String,
    pub plan: Plan,
    pub way: Way,
    pub gates: Vec<Gate>,
    pub line: Line,
    /// Where the clock starts, is read and stops.
    pub start: f64,
    pub splits: Vec<f64>,
    pub finish: f64,
    /// Changes when a gate moves: old times then mean nothing.
    pub key: u64,
}

impl Course {
    fn new(place: &Mountain, plan: &Plan) -> Result<Self, String> {
        let fail = |what: String| Err(format!("course \"{}\" {what}", plan.id));
        let Some(drop) = place.drops.get(plan.drop) else {
            return fail("has no drop".into());
        };
        let way = Way::new(place, plan.drop);
        let from = plan.wand + plan.first;
        let (gates, turns) = set::gates(plan, &way, from);
        let Some(last) = gates.last() else {
            return fail("has no gates".into());
        };
        let finish = last.end + plan.last;
        if plan.wand < 1.0 || finish + 20.0 > way.length() {
            let end = finish + 20.0;
            return fail(format!("needs {end:.0} m of its {:.0}", way.length()));
        }
        if let Some(i) = gates.iter().position(|g| g.widest() > plan.half) {
            return fail(format!("has gate {} beside the run", i + 1));
        }
        // A split lies between two gates and the clock crosses it only once.
        if plan.splits.iter().any(|n| !(1..gates.len()).contains(n)) {
            return fail("takes a split where there is no gate".into());
        }
        if !plan.splits.is_sorted_by(|a, b| a < b) {
            return fail("needs split gates in strictly increasing order".into());
        }
        let ends = |n: usize| (gates[n - 1].end, gates[n].at);
        let half_way = |(a, b): (f64, f64)| fmin(0.5 * (a + b), a + 4.0);
        let splits: Vec<f64> = (plan.splits.iter()).map(|&n| half_way(ends(n))).collect();
        let line = Line::through(plan.wand, &turns, finish);
        let mut key = 0xcbf2_9ce4_8422_2325u64;
        let numbers = gates.iter().flat_map(|g| [g.poles[0], g.poles[1]]);
        for (x, z) in numbers.chain([(plan.wand, finish)]) {
            for v in [x, z] {
                key = (key ^ (v * 100.0).round() as i64 as u64).wrapping_mul(0x0100_0000_01b3);
            }
        }
        Ok(Self {
            id: format!("{}/{}", place.id, plan.id),
            name: drop.name.clone(),
            plan: plan.clone(),
            start: plan.wand,
            way,
            gates,
            line,
            splits,
            finish,
            key,
        })
    }

    /// In the start gate, above the wand, at the speed of a first small push. The
    /// hill does the rest.
    pub fn spawn(&self) -> Spawn {
        let (x, z) = self.way.at(0.0, 0.0);
        let (dx, dz) = self.way.along(0.0);
        Spawn {
            x,
            z,
            heading: DVec3::new(dx, 0.0, dz),
            speed: 1.0,
        }
    }

    /// Whether a point is on the course or beside it.
    pub fn holds(&self, x: f64, z: f64) -> bool {
        let (along, across) = self.way.nearest((x, z));
        across.abs() < self.plan.half + 12.0
            && (!self.plan.through
                || (along < self.finish + RUNOUT && (along > 0. || self.near_start((x, z)))))
    }

    // The projected distance clamps to zero everywhere uphill of the
    // course, including a different run hundreds of metres above it.
    fn near_start(&self, (x, z): (f64, f64)) -> bool {
        let (a, b) = self.way.points[0];
        let reach = self.start + 12.;
        (x - a).powi(2) + (z - b).powi(2) < reach * reach
    }

    /// Every pole: where, whose gate, and whether skiers turn around it. In a gate
    /// down the hill they turn around both.
    pub fn poles(&self) -> impl Iterator<Item = (&Gate, (f64, f64), bool)> {
        (self.gates.iter()).flat_map(|g| [(g, g.poles[0], true), (g, g.poles[1], g.end > g.at)])
    }
}

/// Builds the courses of a place, or tells what is wrong with one.
pub(crate) fn build(place: &Mountain) -> Result<Vec<Course>, String> {
    let all = place.plans.iter().map(|p| Course::new(place, p));
    all.collect()
}
