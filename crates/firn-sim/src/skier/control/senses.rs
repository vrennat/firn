//! Feeling: where the body is over the feet, how it moves, which way is up and
//! what the snow is like. It decides nothing about the skiing, but every later step
//! goes by it, so a change here reaches all of them.

use glam::DVec3;

use super::{MIN_SUPPORT, bite::Bite, ease};
use crate::math::{G, atan2, clamp, fabs, fmax, fmin, sin, smoothstep, sqrt, tan};
use crate::skier::flight::Flight;
use crate::skier::{Skier, SkierTuning};
use crate::snow::ContactProfile;
use crate::terrain::Terrain;

/// What the skier feels, smoothed. Also read by animation, sound and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sense {
    /// Snow normal under the feet, ski heading, and right.
    pub normal: DVec3,
    pub heading: DVec3,
    pub right: DVec3,
    /// Share of each foot's weight on the snow, 0 to 1.
    pub contact: [f64; 2],
    /// Body offset from the ankles: right, forward, up, m, and rates.
    pub offset: DVec3,
    pub offset_rate: DVec3,
    /// Lean of the body from the snow normal, rad.
    pub lean: f64,
    /// Acceleration of the feet, world, m/s², less what the hidden hand adds.
    pub feet: DVec3,
    /// Centre-of-mass velocity in the slope plane, m/s. Unlike ankle motion,
    /// this is unaffected by moving the skis under the body.
    pub travel: DVec3,
    /// Acceleration from gravity, snow, air and poles, m/s².
    pub acceleration: DVec3,
    /// Acceleration from ski contact alone, m/s². In a skid, air drag on
    /// the body can be large even as the edges lose their grip.
    pub snow: DVec3,
    /// Last measured snow load as a fraction of standing load.
    pub support: f64,
    /// Speed of the feet along the skis and to the right, m/s.
    pub speed: f64,
    pub side_speed: f64,
    /// Speed of the feet in any direction, m/s.
    pub feet_speed: f64,
    /// How much this is a slow traverse or start on a very steep face, 0 to 1. The snow
    /// carries little of the weight there, and the skis stand high on their edges.
    pub perched: f64,
    /// Ski heading relative to travel, rad, and turn rate, rad/s.
    pub skid: f64,
    pub yaw_rate: f64,
    /// Measured edge angle of each ski, rad.
    pub edge: [f64; 2],
    /// How well the snow holds an edge next to groomed snow.
    pub grip: f64,
    /// 0 on a hard surface, 1 when the skis ride in deep snow.
    pub deep: f64,
    /// 0 on snow that bears a ski, 1 where one would sink. Fast skis float, and
    /// then only this tells powder from a groomed run.
    pub soft: f64,
    /// How fast the snow normal is tipping, 1/s.
    pub tilting: DVec3,
    /// How far the sidewalls have sunk into the snow, from clear to buried.
    pub buried: f64,
    /// Height of the lower boot over the snow, m.
    pub gap: f64,
    /// Up without a trick, the same as `normal` when there is none.
    pub square: DVec3,
}

impl Sense {
    /// How much the feet have to push against, 0 in the air to 1.
    pub(super) fn ground(&self) -> f64 {
        fmin(self.contact[0] + self.contact[1], 1.0)
    }

    /// How far the skis only brush the snow, 0 when they carry the body to 1.
    pub(super) fn brushing(&self, t: &SkierTuning) -> f64 {
        1.0 - smoothstep(
            t.light[0],
            fmax(t.light[1], t.light[0] + 1e-3),
            self.support,
        )
    }

    /// Height of the body over the feet, m, never so low that the balance blows up.
    pub(super) fn tall(&self) -> f64 {
        fmax(self.offset.z, 0.35)
    }

    /// Gravity along the slope to the right and ahead, m/s².
    pub(super) fn pull_right(&self) -> f64 {
        -G * self.right.y
    }

    pub(super) fn pull_ahead(&self) -> f64 {
        -G * self.heading.y
    }

    /// How fast the skis slide out to the other side than `side`, m/s, 1 being right.
    pub(super) fn outward(&self, side: f64) -> f64 {
        self.speed * tan(clamp(self.skid, -1.2, 1.2)) * side
    }

    /// How much this is powder, whether the skis are down in it or float.
    pub(super) fn mired(&self) -> f64 {
        fmax(self.deep, self.soft)
    }
}

/// The skis and the ankles between them, with the strides of a skater taken out.
struct Footing {
    /// Sum of the ways the skis point.
    ahead: DVec3,
    ankles: DVec3,
    velocity: DVec3,
    spin: DVec3,
}

/// What it takes to feel all that.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Senses {
    started: bool,
    last_feet: DVec3,
    /// How soft the snow ahead was when last looked at, and ticks to the next
    /// look.
    yields: f64,
    look: u32,
}

impl Senses {
    /// Brings `sense` up to date. True in the first tick, when there is nothing to
    /// smooth from yet.
    pub fn step(
        &mut self,
        sense: &mut Sense,
        flight: &mut Flight,
        s: &Skier,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> bool {
        let first = !self.started;
        self.started = true;
        let old = *sense;
        let feet = stand(sense, s, first, dt);
        let (n, under) = square_up(sense, flight, s, terrain, first, dt);
        let h = feet.ahead;
        sense.normal = n;
        for i in 0..2 {
            let foot = &s.feet[i].pose;
            sense.edge[i] = atan2(foot.left().dot(under[i]), foot.up().dot(under[i]));
        }
        sense.heading = (h - n * h.dot(n)).normalize();
        sense.right = sense.heading.cross(n);
        balance(sense, &old, &feet, s, first, dt);
        self.pushes(sense, &feet, s, first, dt);
        if first {
            sense.grip = 1.0;
        }
        learn_grip(sense, s, dt);
        self.sink(sense, feet.ankles, s, terrain, dt);
        first
    }

    /// How the whole skier is pushed about, and how fast the feet go.
    fn pushes(&mut self, sense: &mut Sense, feet: &Footing, s: &Skier, first: bool, dt: f64) {
        let (n, h, right) = (sense.normal, sense.heading, sense.right);
        let feet_v = feet.velocity;
        let a = if first {
            DVec3::ZERO
        } else {
            // The hand pulls on everything alike, which nobody can feel.
            (feet_v - self.last_feet) / dt - s.outside.hand.guide
        };
        self.last_feet = feet_v;
        sense.feet += (a - sense.feet) * ease(dt, s.tune.sense);
        sense.speed = feet_v.dot(h);
        sense.side_speed = feet_v.dot(right);
        sense.feet_speed = feet_v.length();
        // It takes a while of standing there. Going over an edge, or coming down on a
        // steep landing, is none of it.
        let steep = 1.0 - smoothstep(0.62, 0.72, n.y);
        let slow = 1.0 - smoothstep(6.0, 12.0, sense.feet_speed);
        let perched = steep * slow * smoothstep(0.2, 0.6, sense.ground());
        sense.perched = fmin(
            perched,
            sense.perched + (perched - sense.perched) * ease(dt, 0.3),
        );
        // Past sideways the skis run a little backward, and that still counts.
        // Sliding straight backward does not.
        let least = 0.3 - 0.7 * fabs(sense.side_speed);
        let direction = s.tricks.direction();
        sense.skid = atan2(
            -sense.side_speed * direction,
            fmax(sense.speed * direction, least),
        );

        // Separate the path from the fast motions of the feet. A shove between
        // hips and boots should never cause a course correction.
        sense.travel = s.velocity().reject_from(n);
        let snow = s.skis[0].report.force + s.skis[1].report.force;
        let external = (snow + s.outside.drag + s.poles) / s.mass() - DVec3::Y * G;
        let gain = ease(dt, s.tune.sense);
        sense.acceleration += (external - sense.acceleration) * gain;
        sense.snow += (snow / s.mass() - sense.snow) * gain;
        let weight = s.mass() * G * s.tricks.upright(n) + s.mass() * s.ride.press;
        sense.support = fmax(0.0, snow.dot(n) / fmax(weight, s.mass() * MIN_SUPPORT));
    }

    /// How deep the skis run, and how soft the snow is.
    fn sink(
        &mut self,
        sense: &mut Sense,
        ankles: DVec3,
        s: &Skier,
        terrain: &dyn Terrain,
        dt: f64,
    ) {
        let depth = fmax(s.skis[0].report.depth_mid, s.skis[1].report.depth_mid);
        // The sidewall meets snow well before the ski floats in powder.
        let [start, full] = s.tune.sidewall_depth;
        let bank = smoothstep(start, fmax(full, start + 0.001), depth);
        sense.buried += (bank - sense.buried) * ease(dt, 0.06);
        // In deep snow the skis float and the edges hardly count.
        let deep = smoothstep(0.04, 0.16, depth);
        sense.deep += (deep - sense.deep) * ease(dt, 0.08);
        if self.look == 0 {
            self.look = 20;
            let mut snow = ContactProfile::default();
            terrain.profile(ankles.x, ankles.z, &mut snow);
            self.yields = 1.0 - smoothstep(2.0e4, 6.0e4, snow.pressure(0.1));
        }
        self.look -= 1;
        sense.soft += (self.yields - sense.soft) * ease(dt, 0.05);
    }
}

/// Weight on each foot, and where the feet are.
fn stand(sense: &mut Sense, s: &Skier, first: bool, dt: f64) -> Footing {
    let old = *sense;
    let mut h = DVec3::ZERO;
    let mut feet_v = DVec3::ZERO;
    let mut spin = DVec3::ZERO;
    let mut ankles = DVec3::ZERO;
    // A foot on its way out to push off, or back, is where it should be. The balance
    // goes by where it would stand otherwise.
    let skate = &s.skate;
    let [aside, moves] = skate.shifted(old.right, old.heading, old.normal);
    for i in 0..2 {
        let c = clamp(s.skis[i].report.load / 60.0, 0.0, 1.0);
        sense.contact[i] = if first {
            1.0
        } else {
            // Keep pushing through a bounce of a few hundredths of a second.
            let time = if c > old.contact[i] { 0.005 } else { 0.06 };
            old.contact[i] + (c - old.contact[i]) * ease(dt, time)
        };
        let foot = &s.feet[i];
        h += skate.unturned(i, foot.pose.forward(), old.normal);
        ankles += s.ankle(i) * 0.5;
        feet_v += foot.velocity_at(s.ankle(i)) * 0.5;
        spin += foot.spin * 0.5;
    }
    let ankles = ankles - aside;
    let feet_v = feet_v - moves;
    let turns = 0.5 * (skate.steps[0].toe_rate - skate.steps[1].toe_rate);
    let spin = spin - old.normal * turns;
    Footing {
        ahead: h,
        ankles,
        velocity: feet_v,
        spin,
    }
}

/// Which way is up for the balance, and square to the snow under each foot.
fn square_up(
    sense: &mut Sense,
    flight: &mut Flight,
    s: &Skier,
    terrain: &dyn Terrain,
    first: bool,
    dt: f64,
) -> (DVec3, [DVec3; 2]) {
    let old = sense.normal;
    // The slope under the skier, and under each foot. Off a lip the boots are
    // out in the open while the tails still touch: that counts as flying, or
    // the skier would square up to the face below for a moment.
    let below = [0, 1].map(|i| {
        let p = s.feet[i].pose.p;
        let (at, n) = terrain.touch(p);
        (n, (p - at).dot(n))
    });
    sense.gap = fmin(below[0].1, below[1].1);
    let clear = sense.gap > s.tune.flight.clear;
    let light = fmax(sense.contact[0], sense.contact[1]) < 0.5;
    // On and over a curved wall `ride` knows which way is up.
    let walls = s.ride.on();
    if (light || clear) && !first && !walls {
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let pull = s.outside.drag / s.mass() - DVec3::Y * G;
        let t = &s.tune.flight;
        let up = sense.square;
        let n = flight.step(t, terrain, up, feet, s.velocity(), pull, dt);
        sense.square = n;
        // A trick turns the balance of the body with the skier.
        let n = s.tricks.up().unwrap_or(n);
        (n, [n; 2])
    } else {
        flight.end(dt);
        let each = [0, 1].map(|i| {
            let (under, gap) = below[i];
            if let Some(up) = s.ride.up {
                return up;
            }
            if sense.contact[i] >= 0.5 {
                return under;
            }
            // Lifted: read the slope where the foot will come down.
            let v = s.feet[i].velocity;
            let up = v.dot(under);
            let time = (up + sqrt(up * up + 2.0 * G * fmax(gap, 0.0))) / G;
            let at = s.feet[i].pose.p + v * clamp(time, 0.0, 1.0);
            terrain.touch(at).1
        });
        let n = (each[0] + each[1]).normalize();
        // On the first tick back from an inverted trick the old "up"
        // belongs to the body. Blending the wall with that vector makes
        // gravity point out of the snow and breaks the balance solver.
        let inverted = old.y <= 0.0 && s.ride.up.is_none();
        let n = if first || inverted {
            n
        } else {
            old.lerp(n, ease(dt, 0.02)).normalize_or(n)
        };
        sense.square = n;
        (n, each)
    }
}

/// Where the body is over the feet and how fast it moves there.
fn balance(sense: &mut Sense, old: &Sense, feet: &Footing, s: &Skier, first: bool, dt: f64) {
    let n = sense.normal;
    let (h, right) = (sense.heading, sense.right);

    let mass = s.upper.mass + s.pelvis.mass;
    let com = (s.upper.com() * s.upper.mass + s.pelvis.com() * s.pelvis.mass) / mass;
    let vel = (s.upper.velocity * s.upper.mass + s.pelvis.velocity * s.pelvis.mass) / mass;
    let (d, v) = (com - feet.ankles, vel - feet.velocity);
    sense.yaw_rate = -feet.spin.dot(n);
    let o = DVec3::new(d.dot(right), d.dot(h), d.dot(n));
    sense.offset = o;
    // The frame turns with the skis and tips with the slope.
    let trick = s.tricks.spin();
    let [time, share] = s.tune.tilt;
    let share = if trick.is_some() { 1.0 } else { share };
    let tipping = if first || s.tricks.settling() {
        DVec3::ZERO
    } else {
        (sense.normal - old.normal) / dt
    };
    sense.tilting = match trick {
        Some((spin, _)) => spin.cross(n),
        None => sense.tilting + (tipping - sense.tilting) * ease(dt, time),
    };
    let tip = [sense.tilting.dot(right), sense.tilting.dot(h)].map(|r| r * share);
    sense.offset_rate = DVec3::new(
        v.dot(right) - sense.yaw_rate * o.y - tip[0] * o.z,
        v.dot(h) + sense.yaw_rate * o.x - tip[1] * o.z,
        v.dot(n) + tip[0] * o.x + tip[1] * o.y,
    );
    sense.lean = atan2(o.x, o.z);
}

/// How much this snow holds, from the feel of the loaded ski.
fn learn_grip(sense: &mut Sense, s: &Skier, dt: f64) {
    // Both skis must update the same estimate, in either order.
    let mut update = 0.0;
    for i in 0..2 {
        let r = &s.skis[i].report;
        let edge = fabs(sense.edge[i]);
        if r.load > 100.0 && edge > 0.12 {
            // The snow's strength next to that of a firm piste at the same
            // edge angle, fitted to `examples/edge_hold.rs`.
            let firm = 0.52 + 0.83 * sin(fmin(edge, 1.4));
            let looks = clamp(r.side_limit / (r.load * firm), 0.25, 1.05);
            // What it holds right now is better evidence than how it looks:
            // at least that much, and no more once it slips.
            let holds = fabs(r.side) / (r.load * Bite::new(&s.tune, 1.0, sense.deep).at(edge));
            let (to, time) = if sense.deep > 0.5 {
                // Deep snow gives way under any load, so it always tells.
                (holds, s.tune.deep_learn)
            } else if holds > sense.grip {
                (holds, 0.10)
            } else if fabs(r.slip_speed) > 0.2 {
                (holds, 0.12)
            } else {
                (looks, 1.0)
            };
            let w = clamp(r.load / 850.0, 0.0, 1.0);
            update += (clamp(to, 0.2, 1.8) - sense.grip) * ease(dt, time) * w;
        }
    }
    sense.grip += update;
}
