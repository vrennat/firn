//! Sliding on rails, boxes and logs.
//!
//! The skier is the same four bodies as on snow. What differs is what holds the
//! skis up ([`contact`]) and what the skier does with body and stick
//! ([`stance`]). A hidden magnet lines the skier up in the last metres. It only
//! ever pulls sideways, never along the way the skier is going.
//!
//! The left stick turns the skis on a rail as it does in the air ([`turning`]). A pop is
//! the only way off before the end. It goes to the side the left stick is held to, and
//! straight up without it, back onto the rail if there is any left below.

mod contact;
mod rail;
mod sides;
mod stance;
mod structure;
mod tuning;
mod turning;

use glam::DVec3;
use serde::{Deserialize, Serialize};

pub use rail::{Frame, Leg, Lip, LipPlan, Matter, Plan, Rail, Style};
pub use tuning::GrindTuning;

use crate::input::InputFrame;
use crate::math::{G, atan2, clamp, cos, exp, fabs, fmax, fmin, sin, smoothstep, sqrt};
use crate::skier::{Drive, Hand, Pop, Skier};
use crate::terrain::Terrain;
use turning::Turning;

/// How long after the last touch a crouch let go is still a pop, s.
const LATE: f64 = 0.08;

/// Who pops onto a rail and still goes up as fast as this has not come down on it, m/s.
const BRUSH: f64 = 0.3;
/// So far below the rail their boots still get over its end, m: the tips are on top of it.
const BELOW: f64 = 0.3;

/// How far a ski across a thin rail can reach past the edge and still
/// support its skier, m. A tip brushing the bar isn't a landing.
const OVERHANG: f64 = 0.4;

/// What a pop without the legs saves of the time they would need to lift the skier, s.
const SPARED: f64 = 0.07;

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
    /// Came to a stop on it and stepped down.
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
    /// Tips off the way along the rail, rad, + to the left. Half a turn is straight
    /// along it with the tails ahead.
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
    /// Sideways speed to end with, + left, m/s, and which share of the way past the edge
    /// that is meant to go, + left.
    side: f64,
    aside: f64,
    exit: Exit,
    /// Only to take the skis past straight on a narrow rail.
    swap: bool,
    /// The legs have nothing to push off from, so they pull the feet up.
    tucked: bool,
}

/// Where the left stick sends a pop. Two thumbs never move in the same moment, so it is
/// read for a short while after the flick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pick {
    /// Seconds since the flick, and for how long the stick has been over since then.
    since: f64,
    over: f64,
    /// The side it is, + left, or 0 for straight up.
    side: f64,
}

impl Pick {
    fn read(&mut self, [least, last]: [f64; 2], side: f64, dt: f64) {
        self.since += dt;
        self.over = if side != 0.0 && (self.over > 0.0 || self.since < last) {
            self.over + dt
        } else {
            0.0
        };
        if self.side == 0.0 && self.over > least {
            self.side = side;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grind {
    pub tune: GrindTuning,
    pub mode: Mode,
    /// Which rail, how far along it the skier is, and how fast, m/s.
    pub rail: usize,
    pub s: f64,
    pub speed: f64,
    /// Crouch and flick up, on a rail as on the snow.
    legs: Pop,
    /// Seconds for which a crouch let go still counts.
    stands: f64,
    /// How far the stance for a rail has replaced skiing, 0 to 1.
    pub weight: f64,
    /// Which way the skis lie, and what the left stick wants of them.
    turning: Turning,
    /// Popped on the way to this rail, so that the stick already means a spin.
    popped: bool,
    /// Faces the other way from here on, for one tick.
    pub(crate) back: Option<bool>,
    extended: bool,
    /// Seconds for which the skier still wants the pop they asked for.
    asked: f64,
    /// Fraction of a full extension stored with a buffered pop.
    charge: f64,
    pick: Pick,
    /// Where across the rail the skis should be, + left, m.
    slot: f64,
    /// Half the distance between the feet, m.
    half: f64,
    hop: Option<Hop>,
    /// How light the skis are to swing past straight on a narrow rail, 0 to 1.
    light: f64,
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
    /// No part of the ski is over a wide top. On a thin one a turn takes them past it.
    beside: [bool; 2],
    at: DVec3,
    /// The way the skier's stance is laid out.
    frame: Frame,
    lean: f64,
    /// How much sideways hold the feet give up near the balance limit.
    release: f64,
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
        s: &mut Skier,
        input: &InputFrame,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> InputFrame {
        self.moment = None;
        self.back = None;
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
        // On the way to a rail, and over it in a hop, the legs may bend for it and ask a
        // little early.
        // Runs from before the flick popped off a rail with the stick up alone.
        let old = s.tune.pop.flick[0] == 0.0;
        let firm = self.stands > 0.0 || !old && matches!(self.mode, Mode::Aim | Mode::On);
        let legs = self.legs.step(&s.tune.pop, input.body(), firm, dt);
        let extend = if old { legs.extend } else { legs.pop } > 0.5;
        self.pick.read(self.tune.pick, self.turning.side(), dt);
        self.asked = if extend && !self.extended {
            self.pick = Pick::default();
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
                // The next push of the stick, also for a flip or a grab, is one as in any air.
                self.turning.caught &= s.tricks.runs_out();
                if self.mode == Mode::Away && self.turning.carries && s.tricks.runs_out() {
                    self.take_over(s, false);
                    // A pop that the end cut short is still to come.
                    let time = s.control.air().map_or(0.0, |a| a.left)
                        + 2.0 / G * self.hop.map_or(0.0, |h| self.short(s, &h));
                    self.turning.line_up(&self.tune, time);
                }
                self.aim(s, rails, input, dt);
                self.pull += lift;
            }
        }
        if matches!(self.mode, Mode::Free | Mode::Aim) || self.time > 0.4 && !self.touching() {
            self.bump(s, rails, dt);
        }
        let prepare = if s.tune.rail_guide > 0. {
            fmin(0.7, s.tune.rail_guide)
        } else {
            0.7
        };
        let wanted = match self.mode {
            Mode::Away if self.turning.carries => 0.0,
            Mode::Away if s.tricks.snap().on && !self.turning.caught => 0.0,
            Mode::On | Mode::Away => 1.0,
            Mode::Aim if self.due < prepare => 1.0,
            _ => 0.0,
        };
        // Neither leg can brace on the rail after losing it.
        let wanted = if self.lost() { 0.0 } else { wanted };
        if self.weight == 0.0 && wanted > 0.0 && self.mode != Mode::On && !self.turning.caught {
            self.take_over(s, rails[self.rail].narrow());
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
        self.turn_skis(s, &rails[self.rail], dt);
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
        // Never turn a centred stick, start an opposite turn, or amplify
        // steering. Soften a partial input only as a ski reaches the lip.
        let help = if s.tune.rail_guide > 0.0 {
            let limit = 0.25 * fabs(input.steer());
            if help * input.steer() >= 0.0 {
                return *input;
            }
            clamp(help, -limit, limit)
        } else {
            help
        };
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
            self.rail = i;
            self.spot = [0.0; 2];
            self.turning.ready();
            self.popped = false;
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
        // With the bar between the skis on a parallel approach, point the
        // tips toward the entry side. A crossing approach needs room to
        // step over the bar, so turn away from that side instead. A stick
        // request still chooses the stance in either case.
        let crossing = seen.velocity.dot(seen.frame.left);
        let entry = if rail.narrow()
            && s.tune.rail_guide > 0.
            && fabs(seen.side) < self.tune.stance[0]
            && fabs(crossing) * 0.35 < self.tune.stance[0]
        {
            -seen.side
        } else {
            seen.side
        };
        self.come_on(s, rail.narrow(), -input.steer(), entry, dt);
        self.lean = 0.0;
        if self.touching() && seen.s > -0.1 && !self.rises(s) {
            self.land(s, rail, &seen);
            if self.weight == 0.0 {
                // Straight from the snow, with no moment in the air to get ready in.
                self.take_over(s, rail.narrow());
                self.turning
                    .approach(&self.tune, -input.steer(), rail.narrow());
            }
            self.turning.touch(
                &self.tune,
                self.popped,
                s.tune.rail_release && !rail.narrow(),
            );
            if rail.narrow() {
                self.turning.lie_across(entry);
            }
        }
    }

    /// On the way up from a pop off the lip. The skis may brush the start of the rail, and
    /// come down on it later.
    fn rises(&self, s: &Skier) -> bool {
        self.popped && s.velocity().dot(self.frame.up) > BRUSH
    }

    /// Legs against the side or the end of a rail. A soft knock pushes the skier
    /// off it.
    fn bump(&mut self, s: &mut Skier, rails: &[Rail], dt: f64) {
        let rises = self.mode == Mode::Aim && self.rises(s);
        for (i, rail) in rails.iter().enumerate() {
            let (middle, reach) = rail.ball();
            if s.pelvis.pose.p.distance(middle) > reach + 1.5 {
                continue;
            }
            let missed = match self.mode {
                Mode::Free => self.weight == 0. || !self.touching(),
                Mode::Aim => self.rail != i,
                _ => false,
            };
            if s.tune.rail_tips && missed && rail.plan.style == Style::Tube {
                self.deflect(s, rail, dt);
            }
            for foot in &s.feet {
                let at = rail.nearest(foot.pose.p, None);
                if !(0.0..=rail.length()).contains(&at) {
                    continue;
                }
                let f = rail.at(at);
                let off = foot.pose.p - f.p;
                let (high, side) = (off.dot(f.up), off.dot(f.left));
                let room = rail.shin_room(high, side, self.tune.shin, s.tune.rail_seats);
                let over = if rises && i == self.rail {
                    -BELOW
                } else {
                    -0.08
                };
                if high > over || high < -rail.plan.height - 0.2 || fabs(side) > room {
                    continue;
                }
                let out = if side < 0.0 { -1.0 } else { 1.0 };
                let mut blow = -foot.velocity.dot(f.left) * out;
                if at < 0.5 {
                    blow = fmax(blow, foot.velocity.dot(f.along));
                }
                self.blow = fmax(self.blow, blow);
                // A fast hit on the plank edge still trips the skier. Only
                // push sideways once the shin reaches below the board.
                // Shoving a boot grazing the top kicks both feet sideways
                // on the way off a table, even at walking speed.
                if room > rail.half() + self.tune.shin
                    && high > -rail.seat_height() - Rail::SEAT_THICKNESS
                {
                    continue;
                }
                let [firm, damp, most] = self.tune.fend;
                let into = fmax(-foot.velocity.dot(f.left) * out, 0.0);
                let push = firm * (room - fabs(side)) + damp * into;
                self.pull += f.left * (out * fmin(push, most));
            }
        }
    }

    fn enter(&mut self, mode: Mode) {
        self.mode = mode;
        self.release = 0.;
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
        // Keep 15 cm outside the uphill boot for the ski and the last
        // sideways drift as the feet settle into a straight slide.
        let room = fmax(rail.half() - self.tune.stance[0] - 0.15, 0.0);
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
        let angle = fabs(atan2(aside, ahead));
        let max_angle = crooked.to_radians();
        if speed < 2.0 || angle > max_angle {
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
        let low = seen.high < if self.rises(s) { -BELOW } else { -0.05 };
        if seen.s > 1.2 && !airborne || seen.s > 0.0 && (low || seen.high > t.above) {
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
        let stick = -input.steer();
        let quiet = 1. - smoothstep(0., 0.35, fabs(stick));
        // Past the lip and crossing away, the long approach reach can
        // turn the skis sideways just to catch the tip of one. Allow for
        // the pull left in flight and, while gliding straight, the inside
        // boot. Once the skis turn across, the boots are in line.
        let inside = quiet * (1. - self.weight) * t.stance[1];
        let reach = rail.half() + OVERHANG + inside + 0.5 * t.pull[1] * time * time;
        if s.tune.rail_release
            && rail.narrow()
            && seen.s > 0.
            && side * aside > 0.
            && fabs(coming) > reach
        {
            return None;
        }
        // Steering away from the rail on purpose.
        if to_start > 0.35 && fabs(stick) > 0.5 && stick * (coming + 0.4 * stick) > 0.0 {
            return None;
        }
        let to = self.slot_for(rail, coming);
        // Limit the pull by distance and time to the lip. Predict where
        // the skis will land below, but keep the same approach window
        // when a bump briefly takes the weight off both skis.
        let guide = s.tune.rail_guide;
        // Allow time to arrest a diagonal drift. An active turn keeps
        // the short window even on a fast approach to a thin rail.
        let crossing = smoothstep(0.05, 0.12, fabs(aside) / speed)
            * (1. - smoothstep(rail.half(), rail.half() + 0.6, fabs(coming)))
            * quiet;
        let strength = if guide > 0.0 {
            // A thin bar needs both skis across it at touchdown, even
            // when the skier sails well past its nose.
            let early = if rail.half() < 0.3 {
                smoothstep(14., 20., speed) * quiet
            } else {
                0.
            };
            // In switch, leave room for the second foot to come up onto
            // a wide top. Only help if already travelling toward the box.
            let window = if !rail.narrow() && s.tricks.in_switch() && side * aside < 0. {
                guide + fmax(1. - guide, 0.) * quiet
            } else {
                guide
            };
            let left = fmax(to_start / window, -seen.s / 8.0) / (1. + fmax(early, crossing));
            1.0 - smoothstep(0.45, 1.0, left)
        } else {
            1.0
        };
        let time = fmax(time + 0.06, 0.12);
        let pull = -6.0 * (side - to) / (time * time) - 4.0 * aside / time;
        // Keep the magnet for a neutral approach. Ease the force and
        // the matching steering assist together when the player is
        // actively turning against it, right up to contact.
        // Both stick and pull are already relative to travel. Only
        // the steer helper above projects back into the boot frame.
        let release = if !airborne && stick * pull < 0. {
            smoothstep(0.35, 1., fabs(stick)) * clamp(s.tune.rail_yield, 0., 1.)
        } else {
            0.
        };
        let limit = if guide > 0.0 && !airborne {
            t.pull[0] + crossing * (t.pull[1] - t.pull[0])
        } else if guide > 0.0
            && self.popped
            && !rail.narrow()
            && seen.s > 0.0
            && pull * aside > 0.0
            && fabs(coming) + t.stance[0] <= rail.half()
        {
            // When both feet are headed for the deck, don't let the pull
            // turn a slow pop past the approach angle and drop contact.
            // Keep full force available to slow sideways drift.
            t.pull[1] * (1.0 - smoothstep(0.75 * max_angle, max_angle, angle))
        } else {
            t.pull[usize::from(airborne)]
        };
        let most = limit * strength;
        // Square to the way the skier goes, so that it adds no speed.
        let square = DVec3::Y.cross(path / speed);
        Some((touch, square * (clamp(pull, -most, most) * (1. - release))))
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

    /// Takes over the skis, and a spin that is under way.
    fn take_over(&mut self, s: &Skier, narrow: bool) {
        let ski = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let yaw = atan2(ski.dot(self.frame.left), ski.dot(self.frame.along));
        let rate = 0.5 * (s.feet[0].spin + s.feet[1].spin).dot(self.frame.up);
        let spins = s.tricks.snap().on;
        self.popped |= spins;
        let rate = if spins { rate } else { 0.0 };
        let switch = s.tricks.direction() < 0.0;
        self.turning.take(yaw, rate, switch, &self.tune, narrow);
    }

    /// Reads the stick on the way to a rail.
    fn come_on(&mut self, s: &Skier, narrow: bool, stick: f64, side: f64, dt: f64) {
        if s.control.pop.begun() {
            // The snow gave them that pop. It is not for the rail as well.
            (self.popped, self.asked) = (true, 0.0);
        }
        let t = &self.tune;
        if self.weight > 0.0 && self.popped && s.control.sense.contact.iter().sum::<f64>() < 0.5 {
            // Whoever pops with the stick over means more than to steer.
            self.turning.early = false;
            self.turning.read(t, stick, narrow, dt);
        } else if self.due < 0.35 {
            self.turning.approach(t, stick, narrow);
        }
        if narrow && self.due < 0.35 {
            self.turning.lie_across(side);
        }
    }

    /// In the air by a pop, and not only light on the skis.
    fn flies(&self) -> bool {
        self.exit == Exit::Pop || self.hop.is_some_and(|h| !h.swap)
    }

    /// Upward speed that a pop still has to get without the legs, m/s: they are tucked, or
    /// were long already when a late thumb asked for more. The body takes the skis along at
    /// two thirds of its own speed.
    fn lacks(&self, s: &Skier, hop: &Hop) -> f64 {
        let alone = hop.tucked || hop.side != 0.0 && self.loose > 0.0;
        if hop.swap || !alone || hop.time > self.tune.pop[1] {
            return 0.0;
        }
        fmax(2.0 / 3.0 * hop.up - s.velocity().dot(self.frame.up), 0.0)
    }

    /// Seconds until a hop brings the skis down to the rail again.
    fn down(&self, s: &Skier, hop: &Hop) -> f64 {
        let gn = G * self.frame.up.y;
        if self.loose > 0.0 {
            let rise = s.velocity().dot(self.frame.up) + self.lacks(s, hop);
            return (rise + sqrt(rise * rise + 2.0 * gn * fmax(self.high, 0.0))) / gn;
        }
        // The legs push for a while, and then take the skis along at two thirds of the
        // speed of the body.
        fmax(0.15 + 4.0 / 3.0 * hop.up / gn - hop.time, 0.2)
    }

    /// Sends a pop to the side that the left stick picked for it, past the edge of the rail
    /// before the skis are down again.
    fn send(&self, s: &Skier, rail: &Rail, seen: &Seen, mut hop: Hop) -> Hop {
        let t = &self.tune;
        let side = self.pick.side;
        if hop.swap || side == 0.0 {
            return hop;
        }
        let across = rail.half() + 0.3 - side * seen.side;
        if hop.aside == 0.0 {
            if hop.exit == Exit::Pop {
                hop.up = fmax(hop.up, fmin(t.pop[3] * (across + 0.3), t.pop[0]));
            }
            // Who comes down past the end anyway goes straight on.
            let far = fmax(self.speed * self.down(s, &hop), 0.01);
            let [none, all] = t.short;
            hop.aside = side * smoothstep(none, all, (rail.length() - self.s) / far);
            if hop.aside == 0.0 {
                return hop;
            }
        }
        let speed = across / fmax(self.down(s, &hop) - 0.05, 0.1);
        // A rail that bends toward that side comes after the skier.
        let bend = side * seen.frame.bend.dot(seen.frame.left) * self.speed * self.speed;
        let speed = clamp(speed, t.pop[2], t.pop[4]) + fmax(bend, 0.0) * t.inside;
        hop.side = hop.aside * fmax(speed, hop.side / hop.aside);
        hop
    }

    /// A pop, a small hop that takes the skis past straight, or down from a rail that a
    /// skier has come to a stop on.
    fn jump(&mut self, s: &Skier, rail: &Rail, seen: &Seen) {
        let t = self.tune;
        self.hop = self.hop.map(|hop| self.send(s, rail, seen, hop));
        // Skis that swing past straight on a narrow rail are light, and lie along it with
        // nothing to push off from. The player cannot know of either, so a pop comes at once
        // all the same.
        let across = !rail.narrow() || fabs(sin(self.turning.yaw)) > 0.5;
        let light = rail.narrow() && self.loose > 0.0 || self.hop.is_some();
        let pops = self.asked > 0.0 && !self.flies();
        let ready = self.hop.is_none() && self.loose == 0.0 && self.time > 0.05;
        if !(ready || light && pops) {
            return;
        }
        let hop = if pops {
            self.asked = 0.0;
            let tucked = self.loose > 0.0 || !across;
            Hop {
                time: if tucked { SPARED } else { 0.0 },
                up: t.pop[0] * self.charge,
                exit: Exit::Pop,
                tucked,
                ..Hop::default()
            }
        } else if fabs(self.speed) < 0.6 && self.time > 0.3 {
            // To the side of the stick, and to the left without it.
            let side = self.turning.side();
            self.pick.side = if side == 0.0 { 1.0 } else { side };
            Hop {
                up: t.stopped,
                exit: Exit::Side,
                ..Hop::default()
            }
        } else if rail.narrow() && self.stood > t.settle && self.turning.passes() {
            Hop {
                up: t.skip,
                swap: true,
                ..Hop::default()
            }
        } else {
            return;
        };
        self.hop = Some(hop);
    }

    /// On a rail.
    fn ride(&mut self, s: &Skier, rail: &Rail, input: &InputFrame, dt: f64) {
        let seen = see(s, rail, Some(self.s));
        self.s = seen.s;
        self.frame = seen.frame;
        self.speed = seen.velocity.dot(seen.frame.along);
        self.turning
            .read(&self.swing(s, rail), -input.steer(), rail.narrow(), dt);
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
        self.jump(s, rail, &seen);
        if let Some(hop) = &mut self.hop {
            hop.time += dt;
            let rising = s.velocity().dot(seen.frame.up);
            // Legs that are long already cannot push, but they can pull the feet up.
            hop.tucked |= hop.swap && (rising > 0.6 * hop.up || hop.time > t.tucks);
            if hop.time > 2.0 * t.pop[1] && self.loose == 0.0 {
                // It did not get off the rail. Let go of the skis again.
                self.hop = None;
            }
        }
        if let Some(hop) = self.hop.filter(|h| h.side != 0.0) {
            let now = s.velocity().dot(seen.frame.left);
            let path = t.way(s.velocity(), seen.frame.along);
            let square = seen.frame.up.cross(path).normalize_or_zero();
            let most = 2.0 * t.pull[1];
            self.pull = square * clamp((hop.side - now) / 0.05, -most, most);
        } else if self.loose > 0.02 {
            // Hold a bounce, a hop, a light ski that turns and a pop straight up over the
            // rail.
            let aside = s.velocity().dot(seen.frame.left);
            let pull = 60.0 * (self.slot - seen.side) - 14.0 * aside;
            self.pull = seen.frame.left * clamp(pull, -t.pull[1], t.pull[1]);
        }
        if self.hop.is_none_or(|h| h.side == 0.0) {
            // Skis that are light in a turn or a hop cannot push off from a rail that bends
            // away. What they lack for that is made up for.
            let bend = seen.frame.bend.dot(seen.frame.left) * self.speed * self.speed;
            let load = (self.load[0] + self.load[1]) / (s.mass() * G);
            let push = bend * fmax(1.0 - load, 0.0);
            self.pull += seen.frame.left * clamp(push, -t.pull[1], t.pull[1]);
        }

        let lacks = self.hop.map_or(0.0, |h| self.lacks(s, &h));
        self.pull += seen.frame.up * fmin(lacks / 0.03, 40.0);

        let body = (s.upper.com() * s.upper.mass + s.pelvis.com() * s.pelvis.mass)
            / (s.upper.mass + s.pelvis.mass);
        let off = body - seen.feet;
        // Off the lean that a bend in the rail asks for.
        let turn = seen.frame.bend.dot(seen.frame.left) * self.speed * self.speed;
        self.lean = atan2(off.dot(seen.frame.left), off.dot(seen.frame.up))
            - atan2(turn, G * seen.frame.up.y);
        // When the skier is hanging far to the side the bar can't pull
        // the skis back under them as hard as when they are balanced.
        self.release = if s.tune.rail_release && rail.narrow() {
            0.75 * smoothstep(0.5 * t.lost, 0.9 * t.lost, fabs(self.lean))
        } else {
            0.
        };
        self.high = seen.high;
        self.turn = rail.at(seen.s + self.speed * t.foresight).bend;

        // A pop straight up comes back from farther out, where the rail bends away below it.
        let straight = self.flies() && self.hop.is_none_or(|h| h.side == 0.0);
        let beside = fabs(seen.side) > rail.half() + if straight { OVERHANG } else { 0.12 };
        let gone = self.loose > 0.05;
        let exit = if fabs(self.lean) > t.lost {
            Some(Exit::Lost)
        } else if seen.s > rail.length() - 0.02 || seen.s < -0.3 {
            Some(self.hop.map_or(self.exit, |h| h.exit))
        } else if beside && gone || seen.high < -0.08 {
            // A pop straight up can still come down beside a rail that bends.
            let lost = if self.exit == Exit::Pop {
                Exit::Pop
            } else {
                Exit::Lost
            };
            Some(self.hop.map_or(lost, |h| h.exit))
        } else {
            None
        };
        if let Some(exit) = exit {
            self.exit = exit;
            self.moment = Some(Moment::Off(exit));
            self.rest = 0.6;
            self.back = Some(self.turning.leave(exit != Exit::Lost));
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

    /// Upward speed that a pop over the end still lacks, m/s.
    fn short(&self, s: &Skier, hop: &Hop) -> f64 {
        fmin(hop.up, self.tune.late[1]) - s.velocity().dot(self.frame.up)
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
        let Some(mut hop) = self.hop.take() else {
            return DVec3::ZERO;
        };
        hop.time += dt;
        let up = self.frame.up.reject_from(s.velocity().normalize_or_zero());
        let short = self.short(s, &hop);
        if hop.swap || hop.time > t.pop[1] || self.exit == Exit::Lost || short < 0.1 {
            return DVec3::ZERO;
        }
        self.hop = Some(hop);
        up * clamp(short / 0.03, 0.0, 40.0)
    }

    /// In the air beside or past a rail: skis back along the way ahead.
    fn come_down(&mut self, s: &Skier, terrain: &dyn Terrain) {
        let t = &self.tune;
        let v = s.velocity();
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let ground = terrain.surface(feet.x + 0.2 * v.x, feet.z + 0.2 * v.z);
        let n = ground.normal();
        let rail = terrain.rails()[self.rail].at(self.s).along;
        let along = t.way(v, rail).reject_from(n).normalize_or(rail);
        // Ease the stance round, and keep the skis where they are meanwhile.
        let old = self.frame;
        let up = old.up.lerp(n, 0.02).normalize();
        let along = old.along.lerp(along, 0.02).reject_from(up).normalize();
        let left = up.cross(along);
        self.turning.yaw -= atan2(along.dot(old.left), along.dot(old.along));
        self.frame = Frame {
            p: feet,
            along,
            up,
            left,
            bend: DVec3::ZERO,
        };
        self.speed = v.dot(along);
        self.turn = DVec3::ZERO;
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

    fn swing(&self, s: &Skier, rail: &Rail) -> GrindTuning {
        // Pressing the bases into the rail slows both the wind-up and
        // check. Predict the run-out with the same torque as the turn.
        let mut t = self.tune;
        let load = (self.load[0] + self.load[1]) / (s.mass() * G);
        // A short takeoff winds up before the feet leave. Release the
        // resistance in advance so the spin can carry through the lip.
        let left = (rail.length() - self.s) / fmax(1., self.speed);
        let planted = smoothstep(0.45, 0.85, left);
        t.swing[1] *= 1. - s.tune.grind_drag * clamp(load, 0., 1.) * planted;
        t
    }

    /// Turns the skis, and straightens them before the end and on the way down beside it.
    fn turn_skis(&mut self, s: &Skier, rail: &Rail, dt: f64) {
        let t = &self.swing(s, rail);
        let mut until = f64::INFINITY;
        if self.mode == Mode::On {
            let speed = fmax(self.speed, 1.0);
            let left = (rail.length() - self.s) / speed;
            // Skis that hop past straight leave the end on the way up or down. That makes
            // up to a third of the time to the snow.
            let falls = if self.loose > 0.0 { G * left } else { 0.0 };
            let rise = s.velocity().dot(self.frame.up) - falls;
            let soon = clamp(1.0 - left / self.tune.foresees, 0.0, 1.0);
            until = left + rail.fall(speed, rise * soon);
            let late = self.turning.late(t, until);
            if self.hop.is_some_and(|h| h.side != 0.0) {
                self.turning.unwind(t, f64::INFINITY);
            } else if late {
                self.turning.trail(t, until);
            } else if left < t.unwind {
                self.turning.unwind(t, until);
            }
            if self.flies() {
                until = f64::INFINITY;
            }
        }
        let comes = self.mode == Mode::Aim;
        if comes && rail.narrow() {
            until = self.due;
        }
        let over_lip = comes && self.s < -0.35 && !self.popped;
        self.turning.step(t, over_lip, until, comes, dt);
        self.light = if self.mode == Mode::On && rail.narrow() {
            self.turning.light()
        } else {
            0.0
        };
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

    /// Direction of the skis, and across them to the skier's left.
    fn ski_axes(&self) -> [DVec3; 2] {
        let (c, d) = (cos(self.turning.yaw), sin(self.turning.yaw));
        let f = &self.frame;
        [f.along * c + f.left * d, f.left * c - f.along * d]
    }

    /// A turn goes on from the rail into the air.
    pub(crate) fn carries(&self) -> bool {
        self.mode == Mode::Away && self.turning.carries
    }

    /// That turn was let go, and the skis come into line for the snow.
    pub(crate) fn lines_up(&self) -> bool {
        self.mode == Mode::Away && self.turning.caught
    }

    pub fn snap(&self, terrain: &dyn Terrain) -> GrindSnap {
        if self.mode == Mode::Free && self.weight == 0.0 {
            return GrindSnap::default();
        }
        let Some(rail) = terrain.rails().get(self.rail) else {
            return GrindSnap::default();
        };
        let ski = self.ski_axes()[0];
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
