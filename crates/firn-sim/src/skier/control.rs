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

use super::{ANKLE, Assist, Skier, WAIST};
use crate::input::{ControlScheme, InputFrame};
use crate::math::{
    G, acos, asin, atan, atan2, clamp, cos, exp, fabs, fmax, fmin, lerp, look_rotation, sin,
    smoothstep, sqrt, tan,
};
use crate::terrain::Terrain;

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
    /// Acceleration of the feet, world, m/s².
    pub feet: DVec3,
    pub speed: f64,
    /// Ski heading relative to travel, rad, and turn rate, rad/s.
    pub skid: f64,
    pub yaw_rate: f64,
    /// Measured edge angle of each ski, rad.
    pub edge: [f64; 2],
    /// How well the snow holds an edge next to groomed snow.
    pub grip: f64,
}

/// Muscle targets for one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// Wanted force on the pelvis from each leg, and torque on each foot, world.
    pub force: [DVec3; 2],
    pub torque: [DVec3; 2],
    /// Torque on the upper body from the waist.
    pub waist: DVec3,
    pub assist: DVec3,
    pub heading: DVec3,
    pub tuck: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Controller {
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
    /// Fore-aft shift used to steer, m.
    pub press: f64,
    /// Wanted leg length, m.
    pub leg: f64,
    /// Path of the wanted sideways offset and its rate, m and m/s.
    path: [f64; 2],
    /// How far short the boots fall of the fore-aft balance needed, -1 to 1.
    hip: f64,
    yaw_acc: f64,
    last_yaw: f64,
    /// Smoothed acceleration of the feet along the skis, m/s².
    ahead: f64,
    /// Scheme B: strength of the pop, 1 fading to 0.
    pop: f64,
    last_crouch: f64,
    last_feet: DVec3,
    started: bool,
    /// Largest share of any joint limit in use last tick, 1 when saturated.
    pub effort: f64,
}

fn ease(dt: f64, time: f64) -> f64 {
    1.0 - exp(-dt / time)
}

/// Torque that turns `from` toward `to`, with damping relative to `spin`.
fn servo(from: DQuat, to: DQuat, spin: DVec3, gains: [f64; 2]) -> DVec3 {
    let mut q = to * from.conjugate();
    if q.w < 0.0 {
        q = -q;
    }
    q.to_scaled_axis() * gains[0] - spin * gains[1]
}

impl Controller {
    fn feel(&mut self, s: &Skier, terrain: &dyn Terrain, dt: f64) {
        let first = !self.started;
        let old = self.sense;
        let mut n = DVec3::ZERO;
        let mut h = DVec3::ZERO;
        let mut feet_v = DVec3::ZERO;
        let mut spin = DVec3::ZERO;
        let mut ankles = DVec3::ZERO;
        let mut sense = old;
        for i in 0..2 {
            let foot = &s.feet[i];
            let p = foot.pose.p;
            let load = s.skis[i].report.load;
            let c = clamp(load / 60.0, 0.0, 1.0);
            sense.contact[i] = if first {
                1.0
            } else {
                // Keep pushing through a bounce of a few hundredths of a second.
                let time = if c > old.contact[i] { 0.005 } else { 0.06 };
                old.contact[i] + (c - old.contact[i]) * ease(dt, time)
            };
            let mut at = p;
            if sense.contact[i] < 0.5 {
                // In the air: read the slope where the foot will come down.
                let ground = terrain.surface(p.x, p.z);
                let gap = fmax((p.y - ground.height) * ground.normal().y, 0.0);
                let up = foot.velocity.dot(ground.normal());
                let time = (up + sqrt(up * up + 2.0 * G * gap)) / G;
                at += foot.velocity * clamp(time, 0.0, 1.0);
            }
            let ni = terrain.surface(at.x, at.z).normal();
            sense.edge[i] = atan2(foot.pose.left().dot(ni), foot.pose.up().dot(ni));
            n += ni;
            h += foot.pose.forward();
            ankles += s.ankle(i) * 0.5;
            feet_v += foot.velocity_at(s.ankle(i)) * 0.5;
            spin += foot.spin * 0.5;
        }
        let n = n.normalize();
        sense.normal = if first {
            n
        } else {
            old.normal.lerp(n, ease(dt, 0.02)).normalize()
        };
        let n = sense.normal;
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
        // The frame turns with the skis.
        sense.offset_rate = DVec3::new(
            v.dot(right) - sense.yaw_rate * o.y,
            v.dot(h) + sense.yaw_rate * o.x,
            v.dot(n),
        );
        sense.lean = atan2(o.x, o.z);
        let a = if first {
            DVec3::ZERO
        } else {
            (feet_v - self.last_feet) / dt
        };
        self.last_feet = feet_v;
        sense.feet += (a - sense.feet) * ease(dt, s.tune.sense);
        sense.speed = feet_v.dot(h);
        sense.skid = atan2(-feet_v.dot(right), fmax(sense.speed, 0.3));

        // How much this snow holds, from the feel of the loaded ski.
        if first {
            sense.grip = 1.0;
        }
        for i in 0..2 {
            let r = &s.skis[i].report;
            let t = tan(fmin(fabs(sense.edge[i]), 1.25));
            if r.load > 100.0 && t > 0.15 {
                let held = clamp(r.side_limit / (r.load * s.tune.hold * t), 0.15, 1.1);
                let w = clamp(r.load / 850.0, 0.0, 1.0);
                sense.grip += (held - sense.grip) * ease(dt, 0.15) * w;
            }
        }
        self.started = true;
        self.sense = sense;
    }

    #[allow(clippy::too_many_lines)]
    pub fn drive(
        &mut self,
        s: &Skier,
        input: &InputFrame,
        scheme: ControlScheme,
        assist: Assist,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> Drive {
        let first = !self.started;
        self.feel(s, terrain, dt);
        let t = &s.tune;
        let f = self.sense;
        let (n, h, right) = (f.normal, f.heading, f.right);
        let left = -right;
        let mass = s.upper.mass + s.pelvis.mass;
        let ground = fmin(f.contact[0] + f.contact[1], 1.0);

        // --- Stick and triggers ---
        let stick = input.steer();
        let most = t.turn_rate * dt;
        self.turn += clamp(stick - self.turn, -most, most);
        self.stance += (input.stance() - self.stance) * ease(dt, 0.08);
        let (extend, flex, release, drift) = match scheme {
            ControlScheme::ExtendFlex => (
                input.right(),
                input.left(),
                input.left(),
                input.left() * fabs(stick),
            ),
            ControlScheme::PopDrift => {
                let crouch = input.right();
                let drop = self.last_crouch - crouch;
                self.last_crouch = crouch;
                self.pop = clamp(self.pop - dt / 0.25 + fmax(drop, 0.0), 0.0, 1.0);
                (self.pop, crouch, 0.0, input.left())
            }
        };
        let tuck = flex * (1.0 - fabs(stick)) * smoothstep(-0.2, 0.6, input.stance() + 0.4);
        let [low, rest, high] = t.leg;
        let wanted = if ground < 0.5 {
            lerp(rest, high, 0.5)
        } else {
            rest + (high - rest) * extend - (rest - low) * flex
        };
        self.leg += (wanted - self.leg) * ease(dt, 0.05);
        if self.leg < 0.3 {
            self.leg = wanted;
        }

        // --- The turn the stick asks for ---
        let gn = G * n.y;
        let g_right = -G * right.y;
        let g_ahead = -G * h.y;
        let v2 = f.speed * f.speed;
        let radius = s.skis[0].shape.radius;
        let stick_edge = fabs(self.turn) * t.most_edge;
        // What that edge holds with some grip in hand, per kilogram.
        let hold = |edge: f64| gn * t.hold * f.grip * tan(edge) / t.grip_reserve;
        let cap = fmin(t.most_side * gn, hold(t.most_edge));
        let carve = v2 / (radius * fmax(cos(stick_edge), 0.2));
        let carve = self.turn.signum() * fmin(carve, hold(stick_edge));
        // Sideways push from the snow, per kilogram. With the stick centred the
        // skis hold the line across the slope unless they are released.
        let line = clamp(-g_right * (1.0 - release), -cap, cap);
        let most = fmin(fmax(hold(stick_edge), fabs(line)), cap);
        let push = clamp(carve + line, -most, most);
        let turn = push - line;

        // --- Lean ---
        let z = fmax(f.offset.z, 0.35);
        let (y, y_rate) = (f.offset.x, f.offset_rate.x);
        let raw = assist == Assist::Raw;
        let y_want = if raw {
            z * tan(self.turn * 1.0)
        } else {
            z * push / gn
        };
        self.lean = atan2(y_want, z);
        // The body cannot jump to a new lean, so it follows a path there.
        if first {
            self.path = [y, 0.0];
        }
        let track = t.lean_rate;
        let y_acc = track * track * (y_want - self.path[0]) - 1.8 * track * self.path[1];
        self.path[1] += y_acc * dt;
        self.path[0] += self.path[1] * dt;
        // The point the body is falling toward, `y + y'/w`, runs away from its
        // support at rate `w`. Support comes from two places: the load point
        // `p` between the feet, and the feet turning back under the body,
        // `(a_feet - g_right) / w^2`.
        let [close, lead] = t.balance;
        let w = sqrt(gn / z);
        let falling = y + y_rate / w;
        let wanted = self.path[0] + self.path[1] / w;
        let half = 0.5 * t.stance_width[0];
        let error = falling - wanted;
        let load_at = if raw {
            0.0
        } else {
            clamp((1.0 + close / w) * error, -0.95 * half, 0.95 * half)
        };
        // The push that goes with that load point, no harder than the edges bite.
        let bite = |edge: f64| {
            let hold = 0.95 * t.hold * f.grip * tan(fmin(fabs(edge), 1.3)) + 0.07;
            if edge < 0.0 {
                (-hold, 0.12)
            } else {
                (-0.12, hold)
            }
        };
        let loaded = usize::from(self.share > 0.5);
        let (push_lo, push_hi) = bite(f.edge[loaded]);
        let push_wish = (y - load_at) / z;
        let sideways = clamp(push_wish, push_lo, push_hi);

        // --- Edge: turn the feet back under the body ---
        // Skis answer late, so look ahead by about that much.
        let soon = y + y_rate * (1.0 / w + lead);
        let mut side_push = w * w * (soon + close / w * (soon - wanted));
        let counter = gn * t.hold * f.grip * tan(t.counter_edge);
        // Leaning further needs the feet to turn less than the lean does. Ease
        // the edge for that, but never let go of the snow.
        let steady = t.least_push * gn * y / z;
        if y_want >= 0.0 {
            side_push = fmax(side_push, fmax(steady, 0.0) - counter);
        } else {
            side_push = fmin(side_push, fmin(steady, 0.0) + counter);
        }
        let needed = side_push + g_right;
        let side = if side_push < 0.0 { -1.0 } else { 1.0 };
        let share = fabs(side_push) / gn;
        let inward = needed * side;
        // A ski that grips turns at least this hard. In a wider turn, or while
        // the lean is still building, it has to drift at the limit of its grip,
        // and the edge angle sets how hard it pushes.
        let natural = v2 / radius;
        let carving = smoothstep(0.7, 1.1, inward / fmax(natural, 0.05));
        let reserve = lerp(1.0, t.grip_reserve, carving);
        // The snow must push the body as the legs ask, and the feet on top.
        let feet_part = 1.0 - mass / s.mass();
        let total = fmax(
            push_wish * side * (1.0 - feet_part) + share * feet_part,
            0.0,
        );
        let grip_edge = atan(reserve * total / (t.hold * f.grip));
        let margin = t.edge_margin * carving * clamp(share / 0.1, 0.0, 1.0);
        let mut edge = grip_edge + margin;
        if inward > natural {
            edge = fmax(edge, fmin(acos(natural / inward), stick_edge));
        }
        let outward = f.speed * tan(clamp(f.skid, -1.2, 1.2)) * side;
        let [gain, limit] = t.slip_edge;
        edge += carving * clamp(gain * (outward - 0.1), 0.0, limit);
        let mut edge = side * fmin(edge, 1.3) * (1.0 - 0.92 * release);
        if raw {
            edge = self.turn * t.most_edge;
        }
        self.edge += (edge - self.edge) * ease(dt, 0.025);

        // --- Steering ---
        let moving = smoothstep(0.5, 2.5, f.speed.abs() + fabs(outward) * 0.5);
        let loose = 1.0 - smoothstep(0.5, 1.0, fabs(turn) / fmax(natural, 0.05));
        let skid = self.turn * lerp(t.skid[0] * loose, t.skid[1], drift);
        let rate = lerp(
            self.turn * 1.2,
            clamp(needed / fmax(f.speed, 2.0), -2.5, 2.5),
            moving * ground,
        );
        let steer = t.yaw_servo[0] * (skid - f.skid) * moving * ground;

        // --- Posture ---
        let frame_spin = -n * f.yaw_rate * ground;
        let lean = atan2(y, z);
        let twist = -clamp(0.22 * rate, -0.4, 0.4) - t.counter * clamp(f.skid, -1.2, 1.2);
        let flexed = clamp((rest - self.leg) / (rest - low), 0.0, 1.0);
        // When the boots cannot press any further forward, bending at the hips
        // holds the body back, and straightening pushes it on.
        let hip = t.hip_bend * self.hip;
        let posture = |roll: f64, pitch: f64, yaw: f64| {
            let up = n * cos(roll) + right * sin(roll);
            let q = look_rotation(h, up);
            DQuat::from_axis_angle(n, -yaw) * q * DQuat::from_rotation_x(pitch)
        };
        let [upper_roll, pelvis_roll] = [t.body_roll[1] * lean, t.body_roll[0] * lean];
        let upper_to = posture(
            upper_roll,
            t.bend[0] + 0.35 * flexed + 0.12 * self.stance + hip,
            twist,
        );
        let pelvis_to = posture(pelvis_roll, t.bend[1] + 0.10 * flexed, 0.5 * twist);
        let on_upper = servo(
            s.upper.pose.q,
            upper_to,
            s.upper.spin - frame_spin,
            t.waist_servo,
        );
        let on_pelvis = servo(
            s.pelvis.pose.q,
            pelvis_to,
            s.pelvis.spin - frame_spin,
            t.pelvis_servo,
        );
        let turn_body = on_upper + on_pelvis;

        // --- Force on the body from both legs together ---
        // Pressing the tips helps the skis turn. Pressing the tails lets them
        // run straight.
        let short = (rate - f.yaw_rate) + 2.0 * (skid - f.skid) * moving;
        let [gain, limit] = t.press;
        let press = side * clamp(gain * short, -limit, limit) * clamp(share / 0.15, 0.0, 1.0);
        self.press += (press * ground - self.press) * ease(dt, 0.06);
        let x_rate = f.offset_rate.y;
        self.ahead += (f.feet.dot(h) - self.ahead) * ease(dt, 0.04);
        let a_ahead = self.ahead;
        // Lean into the wind: the legs push against air drag too.
        let wind = s.outside.drag.dot(h) / mass;
        // As the skis turn under a leaning body, "inside" becomes "ahead". Hold
        // the body back by that much.
        self.yaw_acc += ((f.yaw_rate - self.last_yaw) / dt - self.yaw_acc) * ease(dt, 0.05);
        self.last_yaw = f.yaw_rate;
        let swing = -(2.0 * f.yaw_rate * y_rate
            + clamp(self.yaw_acc, -6.0, 6.0) * y
            + f.yaw_rate * f.yaw_rate * f.offset.y);
        let a_ahead = a_ahead + clamp(swing, -5.0, 5.0) * ground;
        let x_want = z * (a_ahead - g_ahead - wind) / gn * ground
            + t.stance_centre
            + -ANKLE.z
            + t.stance_travel * self.stance
            + self.press;
        let ahead = t.stance[0] * (x_want - f.offset.y) - t.stance[1] * x_rate;

        // Height: hold the relaxed leg length, but bend the inside leg and drop
        // the hips before the outside leg runs out.
        let legs = [s.hip(0) - s.ankle(0), s.hip(1) - s.ankle(1)];
        let axis = legs.map(DVec3::normalize);
        let length = legs.map(DVec3::length);
        let rate_of = |i: usize| {
            (s.pelvis.velocity_at(s.hip(i)) - s.feet[i].velocity_at(s.ankle(i))).dot(axis[i])
        };
        let rates = [rate_of(0), rate_of(1)];
        let reach = |to: f64, length: f64, rate: f64, axis: DVec3| {
            (t.leg_spring[0] * (to - length) - t.leg_spring[1] * rate) / fmax(axis.dot(n), 0.35)
        };
        let both = reach(
            self.leg,
            0.5 * (length[0] + length[1]),
            0.5 * (rates[0] + rates[1]),
            (axis[0] + axis[1]).normalize(),
        );
        let long = usize::from(length[1] > length[0]);
        let longest = reach(
            fmax(self.leg, t.leg[1]) + t.leg_split,
            length[long],
            rates[long],
            axis[long],
        );
        // A ski that slides away stretches the leg. Follow it with the hips, but
        // keep the ski loaded.
        let rise = clamp(fmin(both, longest), -0.2 * G, 2.0 * G);
        let up = gn + rise;
        let mut force = right * (sideways * up) + n * up + h * (a_ahead + ahead - g_ahead - wind);
        force *= mass * ground;

        // --- Torques on the feet ---
        let mut torque = [DVec3::ZERO; 2];
        for i in 0..2 {
            let foot = &s.feet[i];
            // The boot follows the leg to within the knee's sideways play.
            let line = atan2(legs[i].dot(right), legs[i].dot(n));
            let to = clamp(
                self.edge,
                line - t.knee_angulation,
                line + t.knee_angulation,
            );
            let roll_rate = foot.spin.dot(h);
            let roll = t.edge_servo[0] * (to - f.edge[i]) - t.edge_servo[1] * roll_rate;
            let toe = asin(clamp(foot.pose.forward().dot(right), -1.0, 1.0));
            let yaw_rate = -foot.spin.dot(n);
            let yaw = steer + t.yaw_servo[1] * (rate - yaw_rate) - 200.0 * toe;
            // The body's own turning is braced against the skis.
            let yaw = yaw + 0.5 * turn_body.dot(n);
            torque[i] = foot.pose.forward() * roll - axis[i] * clamp(yaw, -t.twist, t.twist);
        }

        // --- Hold the feet apart and level with each other ---
        let deep = smoothstep(
            0.04,
            0.2,
            fmax(s.skis[0].report.depth_mid, s.skis[1].report.depth_mid),
        );
        let gap = s.ankle(0) - s.ankle(1);
        let gap_rate = s.feet[0].velocity_at(s.ankle(0)) - s.feet[1].velocity_at(s.ankle(1));
        let [ks, cs] = t.stance_servo;
        let width = lerp(t.stance_width[0], t.stance_width[1], deep);
        let apart = ks * (width - gap.dot(left)) - cs * (gap_rate.dot(left));
        // The inside ski leads a little.
        let lead = ks * (-0.12 * sin(lean) - gap.dot(h))
            - cs * (gap_rate.dot(h) + f.yaw_rate * gap.dot(right));
        let brace = left * clamp(apart, -200.0, 200.0) + h * clamp(lead, -200.0, 200.0);
        // On the body: opposite to the push on each foot.
        let inner = [-brace, brace];

        // --- Share the load so the body does not tip ---
        let com = s.ankle(0) * 0.5 + s.ankle(1) * 0.5 + right * y + h * f.offset.y + n * f.offset.z;
        let arm = [s.ankle(0) - com, s.ankle(1) - com];
        let moment = |a: DVec3, b: DVec3| a.cross(b);
        let fixed = moment(arm[0], inner[0]) + moment(arm[1], inner[1]) - torque[0] - torque[1];
        let spread = moment(arm[1] - arm[0], force).dot(h);
        let mut right_share = 0.5;
        if fabs(spread) > 1.0 {
            right_share = (turn_body.dot(h) - fixed.dot(h) - moment(arm[0], force).dot(h)) / spread;
        }
        if raw {
            right_share = 0.5;
        }
        let least = 0.22 * deep;
        let lo = fmax(least, 1.0 - f.contact[0]);
        let hi = fmin(1.0 - least, f.contact[1]);
        right_share = if lo < hi {
            clamp(right_share, lo, hi)
        } else {
            0.5
        };
        self.share = right_share;
        let shares = [1.0 - right_share, right_share];
        let middle = arm[0] * shares[0] + arm[1] * shares[1];
        // If the feet cannot supply the moment, give up some sideways force
        // instead of letting the body roll.
        if ground > 0.5 && !raw {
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
        let flexing =
            (moment(middle, force).dot(left) + fixed.dot(left) - turn_body.dot(left)) / per_flex;
        // Pressed too far forward or back, an edged ski lifts its other end out
        // of the groove and spins.
        let edged = smoothstep(0.05, 0.25, fabs(f.edge[loaded]));
        let reach = lerp(t.press_reach[0], t.press_reach[1], edged);
        let strongest = fmin(t.boot_flex * 2.0, reach * force.length());
        let given = clamp(flexing, -strongest, strongest);
        let short = flexing - given;
        if ground > 0.5 {
            let per = moment(middle, h).dot(left);
            if fabs(per) > 0.2 {
                force += h * clamp(-short * per_flex / per, -900.0, 900.0);
            }
        }
        self.hip += (clamp(short / 120.0, -1.0, 1.0) - self.hip) * ease(dt, 0.03);
        for i in 0..2 {
            torque[i] += hinge[i] * (given * ground * shares[i]);
        }

        // --- In the air: skis under the body and matched to the landing ---
        let loose = 1.0 - ground;
        let mut out = Drive {
            force: [force * shares[0] + inner[0], force * shares[1] + inner[1]],
            torque,
            heading: h,
            tuck,
            ..Drive::default()
        };
        if loose > 0.0 {
            let ahead_want = t.stance_centre - ANKLE.z + 0.04;
            let centre = right * (-40.0 * y - 12.0 * y_rate)
                + h * (40.0 * (ahead_want - f.offset.y) - 12.0 * x_rate);
            for i in 0..2 {
                let foot = &s.feet[i];
                let hang = 60.0 * (self.leg - length[i]) - 12.0 * rates[i];
                out.force[i] += (centre * 10.0 + axis[i] * (12.0 * hang)) * loose;
                let pitch = asin(clamp(foot.pose.forward().dot(n), -1.0, 1.0));
                let level = 260.0 * pitch - 26.0 * foot.spin.dot(left);
                out.torque[i] += left * (level * loose);
            }
        }

        // --- Waist: turn the upper body and carry its weight ---
        let joint = s.upper.pose.point(WAIST[1]);
        let carried = force * (s.upper.mass / mass);
        out.waist = on_upper - (joint - s.upper.com()).cross(carried);

        if assist == Assist::TrainingWheels {
            let tip = (1.0 + close / w) * error * mass * gn * 0.25;
            let most = t.assist_torque;
            out.assist = -h * clamp(tip, -most, most);
        }
        out
    }
}
