//! Riding pipes, bowls and quarterpipes.
//!
//! Only on the shapes of [`crate::transition`] and in the air above them. It adds
//! what a skier there does without thinking and one stick cannot say:
//!
//! - stand against the pull of the bend and square to the wall,
//! - fold and stretch the legs at the right time, which keeps the speed up,
//! - leave the lip pointing up and a little down the pipe, and not over the deck,
//! - turn in the air so that the skis come down pointing back into the pipe.
//!
//! Speed comes from the slope and from the legs. The hand turns the skier in the
//! air and moves the place of landing toward or away from the wall. It never
//! pulls along the way they are going.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use super::air::{attitude, carry, turned};
use super::tricks::{Air, Wall};
use super::{Skier, SkierTuning};
use crate::math::{
    G, PI, asin, atan2, clamp, cos, fabs, fmax, fmin, lerp, look_rotation, sin, smoothstep, sqrt,
};
use crate::ski::Body;
use crate::terrain::Terrain;
use crate::transition::Spot;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RideTuning {
    /// Level share of the wall's normal at which the skier starts to let the wall
    /// bend their way, and does so fully, and how much they still hold against it.
    pub holds: [f64; 3],
    /// Direction over the lip without a key and with one held, degrees up from
    /// straight down the pipe.
    pub leave: [f64; 2],
    /// Farthest from straight down the pipe a held key turns the skier on the way
    /// to the next wall, degrees: when much too slow to fly as high as they aim,
    /// when just right and when much too fast. Straighter down gives speed.
    pub cross: [f64; 3],
    /// Steepness of a wall, degrees, from which a skier begins to fly off its lip,
    /// and always does. On a gentler one they would come down behind it, so they
    /// turn on the wall instead, and cross the floor so that they get this share
    /// of the way up it.
    pub sheer: [f64; 3],
    /// Stick for each radian off those.
    pub steer: f64,
    /// Pull of the bend, g, from which a turn across the floor waits, and that
    /// stops it.
    pub wait: [f64; 2],
    /// Seconds before the foot of the next wall at which a turn across the floor
    /// begins to end, and is over.
    pub ready: [f64; 2],
    /// Height over the lip the legs work toward, m and at most this share of the
    /// wall, and how much too fast or too slow at the foot of the wall makes them
    /// work fully, m/s.
    pub aim: [f64; 2],
    pub effort: f64,
    /// Leg lengths: folded and stretched, m, and the usual one in the air.
    pub legs: [f64; 3],
    /// Metres under the lip where the legs fold and where they push off.
    pub pop: [f64; 2],
    /// The same for a hop off the wall when the lip is out of reach: speed up the
    /// wall at which the legs fold and push, m/s, and how long the push is, m.
    pub hop: [f64; 3],
    /// Level distance of the body from the lip on the way back down, m, how far
    /// under the lip it should have that, m, and the hardest pull toward it, g.
    pub land: [f64; 3],
    /// How upright the skier gets in the middle of a flight, as a share of the
    /// way from the wall's normal to plumb.
    pub upright: f64,
    /// How far the skier leans back up the wall at the landing, rad, and how fast
    /// they already turn with the bend, rad/s.
    pub greet: [f64; 2],
    /// Keeping the body with the bend, so that it does not topple as the wall turns
    /// up or away under the skis: lean along the way they are going, and to the
    /// side of what the turn asks for, that is left alone, rad, how firmly the rest
    /// is taken back, 1/s² and 1/s, and the hardest, rad/s².
    pub catch: [f64; 5],
    /// Pull of slope and bend together, g, from which all that grows with it. A
    /// body topples faster the harder it is pressed into the snow.
    pub heavy: f64,
    /// Level share of the wall's normal at which the skier begins to stand square to
    /// the wall instead of leaning into the turn, and does so fully.
    pub stand: [f64; 2],
    /// Seconds that this goes on after the bend.
    pub calm: f64,
    /// Legacy recordings carried the skier to the next wall between these
    /// angles in degrees. Zero disables automatic steering across and out.
    pub carry: [f64; 2],
    /// Metres before the walls of a pipe sink at its end from which the skier begins
    /// to be turned down and out of it, and always is, and how far off straight
    /// down they may still go there, degrees.
    pub exit: [f64; 3],
    /// Turning in the air: how firmly the body follows, 1/s and 1/s, and the
    /// hardest it is turned, rad/s².
    pub turn: [f64; 3],
    /// How fast the stick swings the skis in the air, rad/s.
    pub swing: f64,
    /// A trick over the lip: how long before it the flick up may come, s, and how long
    /// after it the stick has to be over still, s. Otherwise it is only for the height.
    ///
    /// Runs from before 25 December have no such numbers. There nothing started a trick.
    #[serde(default = "no_flick")]
    pub flick: f64,
    pub held: f64,
    /// Minimum flight for a turn over the lip, s. A short unweighting
    /// halfway up a wall must not spend the throw. Old logs had no limit.
    #[serde(default)]
    pub trick_air: f64,
    /// The pace of a spin there, of one against the turn of a plain air, and of a flip:
    /// how much of the flight is left out, s, the pace over the one that would just come
    /// round in the rest, and the slowest and the fastest, in a tuck, rad/s. Round is for
    /// a spin a whole turn more than a plain air, and against that only the long way.
    pub spin: [f64; 4],
    pub against: [f64; 4],
    pub flip: [f64; 4],
    /// The half turn of a plain air during a flip: how much of the flight is left out, s,
    /// and the pace over the one that would just do it in the rest.
    pub half: [f64; 2],
    /// Tidying a spin up for the landing: hardest torque, rad/s², and the miss up to which it
    /// does so and past which it does nothing, rad.
    pub tidy: [f64; 3],
    /// A flight that has gone far out over the deck, past everything the wall owns, is
    /// still that flight, and a trick in it goes on. Runs from before 26 December forgot
    /// both there, in the middle of the air.
    #[serde(default)]
    pub beyond: bool,
    /// Keep the rider's stance through a pipe entrance and treat a drop
    /// from its deck as ordinary air. Older runs forced a wall turn.
    #[serde(default)]
    pub free_entry: bool,
    /// After a trick on a wall: how far the skis may be across the path, rad, until the
    /// help with the balance begins to let go, and has done so.
    pub across: [f64; 2],
}

/// Longer after the lip than any trick may start.
fn no_flick() -> f64 {
    -10.0
}

impl Default for RideTuning {
    fn default() -> Self {
        Self {
            swing: 1.2,
            flick: 0.6,
            held: 0.1,
            trick_air: 0.8,
            spin: [0.35, 1.17, 2.5, 7.0],
            against: [0.35, 1.05, 1.8, 7.0],
            flip: [0.45, 1.085, 2.2, 7.5],
            half: [0.4, 1.2],
            tidy: [9.0, 0.25, 0.4],
            beyond: true,
            free_entry: true,
            across: [0.5, 0.7],
            holds: [0.88, 0.45, 0.25],
            leave: [72.0, 58.0],
            cross: [62.0, 71.0, 80.0],
            sheer: [60.0, 72.0, 0.5],
            steer: 3.0,
            wait: [2.0, 7.0],
            ready: [0.55, 0.2],
            aim: [2.4, 0.45],
            effort: 2.0,
            legs: [0.64, 0.87, 0.72],
            pop: [2.4, 0.9],
            hop: [4.0, 1.8, 0.07],
            land: [1.02, 0.45, 0.25],
            upright: 0.9,
            greet: [0.18, 0.8],
            catch: [0.28, 0.1, 60.0, 8.0, 30.0],
            heavy: 2.2,
            stand: [0.6, 0.25],
            calm: 0.5,
            carry: [0.0, 0.0],
            exit: [14.0, 2.0, 20.0],
            turn: [10.0, 18.0, 30.0],
        }
    }
}

/// Only a skier supported on the outside deck can drop in. A reversal
/// just below the lip still gets the ordinary wall catch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Entry {
    #[default]
    Other,
    Pipe,
    Deck,
    Dropping,
}

/// A flight from the wall back to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Flight {
    /// Seconds since the lip and until the snow.
    since: f64,
    left: f64,
    /// Square to the wall at the lip and where the skis will come down.
    from: DVec3,
    to: DVec3,
    /// Direction of the skis at both, radians up the wall from straight along it.
    angles: [f64; 2],
    /// Keep the takeoff stance through the landing.
    #[serde(default)]
    switch: bool,
    /// Along the wall, the way the tips point.
    along: DVec3,
    /// Pull that lines the landing up, m/s².
    drift: DVec3,
    /// Turning asked of the whole skier, rad/s.
    spin: DVec3,
    /// Ticks to the next look ahead.
    look: u32,
    /// A trick turns the skier, and nothing else does.
    trick: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ride {
    /// Push of the bend on the body, m/s².
    pub press: f64,
    /// Share of the slope across the skis that the skier does not hold against.
    pub gives: f64,
    /// Steering requested on the snow, limited by grip and the way off the lip.
    pub stick: Option<f64>,
    /// Wanted leg length, m, and how briskly to stretch, 0 to 1.
    pub legs: Option<[f64; 2]>,
    /// Up for the body in the air, and square to the wall it left.
    pub up: Option<DVec3>,
    /// Turning of the whole skier that keeps them with the bend, rad/s², and how
    /// much a bend shakes them now, 0 to 1.
    tip: DVec3,
    shaken: f64,
    flight: Option<Flight>,
    #[serde(default)]
    entry: Entry,
    /// How fast the last flight ended straight into the snow, m/s, if that was on the
    /// deck or the flat floor and not on a wall.
    pub missed: f64,
}

impl Ride {
    /// Whether the skier is on a curved wall or in the air over one.
    pub fn on(&self) -> bool {
        self.stick.is_some() || self.up.is_some()
    }

    pub(super) fn keeps_stance(&self) -> bool {
        self.entry != Entry::Other
    }

    /// Wall angles follow travel, but the boots point the other way in switch.
    fn direction(&self, s: &Skier) -> f64 {
        if self.keeps_stance() {
            s.tricks.direction()
        } else {
            1.0
        }
    }

    /// Seconds in the air so far and to come, if the skier has left a lip.
    pub fn flight(&self) -> Option<[f64; 2]> {
        self.flight.map(|f| [f.since, f.left])
    }

    /// The flight as a trick needs to know it.
    pub(super) fn air(&self, t: &RideTuning) -> Option<Air> {
        self.flight.as_ref().map(|f| f.air(t))
    }

    /// What the hidden hand adds in the air, m/s².
    pub fn drift(&self) -> DVec3 {
        self.flight.map_or(DVec3::ZERO, |f| f.drift)
    }

    pub fn step(&mut self, s: &Skier, stick: f64, terrain: &dyn Terrain, dt: f64) {
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let spot = terrain.shapes().and_then(|all| all.spot(feet));
        let Some(spot) = spot.filter(|p| p.top > 0.8) else {
            if self.goes_on(s, terrain, dt) {
                return;
            }
            if *self != Self::default() {
                *self = Self::default();
            }
            return;
        };
        let t = &s.tune.ride;
        let velocity = s.velocity();
        let load = s.skis[0].report.load + s.skis[1].report.load;
        let climb = velocity.dot(spot.up);
        let pipe = t.free_entry && spot.across.is_finite();
        let mut landed = false;
        match &mut self.flight {
            None if pipe && self.entry == Entry::Dropping => {
                // A tail can brush the lip while the feet are clear and
                // moving away from the wall. That isn't a landing.
                let leaving = spot.off > 0.08 && velocity.dot(spot.normal) > 0.0;
                if load <= 60.0 || leaving {
                    return;
                }
                self.entry = Entry::Pipe;
                landed = true;
            }
            None => {
                // Over the edge, or thrown off below it.
                let clear = load < 30.0 && spot.off > 0.02;
                self.entry = if !pipe {
                    Entry::Other
                } else if load > 60.0 && spot.inside < -0.5 {
                    Entry::Deck
                } else if self.entry == Entry::Deck
                    && spot.over > -0.5
                    && climb < 0.0
                    && velocity.dot(spot.out) < 0.0
                {
                    // Ordinary air until contact, even over the opposite wall.
                    if clear {
                        *self = Self {
                            entry: Entry::Dropping,
                            ..Self::default()
                        };
                        return;
                    }
                    Entry::Deck
                } else {
                    Entry::Pipe
                };
                let gone =
                    spot.to_lip < 0.0 && climb > 0.8 && spot.over < 3.0 && spot.inside > -1.0;
                // Or hopped off the wall near the highest point.
                let hopped = clear && spot.normal.y < 0.5 && climb < t.hop[1] + 0.3;
                if gone
                    || hopped
                    || clear && spot.off > 0.08 && (spot.normal.y < 0.8 || spot.over > 0.0)
                {
                    self.flight = Flight::begin(s, &spot, terrain, self.direction(s));
                    self.missed = 0.0;
                }
            }
            Some(f) => {
                f.since += dt;
                f.left -= dt;
                // Brushing the lip with a tail is not a landing.
                let there = f.left < 0.12 || f.since > 0.25 && spot.normal.dot(f.to) > 0.85;
                let down = load > 60.0 && there;
                if down || f.left < -0.3 {
                    landed = true;
                    self.flight = None;
                }
            }
        }
        if landed && (spot.along <= 0.0 || spot.to_lip < -0.5) {
            self.missed = fmax(-velocity.dot(spot.normal), 0.0);
        }
        self.press = 0.0;
        self.gives = 0.0;
        self.stick = None;
        self.legs = None;
        self.up = None;
        self.tip = DVec3::ZERO;
        if self.flight.is_some() {
            self.fly(s, terrain, dt);
            return;
        }
        let ankles = s.feet[0].velocity.lerp(s.feet[1].velocity, 0.5);
        let climb = ankles.dot(spot.up);
        // The body rides on a tighter circle than the skis.
        let pull = spot.bend * climb * climb * (1.0 - 0.9 * spot.bend);
        // Over a rounded lip it lifts them, but there is always some weight left
        // to balance on while the skis touch.
        self.press = fmax(pull, -0.6 * G * spot.normal.y);
        let [from, to, least] = t.holds;
        self.gives = (1.0 - least) * smoothstep(from, to, spot.normal.y);
        self.stick = Some(steer(t, &spot, ankles, stick) * self.direction(s));
        let bent = smoothstep(0.15, 0.6, spot.bend * climb * climb / G);
        let sheer = smoothstep(t.stand[0], t.stand[1], spot.normal.y);
        self.shaken = fmax(fmax(bent, sheer), self.shaken - dt / t.calm);
        self.tip =
            catch(t, s, &spot, ankles, climb, self.direction(s)) * (self.shaken * s.tricks.held());
        self.legs = Some(legs(t, &s.tune, &spot, ankles, s.velocity().length()));
    }

    /// A flight past the end of everything that belongs to a wall goes on until the
    /// skis are on some snow. False if there is none.
    fn goes_on(&mut self, s: &Skier, terrain: &dyn Terrain, dt: f64) -> bool {
        let load = s.skis[0].report.load + s.skis[1].report.load;
        let Some(f) = self.flight.as_mut().filter(|_| s.tune.ride.beyond) else {
            return false;
        };
        f.since += dt;
        f.left -= dt;
        if load > 60.0 || f.left < -0.3 {
            return false;
        }
        self.stick = None;
        self.fly(s, terrain, dt);
        true
    }

    /// How the body is held and turned in the air.
    fn fly(&mut self, s: &Skier, terrain: &dyn Terrain, dt: f64) {
        let t = &s.tune.ride;
        let Some(f) = &mut self.flight else {
            return;
        };
        f.fly(s, terrain, dt);
        let trick = s.tricks.up();
        f.trick = trick.is_some();
        self.up = Some(trick.unwrap_or_else(|| f.up(t, f.phase())));
        // Folded in the air, and reaching for the snow at the end.
        let reach = smoothstep(0.32, 0.12, f.left);
        self.legs = Some([
            lerp(t.legs[2], lerp(t.legs[2], t.legs[1], 0.75), reach),
            0.6,
        ]);
    }

    /// Force and torque of the hidden hand on one body in the air. `rest` is the
    /// middle and the velocity of the whole skier.
    pub fn turns(&self, t: &RideTuning, body: &Body, rest: (DVec3, DVec3)) -> (DVec3, DVec3) {
        let arm = body.com() - rest.0;
        let Some(f) = &self.flight else {
            let q = body.pose.q;
            let torque = q * (body.inertia * (q.conjugate() * self.tip));
            return (self.tip.cross(arm) * body.mass, torque);
        };
        if f.trick {
            return (DVec3::ZERO, DVec3::ZERO);
        }
        let [_, quick, most] = t.turn;
        let ease = smoothstep(0.0, 0.12, f.since);
        carry(body, f.spin, rest, [quick, most], ease)
    }
}

/// How hard to turn the skier so that they stay with the bend, rad/s².
fn catch(t: &RideTuning, s: &Skier, spot: &Spot, v: DVec3, climb: f64, direction: f64) -> DVec3 {
    let ahead = v.reject_from(spot.normal).normalize_or(DVec3::ZERO);
    let [slack, aside, firm, calm, most] = t.catch;
    let pull = spot.normal.y + spot.bend * climb * climb / G;
    let more = fmax(pull / t.heavy, 1.0);
    let (firm, calm, most) = (firm * more, calm * sqrt(more), most * more);
    // Pitching forward turns round this.
    let axis = spot.normal.cross(ahead);
    let bend = spot.normal.cross(-spot.up) * (spot.bend * climb);
    let feet = (s.ankle(0) + s.ankle(1)) * 0.5;
    let body = (s.com() - feet).normalize_or(spot.normal);
    let trunk = (s.upper.velocity - v) / fmax((s.upper.com() - feet).dot(spot.normal), 0.4);
    let back = |lean: f64, slack: f64, rate: f64| {
        let over = lean - clamp(lean, -slack, slack);
        clamp(
            -over * firm - rate * calm * fmin(fabs(over) * 10.0, 1.0),
            -most,
            most,
        )
    };
    let right = ahead.cross(spot.normal);
    // Nothing to lean on where the wall stands up straight.
    let lean = s.control.lean * direction * smoothstep(t.stand[1], t.stand[0], spot.normal.y);
    let side = body.dot(right) - sin(lean);
    axis * back(body.dot(ahead), slack, trunk.dot(ahead) - bend.dot(axis))
        + ahead * back(side, aside, trunk.dot(right) - bend.dot(ahead))
}

/// Angle of a direction along the wall: 0 down the pipe, positive up the wall.
fn angle(spot: &Spot, v: DVec3) -> f64 {
    atan2(v.dot(spot.up), v.dot(spot.down))
}

/// Let go to coast. Keep the grip and takeoff limits, but the skier can
/// always choose a different wall or turn back down the pipe.
fn steer(t: &RideTuning, spot: &Spot, v: DVec3, stick: f64) -> f64 {
    let speed = v.length();
    if speed < 2.0 || spot.top < 0.8 {
        return stick;
    }
    if t.carry[1] <= 0.0 {
        let turn = keep(t, spot, v, stick);
        let way = angle(spot, v);
        let side = spot.normal.cross(spot.down).dot(spot.up);
        if way * turn * side <= 0.0 {
            return turn;
        }
        // Throwing the skis straight down the fall line while traversing
        // hard into the next transition takes load off the inside edges.
        // Soften the response there without changing its sign.
        let across = smoothstep(0.60, 0.82, fabs(way)) * smoothstep(3., 8., speed);
        let floor = 1.0 - smoothstep(0.04, 0.32, spot.height / spot.top);
        let bank = sheer(t, spot) * smoothstep(0., t.exit[0], spot.left);
        return turn * (1. - 0.84 * across * floor * bank);
    }
    // Runs recorded before manual steering store the old angles. Preserve
    // the original path when replaying them from their saved tuning.
    // Positive turns up the wall, toward it.
    let left = spot.normal.cross(spot.down).dot(spot.up);
    let toward = -left.signum();
    let way = angle(spot, v);
    let on_wall = smoothstep(0.05, 0.3, spot.height / spot.top);
    let deg = PI / 180.0;
    // On the way across they go on to the other wall, whatever the stick says.
    // Up there it counts again.
    let going = smoothstep(t.carry[0] * deg, t.carry[1] * deg, fabs(way));
    let low = if way > 0.0 { 1.0 - on_wall } else { 1.0 };
    let carried = going * low * sheer(t, spot);
    let ahead = toward * way.signum();
    let [from, to, most] = t.exit;
    // Whoever goes up steeply there flies once more.
    let flat = smoothstep(55.0 * deg, 40.0 * deg, fabs(way));
    // Turning takes some push from the snow, and there is none where it stands up.
    let flat = flat * smoothstep(t.stand[1], t.stand[0], spot.normal.y);
    let ending = smoothstep(from, to, spot.left) * fmax(low, flat);
    if ending > 0.0 {
        let room = (most * deg - fabs(way)) * t.steer;
        let out = ahead * fmax(fmin(stick * ahead, room), -1.0);
        return lerp(keep(t, spot, v, stick), out, ending);
    }
    if stick * ahead <= 0.0 && carried > 0.0 {
        let own = if on_wall > 0.0 || carried < 1.0 {
            keep(t, spot, v, stick)
        } else {
            0.0
        };
        return lerp(own, keep(t, spot, v, ahead), carried);
    }
    keep(t, spot, v, stick)
}

/// The stick as asked for, but not farther than that way.
fn keep(t: &RideTuning, spot: &Spot, v: DVec3, stick: f64) -> f64 {
    if stick == 0.0 {
        return stick;
    }
    let speed = v.length();
    let left = spot.normal.cross(spot.down).dot(spot.up);
    let toward = -left.signum();
    let way = angle(spot, v);
    let ask = stick * toward;
    let deg = PI / 180.0;
    let climbing = v.dot(spot.up) > 0.0;
    let on_wall = smoothstep(0.05, 0.3, spot.height / spot.top);
    let sheer = sheer(t, spot);
    let room = if climbing && ask < 0.0 {
        // Turning down the pipe on the way up. What will be left at the lip?
        let up = v.dot(spot.up);
        let rest = left_at_lip(spot, up);
        if rest <= 1.0 {
            // It takes some push from the snow to turn at all.
            return stick * smoothstep(0.35, 0.6, spot.normal.y);
        }
        let leave = sqrt(rest);
        let time = fmax(spot.to_lip, 0.0) / (0.5 * (up + leave));
        let along = v.dot(spot.down) + G * fmax(-spot.down.y, 0.0) * time;
        let least = lerp(t.leave[0], t.leave[1], fabs(ask)) * deg;
        lerp(1.0, atan2(leave, along) - least, on_wall * sheer)
    } else if ask * way > 0.0 || fabs(way) < 0.35 {
        // Going on turning across the pipe, but not back up it.
        let [from, to] = t.ready;
        let left = if climbing {
            fmax(-spot.along, 0.0)
        } else {
            spot.across + spot.along
        };
        let time = left / fmax(fabs(v.dot(spot.up)), 0.5);
        let [slow, right, fast] = t.cross;
        let work = short_of_speed(t, spot, speed);
        let cross = if work > 0.0 {
            lerp(right, slow, work)
        } else {
            lerp(right, fast, -work)
        };
        let pull = spot.bend * v.dot(spot.up) * v.dot(spot.up) / G;
        // Up this wall there is only the rest of it. Across the floor there is
        // all of the next one.
        let (rest, speed) = if ask > 0.0 {
            (t.sheer[2] * spot.top - spot.height, speed)
        } else {
            (
                t.sheer[2] * spot.top,
                sqrt(speed * speed + 2.0 * G * spot.height),
            )
        };
        let gentle = asin(fmin(sqrt(2.0 * G * fmax(rest, 0.0)) / speed, 0.94));
        (lerp(gentle, cross * deg, sheer) - way * ask.signum())
            * smoothstep(to, from, time)
            * smoothstep(t.wait[1], t.wait[0], pull)
    } else {
        return stick;
    };
    stick.signum() * clamp(room * t.steer, 0.0, fabs(stick))
}

/// Whether this is a wall to fly from, 1, or a bank to turn on, 0.
fn sheer(t: &RideTuning, spot: &Spot) -> f64 {
    let deg = PI / 180.0;
    smoothstep(t.sheer[0] * deg, t.sheer[1] * deg, spot.steep)
}

/// How much too slow the skier is to get as high over the lip as they aim, from
/// -1, far too fast, to 1.
fn short_of_speed(t: &RideTuning, spot: &Spot, speed: f64) -> f64 {
    let foot = sqrt(speed * speed + 2.0 * G * spot.height);
    // Up a gentle wall they only want to get part of the way.
    let aim = lerp(
        (t.sheer[2] - 1.0) * spot.top,
        fmin(t.aim[0], t.aim[1] * spot.top),
        sheer(t, spot),
    );
    let want = sqrt(2.0 * G * (spot.top + aim)) / sin(65.0 * PI / 180.0);
    clamp((want - foot) / t.effort, -1.0, 1.0)
}

/// Square of the speed that is left at the lip, m²/s², going up the wall at `up`.
fn left_at_lip(spot: &Spot, up: f64) -> f64 {
    up * up - 2.0 * G * fmax(spot.top - spot.height, 0.0)
}

/// Leg length and how briskly to get there. Stretching against the pull of the
/// bend gives speed, and folding there takes it.
fn legs(t: &RideTuning, tune: &SkierTuning, spot: &Spot, v: DVec3, speed: f64) -> [f64; 2] {
    let [folded, long, _] = t.legs;
    let rest = tune.leg[1];
    let climb = v.dot(spot.up);
    let work = short_of_speed(t, spot, speed);
    let low = lerp(rest, folded, fabs(work));
    let high = lerp(rest, long, fabs(work));
    // Through the bend: from low to high to gain, from high to low to lose.
    let share = spot.along / fmax(spot.along + spot.to_lip, 0.1);
    let through = smoothstep(0.06, 0.62, if climb > 0.0 { share } else { 1.0 - share });
    let through = if climb > 0.0 {
        through
    } else {
        smoothstep(0.38, 0.94, 1.0 - share)
    };
    let bend = if work > 0.0 {
        lerp(low, high, through)
    } else {
        lerp(high, low, through)
    };
    // Fold again where nothing presses, and push off at the lip.
    let [fold, push] = t.pop;
    if left_at_lip(spot, climb) < 1.0 && spot.normal.y < 0.5 && climb > 0.0 {
        let near = smoothstep(t.hop[0], t.hop[0] - 1.0, climb);
        let off = smoothstep(t.hop[1] + 0.1, t.hop[1] - 0.1, climb);
        let low = 0.5 * (folded + rest);
        return [lerp(lerp(bend, low, near), low + t.hop[2], off), 0.5];
    }
    if climb > 1.0 {
        let near = smoothstep(fold + 1.2, fold, spot.to_lip);
        let off = smoothstep(push + 0.05, push - 0.05, spot.to_lip);
        let length = lerp(lerp(bend, lerp(folded, rest, 0.5), near), long, off);
        return [length, fmax(0.4, off)];
    }
    [bend, 0.5]
}

impl Flight {
    fn begin(s: &Skier, spot: &Spot, terrain: &dyn Terrain, direction: f64) -> Option<Self> {
        let velocity = s.velocity();
        let along = if velocity.dot(spot.down) * direction < 0.0 {
            -spot.down
        } else {
            spot.down
        };
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let mut f = Self {
            switch: direction < 0.0,
            from: spot.normal,
            to: spot.normal,
            along,
            ..Self::default()
        };
        let up = f.up_wall(spot.normal);
        f.angles = [atan2(skis.dot(up), skis.dot(along)); 2];
        f.ahead(s, terrain);
        (f.left > 0.2).then_some(f)
    }

    /// Up the wall, for a way up of the body.
    fn up_wall(&self, up: DVec3) -> DVec3 {
        let along = self.along.reject_from(up).normalize_or(self.along);
        let side = up.cross(along);
        if side.y < 0.0 { -side } else { side }
    }

    fn phase(&self) -> f64 {
        clamp(self.since / fmax(self.since + self.left, 0.05), 0.0, 1.0)
    }

    /// Up for the body: square to the wall at both ends, and more upright between.
    fn up(&self, t: &RideTuning, phase: f64) -> DVec3 {
        let wall = self.from.lerp(self.to, smoothstep(0.1, 0.9, phase));
        let high = sin(PI * phase);
        let long = smoothstep(0.3, 0.9, self.since + self.left);
        let soon = smoothstep(0.4, 0.15, self.left);
        let back = (t.greet[0] - t.greet[1] * fmax(self.left, 0.0)) * soon;
        (wall + DVec3::Y * (t.upright * long * high * high) + self.up_wall(self.to) * back)
            .normalize()
    }

    /// The body stays square to the wall the whole way. That is the one axis about which
    /// a turn that began at the lip also ends right with nothing to push against.
    fn air(&self, t: &RideTuning) -> Air {
        let up = self.to;
        let along = self.along.reject_from(up).normalize_or(self.along);
        let way = along * cos(self.angles[1]) + self.up_wall(up) * sin(self.angles[1]);
        Air {
            time: self.since,
            left: self.left,
            up,
            wall: Some(Wall {
                way,
                flick: t.flick,
                held: t.held,
                pace: [t.spin, t.against, t.flip],
                half: t.half,
                tidy: t.tidy,
            }),
        }
    }

    /// The whole attitude at one point of the flight.
    fn attitude(&self, t: &RideTuning, phase: f64) -> glam::DQuat {
        let up = self.up(t, phase);
        let along = self.along.reject_from(up).normalize_or(self.along);
        let turn = lerp(self.angles[0], self.angles[1], smoothstep(0.0, 0.95, phase));
        let skis = along * cos(turn) + self.up_wall(up) * sin(turn);
        look_rotation(skis, up)
    }

    /// Looks where the skier will come down, and pulls that place to a good one.
    fn ahead(&mut self, s: &Skier, terrain: &dyn Terrain) {
        let t = &s.tune.ride;
        let (from, velocity) = (s.com(), s.velocity());
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let Some(shapes) = terrain.shapes() else {
            return;
        };
        // Middle of the skier over the soles when they touch down.
        let tall = clamp((from - feet).length(), 0.75, 1.0);
        let fall = DVec3::Y * -G;
        let path =
            |time: f64, pull: DVec3| from + velocity * time + (fall + pull) * (0.5 * time * time);
        // When the body is back under the lip, how far inside is it?
        let [inside, under, most] = t.land;
        const STEP: f64 = 0.04;
        let mut time = 0.0;
        self.drift = DVec3::ZERO;
        let mut over = false;
        for _ in 0..100 {
            time += STEP;
            let Some(p) = shapes.spot(path(time, DVec3::ZERO)) else {
                break;
            };
            over |= p.over > 0.3;
            if !over && velocity.y < G * time {
                break;
            }
            if p.over < -under && velocity.y - G * time < 0.0 {
                let short = inside - p.inside;
                let time = fmax(time, 0.12);
                let pull = clamp(2.0 * short / (time * time), -most * G, most * G);
                self.drift = -p.out * pull;
                break;
            }
        }
        // Then the landing itself.
        let mut time = 0.0;
        let gap = |time: f64| {
            let p = path(time, self.drift);
            let (at, n) = terrain.touch(p);
            ((p - at).dot(n) - tall, n)
        };
        let now = |time: f64| velocity + (fall + self.drift) * time;
        for _ in 0..125 {
            time += STEP;
            let (off, n) = gap(time);
            if off < 0.0 && now(time).dot(n) < 0.0 {
                let (mut a, mut b) = (time - STEP, time);
                for _ in 0..6 {
                    let mid = 0.5 * (a + b);
                    if gap(mid).0 < 0.0 { b = mid } else { a = mid }
                }
                time = b;
                break;
            }
        }
        let (_, n) = gap(time);
        self.left = time;
        self.to = n;
        let way = now(time).reject_from(n);
        let way = if self.switch { -way } else { way };
        let up = self.up_wall(n);
        self.angles[1] = atan2(way.dot(up), way.dot(self.along));
    }

    fn fly(&mut self, s: &Skier, terrain: &dyn Terrain, dt: f64) {
        if self.look == 0 {
            self.look = 8;
            self.ahead(s, terrain);
        }
        self.look -= 1;
        let t = &s.tune.ride;
        // Follow the planned turn, and close what is left of the way to it.
        let whole = fmax(self.since + self.left, 0.05);
        let phase = self.phase();
        let to = self.attitude(t, phase);
        let soon = self.attitude(t, fmin(phase + 0.02 / whole, 1.0));
        let rate = turned(to, soon) / 0.02;
        let now = attitude(s, self.from, self.along);
        self.spin = (rate + turned(now, to) * t.turn[0]).clamp_length_max(8.0);
        let _ = dt;
    }
}
