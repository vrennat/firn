//! Spins and flips, of the real bodies.
//!
//! The legs and the shoulders push against the snow just before the lip, and what that
//! gives goes on in the air: with nothing else the turning momentum stays, so a skier
//! who tucks goes round faster and one who opens up slower. A hidden torque helps on
//! top ([`TrickTuning::help`]), limited and soft: it brings the turning to the pace the
//! stick asks for, keeps a flip straight, and with the snow close turns the skier to the
//! nearest landing. It pushes nobody along. How it ends is up to the snow and the
//! balance, as in any landing; [`Landed`] only says how that went.
//!
//! The left stick also steers, and players hold it over nearly always, so it starts a
//! trick only after a pop or with a fresh push in the air.

use alloc::format;
use alloc::string::String;

use glam::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::Skier;
use super::air::{attitude, carry};
use crate::grind::Mode;
use crate::input::InputFrame;
use crate::math::{
    G, PI, TAU, acos, asin, atan2, clamp, cos, exp, fabs, fmax, fmin, look_rotation, sin,
    smoothstep, sqrt,
};
use crate::ski::Body;
use crate::terrain::Terrain;

/// Run logs hold these. A field that changes its meaning gets a new name.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrickTuning {
    /// The stick is pushed over past the first and let go inside the second.
    pub push: [f64; 2],
    /// A stick that goes both ways at once does two things if the smaller way is at
    /// least this share of the other.
    pub both: f64,
    /// A stick that is over this long after the lip of a flight that began with a pop
    /// starts a trick, s.
    pub popped: f64,
    /// How long before the lip that pop may be, s.
    pub wound: f64,
    /// In a flight this long, s, a stick to a side or back that was over already starts
    /// one as well, without a pop.
    pub big: f64,
    /// Time to the snow below which nothing starts, s.
    pub ahead: f64,
    /// How fast the whole stick turns a spin and a flip, rad/s, and where the stick
    /// begins to turn.
    pub pace: [f64; 2],
    pub from: f64,
    /// Fastest in a flight that is short for the turn, rad/s, and the time kept back for
    /// the landing, s.
    pub hurry: [f64; 2],
    pub spare: f64,
    /// A flip that comes out this much short of time is still tried, s.
    pub close: f64,
    /// How far they lean into one that there is no time for, rad.
    pub leans: f64,
    /// The push off the snow: how long before the lip it begins, s, and how hard the
    /// chest is thrown round and over against the skis, N·m.
    pub push_off: [f64; 3],
    /// Hardest the hidden torque speeds up a spin and a flip, and turns to a landing,
    /// rad/s², how firmly it follows, 1/s, and how softly it comes and goes, s.
    pub help: [f64; 5],
    /// The same for keeping a trick from tipping over sideways: 1/s and rad/s.
    pub level: [f64; 2],
    /// How far a whole spin and a whole flip tuck the skier up, 0 to 1, and how
    /// quickly that changes, 1/s.
    pub tuck: [f64; 3],
    /// In a full tuck: length of the legs, m, and bend of the chest and hips, rad.
    pub tucked: [f64; 3],
    /// How far the shoulders lead a spin, rad.
    pub lead: f64,
    /// How firmly the parts go round together, 1/s and rad/s² at most.
    pub together: [f64; 2],
    /// With the snow this near the skier turns to a landing whatever the stick does, s,
    /// for a spin and a flip, and at most for this share of the flight.
    pub near: [f64; 2],
    pub near_share: f64,
    /// Fastest that turns, rad/s.
    pub home: [f64; 2],
    /// Fastest a turn that went too far comes back, rad/s.
    pub back: f64,
    /// Where they would come round to in this time counts as where they are, s, and
    /// landing backwards as so much further away, rad.
    pub coast: f64,
    pub backward: f64,
    /// Help with the balance after the landing: for how long, s, how firmly it rights
    /// the skier, 1/s², and slows their tipping, 1/s, and at most, rad/s².
    pub caught: [f64; 4],
    /// Help to slide round to the front: 1/s, rad/s and at most rad/s².
    pub slide: [f64; 3],
    /// From here on a landing was sketchy: skis across the path, a body out of
    /// balance, rad, and turning left over, rad/s.
    pub sketchy: [f64; 3],
    /// It is over after this long without any of that, or at the latest after, s.
    pub settled: [f64; 2],
    /// How long after the landing the stick of the trick still steers nothing, s.
    pub mute: f64,
    /// Less than this is no trick, rad.
    pub nothing: f64,
}

impl Default for TrickTuning {
    fn default() -> Self {
        Self {
            push: [0.6, 0.35],
            both: 0.8,
            popped: 0.35,
            wound: 0.7,
            big: 1.0,
            ahead: 0.25,
            pace: [5.6, 6.2],
            from: 0.2,
            hurry: [6.5, 7.5],
            spare: 0.25,
            close: 0.15,
            leans: 0.35,
            push_off: [0.15, 260.0, 350.0],
            help: [16.0, 18.0, 24.0, 10.0, 0.04],
            level: [4.0, 2.5],
            tuck: [0.35, 0.9, 4.0],
            tucked: [0.58, 1.05, 0.35],
            lead: 0.45,
            together: [12.0, 90.0],
            near: [0.45, 0.6],
            near_share: 0.5,
            home: [7.0, 7.5],
            back: 1.5,
            coast: 0.2,
            backward: 1.0,
            caught: [0.5, 60.0, 10.0, 25.0],
            slide: [6.0, 6.0, 40.0],
            sketchy: [0.45, 0.45, 2.5],
            settled: [0.2, 1.0],
            mute: 0.35,
            nothing: 2.1,
        }
    }
}

/// What a trick needs to know about a flight. Whatever carries the skier through the
/// air can fill it in.
#[derive(Clone, Copy, Debug)]
pub struct Air {
    /// Seconds off the snow and to the landing.
    pub time: f64,
    pub left: f64,
    /// Up for a skier who does no trick.
    pub up: DVec3,
}

/// How a trick was landed, told from what happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Landed {
    Clean,
    Sketchy,
    Bail,
}

/// A trick that is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trick {
    /// Half turns to the right, and whole ones forward.
    pub spins: i8,
    pub flips: i8,
}

impl Trick {
    /// What skiers call it: "360", "double backflip", "frontflip 360".
    pub fn name(&self) -> String {
        let mut name = String::new();
        let mut add = |word: &str| {
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
        };
        let flip = if self.flips < 0 {
            "backflip"
        } else {
            "frontflip"
        };
        match self.flips.unsigned_abs() {
            0 => {}
            1 => add(flip),
            2 => add(&format!("double {flip}")),
            3 => add(&format!("triple {flip}")),
            n => add(&format!("{n} times {flip}")),
        }
        if self.spins != 0 {
            add(&format!("{}", 180 * u32::from(self.spins.unsigned_abs())));
        }
        name
    }
}

/// The trick under way, for drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrickSnap {
    pub on: bool,
    /// Turned so far to the right and forward, rad, and how fast, rad/s.
    pub turned: [f64; 2],
    pub rate: [f64; 2],
}

/// The whole skier as one body.
#[derive(Clone, Copy, Debug)]
struct Whole {
    middle: DVec3,
    velocity: DVec3,
    inertia: DMat3,
    /// How fast they go round, from their turning momentum, rad/s.
    spin: DVec3,
}

impl Whole {
    fn of(s: &Skier) -> Self {
        let (middle, velocity) = (s.com(), s.velocity());
        let mut inertia = DMat3::ZERO;
        let mut momentum = DVec3::ZERO;
        for b in s.bodies() {
            let arm = b.com() - middle;
            let q = DMat3::from_quat(b.pose.q);
            let own = q * DMat3::from_diagonal(b.inertia) * q.transpose();
            let square = DMat3::from_cols(arm * arm.x, arm * arm.y, arm * arm.z);
            inertia += own + (DMat3::IDENTITY * arm.length_squared() - square) * b.mass;
            momentum += own * b.spin + arm.cross(b.velocity - velocity) * b.mass;
        }
        Self {
            middle,
            velocity,
            inertia,
            spin: inertia.inverse() * momentum,
        }
    }

    /// How their turning changes by itself with nothing to push against, rad/s².
    fn free(&self) -> DVec3 {
        -(self.inertia.inverse() * self.spin.cross(self.inertia * self.spin))
    }
}

/// Torque on one body for a turn that gets faster by `more`, rad/s².
fn torque(b: &Body, more: DVec3) -> DVec3 {
    let q = b.pose.q;
    q * (b.inertia * (q.conjugate() * more))
}

/// A landing that is not over yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Down {
    trick: Trick,
    time: f64,
    /// Time without trouble, s, and whether there was any.
    calm: f64,
    rough: bool,
    /// Way round to the front.
    way: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tricks {
    /// The stick was let go since it was last pushed, sideways and ahead.
    ready: [bool; 2],
    /// It was pushed afresh in this flight.
    fresh: [bool; 2],
    /// In a crouch that began on the snow.
    crouch: bool,
    /// Time left in which a pop still counts, s.
    popped: f64,
    /// This flight began with a pop.
    meant: bool,
    /// A trick goes on, and these ways of it were asked for.
    on: bool,
    asked: [bool; 2],
    /// Turned to the right of the way they fly and forward, rad, and how fast.
    angle: [f64; 2],
    rate: [f64; 2],
    /// Where the landing is.
    aim: [Option<f64>; 2],
    /// Time left in which the stick steers nothing, s.
    mute: [f64; 2],
    /// Throwing the body round and over against the snow, -1 to 1.
    throw: [f64; 2],
    /// How far they are tucked up, 0 to 1.
    tuck: f64,
    /// The way they fly.
    way: DVec3,
    /// Up of the skier as they are turned.
    up: DVec3,
    /// How the whole skier turns, rad/s, how that changes, and the share of the hidden
    /// torque in it, rad/s².
    spin: DVec3,
    more: DVec3,
    help: DVec3,
    /// Time since the bodies were last in a trick, up to a little, s.
    settling: f64,
    down: Option<Down>,
    /// Landed backwards and sliding round, rad/s to the right, and how much so, 0 to 1.
    round: Option<(f64, f64)>,
    /// What just ended, for one tick.
    pub over: Option<(Trick, Landed)>,
}

impl Tricks {
    /// The stick turns the trick and leaves the balance alone, or a skier who pulls it
    /// for a backflip would land sitting back.
    pub(super) fn quiet(&self, input: &InputFrame) -> InputFrame {
        let mut quiet = *input;
        if self.mute[0] > 0.0 {
            quiet.steer = 0;
        }
        if self.mute[1] > 0.0 {
            quiet.stance = 0;
        }
        quiet
    }

    pub fn snap(&self) -> TrickSnap {
        if !self.on {
            let mut x = TrickSnap::default(); x.rate = self.throw; x.turned=[-self.spin.y,self.spin.x]; return x; // DBG
        }
        TrickSnap {
            on: true,
            turned: self.angle,
            rate: self.rate,
        }
    }

    /// Up for the balance of the body while a trick goes on.
    pub(super) fn up(&self) -> Option<DVec3> {
        self.on.then_some(self.up)
    }

    /// Share of the weight across the ski base. Upside down there is none, and
    /// nothing on the snow would work out.
    pub(super) fn upright(&self, n: DVec3) -> f64 {
        if self.on { 1.0 } else { n.y }
    }

    /// Turning of the whole skier, rad/s, and to the right about their own axis.
    pub(super) fn spin(&self) -> Option<(DVec3, f64)> {
        (self.on).then(|| (self.spin, -self.spin.dot(self.up)))
    }

    /// The up of the balance jumps at the end of a trick. That is no bend of the snow.
    pub(super) fn settling(&self) -> bool {
        self.settling > 0.0
    }

    /// How far the shoulders are ahead of the skis, rad to the right.
    pub(super) fn lead(&self, t: &TrickTuning) -> f64 {
        let rate = if self.on {
            self.rate[0] / t.pace[0]
        } else {
            self.throw[0]
        };
        t.lead * clamp(rate, -1.0, 1.0)
    }

    /// How hard the chest is thrown round to the right and over forward against the
    /// snow, -1 to 1.
    pub(super) fn throws(&self) -> [f64; 2] {
        self.throw
    }

    /// How fast to slide round after a landing backwards, rad/s to the right, and how
    /// much that is all the skier does, 0 to 1.
    pub(super) fn round(&self) -> (f64, f64) {
        self.round.unwrap_or_default()
    }

    pub(super) fn tuck(&self) -> f64 {
        self.tuck
    }

    /// A fall ends whatever was going on.
    pub fn cut(&self, t: &TrickTuning) -> Option<Trick> {
        if self.on {
            let far = fmax(fabs(self.angle[0]), fabs(self.angle[1])) > 1.0;
            return far.then(|| named(t, self.angle));
        }
        let down = self.down.map(|down| down.trick);
        down.filter(|trick| *trick != Trick::default())
    }

    pub(super) fn step(&mut self, s: &Skier, input: &InputFrame, terrain: &dyn Terrain, dt: f64) {
        let t = &s.tune.tricks;
        self.over = None;
        self.settling = fmax(self.settling - dt, 0.0);
        let stick = [input.steer(), input.stance()];
        let touching = s.skis.iter().any(|k| k.report.load > 20.0) || s.grind.touching();
        let air = (s.control.air()).filter(|_| !s.ride.on() && !touching);
        let down = -input.body() > s.tune.pop.stick[0];
        self.popped = fmax(self.popped - dt, 0.0);
        if s.control.pop.begun() {
            self.popped = t.wound;
        }
        self.crouch = down && (self.crouch || air.is_none());
        let mut over = [false; 2];
        for i in 0..2 {
            let (own, other) = (fabs(stick[i]), fabs(stick[1 - i]));
            over[i] = own > t.push[0] && own > t.both * other;
            if own < t.push[1] {
                self.ready[i] = true;
                self.mute[i] = 0.0;
            } else if over[i] && self.ready[i] {
                self.ready[i] = false;
                self.fresh[i] = air.is_some();
            }
            self.fresh[i] &= air.is_some();
            self.mute[i] = fmax(self.mute[i] - dt, 0.0);
        }
        // By a rail the stick says what to do there.
        let free = s.grind.mode == Mode::Free;
        let Some(air) = air else {
            self.meant = false;
            if s.grind.touching() {
                self.mute = [0.0; 2];
            }
            if self.on {
                self.touch(t);
            }
            self.tuck = fmax(self.tuck - t.tuck[2] * 2.0 * dt, 0.0);
            self.push_off(s, stick, over, free, terrain, dt);
            self.settle(s, dt);
            return;
        };
        self.throw = [0.0; 2];
        if !free {
            self.mute = [0.0; 2];
        }
        let early = air.time < t.popped;
        self.meant |= early && self.popped > 0.0;
        for i in 0..2 {
            // Nobody steers with the stick back or forward, so for a flip a crouch
            // taken over the lip is enough.
            let meant = self.meant || i == 1 && self.crouch;
            // Off a cliff there is time for it, and nothing else to do with the stick.
            // Forward may just be the way they stood.
            let big = air.time + air.left > t.big && (i == 0 || stick[1] < 0.0);
            let start = over[i] && (self.fresh[i] || (meant || big) && early);
            if free && start && air.left > t.ahead {
                if !self.on {
                    self.begin(s, air.up);
                }
                self.asked[i] = true;
            }
        }
        if !self.on {
            self.more = DVec3::ZERO;
            return;
        }
        for i in 0..2 {
            if free && self.asked[i] && fabs(stick[i]) > t.push[1] {
                self.mute[i] = t.mute;
            }
        }
        self.turn(s, &air, stick, dt);
    }

    fn begin(&mut self, s: &Skier, up: DVec3) {
        if let Some(down) = self.down.take() {
            self.over = (down.trick != Trick::default()).then_some((down.trick, Landed::Sketchy));
        }
        self.on = true;
        self.asked = [false; 2];
        self.aim = [None; 2];
        self.angle = [0.0; 2];
        self.help = DVec3::ZERO;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        self.way = s.velocity().reject_from(up).normalize_or(skis);
    }

    /// Reads how the bodies are turned, and works out how that is to go on.
    fn turn(&mut self, s: &Skier, air: &Air, stick: [f64; 2], dt: f64) {
        let t = &s.tune.tricks;
        let whole = Whole::of(s);
        self.way = s.velocity().reject_from(air.up).normalize_or(self.way);
        let base = look_rotation(self.way, air.up);
        let q = attitude(s, air.up, self.way);
        self.up = q * DVec3::Y;
        self.spin = whole.spin;
        // Over about the side axis of the way they fly, tipped to the side, and round
        // their own long axis.
        let up = base.conjugate() * self.up;
        let tipped = asin(clamp(-up.x, -1.0, 1.0));
        let flip = atan2(up.z, up.y);
        let level = DQuat::from_rotation_x(flip);
        let ahead = level.conjugate() * (base.conjugate() * (q * DVec3::Z));
        let spin = atan2(-(ahead.x * cos(tipped) + ahead.y * sin(tipped)), ahead.z);
        for (angle, now) in self.angle.iter_mut().zip([spin, flip]) {
            let by = now - *angle;
            *angle += by - TAU * libm::round(by / TAU);
        }
        let axes = [-self.up, base * DVec3::X, base * (level * DVec3::Z)];
        self.rate = [0, 1].map(|i| whole.spin.dot(axes[i]));
        let tipping = whole.spin.dot(axes[2]);

        let long = air.time + air.left;
        let [gather, over, home, firm, soft] = t.help;
        let mut tuck: f64 = 0.0;
        let mut want = [0.0; 2];
        let mut most = [gather, over];
        for i in 0..2 {
            let near = air.left < fmin(t.near[i], t.near_share * long);
            let share = fmax(fabs(stick[i]) - t.from, 0.0) / (1.0 - t.from);
            let way = stick[i].signum();
            let step = [PI, TAU][i];
            let next = way * step * libm::ceil(way * self.angle[i] / step + 0.05);
            let first = fabs(self.angle[i]) < 0.5 * step;
            // Spins land backwards as well. A flip has to come all the way round.
            let spare = air.left + if first { t.close } else { -t.spare };
            let no_time = i == 1 && takes(t, i, next - self.angle[i], self.rate[i]) > spare;
            if self.asked[i] && share > 0.0 && !near && (first || !no_time) {
                self.aim[i] = None;
                let to_go = fabs(next - self.angle[i]);
                // A short flight takes a quicker turn. One that would not come round
                // even so is no more than a lean, and back.
                let hurry = to_go / fmax(air.left - t.spare, 0.1);
                if no_time {
                    let to = way * t.leans;
                    want[i] = clamp(4.0 * (to - self.angle[i]), -2.0, 2.0);
                    continue;
                }
                let hurry = if i == 1 { hurry } else { 0.0 };
                want[i] = way * share * clamp(hurry, t.pace[i], t.hurry[i]);
                // Against the turn it opens up.
                if want[i] * self.rate[i] >= 0.0 {
                    tuck = fmax(tuck, share * t.tuck[i]);
                }
            } else {
                let best = || choose(t, i, self.angle[i], self.rate[i], air.left);
                let aim = self.aim[i].unwrap_or_else(best);
                self.aim[i] = Some(aim);
                most[i] = home;
                let to_go = aim - self.angle[i];
                // As fast as can still be stopped in time.
                let quick = fmin(6.0 * fabs(to_go), sqrt(1.2 * home * fabs(to_go)));
                let back = to_go * self.rate[i] < 0.0 || fabs(self.rate[i]) < t.back;
                want[i] = to_go.signum() * fmin(quick, if back { t.back } else { t.home[i] });
                // Too slow to get there: stay tucked a little longer.
                let late = fabs(to_go) - fabs(self.rate[i]) * air.left;
                tuck = fmax(tuck, t.tuck[i] * smoothstep(0.3, 1.2, late));
            }
        }
        self.tuck += clamp(tuck - self.tuck, -t.tuck[2] * dt, t.tuck[2] * dt);

        let free = whole.free();
        // The long axis goes over with a flip, and a spin about it with that.
        let along = -self.up.cross(self.spin) * self.rate[0];
        let miss = |to: f64, now: f64, i: usize| (to - now) * firm + (along - free).dot(axes[i]);
        let upright = clamp(-t.level[0] * tipped, -t.level[1], t.level[1]);
        let help = axes[0] * clamp(miss(want[0], self.rate[0], 0), -most[0], most[0])
            + axes[1] * clamp(miss(want[1], self.rate[1], 1), -most[1], most[1])
            + axes[2] * clamp(miss(upright, tipping, 2), -home, home);
        self.help += (help - self.help) * (1.0 - exp(-dt / soft));
        self.more = free + self.help;
    }

    /// Just before the lip the legs and shoulders begin the turn against the snow.
    fn push_off(
        &mut self,
        s: &Skier,
        stick: [f64; 2],
        over: [bool; 2],
        free: bool,
        terrain: &dyn Terrain,
        dt: f64,
    ) {
        let t = &s.tune.tricks;
        let meant = [self.popped > 0.0; 2];
        let may = free && !s.ride.on() && (0..2).any(|i| over[i] && meant[i]);
        self.spin = Whole::of(s).spin; // DBG
        let now = may && lip_within(s, terrain, t.push_off[0]);
        for i in 0..2 {
            let to = if now && over[i] && meant[i] {
                stick[i]
            } else {
                0.0
            };
            self.throw[i] += clamp(to - self.throw[i], -20.0 * dt, 20.0 * dt);
        }
    }

    fn touch(&mut self, t: &TrickTuning) {
        self.on = false;
        self.settling = 0.15;
        self.down = Some(Down {
            trick: named(t, self.angle),
            way: self.rate[0].signum(),
            ..Down::default()
        });
    }

    /// Watches how the landing goes, and helps a little.
    fn settle(&mut self, s: &Skier, dt: f64) {
        self.more = DVec3::ZERO;
        self.round = None;
        let Some(mut down) = self.down else {
            return;
        };
        let t = &s.tune.tricks;
        down.time += dt;
        let whole = Whole::of(s);
        self.spin = whole.spin;
        let n = s.control.sense.normal;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let way = whole.velocity.reject_from(n).normalize_or(skis);
        let skis = skis.reject_from(n);
        let skew = atan2(skis.cross(way).dot(n), skis.dot(way));
        let up = attitude(s, n, way) * DVec3::Y;
        let tilt = acos(clamp(up.dot(n), -1.0, 1.0));
        let round = whole.spin.dot(n);
        let rough = fabs(skew) > t.sketchy[0]
            || tilt > t.sketchy[1]
            || fabs(round) > t.sketchy[2] && down.time > 0.1;
        down.rough |= rough;
        down.calm = if rough { 0.0 } else { down.calm + dt };

        let left = 1.0 - smoothstep(0.6 * t.caught[0], t.caught[0], down.time);
        let tipping = whole.spin - n * round;
        let right = up.cross(n) * t.caught[1] - tipping * t.caught[2];
        self.more = right.clamp_length_max(t.caught[3]) * left;
        if fabs(skew) > 0.3 {
            // On round the way they came, not back.
            let [quick, fastest, most] = t.slide;
            let to_go = if fabs(skew) > 2.0 && skew * down.way > 0.0 {
                TAU - fabs(skew)
            } else {
                fabs(skew)
            };
            let way = if fabs(skew) > 2.0 {
                down.way
            } else {
                -skew.signum()
            };
            let want = -way * fmin(quick * to_go, fastest);
            let backward = smoothstep(1.2, 1.8, fabs(skew));
            self.round = (backward > 0.0).then_some((-want, backward));
            self.more += n * clamp((want - round) * 12.0, -most, most);
        }
        self.down = Some(down);
        if down.calm > t.settled[0] || down.time > t.settled[1] {
            self.down = None;
            let landed = if down.rough {
                Landed::Sketchy
            } else {
                Landed::Clean
            };
            self.over = (down.trick != Trick::default()).then_some((down.trick, landed));
        }
    }

    /// Force and torque on each body, N and N·m, upper body, pelvis and feet.
    /// `given` is the torque that the rest of the hidden hand puts on the skier.
    ///
    /// The parts go round together, which only passes momentum between them. What is
    /// left over of that is taken off again, so that the skier as a whole gets the
    /// torque of `help` and nothing more.
    pub(super) fn turns(&self, s: &Skier, given: DVec3) -> [(DVec3, DVec3); 4] {
        let mut out = [(DVec3::ZERO, DVec3::ZERO); 4];
        if self.more == DVec3::ZERO && !self.on {
            return out;
        }
        let whole = Whole::of(s);
        let bodies = s.bodies();
        let arms = bodies.map(|b| b.com() - whole.middle);
        for i in 0..4 {
            out[i] = (
                self.more.cross(arms[i]) * bodies[i].mass,
                torque(bodies[i], self.more),
            );
        }
        if !self.on {
            return out;
        }
        let round = whole.spin;
        let rest = (whole.middle, whole.velocity);
        for i in 0..4 {
            let (force, _) = carry(bodies[i], round, rest, s.tune.tricks.together, 1.0);
            out[i].0 += force + round.cross(round.cross(arms[i])) * bodies[i].mass;
        }
        let force: DVec3 = out.iter().map(|o| o.0).sum();
        let turn: DVec3 = (0..4).map(|i| arms[i].cross(out[i].0) + out[i].1).sum();
        let push = force / s.mass();
        let extra = whole.inertia.inverse() * (whole.inertia * self.help - turn - given);
        for i in 0..4 {
            out[i].0 += (extra.cross(arms[i]) - push) * bodies[i].mass;
            out[i].1 += torque(bodies[i], extra);
        }
        out
    }
}

/// The ground falls away from under the skier within this time, s.
fn lip_within(s: &Skier, terrain: &dyn Terrain, time: f64) -> bool {
    let p = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
    let v = s.velocity();
    let gap = |t: f64| {
        let at = p + v * t - DVec3::Y * (0.5 * G * t * t);
        at.y - terrain.height(at.x, at.z)
    };
    // A bend of the slope opens up slowly, and a lip at once.
    gap(time + 0.12) > 0.35 && gap(time) > 0.03
}

/// What a turn this far is called.
fn named(t: &TrickTuning, angle: [f64; 2]) -> Trick {
    let small = fabs(angle[0]) < t.nothing;
    Trick {
        spins: if small {
            0
        } else {
            libm::round(angle[0] / PI) as i8
        },
        flips: libm::round(angle[1] / TAU) as i8,
    }
}

/// The best landing for a turn that is this far and this fast, `left` seconds before
/// the snow: any whole flip, and for a spin also a half.
fn choose(t: &TrickTuning, i: usize, angle: f64, rate: f64, left: f64) -> f64 {
    let step = [PI, TAU][i];
    let from = angle + rate * t.coast;
    let first = libm::floor(from / step);
    let cost = |n: f64| {
        let backward = i == 0 && n as i64 % 2 != 0;
        let late = takes(t, i, n * step - angle, rate) - left;
        fabs(n * step - from) + 20.0 * fmax(late, 0.0) + if backward { t.backward } else { 0.0 }
    };
    let best = [first - 1.0, first + 1.0, first + 2.0]
        .into_iter()
        .fold(first, |a, b| if cost(b) < cost(a) { b } else { a });
    best * step
}

/// How long it takes to turn this much further and stop there, s.
fn takes(t: &TrickTuning, i: usize, far: f64, rate: f64) -> f64 {
    let rate = rate * far.signum();
    let far = fabs(far);
    let [up, down] = [t.help[i], t.help[2]];
    // Up to some pace and down again.
    let top = sqrt(fmax((far + rate * rate / (2.0 * up)) * 2.0 * up * down / (up + down), 0.0));
    let top = clamp(top, fabs(rate), fmax(t.hurry[i], fabs(rate)));
    let ends = (top * top - rate * rate) / (2.0 * up) + top * top / (2.0 * down);
    (top - rate) / up + top / down + fmax(far - ends, 0.0) / top.max(1.0)
}
