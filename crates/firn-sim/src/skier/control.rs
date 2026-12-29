//! Balance controller: turns the stick and triggers into muscle targets.
//!
//! The frontal plane is an inverted pendulum on moving feet. With `y` the
//! body's offset to the right of the feet and `z` its height, a body that is not
//! spinning obeys
//!
//! ```text
//! y'' = (g/z)(y - p) + g_right - a_feet
//! ```
//!
//! where `p` is the point between the feet that carries the load. That leaves a
//! skier two handles, and only two: shift load between the feet (`p`, quick but
//! limited by stance) and edge the skis so the feet turn back under the body
//! (`a_feet`, slower and strong). Everything below serves one of them.
//!
//! Signed quantities named `right`, `lean`, `edge` and `turn` are positive to
//! the right.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::flight::{Flight, Held};
use super::pop::Pop;
use super::steady::{Guide, Plan};
use super::tricks::Air;
use super::{ANKLE, Skier, SkierTuning};
use crate::input::{Buttons, InputFrame};
use crate::math::{
    G, acos, asin, atan, atan2, clamp, cos, exp, fabs, fmax, fmin, lerp, look_rotation, sin,
    smoothstep, sqrt, tan,
};
use crate::snow::ContactProfile;
use crate::terrain::Terrain;

/// Air that counts as a whole flight, and the time on the snow until nothing of it is
/// left in the legs, s. A bump is much shorter than the first.
const TAKE_OFF: f64 = 0.4;
const FOOTING: f64 = 0.6;
/// Small positive acceleration for the balance calculation only. The legs
/// can be completely unweighted where a wall rolls over into the deck.
const MIN_SUPPORT: f64 = 0.02 * G;
/// Splay left alone in the air and in a wedge, rad. In the air the legs bring back
/// a ski that was knocked aside, and a firm pull on it from the other one swings
/// it further. Deep snow presses a wedge together, and skis that are held at its
/// full angle there cross their tips.
const LOOSE: f64 = 0.2;

/// What the skier feels, smoothed. Also read by animation, sound and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub travel: DVec3,
    /// Acceleration from gravity, snow, air and poles, m/s².
    #[serde(default)]
    pub acceleration: DVec3,
    /// Acceleration from ski contact alone, m/s². In a skid, air drag on
    /// the body can be large even as the edges lose their grip.
    #[serde(default)]
    pub snow: DVec3,
    /// Last measured snow load as a fraction of standing load.
    #[serde(default)]
    pub support: f64,
    /// Speed of the feet along the skis and to the right, m/s.
    pub speed: f64,
    pub side_speed: f64,
    /// Speed of the feet in any direction, m/s.
    pub feet_speed: f64,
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
}

/// Muscle targets for one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// Wanted force on the pelvis from each leg, and torque on each foot, world.
    pub force: [DVec3; 2],
    pub torque: [DVec3; 2],
    /// Torque the pelvis should end up with. The waist passes on the rest.
    pub pelvis: DVec3,
    /// How much the feet have to push against, 0 in the air to 1.
    pub grounded: f64,
    /// What the hidden hand helps with.
    pub plan: Plan,
    /// A pole tip pressed into the snow: where, and the snow's drag on it.
    pub pole: (DVec3, DVec3),
    /// Torque that turns the left foot, and the right one the other way.
    pub parallel: DVec3,
    pub heading: DVec3,
    pub tuck: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Controller {
    /// The right stick: 1 draws the knees up, -1 stretches out, and to the right.
    /// In the air only the drawn skier looks at it.
    #[serde(default)]
    pub draw: f64,
    #[serde(default)]
    pub side: f64,
    /// The same on the snow, where the body's weight has moved by now.
    #[serde(default)]
    shift: f64,
    /// Extra share of support on the right foot, and opposed ankle roll in radians.
    #[serde(default)]
    foot_pressure: f64,
    #[serde(default)]
    ankle_roll: f64,
    /// Extra distance the left foot leads the right, metres.
    #[serde(default)]
    ski_lead: f64,
    #[serde(default)]
    pub(crate) pop: Pop,
    /// 0 while the poles push, back to 1 soon after.
    #[serde(default)]
    glide: f64,
    pub sense: Sense,
    /// Stick after the human reaction limit, -1 to 1.
    pub turn: f64,
    /// Wanted edge angle, rad.
    pub edge: f64,
    /// Wanted lean, rad.
    pub lean: f64,
    /// Load on the right foot, 0 to 1.
    pub share: f64,
    pub stance: f64,
    /// Wanted angle of the skis to the direction of travel, rad.
    pub skid: f64,
    /// How far the skis are being swung sideways on purpose, 0 to 1.
    drift: f64,
    /// How recently the skier tipped across a loaded ski, 0 to 1.
    #[serde(default)]
    transfer: f64,
    /// Where the stick last came to rest, and how long ago, s. While the body still
    /// leans against the turn, nothing is at rest.
    #[serde(default)]
    rest: [f64; 2],
    /// How long the body has leaned into this turn, s. Below 0 for a while after an upset.
    #[serde(default)]
    even: f64,
    /// Sideways pull of the hidden hand that starts the body across, m/s².
    #[serde(default)]
    carried: f64,
    /// Fore-aft shift used to steer, m.
    pub press: f64,
    /// Wanted leg length, m.
    pub leg: f64,
    /// How fast the body should be tipping, rad/s, and its smoothed change.
    tipping: [f64; 2],
    /// Height above the feet the legs hold now, m.
    height: f64,
    /// How far short the boots fall of the fore-aft balance needed, -1 to 1.
    hip: f64,
    /// Smoothed turn rate of the skis, rad/s.
    turning: f64,
    /// Lasting correction to each ski's edge angle, rad.
    brace: [f64; 2],
    /// How far slipping skis have swung from where the slip began, rad.
    astray: f64,
    /// Smoothed acceleration of the feet along the skis, m/s².
    ahead: f64,
    /// Smoothed fore-aft push on the body that goes with pressing the tips, N.
    kick: f64,
    /// How far the body has wound itself up for a pivot, 0 to 1. At 1 it lets
    /// the skis go.
    wound_up: f64,
    wind_side: f64,
    /// Skis turned sideways have come to rest there, 0 to 1.
    settled: f64,
    /// How far the skis are set in a wedge, 0 to 1.
    #[serde(default)]
    pub wedge: f64,
    /// The left trigger is held, and it means a side stop rather than a wedge.
    #[serde(default)]
    braking: bool,
    #[serde(default)]
    sideways: bool,
    /// The same as a smooth share, 0 to 1.
    #[serde(default)]
    aside: f64,
    /// How much of a flight is still in the legs: 1 in the air, 0 once they have
    /// stood on the snow for a while.
    #[serde(default)]
    aloft: f64,
    /// Push of the snow on the dragged pole, N. Positive on the right hand's.
    pub pole: f64,
    last_feet: DVec3,
    started: bool,
    /// How far the sidewalls have sunk into the snow, from clear to buried.
    #[serde(default)]
    buried: f64,
    /// How soft the snow ahead was when last looked at, and ticks to the next
    /// look.
    yields: f64,
    look: u32,
    /// Smoothed angle of the ground's push back from the slope normal, rad.
    plumb: f64,
    /// How fast the snow normal is tipping, 1/s.
    tilting: DVec3,
    /// The line to stay on while the stick is centred, and for how long it has
    /// been centred, s.
    course: DVec3,
    centred: f64,
    #[serde(default)]
    guide: Guide,
    /// Where the lean should be by now, rad.
    #[serde(default)]
    led: f64,
    /// Sideways push the snow has been giving, per kilogram, + right.
    borne: f64,
    /// Largest share of any joint limit in use last tick, 1 when saturated.
    pub effort: f64,
    #[serde(default)]
    pub flight: Flight,
    /// Up without a trick, the same as `sense.normal` when there is none.
    #[serde(default)]
    square: DVec3,
    #[serde(default)]
    held: Held,
    /// Height of the lower boot over the snow, m.
    #[serde(default)]
    gap: f64,
}

/// How much sideways force this snow gives a ski at an edge angle.
#[derive(Clone, Copy, Debug)]
struct Bite {
    /// Force over load at a low edge angle, over `tan(edge)`.
    hold: f64,
    /// How far steep edges fall short of `tan`. Fitted to
    /// `examples/edge_hold.rs` on groomed snow.
    fade: f64,
}

impl Bite {
    /// A groomed ski hangs on its edge. A ski in deep snow is pushed square to
    /// its base, so its edge angle is the direction of the force.
    fn new(t: &SkierTuning, grip: f64, deep: f64) -> Self {
        Self {
            hold: lerp(t.hold, t.deep_hold, deep) * grip,
            fade: lerp(0.25, 0.0, deep),
        }
    }

    /// Sideways force over load.
    fn at(self, edge: f64) -> f64 {
        let t = tan(fmin(fabs(edge), 1.4));
        self.hold * t / (1.0 + self.fade * t)
    }

    /// The edge angle that gives a force.
    fn edge(self, force: f64) -> f64 {
        let b = fmin(fmax(force, 0.0) / self.hold, 3.5);
        atan(b / (1.0 - self.fade * b))
    }
}

/// With a separate pivot gesture, the thumb controls how far the skis
/// swing across the path. The turning finger then sets the edge. This is
/// a request to the balance controller, so a loaded ski still has to
/// come flat before it can turn, and deep snow still limits the swing.
struct Slide {
    turn: f64,
    brake: f64,
    sweep: f64,
    edge: f64,
    slash: f64,
}

impl Slide {
    fn read(input: &InputFrame, free: bool, f: &Sense, t: &SkierTuning) -> Self {
        let steer = input.steer();
        let slow = input.slow();
        let aim = input.slide();
        if !free || aim == 0.0 {
            return Self {
                turn: steer,
                brake: slow,
                sweep: 0.,
                edge: 1.,
                slash: 1.,
            };
        }
        // Blend through the first third of the stick so a small check
        // during a hard carve need not point the skis straight ahead first.
        let sweep = smoothstep(0., 0.32, fabs(aim));
        let turn = lerp(steer, aim, sweep);
        let release = fmin(sweep, fabs(aim) / fmax(0.01, fabs(turn)));
        // Keep a little edge even in a loose slide. Applying the full
        // pressure before the skis have turned would lock them in the
        // original carve. Measure progress against the shorter arc in powder.
        let reach = lerp(1., t.slash, fmax(f.deep, f.soft));
        let angle = fmax(0.18, t.skid[1] * fabs(aim) * reach);
        let across = smoothstep(0.10, 0.70, f.skid * aim.signum() / angle);
        let load = fmax(slow, aim.signum() * steer);
        Self {
            turn,
            brake: fmax(slow, release),
            sweep,
            edge: lerp(1., 0.26 + 0.74 * load * across, sweep),
            slash: lerp(1., 0.74 + 0.26 * load, sweep),
        }
    }
}

fn ease(dt: f64, time: f64) -> f64 {
    1.0 - exp(-dt / time)
}

/// Muscle torque that turns `from` toward `to`. Tilting the spine and twisting
/// about it are separate, so a twisted body is not also pushed over sideways.
fn servo(from: DQuat, to: DQuat, spin: DVec3, tilt: [f64; 2], twist: [f64; 2]) -> DVec3 {
    let (spine, want) = (from * DVec3::Y, to * DVec3::Y);
    let lean = DQuat::from_rotation_arc(spine, want);
    let ahead = lean * (from * DVec3::Z);
    let face = to * DVec3::Z;
    let turn = atan2(ahead.cross(face).dot(want), ahead.dot(face));
    let about = spin.dot(spine);
    lean.to_scaled_axis() * tilt[0] - (spin - spine * about) * tilt[1]
        + spine * (turn * twist[0] - about * twist[1])
}

impl Controller {
    /// The flight under way, for tricks.
    pub(crate) fn air(&self) -> Option<Air> {
        (self.flight.air > 0.0).then_some(Air {
            time: self.flight.air,
            left: self.flight.left + self.flight.later,
            up: self.square,
            wall: None,
        })
    }

    fn feel(&mut self, s: &Skier, terrain: &dyn Terrain, dt: f64) {
        let first = !self.started;
        let old = self.sense;
        let mut h = DVec3::ZERO;
        let mut feet_v = DVec3::ZERO;
        let mut spin = DVec3::ZERO;
        let mut ankles = DVec3::ZERO;
        let mut sense = old;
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
        // The slope under the skier, and under each foot. Off a lip the boots are
        // out in the open while the tails still touch: that counts as flying, or
        // the skier would square up to the face below for a moment.
        let below = [0, 1].map(|i| {
            let p = s.feet[i].pose.p;
            let (at, n) = terrain.touch(p);
            (n, (p - at).dot(n))
        });
        self.gap = fmin(below[0].1, below[1].1);
        let clear = self.gap > s.tune.flight.clear;
        let light = fmax(sense.contact[0], sense.contact[1]) < 0.5;
        // On and over a curved wall `ride` knows which way is up.
        let walls = s.ride.on();
        let (n, under) = if (light || clear) && !first && !walls {
            let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
            let pull = s.outside.drag / s.mass() - DVec3::Y * G;
            let flight = &s.tune.flight;
            let up = self.square;
            let n = self
                .flight
                .step(flight, terrain, up, feet, s.velocity(), pull, dt);
            self.square = n;
            // A trick turns the balance of the body with the skier.
            let n = s.tricks.up().unwrap_or(n);
            (n, [n; 2])
        } else {
            self.flight.end(dt);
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
            let inverted = old.normal.y <= 0.0 && s.ride.up.is_none();
            let n = if first || inverted {
                n
            } else {
                old.normal.lerp(n, ease(dt, 0.02)).normalize_or(n)
            };
            self.square = n;
            (n, each)
        };
        sense.normal = n;
        for i in 0..2 {
            let foot = &s.feet[i].pose;
            sense.edge[i] = atan2(foot.left().dot(under[i]), foot.up().dot(under[i]));
        }
        sense.heading = (h - n * h.dot(n)).normalize();
        sense.right = sense.heading.cross(n);
        let (h, right) = (sense.heading, sense.right);

        let mass = s.upper.mass + s.pelvis.mass;
        let com = (s.upper.com() * s.upper.mass + s.pelvis.com() * s.pelvis.mass) / mass;
        let vel = (s.upper.velocity * s.upper.mass + s.pelvis.velocity * s.pelvis.mass) / mass;
        let (d, v) = (com - ankles, vel - feet_v);
        sense.yaw_rate = -spin.dot(n);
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
        self.tilting = match trick {
            Some((spin, _)) => spin.cross(n),
            None => self.tilting + (tipping - self.tilting) * ease(dt, time),
        };
        let tip = [self.tilting.dot(right), self.tilting.dot(h)].map(|r| r * share);
        sense.offset_rate = DVec3::new(
            v.dot(right) - sense.yaw_rate * o.y - tip[0] * o.z,
            v.dot(h) + sense.yaw_rate * o.x - tip[1] * o.z,
            v.dot(n) + tip[0] * o.x + tip[1] * o.y,
        );
        sense.lean = atan2(o.x, o.z);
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

        // How much this snow holds, from the feel of the loaded ski.
        if first {
            sense.grip = 1.0;
            self.centred = 1.0;
        }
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
        let depth = fmax(s.skis[0].report.depth_mid, s.skis[1].report.depth_mid);
        // The sidewall meets snow well before the ski floats in powder.
        let [start, full] = s.tune.sidewall_depth;
        let bank = smoothstep(start, fmax(full, start + 0.001), depth);
        self.buried += (bank - self.buried) * ease(dt, 0.06);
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
        self.started = true;
        self.sense = sense;
    }

    /// Sideways push, per kilogram, that brings the path back to the line the
    /// skier was on when the stick was let go. Without it nothing opposes a
    /// small error in the push: it bends the path, gravity then pulls harder
    /// across the skis, and holding against that bends it further.
    fn keep_course(&mut self, f: &Sense, t: &SkierTuning, skates: bool, dt: f64) -> f64 {
        let path = f.travel;
        let speed = path.length();
        let across = path.cross(f.normal);
        if fabs(self.turn) > 0.03 {
            self.centred = 0.0;
        } else {
            self.centred += dt;
        }
        // Coming out of a turn, the new line is where the path straightens. A run
        // that has not turned yet has its line from the start.
        let settled = smoothstep(0.3, 1.0, self.centred);
        if settled < 1.0 || self.course.length_squared() < 0.5 || speed < 1.5 {
            // The first steps of a skater go to the sides more than ahead.
            self.course = if skates && speed < 1.5 {
                f.heading
            } else {
                path.normalize_or(f.heading)
            };
        }
        let moving = smoothstep(1.5, 4.0, speed);
        let along = self.course - f.normal * self.course.dot(f.normal);
        let along = along.normalize_or(f.heading);
        let off = atan2(along.dot(across), along.dot(path));
        let bending = f.acceleration.dot(across) / fmax(across.length_squared(), 1.0);
        let steady = 1.0 - smoothstep(0.0, 0.1, fabs(self.turn));
        let [pull, ahead, most] = t.course;
        let back = speed * pull * (clamp(off, -0.4, 0.4) - ahead * bending);
        // The jolt of a landing must not throw the body over.
        clamp(back, -most * G, most * G) * moving * steady
    }

    #[allow(clippy::too_many_lines)]
    pub fn drive(
        &mut self,
        s: &Skier,
        input: &InputFrame,
        grind: &crate::grind::Grind,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> Drive {
        let first = !self.started;
        self.feel(s, terrain, dt);
        let t = &s.tune;
        let f = self.sense;
        let (n, h, right) = (f.normal, f.heading, f.right);
        let left = -right;
        let upright = s.tricks.upright(n);
        let trick = s.tricks.spin();
        let mass = s.upper.mass + s.pelvis.mass;
        let ground = fmin(f.contact[0] + f.contact[1], 1.0);

        // --- Stick and triggers ---
        let ride = &s.ride;
        // Ski edges and lean live in the boot frame. Heading corrections,
        // skid and the stick belong to the direction of travel.
        let direction = s.tricks.direction();
        let free = ride.stick.is_none() && !grind.touching() && !s.tricks.pivoting();
        let slide = Slide::read(input, free, &f, t);
        let stick = ride.stick.unwrap_or(slide.turn * direction);
        // Pressure transfers through the hips more slowly than the ankles
        // roll. Do both at the solver clock so replays need only the inputs.
        let footing = if free {
            ground * (1.0 - s.skate.share)
        } else {
            0.0
        };
        self.foot_pressure += (0.18 * input.pressure() - self.foot_pressure) * (dt / 0.075).min(1.);
        self.ankle_roll +=
            (0.18 * input.split() * direction - self.ankle_roll) * (dt / 0.050).min(1.);
        self.ski_lead += (0.10 * input.lead() - self.ski_lead) * (dt / 0.090).min(1.);
        // Letting go of one side to go to the other takes no thought.
        // Small corrections stay gentle.
        let keen = |stick: f64| smoothstep(t.keen[0], t.keen[1], fabs(stick));
        let back = f64::from(u8::from(stick * self.turn < 0.0)) * keen(stick);
        let legs = self.pop.step(&t.pop, input.body(), ground >= 0.5, dt);
        // Keep the run-in and the bottom of a pipe on the same response
        // as its walls. Changing on contact moves the next takeoff. Ease
        // into that response locally so a pipe doesn't slow a whole resort.
        // After a flight the quick response comes back with the footing. All of it at
        // the first touch tips over a skier who still sinks in.
        self.aloft = if ground < 0.5 {
            fmin(self.aloft + dt / TAKE_OFF, 1.0)
        } else {
            fmax(self.aloft - dt / FOOTING, 0.0)
        };
        let carving = if ground < 0.5
            || trick.is_some()
            || s.tricks.settling()
            || legs.pop > 0.
            || slide.brake >= 0.1
        {
            0.
        } else if let Some(shapes) = terrain.shapes() {
            let p = s.pelvis.pose.p;
            let room = shapes
                .list
                .iter()
                .map(|wall| wall.outside(p.x, p.z))
                .fold(80., fmin);
            smoothstep(40., 80., room)
        } else {
            1.
        } * (1.0 - self.aloft);
        let [turn, edge] = t.measured_rates;
        let turn_rate = lerp(turn, t.turn_rate, carving);
        let cross_edge = lerp(edge, t.cross_edge, carving);
        let most = turn_rate * lerp(1.0, t.cross_turn, back) * dt;
        // A held stop ends with the skier standing across the slope.
        // Ease out of the pivot onto the uphill edges. A centred stick
        // with LT still means sideslip, and steering alone steps around.
        let go = if input.buttons.has(Buttons::TUCK) {
            fmax(input.go(), -input.body())
        } else {
            input.go()
        };
        let slowing = self.held.step(
            &t.flight,
            slide.brake,
            (ground >= 0.5).then_some(f.speed * direction),
            dt,
        );
        let flex = slowing;
        let extend = legs.extend;
        let popping = legs.pop;
        // While setting a jump the skier needs two planted edges to
        // push against, even when winding across the fall line.
        let setting_jump = fmax(legs.crouch, popping);
        let stopping = fmax(flex, self.drift * extend);
        let downhill = fmax(0.025, sqrt(h.y * h.y + right.y * right.y));
        let across = smoothstep(0.25, 0.9, right.y * stick.signum() / downhill);
        let plant = stopping
            * smoothstep(0.55, 0.9, fabs(stick))
            * across
            * (1.0 - smoothstep(0.5, t.brake_fade, f.travel.length()));
        // Stay braced on a slick slope if the relaxed edges cannot hold it.
        let slope = fabs(right.y) / fmax(upright, 0.02);
        let room = smoothstep(slope, slope + 0.3, f.grip / t.grip_reserve);
        let standing = smoothstep(0.9, 1.0, plant) * fmax(room, f.soft);
        // Weight thrown to a side turns that way, or opens a turn the other way.
        // A thumb that pulls down to crouch is never quite straight, and a rail or a
        // curved wall steers for itself.
        let over = input.side()
            * direction
            * smoothstep(0.1, 0.45, fabs(input.side()))
            * f64::from(u8::from(ride.stick.is_none()))
            * ground
            * (1.0 - slowing);
        self.shift += (over - self.shift) * ease(dt, t.shift.time);
        let shift = self.shift;
        let asked = clamp(stick + t.shift.turn * shift, -1.0, 1.0);
        self.turn += clamp(asked * (1.0 - standing) - self.turn, -most, most);
        // Into a turn that is there already it digs in deeper than the stick alone.
        let deeper = fmax(shift * self.turn.signum(), 0.0)
            * smoothstep(0.4, 0.9, fabs(self.turn))
            * (1.0 - self.drift);
        let [harder, tighter, helped] = t.shift.deeper.map(|share| share * deeper);
        let [held, since] = self.rest;
        let [still, start, end] = t.settle;
        // Nor is it in the air, or where the ground bends up under the skis.
        let bends = !s.ride.on() && -self.tilting.dot(f.travel) > t.keen_bend[1] * G;
        let upset = ground < 0.5 || bends || f.lean * self.turn < 0.0;
        self.rest = if upset || fabs(asked - held) > still {
            [asked, 0.0]
        } else {
            [held, since + dt]
        };
        let meant = smoothstep(t.keen[0], t.keen[1], fabs(self.turn));
        let settled = smoothstep(start, end, self.rest[1]) * meant;
        // The thumb need not lie still for this one. A new turn is even as soon as the
        // body leans into it, but after a landing or a hard bump the legs need all their
        // quickness for longer. Backward the balance stays quick: the gentle one made
        // more falls there, at 25 m/s in cold powder most of all.
        self.even = if ground < 0.5 || bends || direction < 0.0 {
            -0.5
        } else if f.lean * self.turn < 0.0 {
            fmin(self.even + dt, 0.0)
        } else {
            self.even + dt
        };
        let even = smoothstep(0.0, 0.15, self.even) * meant;
        self.stance += (input.stance() - self.stance) * ease(dt, 0.08);
        // Slowing down shortens the legs, which takes weight off the skis and lets
        // them slip or swing. A tuck or a crouch only bends them.
        self.draw = -input.body();
        self.side = input.side();
        let given = extend;
        // The stick already sets the pivot angle. Let part-travel LT
        // free the skis at ordinary steering angles as well as full lock.
        // One way to stop at a time. A thumb that is not quite steady must not
        // trade a wedge for a side stop and back.
        let [keep, start, change] = t.sideways;
        let bent = fabs(stick);
        self.sideways = flex > 0.02
            && (slide.sweep > 0.0
                || match self.braking {
                    false => bent > start || fabs(f.skid) > 0.4,
                    true if self.sideways => bent > keep || fabs(f.skid) > 0.3,
                    true => bent > change,
                });
        self.braking = flex > 0.02;
        let to = f64::from(u8::from(self.sideways || !self.braking));
        self.aside += (to - self.aside) * ease(dt, 0.08);
        let pivoting = fmax(slide.sweep, smoothstep(0.0, 0.5, bent)) * self.aside;
        let stopping = flex * pivoting;
        let switch_stop = t.switch_braking
            && t.switch_slash
            && direction < 0.0
            && free
            && slide.sweep == 0.0
            && slide.brake > 0.0
            && stick * self.turn > 0.0;
        // Skis swung sideways under a body that leans far over leave it nothing
        // to stand on. Come up first, then swing them.
        let [free, stuck] = t.swing_from;
        let drift = stopping * (1.0 - smoothstep(free, stuck, fabs(f.lean)));
        let skid_into = f.skid * self.turn.signum() * direction;
        let swung = smoothstep(0.15, 0.45, skid_into);
        // Soft snow grabs skis that swing sideways, and throws the skier. There
        // a hard stop is a slash across the hill instead.
        let mired = fmax(f.deep, f.soft);
        let swung = fmax(swung, fmax(mired, across));
        let kept = fmin(self.drift, swung * pivoting);
        // Hold LT for a stop, or extend onto the same skid with RT.
        // Releasing the triggers lets the edges hook back up.
        let holding = fmin(kept, fmax(stopping, extend));
        self.drift = fmax(drift, lerp(kept, holding, ease(dt, 0.22)));
        let coming_up = fmax(stopping - self.drift, 0.0);
        // In powder, straightening the skis too early lets the path turn
        // past them. In switch keep the slash until the feet can step round.
        let speed = f.travel.length();
        let reach = smoothstep(1.0, 3.0, speed);
        let reach = if switch_stop {
            lerp(
                reach,
                smoothstep(0.0, fmax(t.steady.slow[0], 0.1), speed),
                stopping,
            )
        } else {
            reach
        };
        let slash = t.slash * reach * slide.slash;
        let drift = self.drift * lerp(1.0, slash, mired) * (1.0 - standing);
        let flex = flex * (1.0 - standing);
        // The left trigger alone, with the skis pointed down the hill, is a
        // wedge. Across the hill it still lets them slip.
        let level = sqrt(h.y * h.y + right.y * right.y);
        let downhill = smoothstep(0.45, 0.8, (0.05 - h.y * direction) / fmax(level, 0.05));
        // At walking pace the ankles can move sideways faster than the
        // skier travels. Keep a committed wedge through that brief skid.
        // Turning across the hill or asking for a side stop still releases it.
        let keep =
            smoothstep(0.2, 0.6, self.wedge) * (1.0 - smoothstep(0.8, 1.8, f.travel.length()));
        let slip = smoothstep(0.3, 0.6, fabs(f.skid));
        let straight = (1.0 - self.aside) * (1.0 - slip * (1.0 - keep));
        let to = flex * downhill * straight * ground;
        self.wedge += (to - self.wedge) * ease(dt, 0.12);
        let wedge = self.wedge;
        let [turned_in, roll] = t.wedge_soft.map(|share| lerp(1.0, share, f.soft));
        let rolled_in = roll * wedge;
        // In switch the heels close instead. Keep the inside edges loaded.
        let full_angle = t.wedge[0] * turned_in * direction;
        // Use the width of the leading end, including in switch.
        let shape = &s.skis[0].shape;
        let shovel = 0.5 * shape.length + direction * shape.setback;
        let wide = if direction > 0. {
            shape.wide_tip
        } else {
            -shape.wide_tail
        };
        let room = t.wedge[2].max(2. * shape.half_width(wide) + shape.thickness(wide));
        // Wide tips need a shallower angle for the same leg span.
        let span = 2. * shovel * sin(fabs(full_angle)) + t.wedge[2];
        let toes_in = direction * asin(((span - room) / (2. * shovel)).clamp(0., 1.)) * wedge;
        // Stay low across the slope. Standing all the way up on skidding
        // edges leaves no travel to take up bumps under the outside boot.
        let bracing =
            self.drift * (1.0 - standing) * smoothstep(0.6, 1.2, t.skid[1] * fabs(self.turn));
        // In deep snow absorb the load with the legs, but keep the
        // slower lean and edge changes of a powder turn.
        let hard_skid = bracing * (1.0 - mired);
        // Measure the pitch along the skis so traversing a steep face
        // still leaves room to skate. A stroke always takes priority.
        let downhill = smoothstep(0.12, 0.34, -f.heading.y);
        let fast = smoothstep(
            t.tuck_from[0],
            t.tuck_from[1],
            f.speed + t.descent_tuck * downhill,
        );
        // Nobody tucks and pushes with the poles at once.
        self.glide = if s.poling {
            0.0
        } else {
            fmin(self.glide + dt / 0.4, 1.0)
        };
        // A bend folds up whoever goes into it crouched, so they stand up for it.
        let open = f64::from(u8::from(!ride.on()));
        // Keep the hands in and the hips low through a clean turn. Open
        // back up to skid, brace against a compression or leave the snow.
        let carry = t.carve_tuck
            * ground
            * (1.0 - self.drift)
            * (1.0 - smoothstep(0.08, 0.32, fabs(f.skid)))
            * carving
            * f64::from(!bends);
        let tuck =
            go * open * (1.0 - fabs(stick) * (1.0 - carry)) * fast * (1.0 - slowing) * self.glide;
        let down = fmax(flex, fmax(tuck, legs.crouch)) * (1.0 - extend);
        let [low, rest, high] = t.leg;
        let wanted = if ground < 0.5 {
            lerp(rest, high, 0.5)
        } else {
            let raised = rest + (high - rest) * extend - (rest - low) * down;
            lerp(raised, low + (rest - low) * 0.32 * extend, bracing)
        };
        // On a curved wall the legs also work with the bend.
        let (wanted, extend) = match ride.legs {
            Some([length, brisk]) => (
                fmax(length, wanted * f64::from(given > 0.5)),
                fmax(extend, brisk),
            ),
            None => (wanted, extend),
        };
        self.leg += (wanted - self.leg) * ease(dt, 0.05);
        if self.leg < 0.3 {
            self.leg = wanted;
        }

        // A wedge holds its line. It must not let go of the slope.
        let flex = flex * (1.0 - wedge);

        // --- The turn the stick asks for ---
        let gn = fmax(G * upright + ride.press, MIN_SUPPORT);
        let g_right = -G * right.y;
        let g_ahead = -G * h.y;
        let v2 = f.speed * f.speed;
        let radius = s.skis[0].shape.radius;
        // A buried ski pushes against snow even with the base flat. Leave
        // room for balance corrections. Pivots keep their own pressure plan.
        let buried = self.buried * (1.0 - drift);
        let most_edge = lerp(t.most_edge, clamp(t.bank_edge, 0.0, t.most_edge), buried);
        // Pressing the shovels or standing on the outside leg commits
        // more edge to the same turn. Weight back makes a longer arc.
        // Taper at both ends so stance alone cannot steer and full stick
        // still means full commitment. A deliberate pivot keeps its angle.
        let extension = fmax(self.leg - rest, 0.0);
        let pressure = extension / fmax(high - rest, 0.01);
        let [tips, legs] = t.commitment;
        let bias = clamp(tips * self.stance + legs * pressure, -1.0, 1.0);
        let intent = self.turn * (1.0 + (1.0 - fabs(self.turn)) * bias * (1.0 - self.drift));
        let set_edge = slide.edge;
        let stick_edge = fabs(intent) * most_edge * set_edge;
        // What that edge holds with some grip in hand, per kilogram.
        let bite = Bite::new(t, f.grip, f.deep);
        // Grip felt for a moment is no reason to lean further.
        let safe = Bite::new(t, fmin(f.grip, 1.0), f.deep);
        let hold = |edge: f64| gn * safe.at(edge) / t.grip_reserve;
        // Back off the force ceiling with the grip. Driving a ski ever
        // steeper to make up for ice eventually tips the whole skier.
        let cap = fmin(
            t.most_side * (1.0 + harder) * gn * fmin(1.0, f.grip),
            hold(t.most_edge),
        );
        let carve = v2 / (radius * fmax(cos(stick_edge), 0.2));
        // Skis already sideways brake instead, as hard as they are edged. Ease
        // off near the end, or the body falls when the push stops.
        let sideways = f.side_speed * self.turn.signum();
        let brake =
            fmin(hold(stick_edge), t.brake_side * gn) * clamp(-sideways / t.brake_fade, 0.0, 1.0);
        // When even the widest arc the sidecut can make would exceed the
        // available grip, the ski drifts. Let it use its full measured bite
        // at the requested angle. There is no arc to save grip for then.
        let wide = smoothstep(0.7 * gn, 1.4 * gn, v2 / radius) * (1.0 - buried) * (1.0 - drift);
        let grip = lerp(hold(stick_edge), gn * bite.at(stick_edge), wide);
        let carve = fmin(fmax(carve, brake), grip);
        // Skis being swung sideways push back only a little until they are
        // there. Leaning in for more would edge them, and they would carve
        // straight on.
        let angle = fmin(1.0, fmax(0.25, t.skid[1] * drift * fabs(self.turn)));
        let turned = smoothstep(0.25, 0.80, skid_into / angle);
        let pivot = drift * (1.0 - turned);
        let carve = lerp(carve, fmin(t.pivot_push * gn, carve), pivot);
        // Skis that lag behind the path need some push left to steer them with.
        // Letting go of the slope any faster would leave them sliding sideways.
        // A deliberate sideslip has no turn to catch up with. In particular,
        // signum(0.0) would treat it as a right turn on only one traverse.
        // In switch the turn is reversed in boot space. Releasing the
        // edge for a skid already going the right way kept restarting
        // the pivot throughout a held stop. Preserve recorded inputs.
        let ahead = if t.switch_braking {
            skid_into
        } else {
            f.skid * self.turn.signum()
        };
        let lagging =
            smoothstep(t.lag[0], t.lag[1], -ahead) * smoothstep(0.0, 0.1, fabs(self.turn));
        let carve = self.turn.signum() * carve * (1.0 - lagging);
        // Sideways push from the snow, per kilogram. With the stick centred the
        // skis hold the line across the slope, and the left trigger sets how
        // fast they slip down it. Aiming for a speed keeps the body near the
        // lean it needs to stop again.
        let steady = 1.0 - smoothstep(0.1, 0.5, fabs(self.turn));
        let uphill = -g_right.signum() * smoothstep(0.3, 1.5, fabs(g_right));
        // An edged ski wants to carve uphill, so to go straight it points a
        // little above its path. That is drift, not slipping.
        let slid = -f.side_speed * uphill;
        let creep = t.creep[0] + t.creep[1] * fabs(f.speed);
        let slipping = slid - clamp(slid, -creep, creep);
        let [firmness, slowest, fastest] = t.slip;
        let catch = clamp(
            firmness * (slipping - flex * t.slip_speed),
            -slowest * fabs(g_right),
            fastest,
        );
        let let_go = flex * (1.0 - steady) * (1.0 - plant);
        let line = clamp(
            -g_right * (1.0 - let_go) + uphill * catch * steady,
            -cap,
            cap,
        );
        let line = clamp(
            line + self.keep_course(&f, t, s.skate.share > 0.0, dt) * direction * (1.0 - flex),
            -cap,
            cap,
        );
        let line = line * (1.0 - ride.gives);
        // The stick asks for a change of direction on top of holding the
        // traverse. Only their sum needs to fit within the available grip.
        let stopping_grip = fmin(hold(t.most_edge), t.brake_side * gn * fmin(f.grip, 1.));
        let most = lerp(cap, stopping_grip, hard_skid);
        let push = clamp(carve + line, -most, most);
        // Turning down the hill, gravity may bend the path more than asked, but
        // skis left on their old edges still steer the other way. With the stick
        // clearly over, cross to the new edges and let them turn the skis.
        let over = self.turn.signum();
        let push = lerp(
            push,
            over * fmax(push * over, 0.0),
            smoothstep(t.cross[0], t.cross[1], fabs(self.turn)) * (1.0 - drift),
        );
        // Limit the extra turn on buried skis without taking away any
        // of the grip needed to hold a traverse.
        let budget = fmin(hold(most_edge), cap);
        let limit = fmax(budget, fabs(line));
        let bank = clamp(line + intent * budget * set_edge, -limit, limit);
        let push = lerp(push, bank, buried);
        let turn = push - line;

        // --- Lean ---
        let z_now = f.offset.z;
        let z = fmax(z_now, 0.35);
        let (y, y_rate) = (f.offset.x, f.offset_rate.x);
        // Lean on what the snow gives and a little more. A body that leans on a
        // push that never comes falls in. But the snow gives what the lean asks
        // of it, and a skier who gives in to every lull sets the turn swinging.
        let [memory, deepen, flatten, wide] = t.calm;
        let given = f.snow.dot(right);
        self.borne = if first {
            line
        } else {
            let less = (given - self.borne) * push < 0.0;
            let time = if less {
                lerp(0.1, memory, settled)
            } else {
                0.1
            };
            self.borne + (given - self.borne) * ease(dt, time)
        };
        let [slow, quick] = t.trust;
        let trust = lerp(slow, quick, smoothstep(5.0, 10.0, f.feet_speed));
        // Skis set across the slide push back as hard as they are edged.
        let trust = lerp(trust, fmax(trust, t.stop_trust), drift);
        // A slow sideslip already has a loaded uphill edge. Let it
        // engage as we release the trigger, even at walking speed.
        let trust = fmax(trust, 0.3 * steady * smoothstep(0.5, 1.5, slipping));
        let most = fmax(self.borne * push.signum(), 0.0) + trust * gn;
        let most = lerp(most, fmin(most, t.pivot_push * gn), coming_up);
        let lean_want = atan2(clamp(push, -most, most), gn);
        self.lean = lean_want;
        // The body cannot jump to a new lean. Tip toward it as fast as can still
        // be stopped in time.
        let now = atan2(y, z);
        let now_rate = (y_rate * z - y * f.offset_rate.z) / (y * y + z * z);
        // Crossing from an opposing lean takes time. Keep both legs moving
        // together until the new outside ski takes the load.
        let crossing = smoothstep(0.0, 0.1, -now * self.turn);
        self.transfer = fmax(crossing, self.transfer * exp(-dt / 0.45));
        let crossed = smoothstep(0.1, 0.5, self.transfer);
        let transfer = crossed * ground * (1.0 - drift);
        // How hard the ground bends up under the skier, m/s². On a curved wall
        // they stand square to it and it does not count.
        let hollow = if s.ride.on() {
            0.0
        } else {
            fmax(-self.tilting.dot(f.travel), 0.0)
        };
        // With the stick well over they mean it, and throw themselves into the
        // turn. At walking pace the skis are only placed, and pressed down at the
        // foot of a steep face nobody can hurry.
        let pressed = smoothstep(t.keen_bend[0] * G, t.keen_bend[1] * G, hollow);
        let eager = keen(self.turn)
            * smoothstep(3.0, 6.0, f.travel.length())
            * ground
            * (1.0 - drift)
            * (1.0 - pressed);
        let [brisk, most, slack] = [0, 1, 2].map(|i| lerp(t.lean_rate[i], t.keen_lean[i], eager));
        // From one turn into the next the ski rolls quicker, too, and the hand helps.
        let throw = crossed * eager;
        let pace = lerp(1.0, t.deep_lean, f.deep) * lerp(1.0, 1.55, hard_skid);
        let to_go = lean_want - now;
        // Deep snow gives way now more and now less. A body that has the lean of the
        // turn and still runs after that sets the legs swinging. After a landing or
        // over a bump they need all their quickness.
        let gentle = 1.0 - t.deep_gentle * mired * even;
        let settling = lerp(gentle, 1.0, smoothstep(0.1, 0.25, fabs(to_go)));
        let brisk = brisk * pace * settling;
        let most = most * pace;
        let fast = fmin(brisk * fabs(to_go), sqrt(1.6 * most * fabs(to_go)));
        let fast = to_go.signum() * fast;
        let old = self.tipping[0];
        // From neutral, unloaded legs can tip quickly at the start, but
        // deceleration and changes of direction need time to catch the body.
        // Use a continuous gain even when a small sway takes the rate past zero.
        let along = old * fast.signum();
        let gains =
            smoothstep(0.0, 0.15, fabs(fast) - along) * (1.0 - smoothstep(0.0, 0.15, -along));
        let open = gains * (1.0 - transfer) * (1.0 - pivot);
        let most = most * lerp(1.0, t.lean_start, open);
        let tip = old + clamp(fast - old, -most * dt, most * dt);
        // Never plan far from what the body is really doing.
        let tip = clamp(tip, now_rate - slack, now_rate + slack);
        let change = clamp((tip - old) / dt, -most, most);
        self.tipping = [
            tip,
            self.tipping[1] + (change - self.tipping[1]) * ease(dt, 0.03),
        ];
        // The same, for a body that did just what it was told. It starts from
        // the real one whenever that is close.
        let ahead = self.led + (now - self.led) * ease(dt, t.steady.follow);
        let to_go = lean_want - ahead;
        let pace = to_go.signum() * fmin(brisk * fabs(to_go), sqrt(1.6 * most * fabs(to_go)));
        self.led = if first || ground < 0.5 {
            now
        } else {
            ahead + pace * dt
        };
        // One lean fixes both how far inside the feet the body is and how low,
        // because the outside leg can only get so long.
        let leg = self.leg;
        let reach = |lean: f64| {
            let s2 = sin(lean) * sin(lean);
            // Leaned over, the outside leg is long already. Extending more
            // would run it into its stop.
            let reach = fmin(
                leg + t.body_height,
                t.leg_long + 0.20 + extension - 0.20 * s2 - 0.24 * s2 * s2,
            );
            // Standing ahead of or behind the feet uses up some of it.
            sqrt(fmax(reach * reach - f.offset.y * f.offset.y, 0.09))
        };
        let place = |lean: f64| [reach(lean) * sin(lean), reach(lean) * cos(lean)];
        let per_lean = (place(now + 0.02)[0] - place(now - 0.02)[0]) / 0.04;
        // On bent legs the same lean takes a shorter step.
        let stood = place(now);
        let folded = sqrt((y * y + z * z) / (stood[0] * stood[0] + stood[1] * stood[1]));
        let per_lean = per_lean * fmin(folded, 1.0);
        let out = [per_lean * tip, per_lean * self.tipping[1]];
        let out_rate = out[0];
        // Drop at once but rise slowly: standing up between turns would leave
        // the skis light just when they must catch the body.
        if first {
            self.height = z;
        }
        // Go by how far the body is to the side of the feet. A body that sinks on
        // bent legs leans further without moving over, and to take that for a
        // lower stance would let it sink all the way to the snow.
        let mut level = now;
        for _ in 0..4 {
            level = asin(clamp(y / reach(level), -t.lowest, t.lowest));
        }
        let tall = place(level)[1];
        let climb = if tall > self.height {
            let rise = lerp(t.rise_time, t.extend_time, extend);
            (tall - self.height) / fmax(rise, dt)
        } else {
            self.height = tall;
            // Down along the same arc.
            let (ahead, behind) = (place(level + 0.02), place(level - 0.02));
            let slope = (ahead[1] - behind[1]) / fmax(ahead[0] - behind[0], 0.01);
            clamp(slope * y_rate, -2.0, 0.0)
        };
        self.height += fmax(climb, 0.0) * dt;
        // The point the body is falling toward, `y + y'/w`, runs away from its
        // support at rate `w`. Support comes from two places: the load point
        // `p` between the feet, and the feet turning back under the body,
        // `(a_feet - g_right) / w^2`.
        let [close, lead] = t.balance;
        let close = close * gentle;
        let w = sqrt(gn / z);
        let falling = y + y_rate / w;
        let wanted = y + out[0] / w;
        let coming = out[0] + out[1] / w;
        let half = 0.5 * t.stance_width[0];
        let error = falling - wanted;
        let reach = 0.95 * half;
        let load_at = clamp((1.0 + close / w) * error, -reach, reach);
        // The push that goes with that load point, no harder than the edges bite.
        let push_range = |edge: f64| {
            let hold = 0.95 * bite.at(edge) + 0.07;
            if edge < 0.0 {
                (-hold, 0.12)
            } else {
                (-0.12, hold)
            }
        };
        let loaded = usize::from(self.share > 0.5);
        let (push_lo, push_hi) = push_range(f.edge[loaded]);
        let push_wish = (y - load_at) / z;
        let sideways = clamp(push_wish, push_lo, push_hi);

        // --- Edge: turn the feet back under the body ---
        // Skis answer late, so look ahead by about that much.
        let soon = y + y_rate * (1.0 / w + lead);
        let mut side_push = w * w * (soon + (close * (soon - wanted) - coming) / w);
        // To tip over to the other side, the feet would first have to turn harder
        // the old way. The hidden hand starts the body across instead, which
        // also bends the path the new way.
        let to = self.turn.signum()
            * throw
            * (1.0 - smoothstep(-t.carry[1], t.carry[1], now * self.turn.signum()));
        self.carried += (to * t.carry[0] * G - self.carried) * ease(dt, t.carry[2]);
        side_push += self.carried;
        // Leaning further needs the feet to turn less than the lean does. Ease
        // the edge for that, but never let go of the snow. Coming back from the
        // other side has no such limit. With the stick over, both edges roll
        // into the turn at once and the outside foot tips the body after them.
        let correction = side_push;
        let opening = t.first_edge * fmin(2.0 * fabs(self.turn), 1.0);
        let first_edge = lerp(
            -gn * bite.at(t.counter_edge),
            gn * bite.at(opening) * opening.signum(),
            smoothstep(0.0, 0.1, fabs(self.turn)),
        );
        let bound = |share: f64| share * gn * y / z;
        if lean_want >= 0.0 {
            let share = if y >= 0.0 { t.least_push } else { 5.0 };
            side_push = fmax(side_push, bound(share) + first_edge);
        } else {
            let share = if y <= 0.0 { t.least_push } else { 5.0 };
            side_push = fmin(side_push, bound(share) - first_edge);
        }
        // A buried ski can still push against its sidewall when rolled
        // flat. Let it countersteer instead of insisting on the opening edge.
        side_push = lerp(side_push, correction, buried);
        let needed = side_push + g_right;
        // The snow must push the body as the legs ask, and the feet as well. The
        // two can differ in sign: a turn starts with the legs pushing the body
        // in while the feet drift out from under it.
        let feet_part = 1.0 - mass / s.mass();
        // Sidewall pressure already opposes the feet sliding out from
        // under the body. Feeding the fast load shift into the edge as well
        // can steer the feet away from a falling skier. Keep the static lean.
        let support = lerp(push_wish, y / z, buried);
        let total = support * (1.0 - feet_part) + side_push / gn * feet_part;
        let side = if total < 0.0 { -1.0 } else { 1.0 };
        let total = fabs(total);
        let share = fmax(side_push * side, 0.0) / gn;
        let inward = needed * side;
        // A ski that grips turns at least this hard. In a wider turn, or while
        // the lean is still building, it has to drift at the limit of its grip,
        // and the edge angle sets how hard it pushes.
        let natural = v2 / radius;
        // Skis sliding along sideways follow no arc at all.
        let sliding = smoothstep(0.35, 0.7, fabs(f.skid)) * smoothstep(1.0, 3.0, f.feet_speed);
        let carving = smoothstep(0.7, 1.1, inward / fmax(natural, 0.05)) * (1.0 - sliding);
        let reserve = lerp(1.0, t.grip_reserve, carving * (1.0 - f.deep));
        let grip_edge = bite.edge(reserve * total);
        let margin = t.edge_margin * carving * clamp(share / 0.1, 0.0, 1.0);
        let mut edge = grip_edge + margin;
        if inward > natural {
            let arc = fmin(acos(natural / inward), stick_edge);
            let release_arc = lerp(sliding, 1.0, buried);
            edge = lerp(fmax(edge, arc), edge, release_arc);
        }
        let outward = f.speed * tan(clamp(f.skid, -1.2, 1.2)) * side;
        let [gain, limit] = t.slip_edge;
        edge += carving * clamp(gain * (outward - 0.1), 0.0, limit);
        let mut edge = side * fmin(edge, 1.3);
        if first {
            self.edge = 0.5 * (f.edge[0] + f.edge[1]);
        }
        // To swing the skis sideways, wind the body up first: it turns against
        // skis that still grip, then stops and takes them along.
        if drift < 0.05 || self.turn * self.wind_side <= 0.0 {
            self.wound_up = 0.0;
            self.wind_side = self.turn.signum();
        } else if f.skid * self.turn.signum() > 0.05 {
            self.wound_up = 1.0;
        }
        let [strength, spin, bite_edge] = t.wind;
        let into = self.turn.signum();
        // Skis that trail the path keep pulling it round until they have caught
        // up, so count that turning as already made.
        let coming = t.wind_grip * fmax(-f.skid * into, 0.0) * ground;
        let made = s.yaw_momentum(n) * into + coming;
        let done = made / (spin * fmin(2.0 * fabs(self.turn), 1.0) + 0.1);
        self.wound_up = fmax(self.wound_up, clamp(done, 0.0, 1.0));
        let winding = pivot * smoothstep(0.0, 0.25, 1.0 - self.wound_up) * ground;
        let winding_up = winding;
        // Then flatten them. They slide out from under the body, which tips it
        // the right way faster than edges can.
        edge *= 1.0 - t.pivot_flat * pivot * (1.0 - winding);
        // Never quite flat: a ski sliding on the wrong edge catches and swings
        // back.
        let floor = lerp(t.swing_edge, bite_edge, winding);
        edge = lerp(edge, into * fmax(edge * into, floor), pivot);
        // Skis sliding sideways must not dig in the leading edge.
        let slide = f.side_speed;
        if edge * slide > 0.0 {
            let across = fabs(slide) / (fabs(f.speed) + fabs(slide) + 0.5);
            edge *= 1.0 - smoothstep(t.caught[0], t.caught[1], across);
        }
        // Skis that come round from backwards have to be flat, or they catch.
        edge *= 1.0 - s.tricks.round().1;
        // In a turn that has settled, the weight on the two feet takes care of
        // small upsets. Edges that answered each of them would never lie still.
        // They may still go deeper soon, or the turn would be a weaker one.
        let digging = (edge - self.edge) * self.edge > 0.0;
        let patience = if digging { deepen } else { flatten };
        let small = 1.0 - smoothstep(0.0, wide, fabs(edge - self.edge));
        let time = lerp(t.edge_time, patience, small * settled);
        // Roll through the transition at a rate the legs can follow.
        let roll = (edge - self.edge) * ease(dt, time);
        let limit = lerp(t.edge_rate, cross_edge, throw) * dt;
        self.edge += lerp(roll, clamp(roll, -limit, limit), transfer);

        // --- Steering ---
        let moving = smoothstep(0.5, 2.5, f.speed.abs() + fabs(outward) * 0.5);
        // Slipping straight sideways, the snow steers the skis just as well.
        let moving = fmax(moving, smoothstep(0.3, 1.2, fabs(f.side_speed)));
        let loose = 1.0 - smoothstep(0.5, 1.0, fabs(turn) / fmax(natural, 0.05));
        // Skis turned sideways slow the feet at once, and an upright body would
        // tip over them. Swing them only as far as the lean is ready for.
        let ready = smoothstep(0.0, t.pivot_lean, now * self.turn.signum());
        let skid = self.turn * direction * lerp(t.skid[0] * loose, t.skid[1], drift * ready);
        self.skid = skid;
        // Skis slipping sideways with the stick centred stay across the hill.
        let across = steady * fmax(flex, smoothstep(0.5, 0.9, fabs(f.skid)));
        let follow = 1.0 - across;
        // How far they have swung from where the slip began.
        self.astray = clamp((self.astray + f.yaw_rate * dt) * across, -0.4, 0.4);
        // Start scrubbing speed as soon as the bases slide diagonally.
        // Waiting until the pivot is complete gives even a strong skid a
        // long dead spot, especially with a half-deflected stick.
        let sliding = smoothstep(0.18, 0.95, f.skid * stick.signum() * direction);
        // In powder the skis cannot swing far enough to measure a
        // skid. Give a half turn a partial check, saving a hard stop
        // for a full slash, as on the piste.
        // The help may only follow what the skis are seen to do.
        let set = smoothstep(
            t.slashed[0],
            fmax(t.slashed[1], t.slashed[0] + 1e-3),
            skid_into,
        );
        let slash = self.drift * mired * fabs(stick) * set;
        let stopping = [
            self.drift * (1.0 - mired) * sliding * set_edge,
            slash * set_edge,
        ];
        let across = [self.carried, t.carry[3] * throw];
        let guide = self.guide.step(
            &t.steady,
            &f,
            intent * direction * (1.0 + tighter) * set_edge,
            stopping,
            [across[0], across[1] + helped],
            dt,
        );
        // Set to land: the skis point along the path and the body is over them.
        let ready = (1.0 - smoothstep(0.5, 0.9, fabs(f.skid)))
            * smoothstep(0.2, 0.6, s.upper.pose.up().dot(self.square));
        let fall = self
            .flight
            .cushion(&t.flight, self.gap, s.velocity(), ready, dt);
        let bent = (self.guide.adds[0] + self.carried) / fmax(f.feet_speed, 2.0);
        let gliding = clamp(
            direction * needed * cos(f.skid) / fmax(f.feet_speed, 2.0) + bent,
            -2.5,
            2.5,
        ) * follow;
        // At a standstill the stick steps the skis round.
        let on_snow = lerp(self.turn * direction * 1.2, gliding, moving);
        let in_air = match (trick, ride.up) {
            (Some((_, rate)), _) => rate,
            (None, Some(_)) => self.turn * t.ride.swing,
            (None, None) => self.flight.swing(&t.flight, self.turn * direction, f.skid),
        };
        let rate = lerp(in_air, on_snow, ground);
        // Swinging the skis sideways: as fast as can still be stopped in time.
        let [quick, slowing] = t.swing;
        let toward = |to_go: f64| {
            to_go.signum() * fmin(quick * fabs(to_go), sqrt(2.0 * slowing * fabs(to_go)))
        };
        let late = lagging * (1.0 - drift) * (1.0 - f.deep);
        // Coming out of a stop is the same the other way round. Skis that swing
        // back under a body that still leans over them leave it behind, on legs
        // at full stretch. So they wait for it, but never quite stop: skis held
        // across the path are what the body leans on.
        let [free, stuck, wait] = t.swing_back;
        let over = f.lean * f.skid.signum();
        let first_up = wait
            * smoothstep(free, stuck, over)
            * smoothstep(0.35, 0.7, fabs(f.skid))
            * (1.0 - drift)
            * ground;
        let plan = toward(skid - f.skid) * drift * (1.0 - winding) - toward(f.skid) * late;
        let rate = (rate + plan * ground) * (1.0 - first_up);
        // Landed backwards they let the skis slide round.
        let [round, backward] = [s.tricks.round().0, s.tricks.round().1 * ground];
        let rate = lerp(rate, round, backward);
        let follow = follow * (1.0 - backward);
        // A pole dragged on one side turns the whole body toward that side. It
        // is the only steering that does not cost any fore-aft balance.
        let path = (h * f.speed + right * f.side_speed).normalize_or(h);
        let abeam = path.cross(n);
        let chest_right = (-s.upper.pose.left()).reject_from(n).normalize_or(right);
        let reach = t.pole[1] * chest_right.dot(abeam);
        let glides = smoothstep(1.0, 3.0, f.feet_speed) * ground;
        // For hard stops only: in ordinary turns the snow on the skis does all
        // the turning (Playtest, 2026-12-23).
        let wish = t.pole[2] * (rate - f.yaw_rate) * drift * (1.0 - winding);
        let most = t.pole[0] * glides * smoothstep(0.2, 0.5, reach);
        let drag = clamp(wish / fmax(reach, 0.2), -most, most);
        if input.buttons.has(Buttons::NO_POLES) {
            self.pole = 0.;
        } else {
            self.pole += (drag - self.pole) * ease(dt, 0.05);
        }
        let feet = (s.ankle(0) + s.ankle(1)) * 0.5 - n * ANKLE.y;
        let tip = feet
            + right * f.offset.x
            + h * f.offset.y
            + chest_right * (t.pole[1] * self.pole.signum());
        let pole = (tip, -path * fabs(self.pole));
        // In deep snow a ski that lags behind the turn slides in under the
        // skier and dives, so point it a little into the turn and hold it there.
        let point = t.deep_point * f.deep * clamp(needed / 5.0, -1.0, 1.0);
        let firmly = lerp(1.0, t.deep_steer, f.deep);
        // Twisting against buried skis winds up the torso. Keep the
        // differential damping below so the skis still track each other.
        let firmly = lerp(firmly, t.bank_steer, buried);
        let steer = firmly
            * t.yaw_servo[0]
            * ((skid + point - f.skid) * follow * (1.0 - first_up) - self.astray)
            * moving
            * ground;
        let steer = steer + firmly * t.yaw_servo[1] * (rate - f.yaw_rate);
        let steer = steer * s.tricks.swings();
        // Twisting the legs turns the upper body the other way, and a waist only
        // turns so far. What it stores comes back at the start of the next turn.
        let chest = s.upper.pose.forward();
        let wound = atan2(chest.dot(right), chest.dot(h)) * steer.signum();
        let steer = steer * clamp(1.0 + wound / t.waist_room, 0.0, 1.0) * (1.0 - winding);

        // --- Posture ---
        let frame_spin = trick.map_or(-n * f.yaw_rate * ground, |(spin, _)| spin);
        let lean = atan2(y, z);
        // In a pivot the chest keeps facing down the path.
        let counter = lerp(t.counter, t.pivot_counter, drift);
        let twist =
            -clamp(0.22 * rate, -0.4, 0.4) * (1.0 - drift) - counter * clamp(f.skid, -1.2, 1.2);
        let lead = s.tricks.lead(&t.tricks);
        let twist = if trick.is_some() { lead } else { twist + lead };
        let flexed = clamp((rest - self.leg) / (rest - low), 0.0, 1.0);
        // When the boots cannot press any further forward, bending at the hips
        // holds the body back, and straightening pushes it on.
        let hip = t.hip_bend * self.hip;
        let posture = |roll: f64, pitch: f64, yaw: f64| {
            let up = n * cos(roll) + right * sin(roll);
            let q = look_rotation(h, up);
            DQuat::from_axis_angle(n, -yaw) * q * DQuat::from_rotation_x(pitch)
        };
        // The way the ground pushes, fore and aft. Coming in to land it will have to
        // hold the body against the wind.
        let held = lerp(
            -s.outside.drag.dot(h) / s.mass(),
            g_ahead - f.feet.dot(h),
            ground,
        );
        let calm = self.flight.calm(&t.flight);
        let push_back = atan2(held, gn) * (1.0 - calm);
        self.plumb += (clamp(push_back, -0.5, 0.8) - self.plumb) * ease(dt, 0.15);
        let back = t.upright * self.plumb;
        // Bent forward is for the snow. In a long flight they stand up.
        // So do they for a spin off a wall, where the arms only count that way.
        let tall = trick.is_some() && ride.up.is_some();
        let calm = if tall { 1.0 } else { calm };
        let bend = lerp(t.bend[0] + 0.22 * flexed, t.flight.bend, calm);
        let (balled, [drawn, chest, hips]) = s.tricks.posture(&t.tricks);
        let bend = lerp(bend, chest, balled);
        let [pelvis_roll, upper_roll] =
            [0, 1].map(|i| t.body_roll[i] * lean + t.shift.tip[i] * shift * ground);
        let upper_to = posture(upper_roll, bend + 0.12 * self.stance + hip - back, twist);
        let pelvis_to = posture(
            pelvis_roll,
            lerp(t.bend[1] + 0.10 * flexed, hips, balled) - back,
            0.5 * twist,
        );
        let on_upper = servo(
            s.upper.pose.q,
            upper_to,
            s.upper.spin - frame_spin,
            t.waist_servo,
            t.waist_twist,
        );
        let on_pelvis = servo(
            s.pelvis.pose.q,
            pelvis_to,
            s.pelvis.spin - frame_spin,
            t.pelvis_servo,
            t.pelvis_twist,
        );
        // Winding up: as hard as the skis can hold without turning away.
        let holds = 1.0 - smoothstep(0.04, 0.08, -f.skid * into);
        let free_yaw = on_upper.dot(n);
        let on_upper = on_upper - n * (winding * (free_yaw + into * strength * holds));
        // Off for a trick: thrown round and over against the skis.
        let [round, over] = s.tricks.throws();
        // Meanwhile nothing holds the body back, until the waist is at its end.
        let chest = s.upper.pose.up();
        let bent = atan2(chest.dot(h), chest.dot(n)) + 0.1 * s.upper.spin.dot(left);
        let [back, most] = if over < 0.0 { [0.0, 0.4] } else { [0.6, 1.0] };
        let over = over * (1.0 - smoothstep(back, most, bent * over.signum()));
        let [_, twists, bends] = t.tricks.push_off;
        let let_go = |torque: DVec3| {
            torque - n * (torque.dot(n) * fabs(round)) - left * (torque.dot(left) * fabs(over))
        };
        let on_upper = let_go(on_upper) - n * (twists * round) + left * (bends * over);
        let on_pelvis = let_go(on_pelvis);
        let balance = 1.0 - fabs(over);
        let turn_body = on_upper + on_pelvis;

        // --- Force on the body from both legs together ---
        // A little weight on the tails keeps edged skis from swinging round.
        // Twisting the legs only borrows turning from the body, so a lasting
        // error is steered by moving the load: back lets the tips swing out of
        // the turn, forward pulls them in.
        let [by_skid, by_rate, most] = t.press;
        let nose_in = side
            * (by_skid * ((f.skid - skid) * follow + self.astray) + by_rate * (f.yaw_rate - rate));
        // Deep snow holds the skis' heading harder, and takes more of it.
        let trim = lerp(-t.tail_trim, t.deep_trim, f.deep) * (1.0 - drift);
        // Moving the body back first needs the load forward, which would feed
        // the swing of a pivot. So wait until the skis have come to rest there.
        let near = fabs(f.skid - skid) < 0.2 && fabs(f.yaw_rate - rate) < 0.8;
        let resting = pivot < 0.5 && near;
        self.settled = if drift < 0.05 {
            0.0
        } else {
            clamp(self.settled + f64::from(resting) * dt / 0.2, 0.0, 1.0)
        };
        let swinging = drift * (1.0 - self.settled);
        let nose_in = nose_in * lerp(1.0, t.deep_press, f.deep) * (1.0 - drift);
        let press = (trim - clamp(nose_in, -most, most))
            * smoothstep(t.press_edge[0], t.press_edge[1], fabs(self.edge))
            * moving;
        self.press += (press * ground - self.press) * ease(dt, 0.25);
        let x_rate = f.offset_rate.y;
        self.ahead += (f.feet.dot(h) - self.ahead) * ease(dt, 0.04);
        let a_ahead = self.ahead;
        // Lean into the wind: the legs push against air drag too.
        let wind = (s.outside.drag + pole.1).dot(h) / mass;
        // As the skis turn under a leaning body, "inside" becomes "ahead". Hold
        // the body back by that much. Uses the slow part of the turn only: a
        // response to every twitch of the skis would feed the twitch.
        self.turning += (f.yaw_rate - self.turning) * ease(dt, 0.12);
        let swing = -self.turning * (2.0 * y_rate + self.turning * f.offset.y);
        let a_ahead = a_ahead + clamp(swing, -5.0, 5.0) * ground;
        // Skis still to be swung round by some angle: what is ahead of the feet
        // now is downhill of them then, and what is beside them will be ahead.
        // Send the feet forward first, so the body ends up on the uphill side.
        let short_of = clamp((skid - f.skid) * into, 0.0, 1.0);
        let left_to_swing = short_of * swinging;
        let behind = fmax(y * into, 0.0) + t.pivot_back;
        // Braking on skis turned sideways, the load along them steers. Holding
        // their angle moves the body by a few centimetres a second, so let it
        // wander rather than have both fight over the same pressure.
        let braking = drift * fmax(self.settled, 1.0 - smoothstep(0.15, 0.5, short_of));
        let x_want = z * (a_ahead - g_ahead - wind) / gn * ground
            + t.stance_centre
            + -ANKLE.z
            + t.stance_travel * self.stance
            + self.press
            - behind * tan(left_to_swing);
        let off = x_want - f.offset.y;
        let off = off - clamp(off, -t.brake_room, t.brake_room) * braking;
        let ahead =
            t.stance[0] * off - t.stance[1] * gentle * x_rate * (1.0 - t.brake_loose * braking);
        let ahead = ahead * balance;

        // Height: hold the relaxed leg length, but bend the inside leg and drop
        // the hips before the outside leg runs out.
        let legs = [s.hip(0) - s.ankle(0), s.hip(1) - s.ankle(1)];
        let axis = legs.map(DVec3::normalize);
        let length = legs.map(DVec3::length);
        let rate_of = |i: usize| {
            (s.pelvis.velocity_at(s.hip(i)) - s.feet[i].velocity_at(s.ankle(i))).dot(axis[i])
        };
        let rates = [rate_of(0), rate_of(1)];
        let long = usize::from(length[1] > length[0]);
        // Past its reach, the outside leg stops pushing.
        let over = fmax(length[long] - t.leg_limits[1] + t.leg_spare, 0.0);
        let [k, c] = t.leg_spring;
        // A hard landing is taken over all the bend the legs have left: as hard
        // as that needs and no harder, up to what legs can do.
        let coming = fmax(climb - f.offset_rate.z, 0.0);
        let room = fmax(fmin(length[0], length[1]) - t.leg_limits[0] - 0.02, 0.02);
        let catch = clamp(
            coming * coming / (2.0 * room),
            2.0 * G,
            fmax(t.absorb, 2.0) * G,
        );
        // Ground that bends up at speed pushes on top of that, and folds the waist
        // long before the legs run out. What they cannot take, the hidden hand
        // does.
        let bent_up = clamp(hollow / G, 0.0, 1.0);
        let theirs = lerp(t.flight.legs, t.flight.soft_legs, f.soft);
        let take = lerp(fmax(t.absorb, 2.0), theirs, bent_up) * G;
        let helped = ground * ready * self.flight.bearable(&t.flight);
        let lift = clamp(
            coming * coming / (2.0 * room) + hollow - take,
            0.0,
            lerp(t.flight.cushion[1], t.flight.valley, bent_up) * G,
        ) * helped;
        let held = smoothstep(0.0, G, hollow - theirs * G) * helped;
        // In a bend the smoothed normal lags and leans down the path. The hand
        // must not push that way.
        let path = s.velocity().normalize_or_zero();
        let lift = (n - path * fmax(n.dot(path), 0.0)) * lift;
        let rise = clamp(
            k * (self.height - z_now - over) + c * (climb - f.offset_rate.z),
            -0.5 * G,
            catch,
        );
        // A pop throws the body up, and it takes the skis along.
        let rise = if popping > 0.0 && over == 0.0 {
            let slow = f.offset_rate.z < t.pop.speed * popping;
            fmax(rise, f64::from(slow) * t.pop.strength * G)
        } else {
            rise
        };
        // Soften the legs as the skis pass under the hips. The spring
        // takes the load back as they compress.
        let release = transfer * (1.0 - smoothstep(0.0, 0.18, fabs(self.edge)));
        let up = gn * (1.0 - 0.62 * release) + rise;
        // Folded up with a hand on a ski they cannot push.
        let up = up * lerp(1.0, t.tricks.grab.legs, s.tricks.hand());
        let mut force = right * (sideways * up) + n * up + h * (a_ahead + ahead - g_ahead - wind);
        force *= mass * ground;

        // --- Torques on the feet ---
        let mut torque = [DVec3::ZERO; 2];
        let mut yaws = [0.0; 2];
        let [inside, until] = t.glide_edge;
        let inside = inside * (1.0 - smoothstep(0.0, until, fabs(self.edge))) * (1.0 - drift);
        // Passing through flat is different from settling into a glide.
        // Keep the skis rolling together until pressure has crossed, then
        // let the stable inside edges return if the skier stays straight.
        let changing = smoothstep(0.0, 0.16, self.transfer)
            * smoothstep(0.04, 0.3, fabs(self.turn))
            * (1.0 - drift);
        // Lining up with a box may steer against a lean as well. It
        // needs the grip of the inside edges to lift the trailing foot.
        let together = if grind.mode == crate::grind::Mode::Free {
            t.parallel_transfer * changing * footing * (1.0 - setting_jump)
        } else {
            0.
        };
        let inside = inside * (1.0 - together);
        let inside = inside + t.wedge[1] * rolled_in;
        let lines = legs.map(|leg| atan2(leg.dot(right), leg.dot(n)));
        // The hips sometimes cross before the ankles. Clamping each
        // boot alone then tips just one ski onto its new edge. Roll the
        // pair through the range both knees can reach, leaving the
        // individual ankle, skate and wedge requests below intact.
        let reach = t.knee_angulation;
        let lo = fmax(lines[0], lines[1]) - reach;
        let hi = fmin(lines[0], lines[1]) + reach;
        let flat = 1. - smoothstep(until, 2. * until, fabs(self.edge));
        let common = if lo <= hi {
            lerp(self.edge, clamp(self.edge, lo, hi), together * flat)
        } else {
            self.edge
        };
        for i in 0..2 {
            let foot = &s.feet[i];
            // The boot follows the leg to within the knee's sideways play.
            let line = lines[i];
            let inside = inside + s.skate.steps[i].roll + self.ankle_roll * footing;
            let to = clamp(
                common + if i == 0 { inside } else { -inside },
                line - t.knee_angulation,
                line + t.knee_angulation,
            );
            let own = trick.map_or(foot.spin, |(spin, _)| foot.spin - spin);
            let roll_rate = own.dot(h);
            // Snow under a loaded edge keeps rolling the ski, so lean on the
            // ankle until it sits where it should.
            let miss = to - f.edge[i];
            self.brace[i] = clamp(
                self.brace[i] + t.edge_trim[0] * miss * dt,
                -t.edge_trim[1],
                t.edge_trim[1],
            ) * f.contact[i];
            let roll = t.edge_servo[0] * (miss + self.brace[i]) - t.edge_servo[1] * roll_rate;
            let toe = asin(clamp(foot.pose.forward().dot(right), -1.0, 1.0));
            let (toes_in, turns) = (toes_in - s.skate.steps[i].toe, s.skate.steps[i].toe_rate);
            let toe = toe - if i == 0 { toes_in } else { -toes_in };
            // Each ski is damped on its own so that they stay parallel.
            let apart = -foot.spin.dot(n) - f.yaw_rate;
            let apart = apart + if i == 0 { turns } else { -turns };
            let yaw = steer - t.yaw_servo[1] * apart - 200.0 * toe;
            // The body's own turning is braced against the skis.
            let yaw = yaw + 0.5 * turn_body.dot(n);
            yaws[i] = clamp(yaw, -t.twist, t.twist);
            torque[i] = foot.pose.forward() * roll - axis[i] * yaws[i];
        }

        // Two skis do not stay parallel by themselves. At rest an edged ski turns
        // about its tip or tail harder than a leg can twist. In a hard turn the
        // lighter inside ski turns less and points across the other, which looks as
        // if it came off the snow. The hidden hand turns both back toward each
        // other, which moves nobody.
        let ahead_of = s.feet.each_ref().map(|foot| foot.pose.forward());
        let splay = atan2(
            ahead_of[1].cross(ahead_of[0]).dot(n),
            ahead_of[1].dot(ahead_of[0]),
        ) + 2.0 * toes_in
            - (s.skate.steps[0].toe + s.skate.steps[1].toe);
        let [firm, damped, room, most] = t.parallel;
        let room = lerp(fmax(room, LOOSE), room, ground);
        let room = lerp(room, fmax(room, LOOSE), smoothstep(0.0, 0.1, fabs(toes_in)));
        let astray = splay - clamp(splay, -room, room);
        let closing = (s.feet[0].spin - s.feet[1].spin).dot(n)
            - (s.skate.steps[0].toe_rate + s.skate.steps[1].toe_rate);
        // Damping comes in with the pull, so that it never lets go at once.
        let damped = damped * smoothstep(0.0, fmax(room, 1e-3), fabs(astray));
        let parallel = clamp(-firm * astray - damped * closing, -most, most);

        // --- Hold the feet apart and level with each other ---
        let deep = f.deep;
        let gap = s.ankle(0) - s.ankle(1);
        let gap_rate = s.feet[0].velocity_at(s.ankle(0)) - s.feet[1].velocity_at(s.ankle(1));
        let [ks, cs] = t.stance_servo;
        let width = lerp(t.stance_width[0], t.stance_width[1], deep);
        // Interpolate the full stance once. Scaling the angle too
        // draws the heels together before the skis have straightened.
        // The feet can slide together faster than a loaded edge releases.
        // Let the boots lead on entry and the tips lead on release.
        let spread = wedge * (1. + 0.25 * (1. - wedge));
        let width = lerp(width, span, spread);
        let [step, other] = s.skate.steps;
        let width = width + (step.at.x + other.at.x);
        let gap_rate =
            gap_rate - left * (step.speed.x + other.speed.x) - h * (other.speed.y - step.speed.y);
        let gap = gap - h * (other.at.y - step.at.y);
        let apart = ks * (width - gap.dot(left)) - cs * (gap_rate.dot(left));
        // The inside ski leads a little.
        let wanted = -0.12 * sin(lean) + self.ski_lead * footing;
        let lead =
            ks * (wanted - gap.dot(h)) - cs * (gap_rate.dot(h) + f.yaw_rate * gap.dot(right));
        let most = lerp(200.0, t.wedge[3], fmax(wedge, s.skate.share));
        let brace = left * clamp(apart, -most, most) + h * clamp(lead, -200.0, 200.0);
        // On the body: opposite to the push on each foot.
        let inner = [-brace, brace];

        // --- Share the load so the body does not tip ---
        let com = s.ankle(0) * 0.5 + s.ankle(1) * 0.5 + right * y + h * f.offset.y + n * f.offset.z;
        let com = com - s.skate.shifted(right, h, n)[0];
        let arm = [s.ankle(0) - com, s.ankle(1) - com];
        let moment = |a: DVec3, b: DVec3| a.cross(b);
        let fixed = moment(arm[0], inner[0]) + moment(arm[1], inner[1]) - torque[0] - torque[1];
        let spread = moment(arm[1] - arm[0], force).dot(h);
        let mut right_share = 0.5;
        if fabs(spread) > 1.0 {
            right_share = (turn_body.dot(h) - fixed.dot(h) - moment(arm[0], force).dot(h)) / spread;
        }
        // Redistribute the same total push before applying the usual
        // contact, deep-snow and leg limits. A free ski cannot carry weight.
        right_share += self.foot_pressure * footing;
        let least = 0.22 * deep;
        let lo = fmax(least, 1.0 - f.contact[0]);
        let hi = fmin(1.0 - least, f.contact[1]);
        right_share = if lo < hi {
            clamp(right_share, lo, hi)
        } else {
            0.5
        };
        let [off_left, off_right] = s.skate.steps.map(|step| step.light);
        let right_share = lerp(lerp(right_share, 1.0, off_left), 0.0, off_right);
        self.share = right_share;
        let shares = [1.0 - right_share, right_share];
        let middle = arm[0] * shares[0] + arm[1] * shares[1];
        // If the feet cannot supply the moment, give up some sideways force
        // instead of letting the body roll.
        if ground > 0.5 {
            let miss = turn_body.dot(h) - fixed.dot(h) - moment(middle, force).dot(h);
            let per = moment(middle, right).dot(h);
            if fabs(per) > 0.2 {
                let load = fmax(force.dot(n), 0.0);
                let now = force.dot(right);
                let to = clamp(now + miss / per, push_lo * load, push_hi * load);
                force += right * (to - now);
            }
        }
        // Fore-aft: press the front or back of the skis. The boot flexes about
        // the ski's own side axis, square to the leg. On an edged ski that also
        // turns the ski, just as moving the load along the edge does, so it
        // costs the leg no twist.
        let hinge = [0, 1].map(|i| {
            let forward = s.feet[i].pose.forward();
            axis[i].cross(forward).normalize_or(left)
        });
        let per_flex = fmax((hinge[0] * shares[0] + hinge[1] * shares[1]).dot(left), 0.3);
        // Pressing the front of the skis moves the snow's side push forward, which
        // turns everything at once. The hips move back meanwhile, so it only
        // bridges the time until the body itself has moved. Pressing with the
        // boots alone would tip the body over instead.
        let [by_rate, by_skid, most, free] = t.quick_press;
        let astray = f.skid - skid;
        let free = free * (1.0 - drift);
        let over = astray - clamp(astray, -free, free);
        let most = lerp(most, t.pivot_press, drift);
        let by_rate = lerp(by_rate, t.swing_press, drift);
        let swing = by_rate * (f.yaw_rate - rate) + by_skid * over * follow;
        let ahead = clamp(-swing * sideways.signum(), -most, most)
            * smoothstep(0.05 * (1.0 - pivot), 0.25 - 0.19 * pivot, fabs(sideways));
        let per = moment(middle, h).dot(left);
        let slides = ground > 0.5 && fabs(per) > 0.2;
        if slides {
            let tips = ahead * force.dot(n) * moving;
            let push = clamp(tips * per_flex / per, -400.0, 400.0);
            // The feet slide the other way, and `ahead` above asks the body to
            // follow them. Ask for that much more, or two thirds is taken back.
            self.kick += (push - self.kick) * ease(dt, 0.04);
            force += h * (push + self.kick * mass / (s.mass() - mass));
        }
        let flexing =
            (moment(middle, force).dot(left) + fixed.dot(left) - turn_body.dot(left)) / per_flex;
        // Pressed too far forward or back, an edged ski lifts its other end out
        // of the groove and spins.
        let edged = smoothstep(0.05, 0.25, fabs(f.edge[loaded]));
        let reach = lerp(t.press_reach[0], t.press_reach[1], edged);
        // Leave half a boot sole between the centre of pressure and the
        // end of the sidecut. A skiboard runs out of leverage much sooner.
        let shape = &s.skis[0].shape;
        let reach = fmin(
            reach,
            (fmin(shape.wide_tip, shape.wide_tail) - 0.15).max(0.),
        );
        let strongest = fmin(t.boot_flex * 2.0, reach * force.length());

        let given = clamp(flexing, -strongest, strongest);
        let short = flexing - given;
        if slides {
            force += h * clamp(-short * per_flex / per, -900.0, 900.0);
        }
        self.hip += (clamp(short / 120.0, -1.0, 1.0) - self.hip) * ease(dt, 0.03);
        for i in 0..2 {
            torque[i] += hinge[i] * (given * ground * shares[i]);
        }

        // Each leg also resists its own foot bouncing, whatever the other does.
        let bounce = clamp(
            0.5 * (rates[0] - rates[1]) * t.leg_each,
            -t.leg_each,
            t.leg_each,
        ) * ground;

        // --- In the air: skis under the body and matched to the landing ---
        let loose = 1.0 - ground;
        let mut out = Drive {
            force: [
                force * shares[0] + inner[0] - axis[0] * bounce,
                force * shares[1] + inner[1] + axis[1] * bounce,
            ],
            torque,
            pole,
            parallel: n * parallel,
            heading: h,
            tuck,
            ..Drive::default()
        };
        if loose > 0.0 {
            // Hang loose on a long flight and stretch out for the landing.
            let reach = match ride.up {
                Some(_) => self.leg,
                None => lerp(fmax(self.leg, t.flight.reach), self.leg, calm),
            };
            // Pulling up into a tuck and opening out of it is quicker than that.
            let reach = lerp(reach, drawn, balled);
            let firmly = if trick.is_some() || balled > 0.0 {
                30.0
            } else {
                12.0
            };
            let ahead_want = t.stance_centre - ANKLE.z + 0.04;
            let centre = right * (-40.0 * y - 12.0 * y_rate)
                + h * (40.0 * (ahead_want - f.offset.y) - 12.0 * x_rate);
            for i in 0..2 {
                let hang = 60.0 * (reach - length[i]) - 12.0 * rates[i];
                out.force[i] += (centre * 10.0 + axis[i] * (firmly * hang)) * loose;
            }
        }
        // A boot that unloads in a skid gets little of the shared tip
        // pressure. As in flight, match each ski to the slope independently
        // so its tip cannot swing up and slap back down on contact. The same
        // goes for skis that only brush the snow over a roll: the drag on the
        // tails would tip them over and spear the tips into the powder.
        let brushing = 1.0 - smoothstep(t.light[0], fmax(t.light[1], t.light[0] + 1e-3), f.support);
        let level = loose + ground * fmax(fmax(bracing, brushing), s.tricks.edge_release());
        let [free, stiff] = t.nose;
        for (i, (foot, torque)) in s.feet.iter().zip(&mut out.torque).enumerate() {
            let level = fmax(level, s.skate.steps[i].light);
            let forward = foot.pose.forward();
            let pitch_axis = n.cross(forward).normalize_or(left);
            let pitch = asin(clamp(forward.dot(n), -1.0, 1.0));
            let rate = match trick {
                Some((spin, _)) => (foot.spin - spin).dot(pitch_axis),
                None => foot.spin.dot(pitch_axis) - self.tilting.dot(forward),
            };
            // In switch, the tail is the leading end. Resist diving at
            // that end as well, especially as a flat pivot loads up again.
            // Snow drag below the ankle can pitch a short ski over its
            // nose before there is enough shovel in the snow to lift it.
            // Flex the ankle as the boot sinks, aiming up by at most
            // 0.2 radians. Ease off for a sideslip or on a firm surface.
            let snow = &s.skis[i].report;
            let end = if direction > 0. {
                shape.tip()
            } else {
                -shape.tail()
            };
            let float = (1. - smoothstep(0.45, 0.72, end))
                * smoothstep(0.012, 0.10, snow.depth_mid)
                * smoothstep(3., 11., fabs(snow.forward_speed));
            let diving = fmin(pitch * direction + free - float * (free + 0.2), 0.0);
            // Damping comes in with the pull, so that it never lets go at once.
            let damped = smoothstep(0.0, 0.1, -diving) * (1.0 - level);
            let hold = (260.0 * pitch - 26.0 * rate) * level;
            *torque += pitch_axis * (hold + direction * stiff * diving - 26.0 * rate * damped);
        }

        // A foot that has pushed off is lifted and brought back, and the other leg
        // carries it.
        for i in 0..2 {
            let step = &s.skate.steps[i];
            if step.light > 0.0 {
                let foot = &s.feet[i];
                let up = (s.ankle(i) - s.ankle(1 - i)).dot(n);
                let rate = (foot.velocity - s.feet[1 - i].velocity).dot(n);
                let lift = 300.0 * (step.at.z - up) + 34.0 * (step.speed.z - rate) + G;
                let lift = n * (step.light * foot.mass * clamp(lift, 0.0, 3.0 * G));
                out.force[i] -= lift;
                out.force[1 - i] += lift;
            }
        }

        // --- Waist: turn the upper body and carry its weight ---
        // Everything the legs pass to the body, as a turning force.
        let passed = |out: &Drive| {
            moment(arm[0], out.force[0]) + moment(arm[1], out.force[1])
                - out.torque[0]
                - out.torque[1]
        };
        // A side force ahead of or behind the body turns it, and so does
        // pressing the boots forward on leaning legs. The legs twist the skis
        // against that, or the skier would slowly wind up.
        let winding = (passed(&out).dot(n) - yaws[0] - yaws[1]) * ground;
        for i in 0..2 {
            let to = clamp(yaws[i] - 0.5 * winding, -t.twist, t.twist);
            out.torque[i] -= axis[i] * (to - yaws[i]);
        }
        // The pelvis gets the turning it needs and the waist hands the rest to the
        // heavy upper body. The other way round, a small error spins the light
        // pelvis right round.
        out.pelvis = on_pelvis;
        out.grounded = ground;
        out.plan = Plan {
            sway: [
                out_rate,
                lerp(x_rate, t.fore_rate * clamp(off, -0.25, 0.25), balance),
            ],
            upper: on_upper,
            // Winding up, the skis have to wait for the body.
            skid: lerp(
                skid + point,
                f.skid,
                fmax(fmax(winding_up, first_up), 1.0 - follow),
            ),
            yaw_rate: lerp(rate, f.yaw_rate, winding_up),
            // Below walking speed, holding a stop means standing across
            // the hill, not stepping through another complete turn.
            turn: self.turn * (1.0 - self.drift),
            guide: guide + fall,
            // Square to the path, so that it adds no speed.
            lift: lift + f.travel.cross(n).normalize_or_zero() * (self.carried * ground),
            brace: held,
            lean: [self.led, pace],
        };
        out
    }
}
