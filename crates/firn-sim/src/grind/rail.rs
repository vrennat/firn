//! Rails, boxes and logs: lines in space with a top that a ski slides on.
//!
//! A [`Plan`] is the data. [`Rail::build`] lays it over the snow of a place and
//! [`Lip`] is the heap of snow that takes a skier up to it.

use alloc::string::String;
use alloc::vec::Vec;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::math::{G, atan, clamp, cos, fabs, floor, fmax, fmin, lerp, sin, sqrt, tan};
use crate::terrain::SurfacePoint;

/// Metres between the stored points of a rail.
const STEP: f64 = 0.05;
/// The first piece of a rail bends down by this much over this length, m, so
/// that a ski rides up it rather than into it.
const NOSE: [f64; 2] = [0.03, 0.25];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    /// A round steel tube.
    Tube,
    /// Square steel tube, with a flat top.
    Square,
    /// A plastic sheet on a frame, with steel edges.
    Box,
    /// A trunk with its bark off.
    Log,
    /// A picnic table.
    Table,
    /// A stone wall with a steel edge along its top.
    Wall,
}

/// What a ski feels and hears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Matter {
    #[default]
    Steel,
    Plastic,
    Wood,
}

impl Style {
    /// The top falls away to both sides.
    fn round(self) -> bool {
        matches!(self, Self::Tube | Self::Log)
    }
    pub fn matter(self) -> Matter {
        match self {
            Self::Tube | Self::Square | Self::Wall => Matter::Steel,
            Self::Box => Matter::Plastic,
            Self::Log | Self::Table => Matter::Wood,
        }
    }
}

/// A straight piece or an even arc.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leg {
    pub long: f64,
    /// Degrees flatter than the snow beneath. Negative is steeper.
    #[serde(default)]
    pub up: f64,
    /// The same at its end, for an arc.
    #[serde(default)]
    pub to: Option<f64>,
    /// Degrees it turns to the left on the way.
    #[serde(default)]
    pub turn: f64,
}

/// One rail as a place's file describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub name: String,
    pub style: Style,
    /// Across the top, m.
    pub width: f64,
    /// Of its start over the snow, m.
    pub height: f64,
    pub legs: Vec<Leg>,
    /// Metres over which a corner between two pieces is bent.
    #[serde(default = "round")]
    pub round: f64,
    #[serde(default)]
    pub lip: LipPlan,
}

fn round() -> f64 {
    0.9
}

impl Plan {
    /// Along the rail, m.
    pub fn length(&self) -> f64 {
        self.legs.iter().map(|l| l.long).sum()
    }
}

/// The snow in front of a rail.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LipPlan {
    /// Length of the way up, m.
    pub run: f64,
    /// Open air between lip and rail, m.
    pub gap: f64,
    /// Degrees it points up more than the start of the rail does, or than the
    /// snow if the rail starts downward.
    pub kick: f64,
    /// Half the width of its top, m.
    pub half: f64,
    /// How far the lip stands over the start of the rail, m.
    pub over: f64,
}

impl Default for LipPlan {
    fn default() -> Self {
        Self {
            run: 6.5,
            gap: 0.5,
            kick: 5.0,
            half: 1.3,
            over: 0.05,
        }
    }
}

/// A rail at one place along it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// Middle of the top.
    pub p: DVec3,
    pub along: DVec3,
    pub up: DVec3,
    pub left: DVec3,
    /// How `along` changes per metre.
    pub bend: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rail {
    pub plan: Plan,
    points: Vec<DVec3>,
    along: Vec<DVec3>,
    /// Feet of its supports on the snow, and how far along each stands.
    pub posts: Vec<(f64, DVec3)>,
    pub(crate) bars: Vec<([DVec3; 2], f64)>,
    lip: Lip,
    middle: DVec3,
    reach: f64,
    /// Height of its end over the snow, m, and how much steeper than the rail that falls
    /// behind it.
    behind: [f64; 2],
}

/// How much sooner than in a free fall the skis are down behind a rail, s, as measured with
/// robots on 125 of them.
const REACH: f64 = 0.03;

/// A heap of snow with a straight way up it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lip {
    /// Middle of its top edge, on the level, and the level direction over it.
    pub top: DVec3,
    pub along: DVec3,
    pub rise: f64,
    pub run: f64,
    /// Slope at the top relative to the snow.
    kick: f64,
    pub half: f64,
}

impl Lip {
    /// Metres over which the back falls away.
    const BACK: f64 = 0.8;

    fn shoulder(&self) -> f64 {
        0.7 + 1.6 * self.rise
    }

    /// West, north, east and south end of its snow.
    pub fn bounds(&self) -> [f64; 4] {
        let side = self.half + self.shoulder();
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (u, v) in [
            (-self.run, side),
            (-self.run, -side),
            (Self::BACK, side),
            (Self::BACK, -side),
        ] {
            let x = self.top.x + self.along.x * u + self.along.z * v;
            let z = self.top.z + self.along.z * u - self.along.x * v;
            b = [fmin(b[0], x), fmin(b[1], z), fmax(b[2], x), fmax(b[3], z)];
        }
        b
    }

    /// Snow it puts on the ground at a point, and how that changes along x and z.
    pub fn snow(&self, x: f64, z: f64) -> SurfacePoint {
        let (dx, dz) = (x - self.top.x, z - self.top.z);
        let (a, b) = (self.along.x, self.along.z);
        // Left of the way over it is +X when it points along +Z.
        let (u, v) = (dx * a + dz * b, dx * b - dz * a);
        let wide = fabs(v) - self.half;
        if u <= -self.run || u >= Self::BACK || wide >= self.shoulder() {
            return SurfacePoint::default();
        }
        let (height, slope) = if u < 0.0 {
            let t = (u + self.run) / self.run;
            let k = self.kick * self.run / self.rise;
            let (p, q) = (3.0 - k, k - 2.0);
            (
                self.rise * t * t * (p + q * t),
                self.rise * t * (2.0 * p + 3.0 * q * t) / self.run,
            )
        } else {
            let w = u / Self::BACK;
            let push = self.kick * Self::BACK;
            (
                self.rise * (1.0 + w * w * (2.0 * w - 3.0)) + push * w * (1.0 + w * (w - 2.0)),
                (self.rise * 6.0 * w * (w - 1.0) + push * (1.0 + w * (3.0 * w - 4.0))) / Self::BACK,
            )
        };
        let t = clamp(wide / self.shoulder(), 0.0, 1.0);
        let hold = 1.0 - t * t * (3.0 - 2.0 * t);
        let fall = -6.0 * t * (1.0 - t) / self.shoulder() * if v < 0.0 { -1.0 } else { 1.0 };
        let (by_u, by_v) = (slope * hold, height * fall);
        SurfacePoint {
            height: height * hold,
            dhdx: by_u * a + by_v * b,
            dhdz: by_u * b - by_v * a,
        }
    }
}

impl Rail {
    /// Lays a rail over snow of the given height, from `(x, z)` in the level
    /// direction `along`. `(x, z)` is where the rail starts. Its lip is not part
    /// of `ground`.
    pub fn build(
        plan: &Plan,
        ground: &dyn Fn(f64, f64) -> f64,
        x: f64,
        z: f64,
        along: DVec3,
    ) -> Self {
        let along = DVec3::new(along.x, 0.0, along.z).normalize_or(DVec3::Z);
        let length = plan.length();
        let count = floor(length / STEP + 0.5) as usize;
        // The snow a little up and down the hill, so that a bump under one end
        // does not tilt the rail.
        let far = fmax(length, 4.0);
        let fall = (ground(x + along.x * far, z + along.z * far) - ground(x, z)) / far;
        let snow = atan(fall);
        // Where the legs begin, and the way and slope that corners blend.
        let mut starts: Vec<(f64, f64, Leg)> = Vec::new();
        let (mut at, mut turned) = (0.0, 0.0);
        for leg in &plan.legs {
            starts.push((at, turned, *leg));
            at += leg.long;
            turned += leg.turn;
        }
        let pitch = |leg: &(f64, f64, Leg), s: f64| {
            let t = clamp((s - leg.0) / leg.2.long, 0.0, 1.0);
            lerp(leg.2.up, leg.2.to.unwrap_or(leg.2.up), t)
        };
        let half = 0.5 * plan.round;
        let way = |s: f64| {
            let i = starts.partition_point(|l| l.0 <= s).max(1) - 1;
            // Within half a bend of a corner both pieces have a say.
            let corner = |k: usize| {
                let t = clamp((s - starts[k].0 + half) / plan.round, 0.0, 1.0);
                let share = t * t * (3.0 - 2.0 * t);
                lerp(pitch(&starts[k - 1], s), pitch(&starts[k], s), share)
            };
            let up = if i + 1 < starts.len() && s > starts[i + 1].0 - half {
                corner(i + 1)
            } else if i > 0 && s < starts[i].0 + half {
                corner(i)
            } else {
                pitch(&starts[i], s)
            };
            let (from, before, leg) = &starts[i];
            let turn = before + leg.turn * (s - from) / leg.long;
            let (up, turn) = (snow + up.to_radians(), turn.to_radians());
            let flat = DVec3::new(
                along.x * cos(turn) + along.z * sin(turn),
                0.0,
                along.z * cos(turn) - along.x * sin(turn),
            );
            flat * cos(up) + DVec3::Y * sin(up)
        };
        let mut p = DVec3::new(x, ground(x, z) + plan.height, z);
        let mut points = Vec::with_capacity(count + 1);
        let mut ways = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let s = i as f64 * STEP;
            points.push(p);
            ways.push(way(s));
            p += way(s + 0.5 * STEP) * STEP;
        }
        let middle = points.iter().sum::<DVec3>() / points.len() as f64;
        let reach = (points.iter()).fold(0.0, |r, p| fmax(r, p.distance(middle)));
        let (end, way) = (points[count], ways[count]);
        let flat = DVec3::new(way.x, 0.0, way.z);
        let level = flat.length();
        let below = |far: f64| ground(end.x + flat.x * far, end.z + flat.z * far);
        let behind = [
            fmax(end.y - below(0.0), 0.0),
            (way.y - (below(3.0) - below(0.0)) / 3.0) / level,
        ];
        let spots = libm::ceil((length - 0.8) / 2.6) as usize;
        let posts = (0..=spots)
            .map(|k| {
                let s = 0.4 + (length - 0.8) * k as f64 / spots as f64;
                let p = points[floor(s / STEP) as usize];
                (s, DVec3::new(p.x, ground(p.x, p.z), p.z))
            })
            .collect();
        let gap = plan.lip.gap;
        let top = DVec3::new(x - along.x * gap, 0.0, z - along.z * gap);
        let slope = tan(snow);
        // The lip continues over the gap onto the start of the rail.
        let bare = ground(top.x, top.z);
        let start = points[0].y;
        let rise = start + plan.lip.over - slope * gap - bare;
        let lip = Lip {
            top,
            along,
            rise: fmax(rise, 0.02),
            run: plan.lip.run,
            kick: tan((plan.lip.kick + fmax(plan.legs[0].up, 0.0)).to_radians()),
            half: plan.lip.half,
        };
        let mut rail = Self {
            bars: Vec::new(),
            plan: plan.clone(),
            points,
            along: ways,
            posts,
            lip,
            middle,
            reach,
            behind,
        };
        rail.bars = rail.structure();
        for &([a, b], radius) in &rail.bars {
            let far = a.distance(middle).max(b.distance(middle));
            rail.reach = rail.reach.max(far + radius);
        }
        rail
    }

    pub fn length(&self) -> f64 {
        (self.points.len() - 1) as f64 * STEP
    }

    /// The same one in another place. The snow there has to have the same shape.
    pub fn moved(&self, by: DVec3) -> Self {
        let mut rail = self.clone();
        rail.points.iter_mut().for_each(|p| *p += by);
        rail.posts.iter_mut().for_each(|(_, p)| *p += by);
        for (axis, _) in &mut rail.bars {
            *axis = axis.map(|p| p + by);
        }
        rail.lip.top += by;
        rail.middle += by;
        rail
    }

    pub fn half(&self) -> f64 {
        0.5 * self.plan.width
    }

    /// Seconds from its end down to the snow for skis that slide off it at `speed` while the
    /// body rises off it at `up`. The legs reach for the snow and are there a little sooner.
    pub(super) fn fall(&self, speed: f64, up: f64) -> f64 {
        let [high, steeper] = self.behind;
        let rise = steeper * speed + up;
        let free = (rise + sqrt(fmax(rise * rise + 2.0 * G * high, 0.0))) / G;
        fmax(free - REACH, 0.0)
    }

    pub fn matter(&self) -> Matter {
        self.plan.style.matter()
    }

    pub fn lip(&self) -> &Lip {
        &self.lip
    }

    /// A ball around all of it.
    pub fn ball(&self) -> (DVec3, f64) {
        (self.middle, self.reach)
    }

    /// Both skis side by side do not fit on top of it.
    pub fn narrow(&self) -> bool {
        self.plan.width < 0.3 || self.plan.style.round()
    }

    /// The rail `s` metres along it. Past the ends it goes straight on.
    pub fn at(&self, s: f64) -> Frame {
        let last = self.points.len() - 1;
        let inside = clamp(s, 0.0, self.length());
        let i = (floor(inside / STEP) as usize).min(last - 1);
        let t = inside / STEP - i as f64;
        let (a, b) = (self.along[i], self.along[i + 1]);
        let along = a.lerp(b, t).normalize();
        // A cubic through both ends with their directions.
        let (p, q) = (self.points[i], self.points[i + 1]);
        let (t2, t3) = (t * t, t * t * t);
        let on = p * (2.0 * t3 - 3.0 * t2 + 1.0)
            + a * (STEP * (t3 - 2.0 * t2 + t))
            + q * (3.0 * t2 - 2.0 * t3)
            + b * (STEP * (t3 - t2));
        let up = (DVec3::Y - along * along.y).normalize();
        let before = self.along[i.saturating_sub(1)];
        let after = self.along[(i + 2).min(last)];
        let span = ((i + 2).min(last) - i.saturating_sub(1)) as f64 * STEP;
        let bend = if s == inside {
            (after - before) / span
        } else {
            DVec3::ZERO
        };
        Frame {
            p: on + along * (s - inside),
            along,
            up,
            left: up.cross(along),
            bend,
        }
    }

    /// How far along the rail a point is. Less than 0 before its start and more
    /// than its length past its end. `near` is where to start looking.
    pub fn nearest(&self, p: DVec3, near: Option<f64>) -> f64 {
        let mut s = near.unwrap_or_else(|| {
            let far = |i: &usize| self.points[*i].distance_squared(p);
            let best = (0..self.points.len()).step_by(8);
            best.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0) as f64 * STEP
        });
        for _ in 0..4 {
            let f = self.at(s);
            let miss = (p - f.p).dot(f.along);
            s += miss;
            if fabs(miss) < 1.0e-4 {
                break;
            }
        }
        s
    }

    /// How far the top at `y` metres left of the middle and `s` along lies below
    /// the frame's origin, and whether there is any rail there.
    pub fn drop(&self, s: f64, y: f64) -> Option<f64> {
        let half = self.half();
        if fabs(y) > half || s < 0.0 || s > self.length() {
            return None;
        }
        let nose = clamp(1.0 - s / NOSE[1], 0.0, 1.0);
        let round = if self.plan.style.round() {
            half - sqrt(fmax(half * half - y * y, 0.0))
        } else {
            0.0
        };
        Some(NOSE[0] * nose * nose + round)
    }

    /// Lateral clearance of a leg at a given boot height relative to the top.
    /// Above the seat or between it and the table, only the deck can hit.
    pub(super) fn shin_room(&self, high: f64, side: f64, shin: f64) -> f64 {
        if self.plan.style == Style::Table
            && high < -self.seat_height()
            && fabs(side) >= self.seat_offset() - Self::SEAT_WIDTH * 0.5 - shin
        {
            self.seat_offset() + Self::SEAT_WIDTH * 0.5 + shin
        } else {
            self.half() + shin
        }
    }

    /// A ball of the rail nearest to a point, for a body that falls against it:
    /// its middle and radius.
    pub fn near(&self, p: DVec3) -> (DVec3, f64) {
        let f = self.at(clamp(self.nearest(p, None), 0.0, self.length()));
        let r = clamp(self.half(), 0.05, 0.2);
        let room = self.half() - r;
        let side = (p - f.p).dot(f.left);
        let top = f.p + f.left * clamp(side, -room, room) - f.up * r;
        if self.plan.style == Style::Table {
            // The closest point may lie on a bench, below and outside the deck.
            let mid = self.seat_offset().copysign(side);
            let radius = Self::SEAT_THICKNESS / 2.0;
            let half = Self::SEAT_WIDTH / 2.0 - radius;
            let seat = f.p + f.left * clamp(side, mid - half, mid + half)
                - f.up * (self.seat_height() + radius);
            if p.distance(seat) - radius < p.distance(top) - r {
                return (seat, radius);
            }
        }
        (top, r)
    }

    /// How far from the middle a base still finds something to stand on, m.
    pub fn bearing(&self) -> f64 {
        if self.plan.style.round() {
            fmin(0.6 * self.half(), 0.09)
        } else {
            self.half()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn kinked() -> Rail {
        let leg = |long, up, turn| Leg {
            long,
            up,
            turn,
            ..Leg::default()
        };
        let plan = Plan {
            name: "kinked".into(),
            style: Style::Square,
            width: 0.1,
            height: 0.4,
            legs: vec![leg(5.0, 4.0, 0.0), leg(5.0, -6.0, 20.0), leg(4.0, 2.0, 0.0)],
            round: round(),
            lip: LipPlan::default(),
        };
        // Snow that falls 10 cm every metre to the south.
        Rail::build(&plan, &|_, z| -0.1 * z, 3.0, 8.0, DVec3::Z)
    }

    fn picnic_table() -> Rail {
        let plan = Plan {
            style: Style::Table,
            width: 0.8,
            height: 0.72,
            ..kinked().plan
        };
        Rail::build(&plan, &|_, _| 0., 0., 0., DVec3::Z)
    }

    #[test]
    fn a_leaning_shin_reaches_the_bench_before_the_ski_under_it() {
        let rail = picnic_table();
        let f = rail.at(2.);
        let shape = crate::ski::SkiShape::preset(Default::default());
        for side in [-1., 1.] {
            let mut s = crate::skier::Skier::new(&shape, Default::default(), &Default::default());
            let out = f.left * side;
            let seat = f.p + out * rail.seat_offset() - f.up * rail.seat_height();
            s.pelvis.pose.p = f.p + f.up * 0.1 + out * 0.2;
            s.feet[0].pose.p = seat + out * 0.30 - f.up * 0.34;
            s.feet[1].pose.p = f.p + f.up;
            let v = f.along * 20. - out * 4.;
            for b in [&mut s.upper, &mut s.pelvis, &mut s.feet[0]] {
                b.velocity = v;
            }
            s.feet[1].velocity = v;
            let mut g = crate::grind::Grind::default();
            g.bump(&mut s, core::slice::from_ref(&rail), 0..1, crate::sim::TICK);
            assert!(g.pull.dot(out) > 0., "no resistance on side {side}");
            let change = g.pull.dot(out) * crate::sim::TICK;
            assert!(change <= 4. + 1e-7, "normal speed change {change}");
            assert!(g.pull.dot(f.along).abs() < 1e-7);
            assert!(g.blow <= g.tune.trip);
        }
    }

    #[test]
    fn a_bench_graze_does_not_shove_the_skier_but_a_hard_strike_can_trip_them() {
        let rail = picnic_table();
        let f = rail.at(2.);
        let shape = crate::ski::SkiShape::preset(Default::default());
        let mut skier = crate::skier::Skier::new(&shape, Default::default(), &Default::default());
        skier.pelvis.pose.p = f.p;
        skier.feet[1].pose.p = f.p + f.up;
        for sign in [-1., 1.] {
            let out = f.left * sign;
            let seat = f.p + out * rail.seat_offset() - f.up * rail.seat_height();
            let mut hit = |depth: f64, speed: f64| {
                skier.feet[0].pose.p = seat - f.up * depth;
                skier.feet[0].velocity = -out * speed;
                let mut grind = crate::grind::Grind::default();
                grind.bump(
                    &mut skier,
                    core::slice::from_ref(&rail),
                    0..1,
                    crate::sim::TICK,
                );
                (grind.blow > grind.tune.trip, grind.pull.dot(out))
            };
            assert_eq!(hit(-0.01, 7.), (false, 0.));
            assert_eq!(hit(0.02, 1.), (false, 0.));
            assert_eq!(hit(0.02, 7.), (true, 0.));
            assert!(hit(0.08, 1.).1 > 0.);
        }
    }

    #[test]
    fn the_bench_only_catches_low_legs_and_the_nearest_falling_body() {
        let rail = picnic_table();
        let f = rail.at(2.);
        for sign in [-1., 1.] {
            let side = sign * rail.seat_offset();
            let height = -rail.seat_height();
            let deck = rail.half() + 0.08;
            let outer = rail.seat_offset() + Rail::SEAT_WIDTH / 2. + 0.08;
            assert_eq!(rail.shin_room(height + 0.01, side, 0.08), deck);
            assert_eq!(rail.shin_room(height, side, 0.08), deck);
            assert_eq!(rail.shin_room(height - 0.02, side, 0.08), outer);
            assert_eq!(rail.shin_room(height - 0.08, side, 0.08), outer);
            assert_eq!(rail.shin_room(height - 0.08, sign * 0.485, 0.08), deck);
            let seat = f.p + f.left * side + f.up * height;
            let (near, radius) = rail.near(seat);
            assert!((near + f.up * radius).distance(seat) < 1e-6);
            assert_eq!(radius, Rail::SEAT_THICKNESS / 2.);
            // Over the deck it is the deck that catches.
            let above = f.p + f.left * (sign * 0.15) + f.up * 0.1;
            let (near, radius) = rail.near(above);
            assert!(near.distance(above) - radius < 0.15);
            assert!((near - f.p).dot(f.left).abs() <= rail.half() + 1e-9);
        }
    }

    #[test]
    fn a_rail_goes_where_its_legs_say() {
        let rail = kinked();
        assert!((rail.length() - 14.0).abs() < 0.06);
        let snow = (-0.1f64).atan();
        for (s, up, turn) in [(2.5, 4.0, 0.0), (7.5, -6.0, 10.0), (12.0, 2.0, 20.0)] {
            let along = rail.at(s).along;
            let pitch = (along.y.asin() - snow).to_degrees();
            let way = along.x.atan2(along.z).to_degrees();
            assert!((pitch - up).abs() < 0.3, "{pitch} at {s}");
            assert!((way - turn).abs() < 0.8, "{way} at {s}");
        }
        let mut before = rail.at(0.0);
        for i in 1..=2800 {
            let s = f64::from(i) * 0.005;
            let f = rail.at(s);
            // One smooth line whose frames stand square to it.
            assert!((f.p - before.p).length() < 0.0051);
            assert!(f.along.dot(before.along) > 0.9999);
            let square = f.along.dot(f.up).abs() + f.left.dot(f.up).abs();
            assert!(square < 1.0e-9 && f.up.y > 0.9);
            // Found again from a point beside and over it.
            let p = f.p + f.left * 0.2 + f.up * 0.3;
            assert!((rail.nearest(p, None) - s).abs() < 0.01, "at {s}");
            before = f;
        }
    }

    #[test]
    fn the_snow_before_a_rail_is_smooth_and_meets_it() {
        let rail = kinked();
        let lip = rail.lip();
        let [west, north, east, south] = lip.bounds();
        let h = 1.0e-5;
        let (mut top, mut steps) = (0.0f64, 0);
        let mut x = west - 0.2;
        while x < east + 0.2 {
            let mut z = north - 0.2;
            while z < south + 0.2 {
                let p = lip.snow(x, z);
                let by_x = (lip.snow(x + h, z).height - lip.snow(x - h, z).height) / (2.0 * h);
                let by_z = (lip.snow(x, z + h).height - lip.snow(x, z - h).height) / (2.0 * h);
                assert!(
                    (p.dhdx - by_x).abs() < 1.0e-3,
                    "{} {by_x} at {x} {z}",
                    p.dhdx
                );
                assert!(
                    (p.dhdz - by_z).abs() < 1.0e-3,
                    "{} {by_z} at {x} {z}",
                    p.dhdz
                );
                top = top.max(p.height);
                steps += 1;
                z += 0.0613;
            }
            x += 0.0517;
        }
        assert!(steps > 5000 && top > 0.3, "{steps} {top}");
        // Skis that leave it straight on pass a little over the start of the rail.
        let edge = -0.1 * lip.top.z + lip.snow(lip.top.x, lip.top.z - 1.0e-6).height;
        let climb = lip.snow(lip.top.x, lip.top.z - 1.0e-6).dhdz - 0.1;
        let over = edge + climb * rail.plan.lip.gap - rail.at(0.0).p.y;
        assert!((0.0..0.2).contains(&over), "{over}");
    }
}
