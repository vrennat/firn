//! Curved walls: half pipes, quarterpipes, bowls, hips and spines.
//!
//! A height grid cannot hold a wall of 80 degrees or an edge that a skier feels.
//! Here each wall is one curve, drawn by how sharply it bends, and swept along a
//! line. It lies over whatever ground is there and replaces it. Everything reads
//! the same curve: the skis, the camera, the drawn snow.
//!
//! Directions of a shape are level: `a` runs down the shape from where it starts
//! and `b` to the left of that. `u` is how far a point is into the wall, and is
//! negative over the floor.

use alloc::string::String;
use alloc::vec::Vec;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::math::{
    PI, TAU, atan, atan2, ceil, clamp, cos, fabs, fmax, fmin, sin, smoothstep, sqrt, tan,
};
use crate::terrain::SurfacePoint;

/// The wall from the floor to the deck, seen from the side.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    /// Height of the lip over the floor, m.
    pub height: f64,
    /// Radius of the bend, m, and the steepest it gets, degrees.
    pub radius: f64,
    pub steep: f64,
    /// Metres over which the bend begins and ends, so that nobody is hit by it.
    #[serde(default = "ease")]
    pub ease: f64,
    /// Metres of snow that turn the wall over into the deck.
    #[serde(default = "lip")]
    pub lip: f64,
}
fn ease() -> f64 {
    1.2
}
fn lip() -> f64 {
    0.16
}

/// How the wall is laid out on the hill.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Form {
    /// Two walls that face each other.
    Pipe {
        /// Width of the flat floor and length, m.
        floor: f64,
        length: f64,
        /// How far the floor swings to each side, m, and metres from one swing
        /// to the next.
        #[serde(default)]
        wander: Option<(f64, f64)>,
        /// Two pipes side by side, with this much between their middles, m. The
        /// walls in the middle meet in a spine.
        #[serde(default)]
        twin: Option<f64>,
    },
    /// One wall across the way.
    Quarter {
        /// Width of the wall, m.
        width: f64,
        /// Flat floor before it, m.
        floor: f64,
    },
    /// A wall all round, open below and above.
    Bowl {
        /// Radius of the flat floor, m.
        floor: f64,
        /// Half the angle that is open downhill, and uphill, degrees.
        open: (f64, f64),
    },
    /// A wedge that points uphill. Skiers go up one face and land on the other.
    Hip {
        /// Half the angle of the wedge, degrees, and its length, m.
        angle: f64,
        length: f64,
        /// How round its nose is, m.
        nose: f64,
    },
}

/// One shape on the hill, as its place's file describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub name: String,
    /// Where it starts, in the middle of its floor: metres east and south, and
    /// height.
    pub at: (f64, f64, f64),
    /// Compass bearing it runs in, degrees: 180 is south, 90 east.
    pub bearing: f64,
    /// Slope of its floor, degrees down.
    pub pitch: f64,
    pub form: Form,
    pub wall: Wall,
    /// Width of the level snow behind the lip, m.
    pub deck: f64,
    /// Metres over which the walls rise at the start and sink at the end.
    #[serde(default = "ends")]
    pub ends: (f64, f64),
}
fn ends() -> (f64, f64) {
    (18.0, 14.0)
}

/// Eases from 0 at `a` to 1 at `b`, with its slope. The bend is continuous too.
#[inline]
fn rise(a: f64, b: f64, x: f64) -> (f64, f64) {
    let t = (x - a) / (b - a);
    if t <= 0.0 {
        (0.0, 0.0)
    } else if t >= 1.0 {
        (1.0, 0.0)
    } else {
        (
            t * t * t * (t * (6.0 * t - 15.0) + 10.0),
            30.0 * t * t * (t - 1.0) * (t - 1.0) / (b - a),
        )
    }
}

/// A point of the drawn wall.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Knot {
    /// Metres along the snow from the foot of the wall, metres into it, height
    /// and slope.
    s: f64,
    u: f64,
    y: f64,
    slope: f64,
}

/// The drawn wall: knots close enough together that the curve through them
/// cannot be told from the real one.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    knots: Vec<Knot>,
    /// Length and depth of the wall up to where the lip starts to turn over.
    pub lip_s: f64,
    pub lip_u: f64,
    /// Where it is level again.
    pub top_u: f64,
    pub height: f64,
    steep: f64,
    /// Share of the greatest bend, 1/m, and where it begins and ends.
    bend: f64,
    ease: f64,
    bent: f64,
}

impl Curve {
    /// Draws the wall, or says why it cannot be.
    pub fn new(w: &Wall) -> Result<Self, String> {
        let steep = w.steep * PI / 180.0;
        let fits = w.radius > 0.5 && w.ease > 0.05 && w.lip > 0.02 && w.height > 0.1;
        if !fits || !(5.0..=84.0).contains(&w.steep) {
            return Err("a wall needs a height, a radius and at most 84 degrees".into());
        }
        // The bend eases in, holds and eases out, and all of it adds up to the
        // steepest angle.
        let bend = 1.0 / w.radius;
        let bent = steep * w.radius + w.ease;
        if bent < 2.0 * w.ease {
            return Err("the bend is over before it has begun: less ease or a wider bend".into());
        }
        let angle = |s: f64| {
            // Area under a smoothstep.
            let eased = |t: f64| {
                let t = clamp(t, 0.0, 1.0);
                w.ease * t * t * t * (1.0 - 0.5 * t)
            };
            let into = eased(s / w.ease) + fmax(fmin(s, bent - w.ease) - w.ease, 0.0);
            let out = 0.5 * w.ease - eased((bent - s) / w.ease);
            bend * (into + if s > bent - w.ease { out } else { 0.0 })
        };
        let mut knots = Vec::new();
        let mut at = Knot::default();
        knots.push(at);
        let step = |at: &mut Knot, ds: f64, from: f64, to: f64| {
            // Simpson along the piece.
            let mid = 0.5 * (from + to);
            at.s += ds;
            at.u += ds * (cos(from) + 4.0 * cos(mid) + cos(to)) / 6.0;
            at.y += ds * (sin(from) + 4.0 * sin(mid) + sin(to)) / 6.0;
            at.slope = tan(to);
        };
        // How much the lip adds while it turns over.
        let turns = |t: f64| steep * (1.0 - rise(0.0, 1.0, t).0);
        let pieces = 40;
        let mut over = Knot::default();
        for i in 0..pieces {
            let t = f64::from(i) / f64::from(pieces);
            let d = 1.0 / f64::from(pieces);
            step(&mut over, w.lip * d, turns(t), turns(t + d));
        }
        let count = ceil(bent / STEP) as usize;
        let ds = bent / count as f64;
        for i in 0..count {
            let s = i as f64 * ds;
            step(&mut at, ds, angle(s), angle(s + ds));
            knots.push(at);
        }
        let left = w.height - at.y - over.y;
        if left < -1.0e-9 {
            return Err("the bend ends above the lip: a smaller radius or a higher wall".into());
        }
        // Straight up to the lip.
        let length = fmax(left, 0.0) / sin(steep);
        let count = ceil(length / STEP) as usize;
        for _ in 0..count {
            step(&mut at, length / count as f64, steep, steep);
            knots.push(at);
        }
        let (lip_s, lip_u) = (at.s, at.u);
        for i in 0..pieces {
            let t = f64::from(i) / f64::from(pieces);
            let d = 1.0 / f64::from(pieces);
            step(&mut at, w.lip * d, turns(t), turns(t + d));
            knots.push(at);
        }
        Ok(Self {
            knots,
            lip_s,
            lip_u,
            top_u: at.u,
            height: at.y,
            steep,
            bend,
            ease: w.ease,
            bent,
        })
    }

    /// Knot below `u`, which must be on the wall.
    #[inline]
    fn below(&self, u: f64) -> usize {
        self.knots
            .partition_point(|k| k.u <= u)
            .clamp(1, self.knots.len() - 1)
            - 1
    }

    /// Height and slope `u` metres into the wall.
    #[inline]
    pub fn at(&self, u: f64) -> (f64, f64) {
        if u <= 0.0 {
            (0.0, 0.0)
        } else if u >= self.top_u {
            (self.height, 0.0)
        } else {
            self.between(self.below(u), u)
        }
    }

    #[inline]
    fn between(&self, i: usize, u: f64) -> (f64, f64) {
        let (a, b) = (self.knots[i], self.knots[i + 1]);
        let w = b.u - a.u;
        let t = clamp((u - a.u) / w, 0.0, 1.0);
        let (m, k) = (w * a.slope, w * b.slope);
        let d = b.y - a.y;
        let (q, c) = (3.0 * d - 2.0 * m - k, m + k - 2.0 * d);
        (
            a.y + t * (m + t * (q + t * c)),
            (m + t * (2.0 * q + 3.0 * t * c)) / w,
        )
    }

    /// Metres along the snow from the foot of the wall.
    pub fn along(&self, u: f64) -> f64 {
        if u <= 0.0 {
            return u;
        }
        if u >= self.top_u {
            return self.knots[self.knots.len() - 1].s + u - self.top_u;
        }
        let i = self.below(u);
        let (a, b) = (self.knots[i], self.knots[i + 1]);
        a.s + (b.s - a.s) * (u - a.u) / (b.u - a.u)
    }

    /// How far into the wall a point `s` metres along the snow is.
    pub fn depth(&self, s: f64) -> f64 {
        if s <= 0.0 {
            return s;
        }
        let last = self.knots[self.knots.len() - 1];
        if s >= last.s {
            return last.u + s - last.s;
        }
        let i = self.knots.partition_point(|k| k.s <= s).max(1) - 1;
        let (a, b) = (self.knots[i], self.knots[i + 1]);
        a.u + (b.u - a.u) * (s - a.s) / (b.s - a.s)
    }

    /// How sharply the snow bends upward `s` metres along it, 1/m. Leaves out the
    /// lip.
    pub fn bend(&self, s: f64) -> f64 {
        self.bend
            * smoothstep(0.0, self.ease, s)
            * (1.0 - smoothstep(self.bent - self.ease, self.bent, s))
    }

    /// The steepest part of the wall, rad.
    pub fn steep(&self) -> f64 {
        self.steep
    }

    /// The point of the wall nearest to `(from, y)`, by how far in it is. `seen`
    /// tells how the wall lies there.
    fn nearest(&self, from: f64, y: f64, seen: &Seen) -> f64 {
        let Seen {
            wide,
            tilt,
            flat,
            tall,
        } = *seen;
        let (tilt, w, c) = (tilt * wide, wide * wide, flat * flat);
        let up = |h: f64, u: f64| tilt * (u - from) + tall * h - y;
        let far = |k: &Knot| {
            let h = up(k.y, k.u);
            w * (k.u - from) * (k.u - from) + c * h * h
        };
        // Walk down from coarse steps along the wall to single knots.
        let last = self.knots.len() - 1;
        let mut stride = 16;
        let mut best = (f64::INFINITY, 0);
        for i in (0..=last).step_by(stride).chain([last]) {
            let d = far(&self.knots[i]);
            if d < best.0 {
                best = (d, i);
            }
        }
        while stride > 1 {
            stride /= 2;
            for i in [best.1.saturating_sub(stride), (best.1 + stride).min(last)] {
                let d = far(&self.knots[i]);
                if d < best.0 {
                    best = (d, i);
                }
            }
        }
        // Past the ends the snow is level. The nearest point of a tilted floor
        // is up its slope from the one below.
        let i = best.1;
        let level = |h: f64| from + c * tilt * (y - tall * h) / (w + c * tilt * tilt);
        if i == 0 && level(0.0) <= 0.0 {
            return level(0.0);
        }
        if i == last && level(self.height) >= self.top_u {
            return level(self.height);
        }
        // How fast the distance grows with `u`. Zero at the nearest point.
        let grow = |u: f64| {
            let (h, slope) = self.at(u);
            w * (u - from) + c * up(h, u) * (tilt + tall * slope)
        };
        let (mut lo, mut hi) = (
            self.knots[i.saturating_sub(1)].u,
            self.knots[(i + 1).min(last)].u,
        );
        let (mut a, mut b) = (grow(lo), grow(hi));
        if a >= 0.0 {
            return lo;
        }
        if b <= 0.0 {
            return hi;
        }
        // False position, halving the end that stays put.
        for _ in 0..24 {
            let u = lo + (hi - lo) * a / (a - b);
            let g = grow(u);
            if fabs(g) < 1.0e-9 || hi - lo < 1.0e-10 {
                return u;
            }
            if g < 0.0 {
                lo = u;
                a = g;
                b *= 0.5;
            } else {
                hi = u;
                b = g;
                a *= 0.5;
            }
        }
        0.5 * (lo + hi)
    }
}

/// How a wall lies on the hill at one place.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// Level metres for each metre into the wall.
    wide: f64,
    /// Climb of the floor per level metre into the wall.
    tilt: f64,
    /// Share of a height that is square to the line along the wall.
    flat: f64,
    /// Height of the wall as a share of the drawn one.
    tall: f64,
}

/// Spacing of the knots on the bend and the straight, m.
const STEP: f64 = 0.02;
/// Metres at the outer edge over which a shape gives way to the hill.
pub const MARGIN: f64 = 3.0;
/// Past the ends of a shape the ground is the hill's again after this far, m.
const RUN_OUT: f64 = 24.0;
/// How far past the circle round a shape the ground is laid out for it, m.
const SPREAD: f64 = 60.0;

/// Level place of a point in a shape, each value with its slope along `a` and `b`.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// How far into the wall.
    u: [f64; 3],
    /// Height of the wall here as a share of its full height.
    tall: [f64; 3],
    /// How much of the ground here is the shape's.
    own: [f64; 3],
}

fn times(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[0] * b[0],
        a[1] * b[0] + a[0] * b[1],
        a[2] * b[0] + a[0] * b[2],
    ]
}

/// A share that eases over a value: `1 - share` if `down`.
fn eased(a: f64, b: f64, v: [f64; 3], down: bool) -> [f64; 3] {
    let (x, d) = rise(a, b, v[0]);
    if down {
        [1.0 - x, -d * v[1], -d * v[2]]
    } else {
        [x, d * v[1], d * v[2]]
    }
}

/// Where a skier is in a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// Which shape, as a place in the list.
    pub shape: usize,
    /// The nearest snow and the way out of it.
    pub at: DVec3,
    pub normal: DVec3,
    /// Metres from the snow. Negative inside it.
    pub off: f64,
    /// Metres into the wall, along the snow to it from its foot, and from here
    /// to the lip. The last is negative on the deck.
    pub u: f64,
    pub along: f64,
    pub to_lip: f64,
    /// Height of that snow over the floor, and that of the lip, m.
    pub height: f64,
    pub top: f64,
    /// Level metres from the point itself to the lip, over the floor, and its
    /// height over the lip.
    pub inside: f64,
    pub over: f64,
    /// Level way into the wall, and metres over the floor from its foot to the
    /// wall across. Endless where there is none.
    pub out: DVec3,
    pub across: f64,
    /// Metres down a pipe until its walls begin to sink. Negative from there on,
    /// and endless in any other shape.
    pub left: f64,
    /// Up the wall and along it, down the hill: unit vectors along the snow.
    pub up: DVec3,
    pub down: DVec3,
    /// How sharply the snow bends going straight up the wall, 1/m.
    pub bend: f64,
    /// Slope of the wall at its steepest, rad.
    pub steep: f64,
}

/// One shape, drawn and placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub plan: Plan,
    pub curve: Curve,
    /// Unit vectors along `a` and `b`, as (x, z), and the fall of the floor per
    /// metre of `a`.
    down: (f64, f64),
    fall: f64,
    /// Middle and radius of the circle that holds all of it.
    middle: (f64, f64),
    reach: f64,
    /// Half extents in the shape's own axes. A pipe can be much longer than wide.
    half_size: (f64, f64),
}

impl Shape {
    pub fn new(plan: Plan) -> Result<Self, String> {
        let bad = |why: &str| Err(alloc::format!("shape \"{}\": {why}", plan.name));
        let curve = match Curve::new(&plan.wall) {
            Ok(c) => c,
            Err(e) => return bad(&e),
        };
        let bearing = plan.bearing * PI / 180.0;
        let down = (sin(bearing), -cos(bearing));
        let fall = tan(plan.pitch * PI / 180.0);
        if !(0.0..40.0).contains(&plan.pitch) || plan.deck < MARGIN {
            return bad("needs a pitch of 0 to 40 degrees and a deck of 3 m");
        }
        let wide = curve.top_u + plan.deck;
        let sizes = match plan.form {
            Form::Pipe { floor, length, .. } => [floor, length - plan.ends.0 - plan.ends.1],
            Form::Quarter { width, floor } => [width, floor],
            Form::Bowl { floor, .. } => [floor, 1.0],
            Form::Hip { angle, length, .. } => [angle, length],
        };
        if sizes.iter().any(|v| *v <= 0.0) {
            return bad("needs a floor and a length longer than its ends");
        }
        // Middle along `a`, and half its length and width.
        let (mid, long, half) = match plan.form {
            Form::Pipe {
                floor,
                length,
                wander,
                twin,
            } => {
                let swing = wander.map_or(0.0, |w| w.0);
                let half = 0.5 * floor + wide + swing + 0.5 * twin.unwrap_or(0.0);
                (0.5 * length, 0.5 * length, half)
            }
            Form::Quarter { width, floor } => {
                let long = 0.5 * (floor + wide);
                (long - floor, long, 0.5 * width + plan.ends.0)
            }
            Form::Bowl { floor, .. } => (0.0, floor + wide, floor + wide),
            Form::Hip { angle, length, .. } => {
                let long = length + plan.ends.1;
                let half = long * tan(angle * PI / 180.0) + wide;
                (0.5 * (long - 2.0 * wide), 0.5 * long + wide, half)
            }
        };
        let middle = (plan.at.0 + down.0 * mid, plan.at.1 + down.1 * mid);
        let reach = sqrt(long * long + half * half) + 2.0 * MARGIN;
        Ok(Self {
            plan,
            curve,
            down,
            fall,
            middle,
            reach,
            half_size: (long, half),
        })
    }

    /// Whether a point is near enough to look closer.
    #[inline]
    pub fn near(&self, x: f64, z: f64, room: f64) -> bool {
        let (dx, dz) = (x - self.middle.0, z - self.middle.1);
        let r = self.reach + room;
        dx * dx + dz * dz < r * r
    }

    /// The circle that holds all of it: middle and radius.
    pub fn circle(&self) -> ((f64, f64), f64) {
        (self.middle, self.reach)
    }

    /// How far the point is past the nearest side of the enclosing box.
    /// Negative inside. Unlike a circle this leaves neighbouring pistes alone.
    pub(crate) fn outside(&self, x: f64, z: f64) -> f64 {
        let (x, z) = (x - self.middle.0, z - self.middle.1);
        let (a, b) = self.down;
        fmax(
            fabs(x * a + z * b) - self.half_size.0,
            fabs(z * a - x * b) - self.half_size.1,
        )
    }

    /// Metres down the shape and to the left.
    #[inline]
    pub fn local(&self, x: f64, z: f64) -> (f64, f64) {
        let (dx, dz) = (x - self.plan.at.0, z - self.plan.at.1);
        let (sx, sz) = self.down;
        (dx * sx + dz * sz, dx * sz - dz * sx)
    }

    /// The other way round.
    pub fn world(&self, a: f64, b: f64) -> (f64, f64) {
        let (sx, sz) = self.down;
        (
            self.plan.at.0 + a * sx + b * sz,
            self.plan.at.1 + a * sz - b * sx,
        )
    }

    /// Height of the floor, as if there were no walls.
    pub fn floor(&self, a: f64) -> f64 {
        self.plan.at.2 - self.fall * a
    }

    /// Level unit vector down the shape.
    pub fn heading(&self) -> DVec3 {
        DVec3::new(self.down.0, 0.0, self.down.1)
    }

    /// Down the length of a pipe, swinging with it: how far off its middle a
    /// point is, with slopes.
    fn off_middle(a: f64, b: f64, wander: Option<(f64, f64)>) -> [f64; 3] {
        match wander {
            Some((swing, wave)) => {
                let w = TAU / wave;
                [b - swing * sin(w * a), -swing * w * cos(w * a), 1.0]
            }
            None => [b, 0.0, 1.0],
        }
    }

    fn place(&self, a: f64, b: f64) -> Place {
        let p = &self.plan;
        let edge = self.curve.top_u + p.deck;
        let along = [a, 1.0, 0.0];
        // Heights are plumb, and a pipe is measured square to its floor.
        let square = sqrt(1.0 + self.fall * self.fall);
        match p.form {
            Form::Pipe {
                floor,
                length,
                wander,
                twin,
            } => {
                let mut c = Self::off_middle(a, b, wander);
                let mut fold = |by: f64| {
                    let s = if c[0] < 0.0 { -1.0 } else { 1.0 };
                    c = [s * c[0] - by, s * c[1], s * c[2]];
                };
                if let Some(apart) = twin {
                    fold(0.5 * apart);
                }
                fold(0.5 * floor);
                let u = c;
                let (first, last) = p.ends;
                let tall = times(
                    eased(0.0, first, along, false),
                    eased(length - last, length, along, true),
                );
                let tall = tall.map(|v| v * square);
                let ends = times(
                    eased(-MARGIN, 0.0, along, false),
                    eased(length, length + MARGIN, along, true),
                );
                let own = times(ends, eased(edge - MARGIN, edge, u, true));
                Place { u, tall, own }
            }
            Form::Quarter { width, floor } => {
                let s = if b < 0.0 { -1.0 } else { 1.0 };
                let side = [s * b, 0.0, s];
                let half = 0.5 * width;
                let tall = eased(half, half + p.ends.0, side, true);
                let ends = times(
                    eased(-floor - MARGIN, -floor, along, false),
                    eased(edge - MARGIN, edge, along, true),
                );
                let out = half + p.ends.0;
                let own = times(ends, eased(out, out + MARGIN, side, true));
                Place {
                    u: along,
                    tall,
                    own,
                }
            }
            Form::Bowl { floor, open } => {
                // In the very middle every way leads to a wall. Take one.
                let a = if a * a + b * b < 1.0e-12 { 1.0e-6 } else { a };
                let r = sqrt(a * a + b * b);
                let u = [r - floor, a / r, b / r];
                // Degrees from straight down, and from straight up.
                let angle = atan2(fabs(b), a) * 180.0 / PI;
                let k = 180.0 / PI / (r * r);
                let s = if b < 0.0 { -1.0 } else { 1.0 };
                let from_down = [angle, -fabs(b) * k, s * a * k];
                let from_up = [180.0 - angle, fabs(b) * k, -s * a * k];
                let gate = |v: [f64; 3], half: f64, ease: f64| {
                    if half <= 0.0 {
                        return [1.0, 0.0, 0.0];
                    }
                    // The ease is in metres round the foot of the wall.
                    eased(half, half + ease / floor * 180.0 / PI, v, false)
                };
                let tall = times(
                    gate(from_down, open.0, p.ends.1),
                    gate(from_up, open.1, p.ends.0),
                );
                let own = eased(edge - MARGIN, edge, u, true);
                Place { u, tall, own }
            }
            Form::Hip {
                angle,
                length,
                nose,
            } => {
                let t = angle * PI / 180.0;
                let (sn, cs) = (sin(t), cos(t));
                let round = sqrt(b * b + nose * nose);
                let u = [a * sn - (round - nose) * cs, sn, -b / round * cs];
                let tall = eased(length, length + p.ends.1, along, true);
                let own = times(
                    eased(-2.0 * MARGIN, -MARGIN, u, false),
                    eased(length + p.ends.1, length + p.ends.1 + MARGIN, along, true),
                );
                Place { u, tall, own }
            }
        }
    }

    /// Lays the shape over the ground that is there.
    fn over(&self, ground: SurfacePoint, x: f64, z: f64) -> SurfacePoint {
        let (a, b) = self.local(x, z);
        let p = self.place(a, b);
        if p.own[0] <= 0.0 {
            return ground;
        }
        let snow = self.snow(a, &p);
        let own = p.own[0];
        if own >= 1.0 {
            return snow;
        }
        let (wx, wz) = self.turn(p.own[1], p.own[2]);
        let step = snow.height - ground.height;
        SurfacePoint {
            height: ground.height + own * step,
            dhdx: ground.dhdx + own * (snow.dhdx - ground.dhdx) + wx * step,
            dhdz: ground.dhdz + own * (snow.dhdz - ground.dhdz) + wz * step,
        }
    }

    /// A slope along the shape and across it as one along x and z.
    fn turn(&self, a: f64, b: f64) -> (f64, f64) {
        let (sx, sz) = self.down;
        (a * sx + b * sz, a * sz - b * sx)
    }

    /// The shape's own snow, `a` metres down it, whether or not it goes that far.
    fn snow(&self, a: f64, p: &Place) -> SurfacePoint {
        let (h, slope) = self.curve.at(p.u[0]);
        let height = self.floor(a) + p.tall[0] * h;
        let along = -self.fall + p.tall[1] * h + p.tall[0] * slope * p.u[1];
        let across = p.tall[2] * h + p.tall[0] * slope * p.u[2];
        let (dhdx, dhdz) = self.turn(along, across);
        SurfacePoint { height, dhdx, dhdz }
    }

    /// The nearest snow of the shape to a point, if the snow there is all its own.
    fn spot(&self, p: DVec3, index: usize) -> Option<Spot> {
        let (a, b) = self.local(p.x, p.z);
        let here = self.place(a, b);
        if here.own[0] < 1.0 {
            return None;
        }
        // Straight into the wall, level, and along it.
        let (into_a, into_b) = (here.u[1], here.u[2]);
        let long = sqrt(into_a * into_a + into_b * into_b);
        let (into_a, into_b) = (into_a / long, into_b / long);
        let (sx, sz) = self.down;
        let out = DVec3::new(into_a * sx + into_b * sz, 0.0, into_a * sz - into_b * sx);
        // Along the wall, whichever way leads down the shape.
        let mut side = DVec3::new(-out.z, 0.0, out.x);
        let mut side_a = into_b;
        if side_a < 0.0 {
            side = -side;
            side_a = -side_a;
        }
        let (h0, _) = self.curve.at(here.u[0]);
        // How the ground climbs along the wall, from the floor and from the ends.
        let sides = side.x * sx + side.z * sz;
        let other = side.x * sz - side.z * sx;
        let grows = here.tall[1] * sides + here.tall[2] * other;
        let climb = -self.fall * side_a + h0 * grows;
        let tilt = -self.fall * into_a;
        let flat = 1.0 / sqrt(1.0 + climb * climb);
        let tall = here.tall[0];
        let floor = self.floor(a);
        let seen = Seen {
            wide: 1.0 / long,
            tilt,
            flat,
            tall,
        };
        let u = fmin(
            self.curve.nearest(here.u[0], p.y - floor, &seen),
            self.ridge(a, b),
        );
        let (h, _) = self.curve.at(u);
        let in_by = (u - here.u[0]) / long;
        let up_by = floor + tilt * in_by + tall * h - p.y;
        // The rest of the way is square to the line along the wall.
        let away = DVec3::Y * flat - side * (climb * flat);
        let at = p + out * in_by + away * (flat * up_by);
        // Land exactly on the snow, whatever else changes on the way there.
        let (a, b) = self.local(at.x, at.z);
        let snow = self.snow(a, &self.place(a, b));
        let at = at.with_y(snow.height);
        let normal = snow.normal();
        let down = side.reject_from(normal).normalize();
        let along = self.curve.along(u);
        let up = normal.cross(down);
        let up = if up.dot(out) < 0.0 { -up } else { up };
        Some(Spot {
            shape: index,
            at,
            normal,
            off: (p - at).dot(normal),
            u,
            along,
            to_lip: self.curve.lip_s - along,
            height: tall * h,
            top: tall * self.curve.height,
            inside: (self.curve.lip_u - here.u[0]) / long,
            over: p.y - floor - tall * self.curve.height,
            out,
            across: match self.plan.form {
                Form::Pipe { floor, .. } => floor,
                _ => f64::INFINITY,
            },
            left: match self.plan.form {
                Form::Pipe { length, .. } => length - self.plan.ends.1 - a,
                _ => f64::INFINITY,
            },
            up,
            down,
            bend: self.curve.bend(along) * tall,
            steep: atan(tall * tan(self.curve.steep())),
        })
    }

    /// How far up the wall the snow of this side goes: between twin pipes, to a
    /// millimetre before the ridge, where the other one's wall begins.
    fn ridge(&self, a: f64, b: f64) -> f64 {
        match self.plan.form {
            Form::Pipe {
                floor,
                wander,
                twin: Some(apart),
                ..
            } if fabs(Self::off_middle(a, b, wander)[0]) < 0.5 * apart => {
                0.5 * (apart - floor) - 0.001
            }
            _ => f64::INFINITY,
        }
    }

    /// Height for the grid under the shape, given the hill there: level with the
    /// deck, or with the floor in front of a wall, and down to the hill in a bank. Nothing in it is steep, so snow
    /// stays on it and it casts no shadow into the pipe. With it comes how much
    /// of the height is the hill's, 0 to 1.
    pub fn bed(&self, x: f64, z: f64, hill: f64) -> Option<(f64, f64)> {
        if !self.near(x, z, SPREAD) {
            return None;
        }
        let (a, b) = self.local(x, z);
        let p = self.place(a, b);
        // Distance past the outer edge.
        let edge = self.curve.top_u + self.plan.deck;
        let (past, ends) = match self.plan.form {
            Form::Pipe { length, .. } => (p.u[0] - edge, fmax(-a, a - length)),
            Form::Quarter { width, floor } => (
                fmax(p.u[0] - edge, -floor - a),
                fabs(b) - 0.5 * width - self.plan.ends.0,
            ),
            Form::Bowl { .. } => (p.u[0] - edge, f64::NEG_INFINITY),
            Form::Hip { length, .. } => (-2.0 * MARGIN - p.u[0], a - length - self.plan.ends.1),
        };
        let out = fmax(fmax(past, ends) - 1.0, 0.0);
        // Where one comes from in front of a single wall, it is level with the floor.
        let front = match self.plan.form {
            Form::Quarter { floor, .. } => rise(-floor, -0.4 * floor, a).0,
            Form::Hip { .. } => rise(-2.0 * MARGIN, 0.0, p.u[0]).0,
            Form::Pipe { .. } | Form::Bowl { .. } => 1.0,
        };
        let top = self.floor(a) + front * p.tall[0] * self.curve.height;
        // A bank of about 27 degrees at its steepest.
        let far = 3.5 * fabs(top - hill) + 8.0;
        // The floor goes on in the same slope past both ends. A hill that bends away
        // from that has it back soon, or a rise below a pipe would become a trench.
        let share = fmax(rise(0.0, far, out).0, rise(0.0, RUN_OUT, ends).0);
        // Next to a much higher hill the bank gets steeper instead of ending in a cliff.
        let (dx, dz) = (x - self.middle.0, z - self.middle.1);
        let gone = sqrt(dx * dx + dz * dz) - self.reach;
        let share = fmax(share, rise(0.0, SPREAD - 2.0, gone).0);
        (share < 1.0).then_some((top + (hill - top) * share, share))
    }

    /// For ground that is drawn beside the shape's own snow: a height that is
    /// never above it within `room` metres, where the snow here is all the
    /// shape's.
    pub fn under(&self, x: f64, z: f64, room: f64) -> Option<f64> {
        if !self.near(x, z, 0.0) {
            return None;
        }
        let (a, b) = self.local(x, z);
        let here = self.place(a, b);
        if here.own[0] < 1.0 {
            return None;
        }
        let tall = [-room, room]
            .map(|d| self.place(a + d, b).tall[0])
            .into_iter()
            .fold(here.tall[0], fmin);
        let (h, _) = self.curve.at(here.u[0] - room);
        Some(self.floor(a) + tall * h - 0.03 * (1.0 + room))
    }

    /// Height of the wall here as a share of its full height.
    pub fn stands(&self, a: f64, b: f64) -> f64 {
        self.place(a, b).tall[0]
    }

    /// Whether the snow here belongs to the shape, or lies close around it.
    pub fn covers(&self, x: f64, z: f64, room: f64) -> bool {
        if !self.near(x, z, room) {
            return false;
        }
        let (a, b) = self.local(x, z);
        [
            (0.0, 0.0),
            (room, 0.0),
            (-room, 0.0),
            (0.0, room),
            (0.0, -room),
        ]
        .iter()
        .any(|(i, j)| self.place(a + i, b + j).own[0] > 0.0)
    }
}

/// All shapes of a place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shapes {
    pub list: Vec<Shape>,
}

impl Shapes {
    pub fn new(plans: &[Plan]) -> Result<Self, String> {
        let list = plans
            .iter()
            .cloned()
            .map(Shape::new)
            .collect::<Result<_, _>>()?;
        Ok(Self { list })
    }

    /// The ground at a point, with whatever shape lies there.
    #[inline]
    pub fn over(&self, mut ground: SurfacePoint, x: f64, z: f64) -> SurfacePoint {
        for shape in &self.list {
            if shape.near(x, z, 0.0) {
                ground = shape.over(ground, x, z);
            }
        }
        ground
    }

    /// Where a point is in the shape that lies there.
    pub fn spot(&self, p: DVec3) -> Option<Spot> {
        self.list
            .iter()
            .enumerate()
            .filter(|(_, s)| s.near(p.x, p.z, 0.0))
            .find_map(|(i, s)| s.spot(p, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::acos;

    pub fn superpipe() -> Plan {
        Plan {
            name: "Superpipe".into(),
            at: (0.0, 0.0, 100.0),
            bearing: 180.0,
            pitch: 17.0,
            form: Form::Pipe {
                floor: 5.2,
                length: 170.0,
                wander: None,
                twin: None,
            },
            wall: Wall {
                height: 6.7,
                radius: 6.6,
                steep: 82.0,
                ease: 1.2,
                lip: 0.16,
            },
            deck: 8.0,
            ends: (18.0, 14.0),
        }
    }

    fn every_form() -> Vec<Plan> {
        let base = superpipe();
        let low = Wall {
            height: 3.6,
            radius: 4.0,
            steep: 72.0,
            ..base.wall
        };
        let forms = [
            Form::Pipe {
                floor: 5.0,
                length: 120.0,
                wander: Some((5.0, 70.0)),
                twin: None,
            },
            Form::Pipe {
                floor: 4.0,
                length: 90.0,
                wander: None,
                twin: Some(12.8),
            },
            Form::Quarter {
                width: 14.0,
                floor: 10.0,
            },
            Form::Bowl {
                floor: 9.0,
                open: (35.0, 20.0),
            },
            Form::Hip {
                angle: 40.0,
                length: 16.0,
                nose: 2.0,
            },
        ];
        let more = forms.map(|form| Plan {
            name: alloc::format!("{form:?}"),
            pitch: 9.0,
            bearing: 200.0,
            form,
            wall: low,
            ends: (8.0, 8.0),
            ..base.clone()
        });
        core::iter::once(base).chain(more).collect()
    }

    fn hill() -> SurfacePoint {
        SurfacePoint {
            height: 100.0,
            dhdx: 0.0,
            dhdz: 0.0,
        }
    }

    #[test]
    fn a_superpipe_has_the_size_of_a_world_cup_one() {
        let shape = Shape::new(superpipe()).unwrap();
        let c = &shape.curve;
        assert!((c.height - 6.7).abs() < 1.0e-6, "{}", c.height);
        // Lip to lip.
        let wide = 5.2 + 2.0 * c.lip_u;
        assert!((19.0..=21.0).contains(&wide), "{wide}");
        let steepest = (0..4000)
            .map(|i| c.at(f64::from(i) * 0.002).1)
            .fold(0.0, fmax);
        assert!((atan(steepest) * 180.0 / PI - 82.0).abs() < 0.2);
        // Square to the slope, the lip stands that far over the floor.
        let shapes = Shapes::new(&[superpipe()]).unwrap();
        let wall = shape.world(80.0, 2.6 + c.top_u + 0.5);
        let up = shapes.over(hill(), wall.0, wall.1).height - shape.floor(80.0);
        assert!((up * cos(17.0 * PI / 180.0) - 6.7).abs() < 1.0e-6, "{up}");
    }

    #[test]
    fn walls_have_no_steps_or_creases() {
        for plan in every_form() {
            let shapes = Shapes::new(core::slice::from_ref(&plan)).unwrap();
            let shape = &shapes.list[0];
            let ((x, z), r) = shape.circle();
            let e = 1.0e-5;
            for i in 0..20_000 {
                let t = f64::from(i) * 2.399_963;
                let d = r * sqrt((f64::from(i) + 0.5) / 20_000.0);
                let (x, z) = (x + d * cos(t), z + d * sin(t));
                let s = shapes.over(hill(), x, z);
                let at = |x, z| shapes.over(hill(), x, z);
                let dx = (at(x + e, z).height - at(x - e, z).height) / (2.0 * e);
                let dz = (at(x, z + e).height - at(x, z - e).height) / (2.0 * e);
                let near = 1.0e-3 * (1.0 + dx * dx + dz * dz);
                assert!(
                    (s.dhdx - dx).abs() < near,
                    "{}: x at {x},{z}: {} {dx}",
                    plan.name,
                    s.dhdx
                );
                assert!(
                    (s.dhdz - dz).abs() < near,
                    "{}: z at {x},{z}: {} {dz}",
                    plan.name,
                    s.dhdz
                );
            }
        }
    }

    /// Riding straight up the wall, the direction never jumps and the bend comes
    /// in over the ease. A ski at 12 m/s moves 12 mm in a tick.
    #[test]
    fn the_bend_comes_in_smoothly() {
        let c = Curve::new(&superpipe().wall).unwrap();
        let angle = |s: f64| atan(c.at(c.depth(s)).1);
        let ds = 0.012;
        let mut last = 0.0;
        let mut before: Option<f64> = None;
        for i in 0..(c.lip_s / ds) as usize {
            let s = i as f64 * ds;
            let now = angle(s);
            let bend = (now - last) / ds;
            assert!(
                (bend - c.bend(s - 0.5 * ds)).abs() < 0.012,
                "at {s}: {bend}"
            );
            // Change of the push at 12 m/s from one tick to the next, in g.
            if let Some(b) = before {
                let jolt = (bend - b).abs() * 144.0 / 9.81;
                assert!(jolt < 0.09, "at {s}: {jolt}");
            }
            before = (i > 0).then_some(bend);
            last = now;
        }
    }

    #[test]
    fn the_nearest_snow_is_square_to_the_surface() {
        for plan in every_form() {
            let shapes = Shapes::new(core::slice::from_ref(&plan)).unwrap();
            let ((x, z), r) = shapes.list[0].circle();
            let mut seen = 0;
            for i in 0..6000 {
                let t = f64::from(i) * 2.399_963;
                let d = r * sqrt((f64::from(i) + 0.5) / 6000.0);
                let (x, z) = (x + d * cos(t), z + d * sin(t));
                let s = shapes.over(hill(), x, z);
                for off in [-0.02, 0.0, 0.01, 0.05] {
                    let p = DVec3::new(x, s.height, z) + s.normal() * off;
                    let Some(spot) = shapes.spot(p) else { continue };
                    seen += 1;
                    let ground = shapes.over(hill(), spot.at.x, spot.at.z);
                    let error = (spot.at.y - ground.height) * ground.normal().y;
                    // The nose of a hip bends across the wall as well.
                    let most = 1.0e-3 + 0.04 * f64::abs(off);
                    assert!(
                        error.abs() < most,
                        "{} {off}: {error} at {x},{z}",
                        plan.name
                    );
                    // The lip is sharper than the farthest of these is away.
                    let sharp = spot.to_lip.abs() < 0.4;
                    if !sharp {
                        assert!(
                            (spot.off - off).abs() < 1.0e-3 + 0.03 * off.abs(),
                            "{}: {} for {off} at {x},{z}",
                            plan.name,
                            spot.off
                        );
                        let turned = acos(fmin(spot.normal.dot(ground.normal()), 1.0));
                        assert!(
                            turned < 0.004 + 0.3 * off.abs(),
                            "{}: {turned} for {off}",
                            plan.name
                        );
                    }
                }
            }
            assert!(seen > 2000, "{}: {seen}", plan.name);
        }
    }

    /// The nearest snow to a point high over the first metre of a pipe lies before
    /// its start. It once came out hundreds of metres down, and skiers fell there.
    #[test]
    fn the_way_in_has_no_hole() {
        for plan in every_form() {
            let shape = Shape::new(plan).unwrap();
            for i in 0..40_000 {
                let (a, b) = ((i % 200) as f64 * 0.5 - 40.0, (i / 200) as f64 * 0.4 - 40.0);
                let (x, z) = shape.world(a, b);
                let snow = shape.snow(a, &shape.place(a, b)).height;
                let Some(spot) = shape.spot(DVec3::new(x, snow + 1.8, z), 0) else {
                    continue;
                };
                assert!(
                    spot.off < 1.85 && spot.off > 0.0,
                    "{} at {a} {b}: {}",
                    shape.plan.name,
                    spot.off
                );
            }
        }
    }

    /// Below a pipe a hill may rise so that everybody stops there. The ground under
    /// the shape once ran on down through that rise, as a trench with a cliff at its end.
    #[test]
    fn a_rise_below_a_pipe_stays_whole() {
        let shape = Shape::new(superpipe()).unwrap();
        let Form::Pipe { length, .. } = shape.plan.form else {
            unreachable!()
        };
        for past in [26, 35, 45, 55, 65] {
            let (x, z) = shape.world(length + f64::from(past), 0.0);
            let hill = shape.floor(length) + 0.4 * f64::from(past);
            let y = shape.bed(x, z, hill).map_or(hill, |b| b.0);
            assert!(
                (y - hill).abs() < 0.01,
                "{y} for {hill} {past} m past the end"
            );
        }
    }

    /// A hill far above or below a shape meets the ground laid out for it. Where that
    /// ended half way, a cliff stood beside the next piste.
    #[test]
    fn the_ground_around_a_shape_ends_at_the_hill() {
        for plan in every_form() {
            let shape = Shape::new(plan).unwrap();
            let ((x, z), reach) = shape.circle();
            for i in 0..72 {
                let (s, c) = (
                    crate::math::sin(i as f64 * 0.0873),
                    crate::math::cos(i as f64 * 0.0873),
                );
                for high in [-60.0, 60.0] {
                    let at = |r: f64| {
                        let (x, z) = (x + c * r, z + s * r);
                        let hill = shape.floor(shape.local(x, z).0) + high;
                        shape.bed(x, z, hill).map_or(high, |b| b.0 - hill + high)
                    };
                    let edge = at(reach + SPREAD - 0.01);
                    assert!((edge - high).abs() < 0.01, "{}: {edge}", shape.plan.name);
                    for r in 0..40 {
                        let r = reach + 20.0 + r as f64;
                        let step = at(r + 1.0) - at(r);
                        assert!(step.abs() < 5.0, "{}: {step} in a metre", shape.plan.name);
                    }
                }
            }
        }
    }

    #[test]
    fn a_wall_that_cannot_be_is_refused() {
        let wall = superpipe().wall;
        for bad in [
            Wall {
                height: 4.0,
                ..wall
            },
            Wall {
                steep: 89.0,
                ..wall
            },
            Wall {
                radius: 0.1,
                ..wall
            },
        ] {
            assert!(Curve::new(&bad).is_err(), "{bad:?}");
        }
        let short = Plan {
            ends: (100.0, 100.0),
            ..superpipe()
        };
        assert!(Shapes::new(&[short]).is_err());
    }
}
