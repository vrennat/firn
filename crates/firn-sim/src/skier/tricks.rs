//! Spins and flips.
//!
//! The left stick already steers, and players hold it over most of the time, also
//! over every little roll. So it only starts a trick when the player means one:
//! after a pop or while holding a grab, when the stick is pushed over afresh, and
//! with enough time left before the snow. Anything else is an ordinary jump.
//!
//! The hidden hand turns the skier, never their path. Holding the stick turns on.
//! Letting go opens the body: it finishes a turn that is nearly round, and else
//! turns on slowly. Nothing stops a skier who holds on for too long.

use alloc::format;
use alloc::string::String;

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::Skier;
use super::air::{attitude, carry, turned};
use crate::input::InputFrame;
use crate::math::{TAU, acos, atan2, clamp, fabs, fmax, fmin, lerp, look_rotation, smoothstep};
use crate::ski::Body;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrickTuning {
    /// The stick is pushed over past the first and let go inside the second.
    pub push: [f64; 2],
    /// A stick that goes both ways at once does two things if the smaller way is at
    /// least this share of the other.
    pub both: f64,
    /// A push this long before the lip still counts, s: thumbs are early.
    pub early: f64,
    /// So does a pop this long before it, s.
    pub popped: f64,
    /// Time to the snow a spin and a flip need to begin, s.
    pub least: [f64; 2],
    /// How fast a spin and a flip turn, rad/s: usually, and at most when there is
    /// little time. Held on, they speed up by the last, as a share.
    pub spin: [f64; 2],
    pub flip: [f64; 2],
    pub gather: f64,
    /// Time the first turn leaves for the landing, s.
    pub spare: f64,
    /// How quickly a turn starts and stops, rad/s².
    pub wind: [f64; 2],
    /// Turning with the stick let go, rad/s.
    pub open: f64,
    /// A turn is finished by the hand when it is this short of round, or past it, rad,
    /// and how firmly, 1/s. Further past than that, up to `past` for a spin and a flip,
    /// it is turned back at `back`, rad/s, and never lands clean.
    pub finish: [f64; 2],
    pub past: [f64; 2],
    pub back: f64,
    pub settle: f64,
    /// How firmly the body follows, 1/s and 1/s, and the hardest it is turned, rad/s².
    pub follow: [f64; 3],
    /// How far the shoulders lead the skis at full speed, rad.
    pub lead: f64,
    /// Skis off the path, body off upright and turning still going on at the touch:
    /// up to here it is clean, and from here on a fall, rad and rad/s.
    pub skew: [f64; 2],
    pub tilt: [f64; 2],
    pub still: [f64; 2],
    /// What a landing that is only just held costs, m/s², and for how long, s.
    pub scrub: [f64; 2],
    /// Less turning than this is no trick, rad.
    pub nothing: f64,
}

impl Default for TrickTuning {
    fn default() -> Self {
        Self {
            push: [0.6, 0.35],
            both: 0.8,
            early: 0.35,
            popped: 0.35,
            least: [0.75, 0.85],
            spin: [7.4, 10.5],
            flip: [6.6, 9.5],
            gather: 0.2,
            spare: 0.25,
            wind: [55.0, 60.0],
            open: 1.5,
            finish: [1.9, 0.75],
            past: [2.1, 1.4],
            back: 4.5,
            settle: 6.0,
            follow: [12.0, 24.0, 90.0],
            lead: 0.45,
            skew: [0.38, 1.1],
            tilt: [0.32, 0.85],
            still: [2.5, 6.0],
            scrub: [4.5, 0.6],
            nothing: 0.8,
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
    /// Up for a skier who does no trick: plumb at first, then square to the landing.
    pub up: DVec3,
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
    /// Whole turns to the right, and forward.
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
            add(&format!("{}", 360 * u32::from(self.spins.unsigned_abs())));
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Turning {
    /// The way the skier travels.
    way: DVec3,
    /// Up without the trick.
    up: DVec3,
    /// Turned to the right of the way, and forward, rad, and how fast.
    angle: [f64; 2],
    rate: [f64; 2],
    /// How fast each way goes with the stick held, or 0 before it was asked for.
    pace: [f64; 2],
    /// Where it started.
    from: f64,
    time: f64,
    /// Let go too late, and turned back.
    swung: [bool; 2],
    /// Turning of the whole skier, rad/s, the attitude it is on the way to, and what
    /// brings the middle of the body back over the feet, rad/s.
    spin: DVec3,
    to: DQuat,
    back: DVec3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tricks {
    /// The stick was let go since it was last pushed, sideways and ahead.
    ready: [bool; 2],
    /// Time left in which a push still counts, s.
    pushed: [f64; 2],
    /// The same for a pop.
    popped: f64,
    /// This flight began with a pop.
    meant: bool,
    turning: Option<Turning>,
    /// Slowing down after a landing that was only just held, and time left of it, s.
    scrub: f64,
    /// Time since a trick ended, up to a little, s.
    settling: f64,
    /// What just ended, for one tick.
    pub over: Option<(Trick, Landed)>,
}

impl Tricks {
    /// Up for the balance of the body while a trick goes on.
    pub(super) fn up(&self) -> Option<DVec3> {
        self.turning.map(|t| t.to * DVec3::Y)
    }

    /// Share of the weight across the ski base. Upside down there is none, and
    /// nothing on the snow would work out.
    pub(super) fn upright(&self, n: DVec3) -> f64 {
        if self.turning.is_some() { 1.0 } else { n.y }
    }

    /// Turning of the whole skier, rad/s, and to the right about their own axis.
    pub(super) fn spin(&self) -> Option<(DVec3, f64)> {
        self.turning.map(|t| (t.spin, t.rate[0]))
    }

    /// How far the shoulders are ahead of the skis, rad to the right.
    pub(super) fn lead(&self, t: &TrickTuning) -> Option<f64> {
        self.turning
            .map(|now| t.lead * clamp(now.rate[0] / t.spin[0], -1.0, 1.0))
    }

    /// The up of the balance jumps at the end of a trick. That is no bend of the snow.
    pub(super) fn settling(&self) -> bool {
        self.turning.is_some() || self.settling > 0.0
    }

    /// Slows a skier who only just held a landing, m/s².
    pub(super) fn slows(&self, t: &TrickTuning, v: DVec3) -> DVec3 {
        let hard = t.scrub[0] * clamp(self.scrub / t.scrub[1], 0.0, 1.0);
        -v.normalize_or_zero() * (hard * smoothstep(3.0, 8.0, v.length()))
    }

    pub fn snap(&self) -> TrickSnap {
        self.turning.map_or_else(TrickSnap::default, |t| TrickSnap {
            on: true,
            turned: [t.angle[0] - t.from, t.angle[1]],
            rate: t.rate,
        })
    }

    pub(super) fn step(&mut self, s: &Skier, input: &InputFrame, dt: f64) {
        let t = &s.tune.tricks;
        self.over = None;
        self.scrub = fmax(self.scrub - dt, 0.0);
        self.settling = fmax(self.settling - dt, 0.0);
        let stick = [input.steer(), input.stance()];
        let air = s.control.air();
        if s.control.pop.begun() {
            self.popped = t.popped;
        } else {
            self.popped = fmax(self.popped - dt, 0.0);
        }
        for i in 0..2 {
            let (own, other) = (fabs(stick[i]), fabs(stick[1 - i]));
            if own < t.push[1] {
                self.ready[i] = true;
                self.pushed[i] = fmin(self.pushed[i], t.early);
            } else if own > t.push[0] && own > t.both * other && self.ready[i] {
                self.ready[i] = false;
                self.pushed[i] = t.early;
            }
            self.pushed[i] = fmax(self.pushed[i] - dt, 0.0);
        }
        let touching = s.skis.iter().any(|k| k.report.load > 20.0) || s.grind.touching();
        let Some(air) = air.filter(|_| !s.ride.on()) else {
            self.meant = false;
            if touching && let Some(turning) = self.turning.take() {
                self.land(t, s, &turning);
            } else if s.ride.on() {
                self.turning = None;
            }
            return;
        };
        if self.turning.is_some() && touching {
            let turning = self.turning.take().unwrap_or_default();
            self.land(t, s, &turning);
            return;
        }
        // Off the lip with a pop, or with one right after it.
        self.meant |= air.time < t.popped && self.popped > 0.0;
        for i in 0..2 {
            let fresh = self.pushed[i] > 0.0 && !self.ready[i];
            let on = self.turning.is_some_and(|now| now.pace[i] > 0.0);
            if !fresh || on || !self.meant || touching || air.left < t.least[i] {
                continue;
            }
            self.pushed[i] = 0.0;
            let now = self.turning.get_or_insert_with(|| Turning::begin(s, &air));
            let [usual, most] = [t.spin, t.flip][i];
            now.pace[i] = clamp(TAU / fmax(air.left - t.spare, 0.1), usual, most);
        }
        if let Some(now) = &mut self.turning {
            now.go(t, s, &air, stick, dt);
        }
    }

    fn land(&mut self, t: &TrickTuning, s: &Skier, now: &Turning) {
        self.settling = 0.15;
        self.meant = false;
        let turned = [now.angle[0] - now.from, now.angle[1]];
        if fmax(fabs(turned[0]), fabs(turned[1])) < t.nothing {
            // The skis only brushed the lip.
            if now.time < 0.15 {
                self.pushed = now.pace.map(|p| if p > 0.0 { t.early } else { 0.0 });
            }
            return;
        }
        let whole = |angle: f64| libm::round(angle / TAU) as i8;
        let trick = Trick {
            spins: whole(now.angle[0]),
            flips: whole(now.angle[1]),
        };
        let n = now.up;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let way = s.velocity().reject_from(n).normalize_or(now.way);
        let skis = skis.reject_from(n);
        let skew = fabs(atan2(skis.cross(way).dot(n), skis.dot(way)));
        let up = attitude(s, n, way) * DVec3::Y;
        let tilt = acos(clamp(up.dot(n), -1.0, 1.0));
        let still = fmax(fabs(now.rate[0]), fabs(now.rate[1]));
        let worst = [(skew, t.skew), (tilt, t.tilt), (still, t.still)]
            .map(|(is, [clean, fall])| (is - clean) / (fall - clean))
            .into_iter()
            .fold(f64::MIN, fmax);
        let landed = if worst > 1.0 {
            Landed::Bail
        } else if worst > 0.0 || now.swung != [false; 2] {
            self.scrub = t.scrub[1] * lerp(0.6, 1.0, fmax(worst, 0.0));
            Landed::Sketchy
        } else {
            Landed::Clean
        };
        self.over = Some((trick, landed));
    }

    /// Force and torque of the hidden hand on one body, as in [`carry`]. `bent` is how
    /// that body is turned from the attitude of the whole skier.
    pub(super) fn turns(
        &self,
        t: &TrickTuning,
        body: &Body,
        bent: DQuat,
        rest: (DVec3, DVec3),
    ) -> (DVec3, DVec3) {
        let Some(now) = &self.turning else {
            return (DVec3::ZERO, DVec3::ZERO);
        };
        let [firm, quick, most] = t.follow;
        let ease = smoothstep(0.0, 0.08, now.time);
        let own = (turned(body.pose.q, now.to * bent) * firm).clamp_length_max(6.0);
        let (_, torque) = carry(body, now.spin + own, rest, [quick, most], ease);
        let (force, _) = carry(body, now.spin + now.back, rest, [quick, most], ease);
        // And the pull toward the middle, or the legs would fly out.
        let arm = body.com() - rest.0;
        let inward = now.spin.cross(now.spin.cross(arm)) * (body.mass * ease);
        (force + inward, torque)
    }
}

impl Turning {
    fn begin(s: &Skier, air: &Air) -> Self {
        let up = air.up;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let way = s.velocity().reject_from(up).normalize_or(skis);
        let skis = skis.reject_from(up);
        let from = atan2(skis.cross(way).dot(up), skis.dot(way));
        Self {
            way,
            up,
            angle: [from, 0.0],
            from,
            to: attitude(s, up, way),
            ..Self::default()
        }
    }

    fn go(&mut self, t: &TrickTuning, s: &Skier, air: &Air, stick: [f64; 2], dt: f64) {
        self.time += dt;
        self.up = air.up;
        self.way = s.velocity().reject_from(self.up).normalize_or(self.way);
        for i in 0..2 {
            let hold = smoothstep(t.push[1], t.push[0], fabs(stick[i]));
            let pace = self.pace[i];
            if pace == 0.0 {
                // A way nobody asked for only straightens out.
                let back = clamp(-t.settle * self.angle[i], -t.open, t.open);
                self.rate[i] += clamp(back - self.rate[i], -t.wind[1] * dt, t.wind[1] * dt);
                self.angle[i] += self.rate[i] * dt;
                continue;
            }
            let faster = t.gather * smoothstep(0.5 * TAU, 1.5 * TAU, fabs(self.angle[i]));
            let held = stick[i].signum() * pace * (1.0 + faster);
            self.swung[i] &= hold == 0.0;
            let to = lerp(self.let_go(t, i), held, hold);
            let slower = fabs(to) < fabs(self.rate[i]);
            let most = t.wind[usize::from(slower)] * dt;
            self.rate[i] += clamp(to - self.rate[i], -most, most);
            self.angle[i] += self.rate[i] * dt;
        }
        let base = look_rotation(self.way, self.up);
        let flat = base * DQuat::from_rotation_x(self.angle[1]);
        self.to = flat * DQuat::from_rotation_y(-self.angle[0]);
        let rate = base * DVec3::X * self.rate[1] - self.to * DVec3::Y * self.rate[0];
        let miss = turned(attitude(s, self.up, self.way), self.to);
        self.spin = rate;
        self.back = (miss * t.follow[0]).clamp_length_max(6.0);
    }

    /// How fast to turn with the stick let go, rad/s.
    fn let_go(&mut self, t: &TrickTuning, i: usize) -> f64 {
        let (angle, pace) = (self.angle[i], self.pace[i]);
        if self.swung[i] {
            let to_go = TAU * libm::round(angle / TAU) - angle;
            return clamp(t.settle * to_go, -t.back, t.back);
        }
        // Going on is ahead, whichever way that is.
        let way = if self.rate[i] < 0.0 || self.rate[i] == 0.0 && angle < 0.0 {
            -1.0
        } else {
            1.0
        };
        let past = angle * way - TAU * libm::floor(angle * way / TAU);
        let short = TAU - past;
        let to_go = if past < t.finish[1] {
            -past
        } else if past < t.past[i] && fabs(angle) > TAU {
            self.swung[i] = true;
            return -way * t.back;
        } else if short < t.finish[0] {
            short
        } else {
            return way * t.open;
        };
        way * clamp(t.settle * to_go, -pace, fmax(pace, t.open))
    }
}
