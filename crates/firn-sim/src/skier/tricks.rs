//! Spins and flips.
//!
//! The skier flies and lands as in any jump. The turning of a trick lies on top of
//! that: [`Tricks::shown`] turns the bodies in the snapshot about their middle, and
//! those of a fall. So a trick never changes the path, and a landing fails only for how
//! far off it was.
//!
//! The left stick turns while it is held, faster the further it is over, and brakes or
//! turns back the other way. Let go, or with the snow close, the skier eases to the
//! nearest good landing. The left stick also steers, and players hold it over nearly
//! always, so it starts a trick only after a pop or with a fresh push in the air.

use alloc::format;
use alloc::string::String;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::Skier;
use crate::grind::Mode;
use crate::input::InputFrame;
use crate::math::{PI, Pose, TAU, clamp, fabs, fmax, fmin, lerp, look_rotation, smoothstep};
use crate::ski::Body;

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
    /// How long before the lip a crouch let go still counts as that pop, s.
    pub wound: f64,
    /// In a flight this long, s, a stick to a side or back that was over already starts
    /// one as well, without a pop.
    pub big: f64,
    /// Time to the snow below which nothing starts, s.
    pub ahead: f64,
    /// How fast the whole stick turns a spin and a flip, rad/s, where the stick begins
    /// to turn, and how quickly that starts and stops, rad/s².
    pub pace: [f64; 2],
    pub from: f64,
    pub gather: f64,
    pub brake: f64,
    /// With the snow this near the skier turns to a landing whatever the stick does, s,
    /// for a spin and a flip, and at most for this share of the flight.
    pub near: [f64; 2],
    pub near_share: f64,
    /// Fastest that turns, rad/s, and how quickly it gets going, rad/s².
    pub help: [f64; 2],
    pub firm: f64,
    /// Where they would come round to in this time counts as where they are, s, and
    /// landing backwards as so much further away, rad.
    pub coast: f64,
    pub backward: f64,
    /// Off a good landing in a spin or a flip: up to here it is clean, and from here on
    /// a fall, rad.
    pub off: [f64; 2],
    /// Sliding round to the front after the landing, 1/s and rad/s.
    pub round: [f64; 2],
    /// How long after the landing the stick of the trick still steers nothing, s.
    pub mute: f64,
    /// What a landing that is only just held costs, m/s², and for how long, s.
    pub scrub: [f64; 2],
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
            gather: 22.0,
            brake: 26.0,
            near: [0.45, 0.6],
            near_share: 0.5,
            help: [7.5, 8.5],
            firm: 40.0,
            coast: 0.2,
            backward: 1.0,
            off: [0.45, 1.15],
            round: [7.0, 8.0],
            mute: 0.35,
            scrub: [4.0, 0.6],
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
}

/// How a trick was landed.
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

/// A turn of the whole skier about a point.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    about: DVec3,
    turn: DQuat,
    /// Velocity of the point, m/s, and turning about it, rad/s.
    velocity: DVec3,
    spin: DVec3,
}

impl Shown {
    pub fn pose(&self, pose: Pose) -> Pose {
        let p = self.about + self.turn * (pose.p - self.about);
        Pose::new(p, self.turn * pose.q)
    }

    pub fn body(&self, body: &Body) -> Body {
        let mut to = *body;
        to.pose = self.pose(body.pose);
        let round = self.spin.cross(to.com() - self.about);
        to.velocity = self.velocity + self.turn * (body.velocity - self.velocity) + round;
        to.spin = self.turn * body.spin + self.spin;
        to
    }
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
    /// Time left in which letting go of it still counts, s.
    popped: f64,
    /// This flight began with a pop.
    meant: bool,
    /// A trick goes on, and these ways of it were asked for.
    on: bool,
    asked: [bool; 2],
    /// Turned to the right and forward from the skier who flies, rad, and how fast.
    angle: [f64; 2],
    rate: [f64; 2],
    /// Where the landing is.
    aim: [Option<f64>; 2],
    /// Time left in which the stick steers nothing, s.
    mute: [f64; 2],
    /// Time left of slowing down after a landing that was only just held, s.
    scrub: f64,
    /// What just ended, for one tick.
    pub over: Option<(Trick, Landed)>,
}

impl Tricks {
    /// Slows a skier who only just held a landing, m/s².
    pub(super) fn slows(&self, t: &TrickTuning, v: DVec3) -> DVec3 {
        let hard = t.scrub[0] * clamp(self.scrub / t.scrub[1], 0.0, 1.0);
        -v.normalize_or_zero() * (hard * smoothstep(3.0, 8.0, v.length()))
    }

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
            return TrickSnap::default();
        }
        TrickSnap {
            on: true,
            turned: self.angle,
            rate: self.rate,
        }
    }

    /// How the skier is turned from the one who flies, if at all.
    pub fn shown(&self, s: &Skier) -> Option<Shown> {
        let [spin, flip] = self.angle;
        if fmax(fabs(spin), fabs(flip)) < 1.0e-4 {
            return None;
        }
        let up = s.control.sense.normal;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let velocity = s.velocity();
        let way = velocity.reject_from(up);
        let way = if way.length() > 1.0 { way } else { skis };
        let base = look_rotation(way.reject_from(up).normalize_or(DVec3::Z), up);
        let over = base * DQuat::from_rotation_x(flip);
        let turn = over * DQuat::from_rotation_y(-spin) * base.conjugate();
        // About the middle. The last bit of a flip goes about the feet, or it would
        // press the skis into the snow.
        let low = smoothstep(1.2, 0.5, fabs(flip));
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        Some(Shown {
            about: s.com().lerp(feet, low),
            turn,
            velocity,
            spin: base * DVec3::X * self.rate[1] - over * DVec3::Y * self.rate[0],
        })
    }

    pub(super) fn step(&mut self, s: &Skier, input: &InputFrame, dt: f64) {
        let t = &s.tune.tricks;
        self.over = None;
        self.scrub = fmax(self.scrub - dt, 0.0);
        let stick = [input.steer(), input.stance()];
        let touching = s.skis.iter().any(|k| k.report.load > 20.0) || s.grind.touching();
        let air = (s.control.air()).filter(|_| !s.ride.on() && !touching);
        // A crouch let go. On the way out of it the pop throws the skier up.
        let down = -input.body() > s.tune.pop.stick[0];
        self.popped = fmax(self.popped - dt, 0.0);
        if self.crouch && !down {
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
        let Some(air) = air else {
            self.meant = false;
            if s.grind.touching() {
                self.mute = [0.0; 2];
            }
            if self.on {
                self.land(t);
            }
            self.slide(t, dt);
            return;
        };
        // By a rail the stick says what to do there.
        let free = s.grind.mode == Mode::Free;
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
                self.asked[i] = true;
                self.on = true;
            }
        }
        if !self.on {
            self.slide(t, dt);
            return;
        }
        let whole = air.time + air.left;
        for i in 0..2 {
            let near = air.left < fmin(t.near[i], t.near_share * whole);
            let share = fmax(fabs(stick[i]) - t.from, 0.0) / (1.0 - t.from);
            let (to, most) = if self.asked[i] && share > 0.0 && !near {
                self.aim[i] = None;
                let to = stick[i].signum() * share * t.pace[i];
                // Against the turn it brakes.
                let brakes = to * self.rate[i] < 0.0;
                (to, if brakes { t.brake } else { t.gather })
            } else {
                let best = || choose(t, i, self.angle[i], self.rate[i], air.left);
                let aim = self.aim[i].unwrap_or_else(best);
                self.aim[i] = Some(aim);
                let quick = fmax(4.0, 3.0 / fmax(air.left, 0.12));
                let to = clamp((aim - self.angle[i]) * quick, -t.help[i], t.help[i]);
                (to, t.firm)
            };
            self.rate[i] += clamp(to - self.rate[i], -most * dt, most * dt);
            self.angle[i] += self.rate[i] * dt;
            if free && self.asked[i] && fabs(stick[i]) > t.push[1] {
                self.mute[i] = t.mute;
            }
        }
    }

    fn land(&mut self, t: &TrickTuning) {
        let halves = libm::round(self.angle[0] / PI);
        let flips = libm::round(self.angle[1] / TAU);
        let off = fmax(
            fabs(self.angle[0] - halves * PI),
            fabs(self.angle[1] - flips * TAU),
        );
        let backward = halves as i64 % 2 != 0;
        let small = fabs(self.angle[0]) < t.nothing;
        let trick = Trick {
            spins: if small { 0 } else { halves as i8 },
            flips: flips as i8,
        };
        let [clean, fall] = t.off;
        let landed = if off > fall {
            Landed::Bail
        } else if off > clean || backward {
            self.scrub = t.scrub[1] * lerp(0.6, 1.0, off / fall);
            Landed::Sketchy
        } else {
            Landed::Clean
        };
        if trick != Trick::default() || landed == Landed::Bail {
            self.over = Some((trick, landed));
        }
        // What is left of a half turn goes on round the way it came.
        let turns = self.angle[0] / TAU;
        let whole = if backward {
            turns.signum() * libm::ceil(fabs(turns))
        } else {
            libm::round(turns)
        };
        self.angle = [self.angle[0] - whole * TAU, self.angle[1] - flips * TAU];
        self.on = false;
        self.asked = [false; 2];
        self.aim = [None; 2];
    }

    /// On the snow what is left of a turn slides away.
    fn slide(&mut self, t: &TrickTuning, dt: f64) {
        for i in 0..2 {
            if self.angle[i] == 0.0 && self.rate[i] == 0.0 {
                continue;
            }
            let to = clamp(-self.angle[i] * t.round[0], -t.round[1], t.round[1]);
            let most = 2.0 * t.firm * dt;
            self.rate[i] += clamp(to - self.rate[i], -most, most);
            self.angle[i] += self.rate[i] * dt;
            if fabs(self.angle[i]) < 1.0e-3 && fabs(self.rate[i]) < 0.02 {
                (self.angle[i], self.rate[i]) = (0.0, 0.0);
            }
        }
    }
}

/// The best landing for a turn that is this far and this fast, `left` seconds before
/// the snow: any whole flip, and for a spin also a half.
fn choose(t: &TrickTuning, i: usize, angle: f64, rate: f64, left: f64) -> f64 {
    let step = [PI, TAU][i];
    let from = angle + rate * t.coast;
    let reach = 0.8 * t.help[i] * left;
    let first = libm::floor(from / step);
    let cost = |n: f64| {
        let backward = i == 0 && n as i64 % 2 != 0;
        let far = fmax(fabs(n * step - angle) - reach, 0.0);
        fabs(n * step - from) + 3.0 * far + if backward { t.backward } else { 0.0 }
    };
    let best = [first - 1.0, first + 1.0, first + 2.0]
        .into_iter()
        .fold(first, |a, b| if cost(b) < cost(a) { b } else { a });
    best * step
}
