//! Sliding on rails, boxes and logs.
//!
//! The skier is the same four bodies as on snow. What differs is what holds the
//! skis up ([`contact`]) and what the skier does with body and stick
//! ([`stance`]). A hidden magnet lines the skier up in the last metres. It only
//! ever pulls sideways, never along the way the skier is going.
//!
//! Stick on a rail: a tap turns the skis across it on that side, a tap the other
//! way brings them back. Holding it leaves the rail on that side. Extending the
//! legs pops off. The right stick takes over rotation continuously through contact.

mod contact;
mod rail;
mod stance;
mod structure;
mod tuning;

use glam::DVec3;
use serde::{Deserialize, Serialize};

pub use rail::{Frame, Leg, Lip, LipPlan, Matter, Plan, Rail, Style};
pub use tuning::GrindTuning;

use crate::input::InputFrame;
use crate::math::{G, atan2, clamp, cos, exp, fabs, fmax, fmin, sin, sqrt};
use crate::skier::{Drive, Hand, Pop, Skier};
use crate::terrain::Terrain;

/// How long after the last touch a crouch let go is still a pop, s.
const LATE: f64 = 0.08;

/// Ticks between two looks for a rail ahead.
const LOOK: u32 = 12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Skiing, with no rail in reach.
    #[default]
    Free,
    /// Lined up with a rail, on snow or in the air.
    Aim,
    /// On a rail, or just over it after a hop.
    On,
    /// Off a rail and not yet back on the snow.
    Away,
}

/// How the skier came off a rail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Exit {
    /// Over the end of it.
    #[default]
    End,
    /// Popped off along it or to the side.
    Pop,
    /// Stepped down on the side the stick was held to.
    Side,
    /// Lost balance.
    Lost,
}

/// For drawing, sound and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GrindSnap {
    /// Skis touch the rail.
    pub on: bool,
    pub matter: Matter,
    /// How far the skier has taken up the stance for a rail, 0 to 1. It starts
    /// in the air before one.
    pub stance: f64,
    /// Skis off the entry stance, rad, + to the left. Zero is straight
    /// along the rail, including when the tails lead.
    pub yaw: f64,
    /// Body off to the left of the rail, as a share of what can still be saved.
    pub sway: f64,
    /// Speed along the rail, m/s, and its push on each ski, N.
    pub speed: f64,
    pub load: [f64; 2],
    /// Where it touches, and the far end of the rail.
    pub at: DVec3,
    pub end: DVec3,
}

/// What to tell the outside about a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    On { speed: f64 },
    Off(Exit),
}

/// A hop under way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hop {
    time: f64,
    /// Upward speed of the body to reach, m/s.
    up: f64,
    /// Sideways speed to end with, + left, m/s.
    side: f64,
    exit: Exit,
    /// To swing the skis round, and the feet are already on their way up for it.
    swap: bool,
    tucked: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grind {
    pub tune: GrindTuning,
    pub mode: Mode,
    /// Which rail, and how far along it the skier is.
    pub rail: usize,
    pub s: f64,
    /// Crouch and flick up, on a rail as on the snow.
    legs: Pop,
    /// Seconds for which a crouch let go still counts.
    stands: f64,
    /// How far the stance for a rail has replaced skiing, 0 to 1.
    pub weight: f64,
    /// A rail straightens the skier back into the stance they brought to it.
    switch: bool,
    /// Rotation away from that stance, + to the left, rad and rad/s.
    yaw: f64,
    yaw_rate: f64,
    /// An intentional twist or an incoming spin owns yaw until the landing.
    pub(crate) twisting: bool,
    /// Side the skis are turned to: -1 left, 0 straight, 1 right, as the stick.
    pub across: f64,
    /// The stick has been let go since it last did something.
    armed: bool,
    held: f64,
    extended: bool,
    /// Seconds for which the skier still wants the pop they asked for.
    asked: f64,
    /// Fraction of a full extension stored with a buffered pop.
    charge: f64,
    /// Where across the rail the skis should be, + left, m.
    slot: f64,
    /// Half the distance between the feet, m.
    half: f64,
    /// Side a held stick leans to, + left.
    leaning: f64,
    hop: Option<Hop>,
    /// About to jump the skis round to the other side of a narrow rail.
    swap: bool,
    /// Turn the skis still have to make, rad.
    spin: f64,
    exit: Exit,
    /// Seconds in this mode, and without touching the rail.
    time: f64,
    loose: f64,
    /// Seconds with weight on it since the last time in the air.
    stood: f64,
    /// Seconds until the rail just left can be aimed at again.
    rest: f64,
    look: u32,
    /// Sideways pull of the magnet, m/s².
    pull: DVec3,
    /// Seconds until the skis touch the rail.
    due: f64,
    /// Push of the rail on each ski, N, and where it is along the rail.
    pub load: [f64; 2],
    spot: [f64; 2],
    at: DVec3,
    /// The way the skier's stance is laid out.
    frame: Frame,
    speed: f64,
    lean: f64,
    /// Height of the skis over the rail, and how it bends a moment ahead.
    high: f64,
    turn: DVec3,
    /// How far the knees must come up to clear the start of the rail, m.
    lift: f64,
    scrub: f64,
    pub moment: Option<Moment>,
    /// Ran into a rail this hard, m/s.
    pub blow: f64,
}

/// The skier against one rail.
#[derive(Clone, Copy, Debug)]
struct Seen {
    s: f64,
    frame: Frame,
    /// Middle of the ski bases, and velocity of the feet.
    feet: DVec3,
    velocity: DVec3,
    /// Height over the top, and metres left of its middle.
    high: f64,
    side: f64,
}

fn see(s: &Skier, rail: &Rail, near: Option<f64>) -> Seen {
    let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
    let velocity = (s.feet[0].velocity + s.feet[1].velocity) * 0.5;
    let along = rail.nearest(feet, near);
    let frame = rail.at(along);
    let off = feet - frame.p;
    Seen {
        s: along,
        frame,
        feet,
        velocity,
        high: off.dot(frame.up),
        side: off.dot(frame.left),
    }
}

impl Grind {
    /// Leaves everything behind but the tuning.
    pub fn reset(&mut self) {
        *self = Self {
            tune: self.tune,
            ..Self::default()
        };
    }

    /// The skis touch a rail.
    pub fn touching(&self) -> bool {
        self.load[0] + self.load[1] > 20.0
    }

    pub(crate) fn contact_normal(&self) -> Option<DVec3> {
        self.touching().then_some(self.frame.up)
    }

    pub(crate) fn lost(&self) -> bool {
        self.mode == Mode::Away && self.exit == Exit::Lost
    }

    /// Looks where the rails are and reads the stick. Returns the controls to
    /// ski with, which steer a little toward a rail ahead.
    pub(crate) fn prepare(
        &mut self,
        s: &Skier,
        input: &InputFrame,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> InputFrame {
        self.moment = None;
        self.blow = 0.0;
        self.pull = DVec3::ZERO;
        let rails = terrain.rails();
        if rails.is_empty() {
            if self.mode != Mode::Free {
                self.reset();
            }
            return *input;
        }
        self.time += dt;
        self.rest = fmax(self.rest - dt, 0.0);
        self.scrub = input.slow();
        // Just off the end of a rail is not too late.
        self.stands = if self.touching() || s.control.sense.contact.iter().sum::<f64>() > 0.5 {
            LATE
        } else {
            fmax(self.stands - dt, 0.0)
        };
        // On the way to a rail the legs may bend for it and ask a little early.
        // Runs from before the flick popped off a rail with the stick up alone.
        let old = s.tune.pop.flick[0] == 0.0;
        let firm = self.stands > 0.0 || !old && self.mode == Mode::Aim;
        let legs = self.legs.step(&s.tune.pop, input.body(), firm, dt);
        let extend = if old { legs.extend } else { legs.pop } > 0.5;
        self.asked = if extend && !self.extended {
            self.charge = if old { 1.0 } else { legs.pop };
            self.tune.memory
        } else {
            fmax(self.asked - dt, 0.0)
        };
        self.extended = extend;
        match self.mode {
            Mode::Free | Mode::Aim => self.aim(s, rails, input, dt),
            Mode::On => self.ride(s, &rails[self.rail], input, dt),
            Mode::Away => {
                let lift = self.end_pop(s, dt);
                self.come_down(s, terrain);
                self.aim(s, rails, input, dt);
                self.pull += lift;
            }
        }
        if matches!(self.mode, Mode::Free | Mode::Aim) || self.time > 0.4 && !self.touching() {
            self.bump(s, rails);
        }
        let wanted = match self.mode {
            Mode::Away if self.twisting || s.tricks.snap().on => 0.0,
            Mode::On | Mode::Away => 1.0,
            Mode::Aim if self.due < 0.7 => 1.0,
            _ => 0.0,
        };
        // Neither leg can brace on the rail after losing it.
        let wanted = if self.lost() { 0.0 } else { wanted };
        if self.weight == 0.0 && wanted > 0.0 {
            // Take the skis over as they are.
            self.switch = s.tricks.in_switch();
            let ski = self.orient(s.feet[0].pose.forward() + s.feet[1].pose.forward());
            self.yaw = atan2(ski.dot(self.frame.left), ski.dot(self.frame.along));
            self.yaw_rate = 0.0;
        }
        let [gain, lose] = self.tune.blend;
        let step = if wanted > self.weight {
            dt / gain
        } else if wanted < self.weight {
            -dt / lose
        } else {
            0.0
        };
        self.weight = clamp(self.weight + step, 0.0, 1.0);
        if self.mode == Mode::Free && self.weight == 0.0 {
            return *input;
        }
        self.turn_skis(s, rails, input.side(), dt);
        self.leaning = -input.steer().signum();
        self.half = match self.mode {
            Mode::On | Mode::Aim => self.half_stance(&rails[self.rail]),
            // Feet a little apart for the landing.
            _ => self.half + (0.17 - self.half) * ease(dt, 0.08),
        };
        self.steer(s, input)
    }

    /// The stick to ski with while the magnet pulls on the snow.
    fn steer(&self, s: &Skier, input: &InputFrame) -> InputFrame {
        if self.mode != Mode::Aim || self.pull == DVec3::ZERO {
            return *input;
        }
        let help = self.pull.dot(s.control.sense.right) * self.tune.steer;
        let help = if s.tricks.in_switch() { -help } else { help };
        let help = InputFrame::from_axes(
            clamp(input.steer() + help, -1.0, 1.0),
            0.0,
            0.0,
            0.0,
            input.buttons,
        );
        InputFrame {
            steer: help.steer,
            ..*input
        }
    }

    /// Looks for a rail the skier is heading for and lines them up with it.
    fn aim(&mut self, s: &Skier, rails: &[Rail], input: &InputFrame, dt: f64) {
        let was = self.mode;
        if was != Mode::Aim {
            if self.look > 0 {
                self.look -= 1;
                return;
            }
            self.look = LOOK;
            let feet = s.feet[0].pose.p;
            let ahead = |r: &Rail| {
                let (middle, reach) = r.ball();
                feet.distance(middle) < reach + 22.0
            };
            let found = (rails.iter().enumerate())
                .filter(|(i, r)| (self.rest == 0.0 || *i != self.rail) && ahead(r))
                .filter_map(|(i, r)| Some((i, self.miss(s, r, input)?)))
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
            let Some((i, _)) = found else { return };
            self.twisting = false;
            self.rail = i;
            self.spot = [0.0; 2];
            self.across = 0.0;
            self.held = 0.0;
            self.armed = fabs(input.steer()) < self.tune.press[1];
            self.enter(Mode::Aim);
        }
        let rail = &rails[self.rail];
        let Some((touch, pull)) = self.miss(s, rail, input) else {
            self.due = f64::INFINITY;
            self.enter(Mode::Free);
            return;
        };
        self.due = touch;
        self.pull = pull;
        let seen = see(s, rail, None);
        self.s = seen.s;
        self.speed = seen.velocity.dot(seen.frame.along);
        self.high = seen.high;
        self.turn = DVec3::ZERO;
        self.lift = self.clear(s, rail, &seen);
        // Stand ready for the place where the skis come down.
        self.frame = rail.at(fmax(seen.s + self.speed * fmin(touch, 0.5), 0.0));
        self.slot = self.slot_for(rail, seen.side);
        self.choose(rail, input, seen.side, dt);
        self.lean = 0.0;
        if self.touching() && seen.s > -0.1 {
            self.land(s, rail, &seen);
        }
    }

    /// Legs against the side or the end of a rail. A soft knock pushes the skier
    /// off it.
    fn bump(&mut self, s: &Skier, rails: &[Rail]) {
        for rail in rails {
            let (middle, reach) = rail.ball();
            if s.pelvis.pose.p.distance(middle) > reach + 1.5 {
                continue;
            }
            for foot in &s.feet {
                let at = rail.nearest(foot.pose.p, None);
                if !(0.0..=rail.length()).contains(&at) {
                    continue;
                }
                let f = rail.at(at);
                let off = foot.pose.p - f.p;
                let (high, side) = (off.dot(f.up), off.dot(f.left));
                let room = rail.half() + self.tune.shin;
                if high > -0.08 || high < -rail.plan.height - 0.2 || fabs(side) > room {
                    continue;
                }
                let out = if side < 0.0 { -1.0 } else { 1.0 };
                let mut blow = -foot.velocity.dot(f.left) * out;
                if at < 0.5 {
                    blow = fmax(blow, foot.velocity.dot(f.along));
                }
                self.blow = fmax(self.blow, blow);
                let [firm, damp, most] = self.tune.fend;
                let into = fmax(-foot.velocity.dot(f.left) * out, 0.0);
                let push = firm * (room - fabs(side)) + damp * into;
                self.pull += f.left * (out * fmin(push, most));
            }
        }
    }

    fn enter(&mut self, mode: Mode) {
        self.mode = mode;
        self.swap = false;
        self.time = 0.0;
        self.loose = 0.0;
        self.stood = 0.0;
        if matches!(mode, Mode::Free | Mode::Aim) {
            self.hop = None;
        }
    }

    fn land(&mut self, s: &Skier, rail: &Rail, seen: &Seen) {
        self.enter(Mode::On);
        self.exit = Exit::End;
        // Steering on the approach can set a stance, but never steps off
        // the instant the skis touch.
        self.held = 0.0;
        self.frame = seen.frame;
        self.slot = self.slot_for(rail, seen.side);
        let speed = fmax(-s.velocity().dot(seen.frame.up), 0.0);
        self.moment = Some(Moment::On { speed });
    }

    /// Where across a rail the skis should be, for a skier over `side`.
    fn slot_for(&self, rail: &Rail, side: f64) -> f64 {
        if rail.narrow() {
            return 0.0;
        }
        let room = fmax(rail.half() - self.tune.stance[0] - 0.05, 0.0);
        clamp(side, -room, room)
    }

    /// Time until the skis touch the rail, from where they are going, and the
    /// sideways pull that lines them up. None if they go somewhere else.
    fn miss(&self, s: &Skier, rail: &Rail, input: &InputFrame) -> Option<(f64, DVec3)> {
        let t = &self.tune;
        let [soon, wide, crooked] = t.reach;
        let seen = see(s, rail, None);
        let v = s.velocity();
        let flat = |d: DVec3| DVec3::new(d.x, 0.0, d.z).normalize_or_zero();
        let path = DVec3::new(v.x, 0.0, v.z);
        let speed = path.length();
        let along = flat(seen.frame.along);
        let left = DVec3::Y.cross(along);
        let (ahead, aside) = (path.dot(along), path.dot(left));
        if speed < 2.0 || fabs(atan2(aside, ahead)) > crooked.to_radians() {
            return None;
        }
        let to_start = fmax(-seen.s, 0.0) / ahead;
        if to_start > soon || seen.s > rail.length() - 0.8 {
            return None;
        }
        let airborne = s.skis.iter().all(|k| k.report.load < 20.0);
        let gn = G * seen.frame.up.y;
        let up = seen.velocity.dot(seen.frame.up);
        let falling = up * up + 2.0 * gn * seen.high;
        let touch = if airborne && falling > 0.0 {
            fmax((up + sqrt(falling)) / gn, 0.0)
        } else {
            f64::INFINITY
        };
        // The tails leave the lip only when the boots are well past it.
        if seen.s > 1.2 && !airborne || seen.s > 0.0 && (seen.high < -0.05 || seen.high > t.above) {
            return None;
        }
        // Too low to come down on it.
        if airborne && touch < to_start - 0.02 {
            return None;
        }
        // The rail may bend away before the skis are down.
        let time = if touch.is_finite() { touch } else { to_start };
        let side = (seen.feet - seen.frame.p).dot(left);
        let coming = side + aside * time;
        if fabs(coming) > wide + rail.half() {
            return None;
        }
        // Steering away from the rail on purpose.
        let stick = -input.steer();
        if to_start > 0.35 && fabs(stick) > 0.5 && stick * (coming + 0.4 * stick) > 0.0 {
            return None;
        }
        let to = self.slot_for(rail, coming);
        let time = fmax(time + 0.06, 0.12);
        let pull = -6.0 * (side - to) / (time * time) - 4.0 * aside / time;
        let most = t.pull[usize::from(airborne)];
        // Square to the way the skier goes, so that it adds no speed.
        let square = DVec3::Y.cross(path / speed);
        Some((touch, square * clamp(pull, -most, most)))
    }

    /// How much too low the skis would come over the start of the rail.
    fn clear(&self, s: &Skier, rail: &Rail, seen: &Seen) -> f64 {
        if s.skis.iter().any(|k| k.report.load > 20.0) || self.speed < 2.0 {
            return 0.0;
        }
        let body = s.velocity();
        let mut lift = 0.0;
        for k in 1..=4 {
            let time = 0.07 * f64::from(k);
            let at = seen.s + self.speed * time;
            if at < 0.0 || at > 1.6 {
                continue;
            }
            let there = seen.feet + body * time - DVec3::Y * (0.5 * G * time * time);
            let f = rail.at(at);
            lift = fmax(lift, 0.04 - (there - f.p).dot(f.up));
        }
        fmin(lift, self.tune.tuck)
    }

    /// Reads which way the skis should lie.
    fn choose(&mut self, rail: &Rail, input: &InputFrame, side: f64, dt: f64) {
        let stick = input.steer();
        let [press, release] = self.tune.press;
        if fabs(stick) < release {
            self.armed = true;
            self.held = 0.0;
        } else if fabs(stick) > press {
            self.held += dt;
            // In the air before a rail a held stick already counts.
            let ahead = self.mode == Mode::Aim && self.due < 0.35;
            if self.armed || ahead && self.across == 0.0 {
                let sign = stick.signum();
                let was = self.across;
                self.across = if self.mode == Mode::Aim || rail.narrow() {
                    sign
                } else {
                    clamp(self.across + sign, -1.0, 1.0)
                };
                // The way round leads over skis that point along the rail, where
                // a narrow one has room for neither: a small jump takes them past.
                // A second tap can cancel a queued change before the first
                // hop. Only launch if the skis really are on the other side.
                let landing = self.time < self.tune.settle && self.loose > 0.025;
                self.swap = !self.twisting
                    && self.mode == Mode::On
                    && rail.narrow()
                    && was == -sign
                    && self.yaw * sign > 0.0
                    && !landing;
                self.armed = false;
                self.held = 0.0;
            }
        }
        // Two skis do not fit side by side on a tube, so they go across it. A
        // skier who drifts one way turns the back to it.
        if self.mode == Mode::Aim && rail.narrow() && self.across == 0.0 && self.due < 0.35 {
            self.across = if side > 0.0 { 1.0 } else { -1.0 };
        }
    }

    /// A pop, a step down on the side the stick is held to, or a swap of the skis.
    /// Tells the side of the stick, + left.
    fn jump(&mut self, input: &InputFrame, patience: f64, clearance: f64) -> f64 {
        let t = self.tune;
        let stick = input.steer();
        let aside = if fabs(stick) > t.press[0] {
            -stick.signum()
        } else {
            0.0
        };
        // Keys for a pop to the side seldom go down in the same moment, so a swap
        // that the stick has just begun still becomes one.
        let begun = self.hop.is_some_and(|h| h.swap && h.time < t.pop[1]);
        let ready = self.hop.is_none() && self.loose == 0.0 && self.time > 0.05;
        if !(ready || begun && self.asked > 0.0) {
            return aside;
        }
        let bend = self.frame.bend.dot(self.frame.left) * self.speed * self.speed;
        let off = |side: f64, by: f64| side * (by + fmax(side * bend, 0.0) * t.inside);
        let hop = if self.asked > 0.0 {
            Hop {
                up: t.pop[0] * self.charge,
                side: off(aside, t.pop[2]),
                exit: Exit::Pop,
                ..Hop::default()
            }
        } else if self.held > patience || fabs(self.speed) < 0.6 && self.time > 0.3 {
            // Leave room for the trailing boot to clear a wide box as
            // the skis straighten. A step from a tube needs no extra reach.
            Hop {
                up: t.step_off[0] + 0.4 * clearance,
                side: off(
                    if aside == 0.0 { 1.0 } else { aside },
                    t.step_off[1] + 0.5 * clearance,
                ),
                exit: Exit::Side,
                ..Hop::default()
            }
        } else if self.swap && self.stood > t.settle {
            Hop {
                up: t.swap,
                exit: Exit::Pop,
                swap: true,
                ..Hop::default()
            }
        } else {
            return aside;
        };
        self.asked = 0.0;
        self.swap = false;
        self.hop = Some(hop);
        aside
    }

    /// On a rail.
    fn ride(&mut self, s: &Skier, rail: &Rail, input: &InputFrame, dt: f64) {
        let seen = see(s, rail, Some(self.s));
        self.s = seen.s;
        self.frame = seen.frame;
        self.speed = seen.velocity.dot(seen.frame.along);
        self.choose(rail, input, seen.side, dt);
        self.stood = if self.touching() {
            self.stood + dt
        } else {
            0.0
        };
        self.loose = if self.touching() {
            self.exit = Exit::End;
            if self.loose > 0.1 {
                // Back on it after a hop.
                let speed = fmax(-s.velocity().dot(seen.frame.up), 0.0);
                self.moment = Some(Moment::On { speed });
            }
            0.0
        } else {
            self.loose + dt
        };

        let t = self.tune;
        // A tap changes stance. Leave at least a thumb's beat for one,
        // even when the whole rail will go by in less than half a second.
        let slide = self.time + (rail.length() - self.s) / fmax(self.speed, 1.0);
        let patience = fmin(t.patience, fmin(s.tune.rail_hold, fmax(0.19, slide * 0.55)));
        let clearance = clamp((rail.plan.width - 0.6) / 0.4, 0.0, 1.0);
        let aside = self.jump(input, patience, clearance);
        // Drift across a wide top under a held stick.
        let edge = fmax(rail.half() - 0.12, 0.0);
        if self.held > 0.25 && !rail.narrow() {
            self.slot = clamp(self.slot + aside * t.stroll * dt, -edge, edge);
        }
        if let Some(hop) = &mut self.hop {
            hop.time += dt;
            let rising = s.velocity().dot(seen.frame.up);
            hop.tucked |= hop.swap && rising > 0.6 * hop.up;
            if hop.time > 2.0 * t.pop[1] && self.loose == 0.0 {
                // It did not get off the rail. Let go of the skis again.
                self.hop = None;
            }
        }
        if let Some(hop) = &self.hop {
            if hop.side != 0.0 {
                let now = s.velocity().dot(seen.frame.left);
                let path = s.velocity().normalize_or(seen.frame.along);
                let square = seen.frame.up.cross(path).normalize_or_zero();
                let most = 2.0 * t.pull[1];
                self.pull = square * clamp((hop.side - now) / 0.05, -most, most);
            }
        } else if self.loose > 0.02 {
            // Hold a small bounce over the rail.
            let aside = s.velocity().dot(seen.frame.left);
            let pull = 60.0 * (self.slot - seen.side) - 14.0 * aside;
            self.pull = seen.frame.left * clamp(pull, -t.pull[1], t.pull[1]);
        }

        let body = (s.upper.com() * s.upper.mass + s.pelvis.com() * s.pelvis.mass)
            / (s.upper.mass + s.pelvis.mass);
        let off = body - seen.feet;
        // Off the lean that a bend in the rail asks for.
        let turn = seen.frame.bend.dot(seen.frame.left) * self.speed * self.speed;
        self.lean = atan2(off.dot(seen.frame.left), off.dot(seen.frame.up))
            - atan2(turn, G * seen.frame.up.y);
        self.high = seen.high;
        self.turn = rail.at(seen.s + self.speed * t.foresight).bend;

        let beside = fabs(seen.side) > rail.half() + 0.12;
        let gone = self.loose > 0.05;
        let exit = if fabs(self.lean) > t.lost {
            Some(Exit::Lost)
        } else if seen.s > rail.length() - 0.02 || seen.s < -0.3 {
            Some(self.hop.map_or(self.exit, |h| h.exit))
        } else if beside && gone || seen.high < -0.08 {
            Some(self.hop.map_or(Exit::Lost, |h| h.exit))
        } else {
            None
        };
        if let Some(exit) = exit {
            self.exit = exit;
            self.moment = Some(Moment::Off(exit));
            self.rest = 0.6;
            self.across = 0.0;
            self.enter(Mode::Away);
        } else if gone && self.hop.is_some_and(|h| h.side == 0.0 && h.time > t.pop[1]) {
            // The push is over. Keep the exit until the skis actually
            // land again, in case the rail ends underneath a straight pop.
            if self.hop.is_some_and(|h| !h.swap) {
                self.exit = Exit::Pop;
            }
            self.hop = None;
        }
    }

    /// A pop that the end of the rail cut short, or that was asked for a moment too
    /// late, still gets its height: only upward, square to the way ahead.
    fn end_pop(&mut self, s: &Skier, dt: f64) -> DVec3 {
        let t = &self.tune;
        if self.asked > 0.0 && self.hop.is_none() && self.time < t.late[0] {
            self.asked = 0.0;
            self.hop = Some(Hop {
                up: t.pop[0] * self.charge,
                exit: Exit::Pop,
                ..Hop::default()
            });
        }
        let Some(hop) = &mut self.hop else {
            return DVec3::ZERO;
        };
        hop.time += dt;
        let up = self.frame.up.reject_from(s.velocity().normalize_or_zero());
        let short = fmin(hop.up, t.late[1]) - s.velocity().dot(self.frame.up);
        if hop.swap || hop.time > t.pop[1] || self.exit == Exit::Lost || short < 0.1 {
            self.hop = None;
            return DVec3::ZERO;
        }
        up * clamp(short / 0.03, 0.0, 40.0)
    }

    /// In the air beside or past a rail: skis back along the way ahead.
    fn come_down(&mut self, s: &Skier, terrain: &dyn Terrain) {
        let v = s.velocity();
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let ground = terrain.surface(feet.x + 0.2 * v.x, feet.z + 0.2 * v.z);
        let n = ground.normal();
        let along = v.reject_from(n).normalize_or(self.frame.along);
        // Ease the stance round, and keep the skis where they are meanwhile.
        let old = self.frame;
        let up = old.up.lerp(n, 0.02).normalize();
        let along = old.along.lerp(along, 0.02).reject_from(up).normalize();
        let left = up.cross(along);
        self.yaw -= atan2(along.dot(old.left), along.dot(old.along));
        self.frame = Frame {
            p: feet,
            along,
            up,
            left,
            bend: DVec3::ZERO,
        };
        self.speed = v.dot(along);
        self.lean = 0.0;
        self.slot = 0.0;
        self.pull = DVec3::ZERO;
        let down = s.skis.iter().any(|k| k.report.load > 40.0);
        if down || self.time > 1.6 || self.exit == Exit::Lost {
            self.due = f64::INFINITY;
            self.mode = if self.exit == Exit::Lost && self.time < 0.4 && !down {
                Mode::Away
            } else {
                Mode::Free
            };
        }
    }

    /// Moves the wanted direction of the skis toward where they should lie.
    fn turn_skis(&mut self, s: &Skier, rails: &[Rail], stick: f64, dt: f64) {
        let entering = self.mode == Mode::Aim && self.due < 0.35;
        let trick = s.tricks.snap();
        let incoming = entering && trick.on && fabs(trick.rate[0]) > 1.0;
        if !self.twisting
            && (incoming || (entering || self.mode == Mode::On) && fabs(stick) > self.tune.press[1])
        {
            // Start at the measured ski direction and angular velocity, including
            // a spin already thrown on the lip.
            let ski = self.orient(s.feet[0].pose.forward() + s.feet[1].pose.forward());
            self.yaw = atan2(ski.dot(self.frame.left), ski.dot(self.frame.along));
            self.yaw_rate = 0.5 * (s.feet[0].spin + s.feet[1].spin).dot(self.frame.up);
            self.twisting = true;
            self.swap = false;
        }
        if self.twisting {
            // Torque accelerates the turn. Loaded bases resist pivoting. In
            // flight only carry the spin as the trick controller takes over.
            let most = self.tune.swing[2];
            let [acceleration, resistance] = self.tune.twist;
            let weight = (s.upper.mass + s.pelvis.mass + s.feet[0].mass + s.feet[1].mass) * G;
            let pressure = clamp((self.load[0] + self.load[1]) / weight, 0., 2.);
            let drive = -stick.signum() * fmax(fabs(stick) - 0.15, 0.) / 0.85;
            let drag = resistance * pressure * (1. + self.scrub);
            let torque = if matches!(self.mode, Mode::On | Mode::Aim) {
                drive * acceleration - drag * self.yaw_rate
            } else {
                0.
            };
            self.yaw_rate = clamp(self.yaw_rate + torque * dt, -most, most);
            self.yaw += self.yaw_rate * dt;
            self.spin = if self.mode == Mode::On && rails[self.rail].narrow() {
                fabs(cos(self.yaw)) * fmin(fabs(self.yaw_rate) / 4., 1.)
            } else {
                0.
            };
            return;
        }
        let t = &self.tune;
        let mut to = -self.across * t.across.to_radians();
        match self.mode {
            Mode::On => {
                let left = rails[self.rail].length() - self.s;
                if left < t.unwind * fmax(self.speed, 1.0)
                    || self.hop.is_some_and(|h| h.side != 0.0)
                {
                    to = 0.0;
                }
                // Skis turn once they are off the rail.
                let push = self.hop.is_some_and(|h| h.swap && !h.tucked);
                if self.swap {
                    // Finish setting the supporting edge instead of freezing
                    // halfway into a stance while waiting for enough pressure.
                    to = -to;
                } else if push {
                    to = self.yaw;
                }
            }
            // The tails are still over the lip.
            Mode::Aim if self.s < -0.35 => to = 0.0,
            Mode::Aim => {}
            Mode::Free | Mode::Away => to = 0.0,
        }
        let [close, hard, most] = t.swing;
        let go = to - self.yaw;
        self.spin = go;
        let rate = fmin(fmin(close * fabs(go), sqrt(1.6 * hard * fabs(go))), most) * go.signum();
        self.yaw_rate += clamp(rate - self.yaw_rate, -hard * dt, hard * dt);
        self.yaw += self.yaw_rate * dt;
    }

    /// Replaces what the skier does by the stance for a rail, as far as they
    /// have taken it up.
    pub(crate) fn drive(&self, s: &Skier, skiing: Drive) -> Drive {
        if self.weight == 0.0 {
            return skiing;
        }
        stance::mix(&skiing, &self.stand(s), self.weight)
    }

    /// The same for the hidden hand. `given` is the torque the muscles already
    /// put on the pelvis and the upper body.
    pub(crate) fn hand(&self, s: &Skier, drive: &Drive, given: [DVec3; 2], skiing: Hand) -> Hand {
        let mut hand = if self.weight == 0.0 {
            skiing
        } else {
            self.steady(s, drive, given, skiing)
        };
        hand.guide += self.pull;
        hand
    }

    /// Travel and the rail's left stay fixed. The skier's own axes reverse.
    fn orient(&self, axis: DVec3) -> DVec3 {
        if self.switch { -axis } else { axis }
    }

    /// Direction of the skis, and across them to the skier's left.
    fn ski_axes(&self) -> [DVec3; 2] {
        let (c, d) = (cos(self.yaw), sin(self.yaw));
        let f = &self.frame;
        [
            self.orient(f.along * c + f.left * d),
            self.orient(f.left * c - f.along * d),
        ]
    }

    pub fn snap(&self, terrain: &dyn Terrain) -> GrindSnap {
        if self.mode == Mode::Free && self.weight == 0.0 {
            return GrindSnap::default();
        }
        let Some(rail) = terrain.rails().get(self.rail) else {
            return GrindSnap::default();
        };
        let ski = self.orient(self.ski_axes()[0]);
        GrindSnap {
            on: self.touching(),
            matter: rail.matter(),
            stance: self.weight,
            yaw: atan2(ski.dot(self.frame.left), ski.dot(self.frame.along)),
            sway: clamp(self.lean / self.tune.lost, -1.0, 1.0),
            speed: self.speed,
            load: self.load,
            at: self.at,
            end: rail.at(rail.length()).p,
        }
    }
}

/// Share of the way toward a value that takes `time` seconds.
fn ease(dt: f64, time: f64) -> f64 {
    1.0 - exp(-dt / time)
}
