//! The skier: four bodies, two actuated legs and a balance controller
//! (SPEC section 8).
//!
//! Every muscle is a pair of equal and opposite forces between two bodies. The
//! only outside forces are gravity, snow, air and a hidden hand that steadies the
//! skier without pushing them along.

mod air;
mod boots;
mod control;
mod flight;
mod grabs;
mod hips;
mod hold;
mod pop;
mod ride;
mod skate;
mod steady;
mod tricks;
mod tuning;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

pub use control::{Controller, Drive, Sense};
pub use flight::{Flight, FlightTuning};
pub use grabs::{Grab, GrabHand, GrabTuning};
pub use hips::HipTuning;
pub use pop::{Pop, PopTuning};
pub use ride::{Ride, RideTuning};
pub use skate::{Skate, SkateTuning};
pub use steady::{Guide, Hand, SteadyTuning, steady};
pub use tricks::{Air, Landed, Trick, TrickSnap, TrickTuning, Tricks, Wall};
pub use tuning::SkierTuning;

use crate::grind::Grind;
use crate::input::InputFrame;
use crate::math::{
    G, Pose, atan2, clamp, exp, fabs, fmax, fmin, lerp, look_rotation, smoothstep, wrap_angle,
};
use crate::ski::{Body, ExternalLoad, Ski, SkiShape, SolverTuning, free_flight, step_body};
use crate::snow::{Marks, SnowTiles, SnowTuning, Spray};
use crate::terrain::Terrain;

/// Ankle in the foot frame, whose origin is on the ski base.
pub const ANKLE: DVec3 = DVec3::new(0.0, 0.14, -0.03);
/// Hip joint in the pelvis frame. Index 0 is the left.
pub const HIP: [DVec3; 2] = [
    DVec3::new(0.105, -0.035, 0.0),
    DVec3::new(-0.105, -0.035, 0.0),
];
/// Waist joint in the pelvis and upper-body frames.
pub const WAIST: [DVec3; 2] = [DVec3::new(0.0, 0.10, 0.0), DVec3::new(0.0, -0.30, 0.0)];

/// What one leg does this tick. Forces are in world axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    /// Force on the pelvis at the hip. The boot gets the opposite.
    pub force: DVec3,
    /// Torque on the foot, and on the pelvis at the hip.
    pub boot_torque: DVec3,
    pub hip_torque: DVec3,
    pub length: f64,
    /// How fast the boot pitches with the snow, rad/s, without its rocking.
    pub pitching: f64,
    /// Largest share of any joint limit in use, 1 when saturated.
    pub effort: f64,
}

/// Forces from outside other than snow and gravity, summed for the tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outside {
    pub drag: DVec3,
    pub hand: Hand,
}

/// World things a skier touches in a tick.
pub struct Scene<'a> {
    pub terrain: &'a dyn Terrain,
    pub tiles: &'a mut SnowTiles,
    pub spray: &'a mut Spray,
    pub marks: &'a mut Marks,
    pub snow: &'a SnowTuning,
    pub solver: &'a SolverTuning,
    pub wind: DVec3,
}

#[derive(Clone, Debug)]
pub struct Skier {
    pub upper: Body,
    pub pelvis: Body,
    pub feet: [Body; 2],
    pub skis: [Ski; 2],
    pub tune: SkierTuning,
    pub control: Controller,
    /// Takes over while the skis are on a rail.
    pub grind: Grind,
    /// What riding a curved wall adds. Nothing anywhere else.
    pub ride: Ride,
    /// Spins and flips.
    pub tricks: Tricks,
    pub legs: [Leg; 2],
    /// What the controller asked of the muscles this tick.
    pub drive: Drive,
    pub outside: Outside,
    /// Thrust from the legs and any poles, N. The caller sets the skating
    /// push each tick and the skier adds any drag from a pole on a hard stop.
    pub poles: DVec3,
    /// In the push or recovery of a stride, with or without poles.
    pub poling: bool,
    /// What the legs do meanwhile. The caller sets this as well.
    pub skate: Skate,
    /// 0 upright, 1 tucked.
    pub tuck: f64,
}

impl Skier {
    pub fn new(shape: &SkiShape, tune: SkierTuning, solver: &SolverTuning) -> Self {
        let body = |mass, inertia, centre| Body {
            pose: Pose::IDENTITY,
            velocity: DVec3::ZERO,
            spin: DVec3::ZERO,
            mass,
            inertia,
            centre,
        };
        // Boot, binding, foot and shin sit close to the leg's own axis, so the
        // ski makes up nearly all of what the leg has to twist.
        let foot = body(
            14.5,
            DVec3::new(1.35, 0.10 + shape.swing(), 0.24),
            DVec3::new(0.0, 0.15, -0.01),
        );
        let ski = || Ski::new(shape.clone(), Pose::IDENTITY, solver);
        Self {
            // Together the bodies weigh 87 kg, skis and all.
            // About the spine: trunk and head 0.4, and 4 kg an arm held out with
            // the poles, 0.4 m away.
            upper: body(
                40.0,
                DVec3::new(2.3, tricks::CHEST, 2.2),
                DVec3::new(0.0, 0.03, 0.03),
            ),
            pelvis: body(18.0, DVec3::new(0.24, 0.22, 0.24), DVec3::ZERO),
            feet: [foot; 2],
            skis: [ski(), ski()],
            tune,
            control: Controller::default(),
            grind: Grind::default(),
            ride: Ride::default(),
            tricks: Tricks::default(),
            legs: [Leg::default(); 2],
            drive: Drive::default(),
            outside: Outside::default(),
            poles: DVec3::ZERO,
            poling: false,
            skate: Skate::default(),
            tuck: 0.0,
        }
    }

    pub fn bodies(&self) -> [&Body; 4] {
        [&self.upper, &self.pelvis, &self.feet[0], &self.feet[1]]
    }

    /// Turning momentum about `n` through the common centre of mass, N·m·s,
    /// positive to the right.
    pub fn yaw_momentum(&self, n: DVec3) -> f64 {
        let (centre, mean) = (self.com(), self.velocity());
        let sum: DVec3 = self
            .bodies()
            .iter()
            .map(|b| {
                let q = b.pose.q;
                (b.com() - centre).cross((b.velocity - mean) * b.mass)
                    + q * (b.inertia * (q.conjugate() * b.spin))
            })
            .sum();
        -sum.dot(n)
    }

    pub fn mass(&self) -> f64 {
        self.bodies().iter().map(|b| b.mass).sum()
    }

    pub fn com(&self) -> DVec3 {
        let sum: DVec3 = self.bodies().iter().map(|b| b.com() * b.mass).sum();
        sum / self.mass()
    }

    pub fn velocity(&self) -> DVec3 {
        let sum: DVec3 = self.bodies().iter().map(|b| b.velocity * b.mass).sum();
        sum / self.mass()
    }

    pub fn ankle(&self, i: usize) -> DVec3 {
        self.feet[i].pose.point(ANKLE)
    }

    pub fn hip(&self, i: usize) -> DVec3 {
        self.pelvis.pose.point(HIP[i])
    }

    /// While the skis come round, the hand keeps the body over them where they sink in.
    /// For that moment they lie flat and hold nothing, and across the path deep snow stops
    /// them under a body that travels on. The usual plan of the hand turns with the skis,
    /// and would push a body that does not lean any more where it leaned before.
    fn stay_over(&self, hand: &mut Hand) {
        let f = &self.control.sense;
        let (n, mired) = (f.normal, fmax(f.deep, f.soft));
        let body = [&self.pelvis, &self.upper];
        let mass = body[0].mass + body[1].mass;
        let middle = (body[0].com() * body[0].mass + body[1].com() * body[1].mass) / mass;
        let moves = (body[0].velocity * body[0].mass + body[1].velocity * body[1].mass) / mass;
        let ankles = (self.ankle(0) + self.ankle(1)) * 0.5;
        let slide = (0..2).map(|i| self.feet[i].velocity_at(self.ankle(i)));
        let slide = slide.sum::<DVec3>() * 0.5;
        let [firm, damped, most] = self.tune.steady.about;
        let push = (ankles - middle) * firm + (slide - moves) * damped;
        let push = push.reject_from(n).clamp_length_max(most * G) * mass * self.drive.grounded;
        hand.push = hand.push.lerp(push, mired);
        hand.catch = hand.catch.lerp(hand.catch.project_onto(n), mired);
    }

    /// Stands the skier on the snow at `(x, z)`, gliding along `heading`.
    pub fn place(&mut self, terrain: &dyn Terrain, x: f64, z: f64, heading: DVec3, speed: f64) {
        let ground = terrain.surface(x, z);
        let n = ground.normal();
        let forward = (heading - n * heading.dot(n)).normalize();
        // Across a slope the body stands plumb and the skis edge into the hill.
        let up = (DVec3::Y - forward * forward.y).normalize();
        let q = look_rotation(forward, up);
        let left = n.cross(forward);
        let edge = crate::math::asin(clamp(q.mul_vec3(DVec3::X).dot(n), -1.0, 1.0));
        let velocity = forward * speed;
        // Over a hollow narrower than the skis are long, they rest on its edges.
        let origin = DVec3::new(x, ground.height, z);
        let lift = fmax(crate::way::lodged(terrain, origin, heading) - 0.03, 0.0);
        let origin = origin + DVec3::Y * lift;
        let half = 0.5 * self.tune.stance_width[0];
        for i in 0..2 {
            let side = if i == 0 { half } else { -half };
            let mut p = origin + left * side;
            p.y = terrain.height(p.x, p.z) + lift;
            let drop = self.skis[i].shape.edge_drop(edge * 1.2);
            // Edge a little past plumb, as the snow needs.
            let bite = DQuat::from_rotation_z(clamp(edge * 0.2, -0.1, 0.1));
            self.feet[i].pose = Pose::new(p + n * drop, q * bite);
            self.skis[i].reset();
        }
        let [bend_upper, bend_pelvis] = self.tune.bend;
        let pelvis_q = q * DQuat::from_rotation_x(bend_pelvis);
        let upper_q = q * DQuat::from_rotation_x(bend_upper);
        let mut hips = origin + up * (ANKLE.y + self.tune.leg[1] + 0.035);
        for _ in 0..2 {
            self.pelvis.pose = Pose::new(hips, pelvis_q);
            let waist = self.pelvis.pose.point(WAIST[0]);
            self.upper.pose = Pose::new(waist - upper_q * WAIST[1], upper_q);
            let body = (self.upper.com() * self.upper.mass + self.pelvis.com() * self.pelvis.mass)
                / (self.upper.mass + self.pelvis.mass);
            let ahead = (body - origin).dot(forward) - (self.tune.stance_centre + ANKLE.z);
            hips -= forward * ahead;
        }
        for b in [&mut self.upper, &mut self.pelvis] {
            b.velocity = velocity;
            b.spin = DVec3::ZERO;
        }
        for b in &mut self.feet {
            b.velocity = velocity;
            b.spin = DVec3::ZERO;
        }
        self.control = Controller::default();
        self.grind.reset();
        self.ride = Ride::default();
        self.tricks = Tricks::default();
        self.upper.inertia.y = tricks::CHEST;
        self.drive = Drive::default();
        self.tuck = 0.0;
        self.legs = [Leg::default(); 2];
        self.outside = Outside::default();
        self.poles = DVec3::ZERO;
        self.skate = Skate::default();
    }

    /// One tick.
    pub fn step(&mut self, input: &InputFrame, scene: &mut Scene, dt: f64) {
        let mut ride = self.ride;
        ride.step(self, input.steer(), scene.terrain, dt);
        self.ride = ride;
        let mut tricks = self.tricks;
        tricks.step(self, input, scene.terrain, dt);
        self.tricks = tricks;
        let input = &tricks.quiet(input);
        if let Some(arms) = tricks.arms() {
            // Arms go in and out without a push from outside.
            let chest = &mut self.upper;
            let long = chest.pose.up();
            let spin = chest.spin.dot(long);
            chest.spin += long * (spin * (chest.inertia.y / arms - 1.0));
            chest.inertia.y = arms;
        }
        let mut grind = core::mem::take(&mut self.grind);
        let input = &grind.prepare(self, input, scene.terrain, dt);
        if let Some(back) = grind.back {
            self.tricks.face(back);
        }
        let mut control = core::mem::take(&mut self.control);
        let drive = control.drive(self, input, &grind, scene.terrain, dt);
        self.control = control;
        let mut drive = grind.drive(self, drive);
        let rebound =
            self.rebound(&grind, &mut drive.torque) + self.check_split(&grind, &mut drive.torque);
        self.drive = drive;
        self.tuck += (drive.tuck - self.tuck) * (1.0 - exp(-dt / 0.15));

        let mut on_pelvis = (DVec3::ZERO, DVec3::ZERO);
        for i in 0..2 {
            let leg = self.leg(i, drive.force[i], drive.torque[i], &drive, dt);
            on_pelvis.0 += leg.force;
            on_pelvis.1 += leg.hip_torque + (self.hip(i) - self.pelvis.com()).cross(leg.force);
            self.legs[i] = leg;
        }
        self.control.effort = fmax(self.legs[0].effort, self.legs[1].effort);

        // Waist: a stiff ball joint and a muscle torque.
        let joint = [
            self.pelvis.pose.point(WAIST[0]),
            self.upper.pose.point(WAIST[1]),
        ];
        let at = (joint[0] + joint[1]) * 0.5;
        let [k, c] = self.tune.waist_joint;
        let pull = (joint[0] - joint[1]) * k
            + (self.pelvis.velocity_at(at) - self.upper.velocity_at(at)) * c;
        // Leave the pelvis the torque it needs and pass the rest on. Count what
        // the legs really gave: a leg at its limit would otherwise spin the
        // light pelvis. With nothing to stand on, the waist can only square the
        // pelvis up with the heavy upper body.
        let given = on_pelvis.1 - (at - self.pelvis.com()).cross(pull);
        let bend = given * drive.grounded - drive.pelvis;
        let bend = self.brace_waist(bend, drive.grounded);
        let bend = bend.clamp_length_max(self.tune.waist_torque);
        let on_upper = (pull, bend + (at - self.upper.com()).cross(pull));
        on_pelvis.0 -= pull;
        on_pelvis.1 -= bend + (at - self.pelvis.com()).cross(pull);

        // Air.
        let air = scene.wind - self.upper.velocity;
        let airspeed = air.length();
        let [upright, tucked] = self.tune.drag_area;
        let [onset, full, extra] = self.tune.tuck_drag_rise;
        let exposed = if extra > 0.0 && airspeed > onset {
            extra * smoothstep(onset, full, airspeed)
        } else {
            0.0
        };
        let area = upright + (tucked + exposed - upright) * self.tuck;
        // Density at the skier's altitude, kg/m³.
        let rho = 1.225 * exp(-fmax(self.upper.pose.p.y, 0.0) / 9000.0);
        let drag = air * (0.5 * rho * area * airspeed);
        let hand = steady(
            &self.tune.steady,
            &self.control.sense,
            &drive,
            [on_pelvis.1, on_upper.1],
            self.upper.mass + self.pelvis.mass,
        );
        let hand = grind.hand(self, &drive, [on_pelvis.1, on_upper.1], hand);
        let mut hand = hand.eased(self.tricks.held());
        // The assist that keeps a stopped skier from rolling back would
        // also stop somebody intentionally travelling tails first.
        if self.tricks.direction() < 0.0 || self.tricks.pivoting() {
            hand.hold = DVec3::ZERO;
        }
        if self.tricks.pivoting() {
            self.stay_over(&mut hand);
        }
        self.outside = Outside { drag, hand };
        // Turning in the air. The parts together get no push from it.
        let middle = (self.com(), self.velocity());
        let given = hand.upper + hand.pelvis + hand.skis;
        let mut turn = if grind.lines_up() {
            // A turn off a rail that runs out into line. The stance for the rail does that.
            [(DVec3::ZERO, DVec3::ZERO); 4]
        } else {
            self.tricks.turns(self, given)
        };
        for (turn, body) in turn.iter_mut().zip(self.bodies()) {
            let ride = self.ride.turns(&self.tune.ride, body, middle);
            *turn = (turn.0 + ride.0, turn.1 + ride.1);
        }
        let left_over: DVec3 = turn.iter().map(|t| t.0).sum::<DVec3>() / self.mass();
        let drift = self.ride.drift() - left_over;
        let masses = [self.upper.mass, self.pelvis.mass];
        let share = masses[0] / (masses[0] + masses[1]);

        for i in 0..2 {
            let leg = self.legs[i];
            let foot = &mut self.feet[i];
            let rail = grind.press(i, foot, &self.skis[i], scene.terrain, dt);
            let mut load = ExternalLoad {
                edge_release: self.tricks.edge_release(),
                force: -leg.force
                    + (hand.hold - hand.push) * 0.5
                    + (hand.guide + drift) * foot.mass
                    + turn[2 + i].0
                    + if i == 0 { rebound } else { -rebound },
                torque: leg.boot_torque - (foot.pose.point(ANKLE) - foot.com()).cross(leg.force)
                    + hand.skis * 0.5
                    + turn[2 + i].1
                    + if i == 0 {
                        drive.parallel
                    } else {
                        -drive.parallel
                    },
                ..ExternalLoad::default()
            };
            if let Some(rail) = &rail {
                load.force += rail.load.force;
                load.torque += rail.load.torque;
                load.stiffness = rail.load.stiffness;
            }
            step_body(
                foot,
                core::slice::from_mut(&mut self.skis[i]),
                &load,
                scene.terrain,
                scene.tiles,
                scene.spray,
                scene.snow,
                scene.solver,
                dt,
            );
            if let Some(rail) = &rail {
                self.skis[i].bow(&rail.bends, dt);
            }
        }
        self.grind = grind;
        boots::contact(&mut self.feet, dt);
        boots::edges(&mut self.feet, &self.skis, dt);
        if drive.grounded > 0.0 && !self.tricks.pivoting() {
            boots::stance(&mut self.feet, self.control.sense.right, dt);
        }
        let (tip, pull) = drive.pole;
        self.poles += pull;
        let twist = (tip - self.upper.com()).cross(pull);
        free_flight(
            &mut self.upper,
            on_upper.0
                + drag
                + self.poles
                + (hand.push + hand.catch) * share
                + (hand.guide + drift) * masses[0]
                + turn[0].0,
            on_upper.1 + twist + hand.upper + turn[0].1,
            dt,
        );
        free_flight(
            &mut self.pelvis,
            on_pelvis.0
                + (hand.push + hand.catch) * (1.0 - share)
                + (hand.guide + drift) * masses[1]
                + turn[1].0,
            on_pelvis.1 + hand.pelvis + turn[1].1,
            dt,
        );
        if input.slow() >= 0.95 {
            self.hold_stop(middle, dt);
        }
    }

    // When one ski slows suddenly in a fast skid, the knees tip onto
    // opposing edges and the snow can drive the feet apart faster than
    // the stance servo can follow. Brace against the opening motion
    // while the hips still have travel left.
    fn check_split(&self, grind: &Grind, torque: &mut [DVec3; 2]) -> DVec3 {
        let f = &self.control.sense;
        let speed = f.feet_speed;
        if speed < 20.
            || f.contact[0] + f.contact[1] <= 0.
            || self.skate.share > 0.
            || self.tricks.pivoting()
            || self.ride.on()
            || grind.mode != crate::grind::Mode::Free
        {
            return DVec3::ZERO;
        }
        let [a, b] = &self.feet;
        let gap = b.com() - a.com();
        let mut brace = self.pitch_brace(gap, torque);
        if self.control.brakes.sideways {
            let out = gap.dot(f.right) - self.tune.stance_width[0];
            let sideways = smoothstep(0.05, 0.26, out)
                * smoothstep(20., 30., speed)
                * (1. - smoothstep(0.0, 0.40, self.control.wedge()));
            brace = fmax(brace, sideways);
        }
        if brace == 0. {
            return DVec3::ZERO;
        }
        // Equal and opposite through the two centres. No steering moment,
        // and no force at all once the gap starts to close.
        let axis = gap.normalize();
        let opening = (b.velocity - a.velocity).dot(axis);
        axis * (brace * clamp(self.tune.leg_stop[1] * opening, 0., self.tune.leg_force))
    }

    // A diving shovel in powder or a caught tail on steep snow can
    // drag one ski behind the other.
    // Share the pitch load through both ankles while both skis are
    // planted. Leave the tips free to turn in during a braking wedge.
    fn pitch_brace(&self, gap: DVec3, torque: &mut [DVec3; 2]) -> f64 {
        let f = &self.control.sense;
        let switch = f.speed < -20. && f.normal.y < 0.9;
        let strength = if switch {
            // Let the shorter tails follow the terrain independently on
            // gentler runs. Ease the brace in from 26 to 35 degrees.
            smoothstep(20., 30., -f.speed) * smoothstep(0.1, 0.18, 1. - f.normal.y)
        } else if f.speed > 20. && f.soft > 0.55 {
            smoothstep(20., 30., f.speed) * smoothstep(0.55, 0.95, f.soft)
        } else {
            return 0.;
        };
        let planted = smoothstep(0.25, 0.85, fmin(f.contact[0], f.contact[1]));
        let release = 1. - smoothstep(0., 0.70, self.control.wedge());
        let coupled = strength * planted * release;
        let [a, b] = &self.feet;
        let pitch = (a.pose.forward() - b.pose.forward()).dot(f.normal);
        let [free, stiff] = self.tune.nose;
        let room = 0.5 * free;
        if pitch.abs() > room {
            let error = pitch - clamp(pitch, -room, room);
            let rate = (a.spin - b.spin).dot(f.right);
            let damping = self.tune.boot_damp[0] * smoothstep(0., 0.1, error.abs());
            let limit = self.tune.boot_flex;
            let effort = clamp(stiff * error + damping * rate, -limit, limit);
            let pair = f.right * (coupled * effort * if switch { 0.5 } else { 1. });
            torque[0] -= pair;
            torque[1] += pair;
        }

        // Allow a normal lead. If a ski still catches, resist only
        // further separation. Leave the trailing leg free on a switch
        // step or wedge. A buried shovel still needs the pull in powder.
        let width = self.tune.stance_width[0];
        // Use less force through a caught tail. A full pull can twist
        // the downhill boot out of its binding before the ski releases.
        let pull = if switch { 0.4 * coupled } else { strength };
        pull * smoothstep(width, 1.5 * width, gap.dot(f.heading).abs())
    }

    /// A lip can kick one ski up even when both legs are shortening
    /// together. The usual damping along the legs misses that separation.
    /// Brace the raised boot through the leg and return the force on the
    /// left foot. The right foot takes the opposite force.
    fn rebound(&self, grind: &Grind, torque: &mut [DVec3; 2]) -> DVec3 {
        // At lower speeds let the feet follow separate bumps as usual.
        let sense = &self.control.sense;
        if sense.speed <= 25. || self.skis[0].report.contact == self.skis[1].report.contact {
            return DVec3::ZERO;
        }
        let [left, right] = &self.feet;
        let gap = right.com() - left.com();
        let height = gap.dot(sense.normal);
        let high = usize::from(height > 0.);
        if height.abs() <= 0.20
            || self.skis[high].report.contact
            || self.skate.share > 0.
            || self.tricks.pivoting()
            || self.ride.on()
            || grind.mode != crate::grind::Mode::Free
        {
            return DVec3::ZERO;
        }
        let catch = smoothstep(0.20, 0.40, height.abs()) * smoothstep(25., 32., sense.speed);

        // On a deep edge some of the steering effort pitches the ski.
        // The unloaded boot has lost its usual damping. Calm its pitch
        // and resist the tip diving below the other ski's line.
        let foot = &self.feet[high];
        let other = self.feet[1 - high].pose.forward();
        let dive = foot.pose.forward().cross(other).dot(sense.right);
        let rate = foot.spin.dot(sense.right);
        let brace = self.tune.nose[1] * fmax(0., dive) - self.tune.boot_damp[0] * rate;
        let limit = self.tune.boot_flex;
        torque[high] += sense.right * (catch * clamp(brace, -limit, limit));

        // Let a tucked foot rise without pulling the planted ski off its
        // edge. Start resisting separation beyond the normal stance and
        // take the full load at half a stance farther apart.
        let stance = self.tune.stance_width[0];
        let spread = smoothstep(stance, 1.5 * stance, gap.length());
        // Resist only the opening motion through the two foot centres.
        let axis = gap.normalize();
        let opening = clamp((right.velocity - left.velocity).dot(axis), 0., 1.);
        axis * (self.tune.leg_each * catch * 0.75 * (opening * spread))
    }

    /// The ground can lift the hips faster than the shoulders follow.
    /// Take energy out of the closing motion only. A flip of the whole
    /// body and the return to upright both stay free.
    fn brace_waist(&self, bend: DVec3, grounded: f64) -> DVec3 {
        let landing = self.tricks.landing();
        if !landing && grounded == 0.0 {
            return bend;
        }
        let hip = self.pelvis.pose.up();
        let chest = self.upper.pose.up();
        let axis = hip.cross(chest);
        let closing = (self.upper.spin - self.pelvis.spin).dot(axis);
        // At touchdown start bracing at 20°. Over a dip, leave room to
        // tuck and take the load progressively from 35° to 45°. The legs
        // can keep bracing as the pressure peak passes, until they unload.
        let alignment = hip.dot(chest);
        let brace = if landing {
            smoothstep(0.94, 0.61, alignment)
        } else {
            // Look for a fold toward the tips. A sideways lean to set
            // the edges in a hard stop is not a forward compression.
            // Leave the legs to absorb impacts of 2.5 m/s and above.
            let impact = smoothstep(0.0, 2.5, self.control.flight.hit());
            let tipped = smoothstep(0.70, 0.82, chest.dot(self.control.sense.heading));
            2.0 * grounded * (1.0 - impact) * tipped * smoothstep(0.82, 0.71, alignment)
        };
        let bend = bend - axis * (2.0 * self.tune.waist_servo[1] * brace * fmax(0.0, closing));
        if !landing {
            return bend;
        }
        // The edges stop a spin long before the shoulders have. The same muscles
        // keep those from winding up past the hips, and drag the skis round instead,
        // unless they came down folded up.
        let ahead = self.pelvis.pose.q.conjugate() * self.upper.pose.q;
        let ahead = 2.0 * atan2(ahead.y, ahead.w);
        let ahead = wrap_angle(ahead);
        let winding = (self.upper.spin - self.pelvis.spin).dot(chest) * ahead.signum();
        let held = if self.tricks.hangs_on() {
            0.0
        } else {
            smoothstep(0.3, 0.9, fabs(ahead)) * fmax(winding, 0.0) * ahead.signum()
        };
        bend - chest * (2.0 * self.tune.waist_twist[1] * held)
    }

    /// Turns a wanted leg wrench into one human joints can give. `force` is
    /// wanted on the pelvis side, `torque` on the foot.
    fn leg(&self, i: usize, force: DVec3, torque: DVec3, drive: &Drive, dt: f64) -> Leg {
        let t = &self.tune;
        let (hip, ankle) = (self.hip(i), self.ankle(i));
        let r = hip - ankle;
        let length = r.length();
        let axis = r / length;
        let mut effort: f64 = 0.0;
        let mut limit = |x: f64, most: f64| {
            effort = fmax(effort, (x / most).abs());
            clamp(x, -most, most)
        };

        // Boot: roll about the ski, flex about its side axis, twist along the leg.
        // Roll and flex are taken square to the leg, so the three add up to the
        // whole torque and nothing is lost when the ski is edged.
        let fwd = self.feet[i].pose.forward();
        let fwd = (fwd - axis * fwd.dot(axis)).normalize_or_zero();
        let side = axis.cross(fwd);
        let twist = limit(torque.dot(axis), t.twist);
        let roll = limit(torque.dot(fwd), t.boot_roll);
        // That torque is for the balance alone. A ski is a spring with next to no
        // damping, and a boot left to rock on it fore and aft, some 8 times a
        // second, never stops while a turn lasts. The ankle calms it, and gives
        // in to the slower pitching of the snow.
        // On a very steep face the skis stand high on their edges. The same rocking
        // swings them round there, so it is calmed harder.
        let perched = self.control.sense.perched;
        let firm = lerp(t.boot_damp[0], t.perched_damp[0], perched);
        let slow = lerp(t.boot_damp[1], t.perched_damp[1], perched);
        let rate = self.feet[i].spin.dot(side);
        let last = self.legs[i].pitching;
        let pitching = last + (rate - last) * (1.0 - exp(-dt / slow));
        // A rail or a curved wall pitches the skis fast, and a foot in the air
        // has to come back under the body.
        let free = !self.ride.on() && !self.grind.touching();
        let loaded = smoothstep(0.0, 200.0, self.skis[i].report.load) * f64::from(u8::from(free));
        let calm = firm * (rate - pitching) * loaded;
        let flex = limit(torque.dot(side), t.boot_flex) - clamp(calm, -t.boot_flex, t.boot_flex);
        let boot = fwd * roll + side * flex;

        // Hip: whatever is needed so that a leg with no mass is in balance.
        let across = force - axis * force.dot(axis);
        let on_leg = r.cross(across);
        let hip_need = -on_leg - boot;
        let h = drive.heading;
        let l = axis.cross(h).normalize_or_zero();
        let h = l.cross(axis);
        let hip_torque =
            h * limit(hip_need.dot(h), t.hip_side) + l * limit(hip_need.dot(l), t.hip_fore);
        let hips = self.pelvis.pose.q;
        let swing = self.feet[i].velocity_at(ankle) - self.pelvis.velocity_at(ankle);
        let inside = hips.conjugate();
        let out = if i == 0 { 1.0 } else { -1.0 };
        let hip_torque = hip_torque - hips * t.hips.hold(inside * -r, inside * swing, out);
        let on_leg = -(boot + hip_torque);
        let across = on_leg.cross(r) / (length * length);

        // Muscle along the leg, plus bone and tendon at the ends of its travel.
        let mut push = force.dot(axis);
        effort = fmax(effort, push / t.leg_force);
        push = clamp(push, -300.0, t.leg_force);
        let closing = (self.feet[i].velocity_at(ankle) - self.pelvis.velocity_at(hip)).dot(axis);
        let [k, c] = t.leg_stop;
        let short = t.leg_limits[0] - length;
        let long = length - t.leg_limits[1];
        if short > 0.0 {
            push += fmax(k * short + c * closing, 0.0);
        } else if long > 0.0 {
            push -= fmax(k * long - c * closing, 0.0);
        }
        Leg {
            force: axis * push + across,
            boot_torque: boot + axis * twist,
            hip_torque: hip_torque - axis * twist,
            length,
            pitching,
            effort: fmin(effort, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Setup, Sim, Spawn};
    use crate::snow::SnowPreset;
    use crate::test_hill::Plane;

    #[test]
    fn numbers_a_tuning_leaves_out_are_those_of_today() {
        use serde::de::value::{Error, MapDeserializer};

        let fields = core::iter::empty::<(&str, f64)>();
        let tune = SkierTuning::deserialize(MapDeserializer::<_, Error>::new(fields)).unwrap();
        assert_eq!(tune, SkierTuning::default());
    }

    #[test]
    fn racing_drag_depends_on_relative_airspeed_and_tuck() {
        let snow = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let drag = |speed, tailwind, tucked: bool, plain| {
            let spawn = Spawn {
                heading: DVec3::Z,
                speed,
                ..Spawn::default()
            };
            let setup = Setup {
                wind: DVec3::Z * tailwind,
                ..Setup::default()
            };
            let mut tune = SkierTuning::default();
            if plain {
                tune.tuck_drag_rise = [0.0; 3];
            }
            let mut sim = Sim::with_tuning(&snow, spawn, setup, tune);
            let go = f64::from(u8::from(tucked));
            sim.skier.tuck = go;
            sim.step(
                &snow,
                &InputFrame::from_axes(0.0, 0.0, go, 0.0, Default::default()),
            );
            sim.skier.outside.drag
        };

        assert_eq!(drag(40.0, 0.0, true, false), drag(40.0, 0.0, true, true));
        assert_eq!(drag(76.0, 5.0, true, false), drag(76.0, 5.0, true, true));
        assert_eq!(drag(76.0, 0.0, false, false), drag(76.0, 0.0, false, true));
        let racing = drag(76.0, 0.0, true, false);
        assert!(racing.dot(DVec3::Z) < drag(76.0, 0.0, true, true).dot(DVec3::Z));
    }

    #[test]
    fn only_a_free_high_boot_braces_in_a_fast_forward_run() {
        let shape = SkiShape::preset(Default::default());
        let mut s = Skier::new(&shape, Default::default(), &Default::default());
        s.control.sense.normal = DVec3::Y;
        s.control.sense.right = -DVec3::X;
        s.feet[0].pose.p.y = 0.42;
        s.feet[0].velocity = DVec3::Y * 2.;
        s.feet[0].spin = DVec3::X * 3.;
        let mut response = |speed, left, right| {
            s.control.sense.speed = speed;
            s.skis[0].report.contact = left;
            s.skis[1].report.contact = right;
            let mut torque = [DVec3::ZERO; 2];
            (s.rebound(&s.grind, &mut torque), torque)
        };
        let (force, [left, right]) = response(35., false, true);
        assert!(force.y < 0. && left.x < 0.);
        assert_eq!(right, DVec3::ZERO);

        let quiet = (DVec3::ZERO, [DVec3::ZERO; 2]);
        assert_eq!(response(35., false, false), quiet);
        assert_eq!(response(35., true, true), quiet);
        assert_eq!(response(35., true, false), quiet);
        assert_eq!(response(25., false, true), quiet);
        assert_eq!(response(-35., false, true), quiet);
    }

    #[test]
    fn a_diving_tip_shares_pitch_and_a_late_foot_only_checks_opening() {
        let shape = SkiShape::preset(Default::default());
        let mut s = Skier::new(&shape, Default::default(), &Default::default());
        s.control.sense = Sense {
            normal: DVec3::Y,
            heading: DVec3::Z,
            right: -DVec3::X,
            contact: [1.; 2],
            speed: 33.,
            feet_speed: 33.,
            soft: 1.,
            ..Sense::default()
        };
        s.feet[0].pose.q = DQuat::from_rotation_x(0.25);
        s.feet[1].pose.p = DVec3::new(-0.3, 0., 0.57);
        s.feet[1].velocity = DVec3::Z * 4.;
        let response = |s: &Skier| {
            let mut torque = [DVec3::ZERO; 2];
            (s.check_split(&s.grind, &mut torque), torque)
        };
        let (pull, [a, b]) = response(&s);
        assert!(a.x < 0. && a == -b);
        let gap = s.feet[1].com() - s.feet[0].com();
        assert!(pull.dot(s.feet[1].velocity) > 0.);
        assert!(pull.cross(gap).length() < 1e-10);
        s.feet[1].velocity = -s.feet[1].velocity;
        assert_eq!(response(&s).0, DVec3::ZERO);
        s.feet[1].velocity = -s.feet[1].velocity;
        for (soft, contact) in [(0., 1.), (1., 0.)] {
            s.control.sense.soft = soft;
            s.control.sense.contact = [contact; 2];
            assert_eq!(response(&s), (DVec3::ZERO, [DVec3::ZERO; 2]));
        }
    }

    #[test]
    fn the_switch_brace_needs_speed_a_steep_slope_and_an_opening_stance() {
        let shape = SkiShape::preset(Default::default());
        let mut s = Skier::new(&shape, Default::default(), &Default::default());
        let slope = DQuat::from_rotation_x(0.8);
        let up = slope * DVec3::Y;
        let heading = slope * DVec3::NEG_Z;
        s.control.sense = Sense {
            normal: up,
            heading,
            right: DVec3::X,
            contact: [1.; 2],
            speed: -32.,
            feet_speed: 32.,
            ..Sense::default()
        };
        let turn = slope * DQuat::from_rotation_y(std::f64::consts::PI);
        s.feet[0].pose.q = turn * DQuat::from_rotation_x(0.24);
        s.feet[1].pose.q = turn;
        // Match the separation of the loaded centres, including the
        // different offset of the pitched boot from its ankle.
        let gap = s.feet[1].com() - s.feet[0].com();
        s.feet[1].pose.p += DVec3::X * 0.32 + heading * 0.56 - gap;
        let response = |s: &Skier| {
            let mut torque = [DVec3::ZERO; 2];
            (s.check_split(&s.grind, &mut torque), torque)
        };
        s.feet[1].velocity = heading * 2.;
        let (pull, [a, b]) = response(&s);
        assert!(pull.dot(heading) > 0.);
        assert!((pull.length() - 0.4 * s.tune.leg_force).abs() < 1e-6);
        assert!(a.x > 0. && a == -b);
        for contact in [[0., 1.], [1., 0.]] {
            s.control.sense.contact = contact;
            assert_eq!(response(&s), (DVec3::ZERO, [DVec3::ZERO; 2]));
        }
        s.control.sense.contact = [1.; 2];
        s.control.brakes.wedge = 1.;
        assert_eq!(response(&s), (DVec3::ZERO, [DVec3::ZERO; 2]));
        s.control.brakes.wedge = 0.;
        s.feet[1].velocity *= -1.;
        assert_eq!(response(&s).0, DVec3::ZERO);
        s.feet[1].velocity *= -1.;
        for (speed, normal, contact) in [
            (-32., DVec3::Y, 1.),
            (-18., up, 1.),
            (32., up, 1.),
            (-32., up, 0.),
        ] {
            s.control.sense.speed = speed;
            s.control.sense.normal = normal;
            s.control.sense.contact = [contact; 2];
            assert_eq!(response(&s), (DVec3::ZERO, [DVec3::ZERO; 2]));
        }
    }

    #[test]
    fn a_rising_ski_has_room_before_it_pulls_on_the_planted_foot() {
        let shape = SkiShape::preset(Default::default());
        let mut s = Skier::new(&shape, Default::default(), &Default::default());
        s.control.sense.normal = DVec3::Y;
        s.control.sense.right = -DVec3::X;
        s.control.sense.speed = 35.;
        s.skis[1].report.contact = true;
        s.feet[0].pose.p = DVec3::new(0.20, 0.24, 0.);
        s.feet[0].velocity = DVec3::Y * 3.;
        let force = |s: &Skier| s.rebound(&s.grind, &mut [DVec3::ZERO; 2]);
        assert_eq!(force(&s), DVec3::ZERO);

        // Once wide, the force through both centres can only remove energy.
        s.feet[0].pose.p.x = 0.45;
        let pull = force(&s);
        let gap = s.feet[0].com() - s.feet[1].com();
        assert!(pull.dot(s.feet[0].velocity) < 0.);
        assert!(pull.cross(gap).length() < 1e-10);
        s.feet[0].velocity = -s.feet[0].velocity;
        assert_eq!(force(&s), DVec3::ZERO);
    }
}
