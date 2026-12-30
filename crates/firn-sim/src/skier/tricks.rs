//! Spins and flips, of the real bodies.
//!
//! The legs and the shoulders push against the snow just before the lip, and what that
//! gives goes on in the air: with nothing else the turning momentum stays, so a skier
//! who tucks goes round faster and one who opens up slower. A hidden torque helps on
//! top ([`TrickTuning::torque`]), limited and soft:
//! - It adds to the throw, for a third of a second from when a turn begins. One who has
//!   braked a turn to a stand may throw it again.
//! - It makes arms and legs count for more than they weigh, both when a skier opens up and,
//!   in a spin that is held on, when they draw in. So a held spin winds up by about a
//!   quarter, which is more than the drawn arms alone would give.
//! - It brakes a turn while the stick is held against it.
//! - It keeps a spin flat and a flip straight.
//! - Just before the snow it tidies up the last few degrees of a turn that nearly fits.
//!
//! Holding the stick keeps the tuck and letting go opens it, so when to let go is up to the
//! player. How it ends is up to the snow and the balance, as in any landing; [`Landed`]
//! only says how that went.
//!
//! Every push in the air begins as a trim: it turns the skier a little and changes nothing
//! else, in a straight air as well as in the middle of a trick, with the turn or against
//! it. Only a push that lasts becomes a trick, and a flip takes longer to become one than
//! a spin, because half a flip is a fall. Half a spin is a trick, so a short push gives that. Straight after a pop a flip has no time to lose,
//! so there a push forward or back sets out like one, and a tap is brought back.
//!
//! The left stick also steers, and players hold it over nearly always, so it starts a
//! trick only after a pop, with a fresh push in the air, or if it stays over for a while
//! after the lip. Who steers lets it back there.

use alloc::format;
use alloc::string::String;

use glam::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::Skier;
use super::air::{attitude, carry};
use super::grabs::{Grab, GrabTuning, Hands};
use crate::grind::Mode;
use crate::input::{Buttons, InputFrame};
use crate::math::{
    G, PI, TAU, acos, asin, atan2, clamp, cos, exp, fabs, fmax, fmin, lerp, look_rotation, sin,
    smoothstep, wrap_angle,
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
    /// In a flight this long, s, a stick that was back already starts a backflip as
    /// well, without a pop.
    pub big: f64,
    /// A sideways press this soon after takeoff counts as steering over
    /// the lip, s. Older run logs treated every airborne press as fresh.
    #[serde(default)]
    pub steer_grace: f64,
    /// A stick that stays over to one side for so long after the lip means a spin, s.
    /// Who only steers lets it back.
    pub stays: f64,
    /// The hidden throw for that, rad/s², the fastest turn, rad/s, and the time to spare
    /// at the end, s. It has no push off the snow. Where this does not make a whole round
    /// nothing starts: they turn over every bump, and half a round that nobody asked for
    /// ends in a fall.
    pub late: [f64; 3],
    /// Time to the snow below which nothing starts, s.
    pub ahead: f64,
    /// The same for a spin, a backflip and a frontflip that no pop announced, s. In less
    /// than that nobody comes round. Who pushes the stick so late, or the key that is `go`
    /// on the snow, is getting ready to land.
    pub room: [f64; 3],
    /// Nobody throws a flip in a whole flight shorter than this, s.
    pub hop: f64,
    /// The throw that starts a turn goes on this long, s, counted from when the turn begins.
    /// From then on the skier can only tuck, open up or brake.
    pub throw: f64,
    /// How its pace is chosen, for a spin, a backflip and a frontflip: how much of the
    /// flight is left out, s, the pace over the one that would just come round in the
    /// rest, and the slowest, in a tuck, rad/s.
    pub plan: [[f64; 3]; 3],
    /// Fastest throw of a spin and a flip in a tuck, rad/s.
    pub fastest: [f64; 2],
    /// Inertia in that tuck for a spin and a flip, kg·m². More than that turns slower.
    pub tight: [f64; 2],
    /// When to tell a player to let go: how long a thumb takes, s, and between what and what
    /// past a whole turn they would come down then, in a spin and in a flip, rad, and up to
    /// what without the time for one more. What is foreseen for a flip is a quarter of a
    /// radian too far.
    pub thumb: f64,
    pub says: [[f64; 3]; 2],
    /// Inertia stretched out, kg·m², and how long they take to get there, s, for a spin and
    /// a flip. Only to foresee where they come down.
    pub stretched: [[f64; 2]; 2],
    /// Over to a side, and forward or back, for less than this, s, the stick only trims.
    /// After that it is the beginning of a spin or a flip, if there is time for one.
    pub tap: [f64; 2],
    /// How fast a tap turns a skier round and over while it lasts, rad/s, and how softly
    /// that comes and goes, s. The legs and the shoulders do that against each other.
    pub trim: [f64; 3],
    /// No further than this it brings a skier round and over, rad, however often. Tipped by
    /// much more they fall. Half a stick does half of it.
    pub bends: [f64; 2],
    /// A push forward or back that begins so close to the snow, s, tips nobody at all, and
    /// from the second on as far as any. With keys that is `go` or the brake for the snow, and
    /// whoever presses it then is getting ready to ski on.
    pub close: [f64; 2],
    /// A stick that stays over is no tap any more: how long that takes to begin and to be
    /// complete, s.
    pub holds: [f64; 2],
    /// Where the stick begins to count and from where on it means all of it. A thumb
    /// that pulls a little aslant, or not quite to the end, asks for the same trick.
    pub means: [f64; 2],
    /// The push off the snow: how long before the lip it begins, s, and how hard the
    /// chest is thrown round and over against the skis, N·m.
    pub push_off: [f64; 3],
    /// Hardest the hidden torque throws a spin and a flip, and keeps a turn straight,
    /// rad/s², how firmly it follows, 1/s, and how softly it comes and goes, s.
    pub torque: [f64; 5],
    /// Spinning, they begin to tip to the slope of the landing that long before it, s, and
    /// tip at most that fast, rad/s. Coming down backwards they lean uphill that far, rad.
    pub square: [f64; 3],
    /// Tidying up a flip for the landing on a wall: hardest torque, rad/s², and the miss
    /// up to which it does so and past which it does nothing, rad. For a spin see
    /// [`Wall::tidy`].
    pub wall_flip: [f64; 3],
    /// Opened out, a spin and a flip have so many times more to turn than the bodies alone say.
    /// That slows them for as long as they stay open, and tucked again they get back what
    /// they had. And how quickly a spin and a flip open out, 1/s.
    pub opens: [f64; 4],
    /// Held on, a spinning skier draws in arms and legs bit by bit: how much is left to turn
    /// then, and how quickly that goes, 1/s. A short push gives an easy spin, a long one a
    /// fast one, and it all comes back when they open out.
    pub draws: [f64; 2],
    /// The hardest a stick held against the turn brakes a spin and a flip, rad/s². That is
    /// lost for good.
    pub brakes: [f64; 2],
    /// Elsewhere a skier can make up for so much of a miss of a spin and of a flip by
    /// reaching for the snow, rad: still tucked, and opened out. Nearly all of a small
    /// one, and less and less of one that is larger than this. The rest is left over at
    /// the landing, so that it goes a little worse for every little error.
    pub reach: [[f64; 2]; 2],
    /// The hardest torque of that for a spin and a flip, rad/s².
    pub reach_hard: [f64; 2],
    /// That long before the snow they begin, s, tucked and opened out.
    pub reach_from: [f64; 2],
    /// Opened out, a flip hurries to be round a little early and lands with less turn left:
    /// how much. A spin that gets faster by itself looks steered.
    pub early: f64,
    /// How quickly a lean goes away that nobody asked for, 1/s and rad/s.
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
    /// Inertia of the chest about its long axis with the arms in and out, kg·m².
    pub arms: [f64; 2],
    /// How quickly that changes, kg·m²/s.
    pub arms_go: f64,
    /// Help with the balance after the landing: for how long, s, how firmly it rights
    /// the skier, 1/s², and slows their tipping, 1/s, and at most, rad/s².
    pub caught: [f64; 4],
    /// That far out of balance the help begins to end, ends, and the rest of the hidden
    /// hand lets go as well, rad.
    pub saved: [f64; 3],
    /// Help to slide round to the front: 1/s, rad/s and at most rad/s², and how far off
    /// straight backwards it still comes, rad.
    pub slide: [f64; 4],
    /// Ride out an odd half turn on the tails. Earlier recordings
    /// finished the rotation on the snow.
    #[serde(default)]
    pub switch: bool,
    /// From here on a landing was sketchy: skis across the path, a body out of
    /// balance, rad, and turning left over, rad/s.
    pub sketchy: [f64; 3],
    /// It is over after this long without any of that, or at the latest after, s.
    pub settled: [f64; 2],
    /// How long after the landing the stick of the trick still steers nothing, s.
    pub mute: f64,
    /// Less than this is no trick, rad.
    pub nothing: f64,
    pub grab: GrabTuning,
}

impl Default for TrickTuning {
    fn default() -> Self {
        Self {
            push: [0.6, 0.35],
            both: 0.8,
            popped: 0.35,
            wound: 0.7,
            big: 1.0,
            steer_grace: 0.1,
            stays: 0.17,
            late: [22.0, 9.5, 0.06],
            ahead: 0.25,
            room: [0.45, 1.1, 1.25],
            hop: 0.5,
            throw: 0.35,
            // Leave room to open up on long backflips. Shorter jumps
            // still need a quick throw to get the skis back underneath.
            plan: [[0.2, 1.1, 5.2], [0.64, 0.8, 3.5], [0.2, 1.17, 3.7]],
            fastest: [7.5, 8.0],
            tight: [4.2, 20.0],
            thumb: 0.2,
            says: [[0.0, 0.6, 0.6], [0.3, 0.75, 1.0]],
            stretched: [[5.7, 0.15], [28.5, 0.28]],
            tap: [0.15, 0.25],
            trim: [3.3, 3.0, 0.1],
            bends: [0.4, 0.3],
            close: [0.35, 0.7],
            holds: [0.1, 0.3],
            means: [0.2, 0.7],
            push_off: [0.15, 260.0, 350.0],
            torque: [16.0, 18.0, 22.0, 10.0, 0.03],
            square: [0.7, 2.5, 0.2],
            wall_flip: [8.0, 0.4, 0.55],
            opens: [1.4, 1.2, 12.0, 4.0],
            draws: [0.8, 2.0],
            brakes: [8.0, 6.0],
            reach: [[0.3, 0.55], [0.2, 0.6]],
            reach_hard: [9.0, 8.0],
            reach_from: [0.4, 0.8],
            early: 0.49,
            level: [4.0, 2.5],
            tuck: [0.35, 0.8, 4.0],
            tucked: [0.58, 1.05, 0.35],
            lead: 0.45,
            together: [12.0, 90.0],
            arms: [0.9, 3.2],
            arms_go: 16.0,
            caught: [0.5, 60.0, 10.0, 30.0],
            saved: [0.4, 0.6, 0.9],
            slide: [6.0, 6.0, 40.0, 0.7],
            switch: true,
            sketchy: [0.45, 0.45, 2.5],
            settled: [0.2, 1.0],
            mute: 0.35,
            nothing: 2.1,
            grab: GrabTuning::default(),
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
    /// Over a curved wall, what is different there.
    pub wall: Option<Wall>,
}

/// A flight from a curved wall back to it. A skier turns by about a half on the way
/// without any trick, and rides walls with the stick held to a side.
#[derive(Clone, Copy, Debug)]
pub struct Wall {
    /// The flick up comes at most that long before the lip, s.
    pub flick: f64,
    /// Where the skis have to point when they come down.
    pub way: DVec3,
    /// How long after the lip a stick must still be over, s.
    pub held: f64,
    /// How the pace of a spin, of one against the turn of a plain air and of a flip is
    /// chosen, and how a spin is tidied up at the end, see [`super::RideTuning`].
    pub pace: [[f64; 4]; 3],
    /// How soon the half turn of a plain air is done during a flip.
    pub half: [f64; 2],
    pub tidy: [f64; 3],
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
    #[serde(default)]
    pub grab: Option<Grab>,
}

impl Trick {
    /// What skiers call it: "360", "double backflip", "360 mute".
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
        if let Some(grab) = self.grab {
            add(grab.name());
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
    /// A hand on a ski, also without a turn.
    #[serde(default)]
    pub grab: Option<Grab>,
    /// How far the skier is folded up, 0 to 1. Opened out they turn slower.
    #[serde(default)]
    pub tuck: f64,
    /// About time to let go of the stick in a turn or a grab. Only to be told: nothing here
    /// acts on it.
    #[serde(default)]
    pub due: bool,
}

/// Inertia of the chest about its long axis when there is no trick, kg·m².
pub(super) const CHEST: f64 = 1.7;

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
    /// Way round to the front, and whether they landed backwards.
    way: f64,
    back: bool,
    /// It began over a curved wall.
    wall: bool,
    /// They came down an odd number of half turns off the way they faced before.
    odd: bool,
    /// They came down with a hand still on a ski.
    holds: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tricks {
    /// The stick was let go since it was last pushed, sideways and ahead.
    ready: [bool; 2],
    /// It was pushed afresh in this flight.
    fresh: [bool; 2],
    /// How long the stick has been over to one side in this flight, s, and which.
    stayed: [f64; 2],
    /// How long since it left the middle, sideways and ahead, s, and which way. Straight over
    /// to the other side it begins again.
    pressed: [f64; 2],
    side: [f64; 2],
    /// The way a spin and a flip were thrown.
    flung: [f64; 2],
    /// A turn let go in a moment comes round in time, or a hand has to come off a ski.
    due: bool,
    /// This spin began that way.
    late: bool,
    /// How fast the flip is to be that a push straight after a pop begins, rad/s, reckoned at
    /// the press. 0 for one that begins as a trim.
    planned: f64,
    /// In a crouch that began on the snow.
    crouch: bool,
    /// Time left in which a pop still counts, s.
    popped: f64,
    /// This flight began with a pop.
    meant: bool,
    /// A trick goes on, and these ways of it were asked for.
    on: bool,
    /// The stance of the last landing, also the reference for the next throw.
    #[serde(default)]
    switch: bool,
    pivot: Option<Pivot>,
    asked: [bool; 2],
    /// Turned to the right of the way they fly and forward, rad, and how fast. Over a
    /// wall it is the way they will come down, and they begin half a turn from that.
    angle: [f64; 2],
    began: f64,
    /// How far round they were already when they came off a rail in the middle of a turn,
    /// rad. That is no part of this flight.
    lip: f64,
    rate: [f64; 2],
    /// Time left of the throw that gives a turn its momentum, s, and how fast it is to
    /// be, rad/s. That is 0 for one that came off a rail.
    thrown: [f64; 2],
    fast: [f64; 2],
    /// Turning momentum of both, kg·m²/s. Between adjustments it stays, whatever the wind
    /// does to a body that flies across it.
    kept: [f64; 2],
    /// How far they are opened out of the turn, 0 to 1, or below that drawn in, down to -1.
    opened: [f64; 2],
    /// What a tap adds to how fast they turn, rad/s, and how far taps have turned them on a
    /// way that is no trick, rad.
    nudge: [f64; 2],
    trimmed: [f64; 2],
    /// How much farther round they come down for reaching for the snow, rad.
    reached: [f64; 2],
    /// Time left in which the stick steers nothing, s.
    mute: [f64; 2],
    hands: Hands,
    /// Throwing the body round and over against the snow, -1 to 1.
    throw: [f64; 2],
    /// How far they are tucked up, 0 to 1, and the inertia of the chest about its long
    /// axis with the arms held in or out, kg·m².
    tuck: f64,
    arms: Option<f64>,
    /// How badly out of balance they landed, 0 to 1.
    lost: f64,
    /// How much landing assistance is lost to skis across the path, 0 to 1.
    across: f64,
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

/// A flat, sliding half turn to reverse stance. It earns no aerial trick.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Pivot {
    to_switch: bool,
    #[serde(default)]
    again: bool,
    side: f64,
    elapsed: f64,
}

impl Skier {
    pub(crate) fn begin_pivot(&mut self, stick: f64) {
        let f = &self.control.sense;
        if !self.tune.tricks.switch
            || self.tricks.on
            || self.tricks.down.is_some()
            || self.ride.on()
            || self.grind.mode != Mode::Free
            || f.contact[0] + f.contact[1] < 0.5
        {
            return;
        }
        if let Some(mut p) = self.tricks.pivot {
            // Remember one fresh press, never a held button. While the skis
            // are sideways their forward speed can be close to zero.
            if self.tune.link_pivots && self.velocity().length() > 1.5 {
                p.again = true;
                self.tricks.pivot = Some(p);
            }
        } else if fabs(f.speed) > 1.5 {
            self.tricks.pivot = Some(Pivot {
                to_switch: !self.tricks.switch,
                again: false,
                side: if stick < -0.1 { -1.0 } else { 1.0 },
                elapsed: 0.0,
            });
        }
    }
}

impl Tricks {
    pub(crate) fn pivoting(&self) -> bool {
        self.pivot.is_some()
    }

    pub(super) fn edge_release(&self) -> f64 {
        self.pivot.map_or(0., |p| {
            smoothstep(0., 0.050, p.elapsed) * smoothstep(0.8, 2.7, fabs(self.round().0))
        })
    }

    fn pivot(&mut self, s: &Skier, dt: f64) {
        let Some(mut p) = self.pivot.take() else {
            return;
        };
        // A rail that only comes into reach is no reason to stop half way, with the skis
        // across the path.
        if s.ride.on() || s.grind.mode == Mode::On {
            return;
        }
        p.elapsed += dt;
        let n = s.control.sense.normal;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        let path = s.velocity().reject_from(n);
        let yaw = atan2(skis.cross(path).dot(n), skis.dot(path));
        let target = if p.to_switch { PI } else { 0. };
        let mut left = wrap_angle(target - yaw);
        if fabs(left) > 2.0 {
            left = p.side * fabs(left);
        }
        // Advance the target before braking. Keep both the turn direction
        // and the released edges as the tips pass the fall line.
        if p.again
            && fabs(left) < 1.0
            && path.length() > 1.5
            && s.grind.mode == Mode::Free
            && s.control.sense.support > 0.35
        {
            p.to_switch = !p.to_switch;
            p.again = false;
            p.elapsed = 0.05;
            left += p.side * PI;
        }
        let whole = Whole::of(s);
        let rate = -whole.spin.dot(n);
        let error = fabs(left);
        self.switch = fabs(yaw) > PI * 0.5;
        if error < 0.12 && fabs(rate) < 1.2 && s.control.sense.support > 0.35
            || p.elapsed > 1.25
            || path.length() < 0.8
        {
            return;
        }
        if p.elapsed < 0.040 {
            self.pivot = Some(p);
            return;
        }
        // Keep the shoulders and feet together, then slow the turn as
        // the edges re-engage. No pop or upward impulse.
        let [quick, fastest, most] = [10., 6.8, 63.];
        let want = clamp(quick * left, -fastest, fastest);
        self.round = Some((want, 1.0));
        let up = attitude(s, n, s.control.sense.heading) * DVec3::Y;
        let tip = up.cross(n) * 12.0 - whole.spin.reject_from(n);
        let level = (tip * 20.0).clamp_length_max(50.0);
        self.help = level - n * clamp((want - rate) * 22.0, -most, most);
        self.more = whole.free() + self.help;
        self.pivot = Some(p);
    }

    /// The stick turns the trick and leaves the balance alone, or a skier who pulls it
    /// for a backflip would land sitting back.
    pub(super) fn quiet(&self, input: &InputFrame) -> InputFrame {
        if self.pivoting() {
            return InputFrame::default();
        }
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
            return TrickSnap {
                grab: self.hands.now,
                tuck: self.hands.folded,
                due: self.due,
                ..TrickSnap::default()
            };
        }
        TrickSnap {
            on: true,
            turned: self.turned(),
            rate: [self.rate[0], self.over() * self.rate[1]],
            grab: self.hands.now,
            tuck: fmax(self.tuck, self.hands.folded),
            due: self.due,
        }
    }

    /// Only turns about the long axis, with the hands free and the stick for it let go.
    pub(crate) fn runs_out(&self) -> bool {
        self.on && !self.asked[1] && self.hands.now.is_none() && self.mute[0] == 0.0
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

    /// How far the shoulders are ahead of the skis, rad to the right. In a trim they stay
    /// where they were and the legs turn under them.
    pub(super) fn lead(&self, t: &TrickTuning) -> f64 {
        let rate = if self.on {
            (self.rate[0] - self.nudge[0]) / t.plan[0][2]
        } else {
            self.throw[0]
        };
        let trimmed = self.trimmed[0] + t.trim[2] * self.nudge[0];
        t.lead * clamp(rate, -1.0, 1.0) - clamp(trimmed, -0.6, 0.6)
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

    /// Riding tails first, after the skis have come round.
    pub fn in_switch(&self) -> bool {
        self.switch && !self.on && self.pivot.is_none()
    }

    /// A rail has turned the skier round, or back.
    pub(super) fn face(&mut self, back: bool) {
        self.switch = back;
    }

    pub(crate) fn landing(&self) -> bool {
        self.down.is_some()
    }

    /// Came down folded up, with a hand on the ski or in the tuck of a flip.
    pub(super) fn hangs_on(&self) -> bool {
        self.down.is_some_and(|down| down.holds)
    }

    /// The sign from the skier's right to the right of the path.
    pub(crate) fn direction(&self) -> f64 {
        if self.switch { -1.0 } else { 1.0 }
    }

    /// Arms pulled in turn faster and arms held out slower.
    pub(super) fn arms(&self) -> Option<f64> {
        self.arms
    }

    /// Nobody is held up who comes down on their back, or with the skis across a wall.
    pub(super) fn held(&self) -> f64 {
        1.0 - fmax(self.lost, self.across)
    }

    /// Legs that take the bend of a wall do not swing skis that stand across as well.
    pub(super) fn swings(&self) -> f64 {
        1.0 - self.across
    }

    /// How much a hand on a ski still folds the skier up, 0 to 1.
    pub(super) fn hand(&self) -> f64 {
        self.hands.folded
    }

    /// How far the skier is folded up, 0 to 1, and to what: length of the legs, m, and
    /// bend of the chest and hips, rad. A hand on a ski decides before a tuck does.
    pub(super) fn posture(&self, t: &TrickTuning) -> (f64, [f64; 3]) {
        let hand = self.hands.folded;
        let shape = (self.hands.shape).map_or(t.tucked, |grab| t.grab.shape[grab as usize]);
        let share = hand / fmax(fmax(hand, self.tuck), 1.0e-9);
        let to = [0, 1, 2].map(|i| lerp(t.tucked[i], shape[i], share));
        (fmax(hand, self.tuck), to)
    }

    /// A fall ends whatever was going on.
    pub fn cut(&self, t: &TrickTuning) -> Option<Trick> {
        if self.on {
            let [round, over] = self.turned();
            let far = fmax(fabs(round), fabs(over)) > 1.0;
            let mut trick = self.named(t);
            if trick.flips == 0 && fabs(over) > 1.0 {
                trick.flips = over.signum() as i8;
            }
            if !far {
                trick = Trick::default();
            }
            trick.grab = self.hands.done();
            return Some(trick).filter(|trick| *trick != Trick::default());
        }
        let grab = self.hands.done().map(|grab| Trick {
            grab: Some(grab),
            ..Trick::default()
        });
        let down = grab.or(self.down.map(|down| down.trick));
        down.filter(|trick| *trick != Trick::default())
    }

    pub(super) fn step(&mut self, s: &Skier, input: &InputFrame, terrain: &dyn Terrain, dt: f64) {
        let t = &s.tune.tricks;
        self.over = None;
        if self.pivoting() {
            self.settle(s, dt);
            self.throw = [0.0; 2];
            self.pivot(s, dt);
            return;
        }
        self.settling = fmax(self.settling - dt, 0.0);
        for i in 0..2 {
            // What taps have turned means nothing any more on the snow or in a trick. The
            // shoulders come back over the skis smoothly.
            if !self.on || self.asked[i] {
                self.trimmed[i] -= clamp(self.trimmed[i], -4.0 * dt, 4.0 * dt);
            }
            if !self.on {
                self.nudge[i] = 0.0;
                self.planned = 0.0;
            }
        }
        let stick = [input.steer(), input.stance()];
        let touching = s.skis.iter().any(|k| k.report.load > 20.0) || s.grind.touching();
        if self.switch
            && !self.on
            && !self.pivoting()
            && touching
            && s.grind.weight == 0.0
            && (s.ride.on() && !s.ride.keeps_stance()
                || s.velocity().dot(s.pelvis.pose.forward()) > 1.0)
        {
            self.switch = false;
        }
        // Over a wall the ride says what a landing is.
        let air = if s.ride.on() {
            s.ride.air(&s.tune.ride)
        } else {
            s.control.air().filter(|_| !touching)
        };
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
            let side = if own > t.means[0] {
                stick[i].signum()
            } else {
                0.0
            };
            let turned = side != self.side[i];
            // Pushed the other way after letting go of a spin, the stick brakes it.
            if i == 0 && self.side[0] == 0.0 && side * self.flung[0] < 0.0 {
                self.thrown[0] = 0.0;
            }
            self.side[i] = side;
            self.pressed[i] = match side {
                0.0 => 0.0,
                _ if turned => dt,
                _ => self.pressed[i] + dt,
            };
            if turned && i == 1 && !self.asked[1] {
                self.planned = 0.0;
            }
            if own < t.push[1] || turned {
                self.ready[i] = true;
                self.mute[i] = 0.0;
            }
            if over[i] && self.ready[i] {
                self.ready[i] = false;
                // Decide at the press. A short correction must not become a
                // spin just because the grace period ends before release.
                // Pops and held steering can still start a trick below.
                self.fresh[i] = air.is_some_and(|a| i != 0 || a.time > t.steer_grace);
            }
            self.fresh[i] &= air.is_some();
            self.mute[i] = fmax(self.mute[i] - dt, 0.0);
        }
        let sticks = [input.side(), input.body()];
        // Over a curved wall there are grabs as well.
        let lip = &s.tune.ride;
        let flight = s.ride.flight();
        let ride = flight.map(|[_, left]| left);
        // A tail can brush the rim after the boots leave. Keep the grab
        // until the wall ride ends, just as we keep the spin.
        let hangs = if let Some([since, left]) = flight
            && lip.trick_air > 0.0
            && since + left >= lip.trick_air
            && (!touching || self.on || self.hands.now.is_some())
        {
            if since < t.popped && self.popped > 0.0 && t.wound - self.popped <= since + lip.flick {
                self.hands.roll(&t.grab, sticks);
            }
            Some(left)
        } else {
            // Over a rail a crouch is for the next pop.
            ride.or(air.map(|a| a.left))
                .filter(|_| !touching && s.grind.mode != Mode::On)
        };
        let grab = self.hands.step(&t.grab, sticks, hangs, dt);
        // A thumb needs a moment for that too, and the body another one to open.
        let open = t.thumb + 2.0 / t.grab.quick;
        self.due = self.hands.now.is_some() && hangs.is_some_and(|left| left < open);
        let side = stick[0].signum();
        self.stayed = if air.is_some() && over[0] {
            let so_far = if self.stayed[1] == side {
                self.stayed[0]
            } else {
                0.0
            };
            [so_far + dt, side]
        } else {
            [0.0; 2]
        };
        // By a rail the stick says what to do there.
        let exiting = s.grind.carries();
        let free = matches!(s.grind.mode, Mode::Free | Mode::Away);
        let Some(air) = air else {
            self.meant = false;
            if s.grind.touching() {
                self.mute = [0.0; 2];
            }
            if self.on || grab.is_some() {
                self.touch(t, grab);
            }
            self.tuck = fmax(self.tuck - t.tuck[2] * 2.0 * dt, 0.0);
            self.push_off(s, stick, over, free, terrain, dt);
            self.settle(s, dt);
            return;
        };
        // Keep the actual angular momentum at release. The normal flight
        // controller now handles tuck, opening up and catching the landing.
        // Let go there, the stance for the rail brings the skis into line, and
        // a new push takes over from what that has made of it.
        let lines_up = self.on && s.grind.lines_up();
        if exiting && !self.on || lines_up {
            if !self.on {
                self.begin(s, &air);
                self.angle[0] = skew(s, self.way, air.up);
                self.lip = self.angle[0];
            }
            let whole = Whole::of(s);
            self.asked = [true, false];
            self.kept[0] = -whole.spin.dot(air.up) * air.up.dot(whole.inertia * air.up);
        }
        self.throw = [0.0; 2];
        if !free {
            self.mute = [0.0; 2];
        }
        // Up a wall the skier looks away from where they come down, so what is over
        // backward for them is forward on that way.
        let stick = match air.wall {
            Some(_) => [stick[0], -stick[1]],
            None => stick,
        };
        // On a wall the skier may hold both sticks for a whole pump.
        // A late pop is deliberate. An earlier pop must come back out
        // of extension (including rolling sideways for a grab). Latch it
        // while the timer is alive, before the time since takeoff grows
        // enough to turn an expired pump into a flick.
        let flick = air.wall.is_none_or(|wall| {
            let before = t.wound - self.popped - air.time;
            before < wall.flick && (before < s.tune.pop.push || input.body() < s.tune.pop.stick[1])
        });
        self.meant |= air.time < t.popped && self.popped > 0.0 && flick;
        // How fast a push turns that is still a trim, but goes over into a trick if it
        // lasts, rad/s.
        let mut begins = [0.0; 2];
        for i in 0..2 {
            // Nobody steers with the stick back or forward, so for a flip a crouch
            // taken over the lip is enough.
            let meant = self.meant || i == 1 && self.crouch;
            let long = air.time + air.left;
            // What a push means shows only after a while, and then it counts from when it began.
            let since = if air.wall.is_none() && self.pressed[i] < air.time {
                self.pressed[i]
            } else {
                0.0
            };
            let early = air.time - since < t.popped;
            // Off a cliff there is time for it, and a stick held back has no other use.
            // Forward may just be the way they stood.
            let big = long > t.big && i == 1 && stick[1] < 0.0;
            // At this pace a whole round is done a little before the snow.
            let time = fmax(air.left - t.late[2], 0.0);
            let rest = time * time - 2.0 * TAU / t.late[0];
            let whole = t.late[0] * (time - libm::sqrt(fmax(rest, 0.0)));
            let fits = rest > 0.0 && whole < t.late[1];
            let stays = i == 0 && self.stayed[0] > t.stays && fits;
            // A separate spin input can be held through takeoff without the
            // steering grace period. It still needs room to turn and a hard
            // push. Curved walls and rails retain their own takeoff rules.
            let independent = i == 0
                && air.wall.is_none()
                && s.grind.mode == Mode::Free
                && input.buttons.has(Buttons::AIR_SPIN);
            let start =
                over[i] && (self.fresh[i] || independent || (meant || big || stays) && early);
            // Any push that began in this flight trims, also a small one of a thumb and one
            // too near the snow for a trick. Who only steers over the lip does not mean it.
            // Behind a rail its stance brings the skis into line, and a trim would end that.
            let grace = if i == 0 { t.steer_grace } else { 0.0 };
            let trims = air.wall.is_none()
                && s.grind.mode == Mode::Free
                && self.pressed[i] > 0.0
                && (self.pressed[i] + grace < air.time || over[i] && self.meant);
            if free && trims && long > t.hop && !self.on {
                self.begin(s, &air);
            }
            // Only a pop says that a stick held on a wall means more than the ride. And
            // forward it is held there for speed, so of the flips there is one backward.
            let start = air.wall.map_or(start, |wall| {
                let may = i == 0 || stick[1] > 0.0;
                // A short hop on the way up can briefly look like the
                // whole flight while the skis are still loaded.
                let clear = lip.trick_air == 0.0 || !touching || self.on;
                may && over[i]
                    && self.meant
                    && early
                    && air.time > wall.held
                    && long >= lip.trick_air
                    && clear
            });
            let kind = if stick[1] > 0.0 { 2 * i } else { i };
            let least = if meant && early {
                t.ahead
            } else {
                t.room[kind]
            };
            let room = air.left + since > least && (i == 0 || long > t.hop);
            let [out, over, slowest] = t.plan[kind];
            // One who braked a turn until it nearly stood still may throw it on again. One that
            // came off a rail was not thrown yet, and once let go it takes a push to either side.
            let stands = self.thrown[i] == 0.0 && fabs(self.kept[i]) < 0.35 * slowest * t.tight[i];
            let onward = stands && stick[i] * self.angle[i] > 0.0 || self.fast[i] == 0.0;
            let again = air.wall.is_none() && self.fresh[i] && onward;
            let may = free && start && room && !(self.on && self.asked[i] && !again && !lines_up);
            let sure = air.wall.is_some() || self.pressed[i] > t.tap[i];
            // Forward or back straight after a pop can hardly be anything but a flip, and a
            // small jump leaves it no time to lose. So that goes as fast as one at once.
            let quick = i == 1 && air.wall.is_none() && meant && early;
            // As a skier does who knows the jump: just fast enough to come round with the
            // stick held for a good part of the way. The flight may last a little longer than
            // the boots say, but for a flip on a small jump it is better to be round too early
            // than too late.
            let [far, time] = if quick {
                [TAU, s.control.flight.left]
            } else {
                [TAU - fabs(self.angle[i]) % TAU, air.left]
            };
            let round = far / fmax(time - out, 0.1) * over;
            let mut fast = clamp(round, slowest, t.fastest[i]);
            if quick && may {
                if self.planned == 0.0 {
                    self.planned = fast;
                }
                fast = self.planned;
            }
            if may && !sure {
                begins[i] = if quick { fast } else { t.trim[i] };
            }
            if may && sure {
                if !self.on {
                    self.begin(s, &air);
                }
                self.asked[i] = true;
                self.thrown[i] = t.throw - if quick { since } else { 0.0 };
                self.nudge[i] = 0.0;
                self.flung[i] = stick[i].signum();
                self.kept[i] = 0.0;
                self.fast[i] = fast;
                self.late = stays && !meant && !self.fresh[i];
                if self.late {
                    self.thrown[i] += t.stays;
                    self.fast[i] = whole;
                }
                if let Some(wall) = air.wall {
                    // A spin is a round more than a plain air, or against the turn of
                    // that the long way round. What turns them the wrong way has to
                    // stop first.
                    let way = stick[i].signum();
                    let plain = -self.angle[0] * way;
                    let [spin, against, flip] = wall.pace;
                    let (turn, [out, over, slowest, fastest]) = match i {
                        0 if plain > 0.0 => (TAU + plain, spin),
                        0 => (TAU + plain, against),
                        _ => (TAU, flip),
                    };
                    let pace = turn / fmax(air.left - out, 0.1) * over;
                    self.fast[i] = clamp(pace, slowest, fastest);
                    if i == 1 && air.time < 2.0 * wall.held {
                        // The stick was only on its way back from riding the wall.
                        self.asked[0] = false;
                    }
                    if i == 0 {
                        let round = -Whole::of(s).spin.dot(air.up) * way;
                        self.thrown[i] += fmax(-round, 0.0) / t.torque[0];
                    }
                }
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
        self.turn(s, &air, stick, begins, dt);
    }

    fn begin(&mut self, s: &Skier, air: &Air) {
        if let Some(down) = self.down.take() {
            self.over = (down.trick != Trick::default()).then_some((down.trick, Landed::Sketchy));
        }
        self.on = true;
        self.asked = [false; 2];
        self.opened = [0.0; 2];
        self.nudge = [0.0; 2];
        self.trimmed = [0.0; 2];
        self.reached = [0.0; 2];
        self.angle = [0.0; 2];
        self.thrown = [0.0; 2];
        self.fast = [0.0; 2];
        self.help = DVec3::ZERO;
        let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
        self.way = (s.velocity() * self.direction())
            .reject_from(air.up)
            .normalize_or(skis);
        (self.began, self.lip) = (0.0, 0.0);
        if let Some(wall) = air.wall {
            self.angle[0] = skew(s, wall.way, air.up);
            self.began = PI * self.angle[0].signum();
        }
    }

    /// Turned to the right and over forward since the lip, rad, as the skier sees it.
    fn turned(&self) -> [f64; 2] {
        let round = self.angle[0] - self.began - self.lip;
        [round, self.over() * self.angle[1]]
    }

    /// Which way is over forward for the skier, on the way they fly.
    fn over(&self) -> f64 {
        if self.began == 0.0 { 1.0 } else { -1.0 }
    }

    /// What the trick is called as far as it has come. Over a wall the half turn that
    /// any skier makes there counts, but is no trick by itself.
    fn named(&self, t: &TrickTuning) -> Trick {
        let turned = self.turned();
        let mut trick = named(t, turned);
        if f64::from(trick.spins) * PI == -self.began {
            trick.spins = 0;
        }
        if self.lip != 0.0 {
            // From across a rail they come down in line after a quarter more or less. Only
            // half turns that they did most of count.
            let most = (fabs(turned[0]) + PI - t.nothing) / PI;
            trick.spins = (turned[0].signum() * libm::floor(most)) as i8;
        }
        trick
    }

    /// Reads how the bodies are turned, and works out how that is to go on. `begins` says
    /// how fast a push turns of which a trick may still come, rad/s.
    fn turn(&mut self, s: &Skier, air: &Air, stick: [f64; 2], begins: [f64; 2], dt: f64) {
        let t = &s.tune.tricks;
        let whole = Whole::of(s);
        let way = air
            .wall
            .map_or_else(|| s.velocity() * self.direction(), |wall| wall.way);
        self.way = way.reject_from(air.up).normalize_or(self.way);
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
        // Round, over and sideways, square to each other. Tipped to a side, a flip takes the
        // long axis along, and some of the turn about that is the flip.
        let [side, front] = [base * DVec3::X, base * (level * DVec3::Z)];
        let across = side.reject_from(self.up).normalize_or(side);
        let axes = [-self.up, across, front];
        let [aslant, upright] = [sin(tipped), fmax(cos(tipped), 0.3)];
        let flipping = whole.spin.dot(across) / upright;
        self.rate = [whole.spin.dot(axes[0]) - flipping * aslant, flipping];
        let tipping = whole.spin.dot(front);
        // All of that goes round with the skier. To keep on turning the same way they have
        // to be turned over all the time, or a lean turns into a wobble.
        let leaning = across * (upright * flipping) + front * tipping;
        let carried = leaning.cross(axes[0]) * whole.spin.dot(axes[0])
            + (side * flipping + front * tipping).cross(leaning)
            - whole.free();

        let [mut spins, flips, level, firm, soft] = t.torque;
        if self.late {
            spins = t.late[0];
        }
        // How far the slope they come down on tips forward from what is up now.
        let n = s.control.flight.landing;
        let slope = if air.wall.is_none() {
            atan2(air.up.cross(n).dot(side), air.up.dot(n))
        } else {
            0.0
        };
        let mut tuck: f64 = 0.0;
        let mut arms = CHEST;
        let mut help = [0.0; 2];
        let miss = |to: f64, now: f64, i: usize| {
            (to - now) * [1.0, upright, 1.0][i] * firm + carried.dot(axes[i])
        };
        for i in 0..2 {
            let (angle, rate) = (self.angle[i], self.rate[i]);
            let share = clamp(
                (fabs(stick[i]) - t.means[0]) / (t.means[1] - t.means[0]),
                0.0,
                1.0,
            );
            let way = stick[i].signum();
            // A tap turns them a little further or back. Held on, the stick means a tuck or
            // a brake, and the turn that this gave goes over into that. With no time for a
            // trick it just ends: a body only bends so far.
            let stays = smoothstep(t.holds[0], t.holds[1], self.pressed[i]);
            let with = self.asked[i] && way * rate > 0.0;
            let part = if with { fmax(self.opened[i], 0.0) } else { 1.0 };
            // It takes a moment to end.
            let ends = way * (self.trimmed[i] + t.trim[2] * self.nudge[i]);
            let bent = !self.asked[i] && ends > share * t.bends[i];
            let undecided = begins[i] > 0.0;
            let at_once = begins[i] > t.trim[i];
            let fades = match undecided {
                true => 0.0,
                false if bent => 1.0,
                false => stays,
            };
            let free = air.wall.is_none();
            // Only the torso scales with skier weight. About half the moment
            // comes from the lower body, boots and skis at full extension.
            let mass = if free {
                lerp(1.0, s.tune.size.torso_scale(), 0.48)
            } else {
                1.0
            };
            let pace = if at_once {
                // Still stretched out, the same momentum is less speed.
                let bare = axes[i].dot(whole.inertia * axes[i]);
                begins[i] * fmin(t.tight[i] * mass / bare, 1.0)
            } else {
                t.trim[i]
            };
            let near = if i == 1 && !self.asked[1] {
                smoothstep(t.close[0], t.close[1], air.left + self.pressed[1])
            } else {
                1.0
            };
            let to = way * share * pace * (1.0 - fades) * part * near;
            // On a wall the stick steers the ride.
            let to = if self.thrown[i] > 0.0 || air.wall.is_some() {
                0.0
            } else {
                to
            };
            let softly = if at_once { 0.3 } else { 1.0 } * t.trim[2];
            self.nudge[i] += (to - self.nudge[i]) * (1.0 - exp(-dt / softly));
            let nudge = self.nudge[i];
            if !self.asked[i] {
                if at_once {
                    tuck = fmax(tuck, t.tuck[i] * share);
                }
                // Off a wall that is the half turn of any air there, done in time.
                let half = match air.wall {
                    Some(Wall { half, .. }) if i == 0 => {
                        fabs(angle) / fmax(air.left - half[0], 0.1) * half[1]
                    }
                    _ => 0.0,
                };
                let [firmly, most] = if air.wall.is_some() {
                    [3.0, 1.5]
                } else {
                    t.level
                };
                let quick = fmax(half, most);
                let most = if undecided { PI } else { t.bends[i] };
                let mut trimmed = clamp(self.trimmed[i] + nudge * dt, -most, most);
                if i == 1 && !undecided && free {
                    // Whoever still holds it then is getting ready to ski on.
                    trimmed *= exp(-stays * dt / t.trim[2]);
                }
                self.trimmed[i] = trimmed;
                let mut to = clamp(firmly * (trimmed - angle), -quick, quick) + nudge;
                if undecided {
                    to = nudge;
                }
                // In a spin, too, a skier is square to the slope by the time they reach
                // it. Leaning back from a steep one the legs would find nothing to push.
                // With a hand on a ski they are folded over it and cannot.
                let bends = air.wall.is_none() && self.hands.folded < 0.5;
                if i == 1 && bends && !undecided && air.left < t.square[0] {
                    let [_, quick, lean] = t.square;
                    // The snow brakes the skis. Forwards the hips are behind the boots and
                    // ready for that, and backwards they would go over them.
                    let back = 0.5 * (1.0 - cos(self.angle[0]));
                    let square = slope - lean * back + trimmed;
                    // They follow a moment late.
                    let left = fmax(air.left - 1.0 / firm, 0.1);
                    to = clamp((square - angle) / left, -quick, quick) + nudge;
                }
                // What may still become a trick begins as hard as one.
                let most = if air.wall.is_none() && self.pressed[i] > 0.0 {
                    [spins, flips][i]
                } else {
                    level
                };
                // And a flip gains on it as they fold up.
                let brake = if at_once { 0.0 } else { most };
                help[i] = way * clamp(way * miss(to, rate, i), -brake, most);
                continue;
            }
            // A cork is one turn about one slanted axis. What slows the flip slows the spin
            // as much, and both come round together.
            let j = if free && self.asked[1] { 1 } else { i };
            let bare = axes[j].dot(whole.inertia * axes[j]);
            // What came off a rail was not thrown, and is as fast as the bodies make it.
            let [spread, draw] = if self.fast[j] > 0.0 {
                [t.opens[j], t.draws[0]]
            } else {
                [1.0; 2]
            };
            let wide = t.stretched[i][0] * mass * spread;
            let fast = self.fast[j] * fmin(t.tight[j] * mass / bare, 1.0);
            // Thrown is thrown, also when the stick is let go meanwhile: a flip in full, and a
            // spin until it will come round by a half, if there is time for that. With less
            // the skis come down across the hill. Who only steers lets the stick back as well.
            let flung = self.flung[i];
            let going = flung * rate;
            let ends = |rate: f64| flung * angle + rate * bare / wide * air.left;
            let most = ends(fmin(going + spins * self.thrown[i], fast));
            let half = free && j == 0 && !self.late && ends(going) < PI && most > 0.75 * PI;
            let on = share == 0.0 && self.thrown[i] > 0.0 && (i == 1 || half);
            let (share, way) = if on { (1.0, flung) } else { (share, way) };
            self.thrown[i] = if share > 0.0 {
                fmax(self.thrown[i] - dt, 0.0)
            } else {
                0.0
            };
            let along = share > 0.0 && way * rate > -0.5;
            let held = if along && !on { share } else { 0.0 };
            // What gives the turn its momentum. After that the player can trim it.
            // Still stretched out, the same momentum is less speed.
            let in_air = free && self.thrown[i] == 0.0;
            let to = match in_air {
                true if j == 0 => 1.0 - 2.0 * held,
                true => 1.0 - held,
                false => 0.0,
            };
            let quick = t.opens[2 + j] * dt;
            let slow = if self.opened[i] > 0.0 {
                quick
            } else {
                t.draws[1] * dt
            };
            self.opened[i] += clamp(to - self.opened[i], -slow, quick);
            let drawn = fmax(-self.opened[i], 0.0);
            let open = fmax(self.opened[i], 0.0);
            let now = bare * lerp(1.0, spread, open) * lerp(1.0, draw, drawn);
            let short = way * miss(way * share * fast, rate, i);
            if self.thrown[i] > 0.0 {
                // On a big jump the trim it began as is quicker than a flip needs to be, and at
                // speed the wind turns the skis over as well.
                let brake = if free && i == 1 { flips } else { 0.0 };
                help[i] = way * clamp(short, -brake, [spins, flips][i]);
                self.kept[i] = rate * now;
            } else {
                let most = [spins, flips][i];
                help[i] = clamp(miss(self.kept[i] / now + nudge, rate, i), -most, most);
            }
            if j != i && fmax(self.thrown[i], self.thrown[j]) > 0.0 {
                self.kept[i] = rate.signum() * fabs(self.kept[j]);
            }
            if held > 0.0 && i == j {
                // Where they come down if they let go a thumb's time from now.
                let thumb = t.thumb;
                let going = way * rate;
                let (soon, turns) = if self.thrown[i] > 0.0 {
                    let more = [spins, flips][i] * fmin(self.thrown[i], thumb);
                    let soon = fmin(going + more, fmax(share * fast, going));
                    (soon, soon * now)
                } else {
                    let closer = if i == 0 { t.draws[1] * thumb } else { 0.0 };
                    let less = lerp(1.0, draw, fmin(drawn + closer, 1.0));
                    let soon = going * lerp(1.0, draw, drawn) / less;
                    (soon, fabs(self.kept[i]))
                };
                let slows = t.stretched[i][1];
                let slow = turns / wide;
                let rest = fmax(air.left - thumb, 0.0);
                // Down a slope a frontflip has farther to go and a backflip less.
                let angle = way * (angle - if i == 1 { slope } else { 0.0 });
                let ends = angle
                    + 0.5 * (going + soon) * thumb
                    + slow * rest
                    + (soon - slow) * slows * (1.0 - exp(-rest / slows));
                self.due |= says(t, air, i, [angle, going, ends]);
            }
            let mut good = 0.0;
            // Flight times the boots where they are now. In a flip they
            // may be overhead. Estimate the earlier contact with legs down
            // just for the rotation. The real boots still take the landing.
            let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
            let closing = fmax(4., (air.left * G) * n.y - whole.velocity.dot(n));
            let mut left = air.left;
            if free && self.thrown[i] == 0.0 && self.asked[1] {
                let rise = (feet - whole.middle).dot(n) + 0.84;
                left = fmax(0.03, left - clamp(rise / closing, 0., 0.34) * 0.94);
            }
            // Held against the turn the stick brakes it, for good.
            let goes = self.kept[i] / now;
            let mut push = if free && self.thrown[i] == 0.0 {
                -goes.signum() * t.brakes[i] * smoothstep(0.0, 0.6, -way * goes) * share * stays
            } else {
                0.0
            };
            if left < lerp(t.reach_from[0], t.reach_from[1], open) && air.time > t.reach_from[0] {
                // On a slope they stand square to it when they are round.
                let angle = if i == 1 { angle - slope * open } else { angle };
                let ends = angle + rate * left;
                let step = [PI, TAU][i];
                let (most, to) = if free {
                    // Where they would end by themselves, and how much of that miss
                    // they can still make up for.
                    let alone = ends - self.reached[i];
                    let aim = libm::round(alone / step) * step;
                    let miss = alone - aim;
                    let most = lerp(t.reach[i][0], t.reach[i][1], open);
                    // A flip that is not even half round goes on as it is.
                    if !(i == 1 && aim == 0.0) {
                        good = 1.0 - smoothstep(0.8, 1.3, fabs(miss));
                    }
                    (t.reach_hard[i], alone - most * libm::tanh(miss / most))
                } else {
                    let aim = libm::round(ends / step) * step;
                    let [most, full, none] = match air.wall {
                        Some(wall) if i == 0 => wall.tidy,
                        _ => t.wall_flip,
                    };
                    good = 1.0 - smoothstep(full, none, fabs(ends - aim));
                    (most, aim)
                };
                let to = (to - angle) * rate.signum() / fmax(left, lerp(0.1, 0.225, open));
                // Get the skis round a little early to bleed off angular
                // speed before contact. Never turn back to reach the target.
                let ease = if i == 1 {
                    fmin(fmax(to - 1.25, 0.) * t.early, most * 0.50 * left)
                } else {
                    0.0
                };
                let to = rate.signum() * fmax(to + ease * open, 0.0);
                let tidy = clamp((to - rate) * firm, -most, most);
                let tidy = tidy
                    * if free {
                        f64::from(u8::from(good > 0.0))
                    } else {
                        good
                    };
                push += tidy;
                self.reached[i] += tidy * left * dt;
            }
            if self.thrown[i] == 0.0 {
                help[i] += push;
                self.kept[i] += push * now * dt;
            }
            // Legs out for a landing that is going to work. In a flip only the player
            // does that, by letting go.
            let ready = if free && i == 1 {
                0.0
            } else {
                good * (1.0 - smoothstep(0.15, 0.3, air.left))
            };
            // Bent over, a skier turns slower about their long axis. Over a jump that
            // looks right, but off a wall there is time to notice.
            let ball = match air.wall {
                Some(_) if i == 0 => 0.0,
                _ => t.tuck[i],
            };
            tuck = fmax(tuck, ball * held * (1.0 - ready));
            if i == 0 {
                arms = lerp(t.arms[1], t.arms[0], held);
                arms = lerp(arms, fmin(arms, t.grab.arms), self.hands.folded);
            }
        }
        self.tuck += clamp(tuck - self.tuck, -t.tuck[2] * dt, t.tuck[2] * dt);
        let now = self.arms.unwrap_or(CHEST);
        self.arms = Some(now + clamp(arms - now, -t.arms_go * dt, t.arms_go * dt));

        let free = whole.free();
        let upright = clamp(-t.level[0] * tipped, -t.level[1], t.level[1]);
        let help = axes[0] * help[0]
            + axes[1] * help[1]
            + axes[2] * clamp(miss(upright, tipping, 2), -level, level);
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

    fn touch(&mut self, t: &TrickTuning, grab: Option<Grab>) {
        let (mut trick, mut way, mut odd) = (Trick::default(), 0.0, false);
        let wall = self.on && self.began != 0.0;
        if self.on {
            (trick, way) = (self.named(t), self.rate[0].signum());
            odd = named(t, self.angle).spins % 2 != 0;
            self.settling = 0.15;
        }
        self.on = false;
        self.down = Some(Down {
            trick: Trick { grab, ..trick },
            way,
            wall,
            odd,
            holds: self.hands.folded > 0.5 || self.asked[1] && self.tuck > 0.4,
            ..Down::default()
        });
    }

    /// Watches how the landing goes, and helps a little.
    fn settle(&mut self, s: &Skier, dt: f64) {
        self.more = DVec3::ZERO;
        self.round = None;
        self.lost = 0.0;
        self.across = 0.0;
        self.arms = (self.arms).map(|now| now + clamp(CHEST - now, -8.0 * dt, 8.0 * dt));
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
        // A 180 out of switch is forward again. Decide from where the
        // skis actually land so an under-rotated spin still catches.
        if down.time <= dt && t.switch && !down.wall {
            let reverse = PI - fabs(skew) < t.slide[3];
            self.switch = reverse && (self.switch || down.odd);
        }
        let error = if self.switch {
            PI - fabs(skew)
        } else {
            fabs(skew)
        };
        let rough = error > t.sketchy[0]
            || tilt > t.sketchy[1]
            || fabs(round) > t.sketchy[2] && down.time > 0.1;
        down.rough |= rough;
        down.calm = if rough { 0.0 } else { down.calm + dt };

        // Backwards they keep turning until they look ahead again. Straight across
        // the path nobody helps.
        if !self.switch && down.time < 0.05 && PI - fabs(skew) < t.slide[3] {
            down.back = true;
        }
        if !down.back && !s.grind.touching() {
            let [from, to] = s.tune.ride.across;
            let cross = fmin(fabs(skew), PI - fabs(skew));
            self.across = if down.wall {
                smoothstep(from, to, cross)
            } else {
                // A sideways touchdown with speed across the edges is harder
                // to catch. Leave a slow skid and a straight switch landing alone.
                let slip = fabs(whole.velocity.dot(n.cross(skis).normalize_or_zero()));
                0.5 * smoothstep(0.85, 1.45, cross)
                    * smoothstep(3., 10., slip)
                    * (1.0 - smoothstep(0.05, t.settled[0], down.time))
            };
        }
        let left = 1.0 - smoothstep(0.6 * t.caught[0], t.caught[0], down.time);
        let tipping = whole.spin - n * round;
        let right = up.cross(n) * t.caught[1] - tipping * t.caught[2];
        let near = 1.0 - smoothstep(t.saved[0], t.saved[1], tilt);
        self.lost = smoothstep(t.saved[1], t.saved[2], tilt);
        self.more = right.clamp_length_max(t.caught[3]) * (left * near * (1.0 - self.across));
        down.rough |= down.holds;
        if down.holds && down.time < t.grab.caught {
            self.more = DVec3::ZERO;
            self.lost = 1.0;
        }
        if down.back && fabs(skew) > 0.3 {
            // On round the way they came, not back.
            let [quick, fastest, most, _] = t.slide;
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
        if !self.on && !self.pivoting() {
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

/// Whether a turn that has come so far, rad, at that pace, rad/s, and is let go now ends
/// near a whole number of rounds. A flip that has no time for one more goes on being told
/// so a little longer, because later is only worse. Without the time to open up nobody is
/// told anything. One flip on a small jump needs twice that: the boots are overhead then, and
/// come down sooner than they seem to.
fn says(t: &TrickTuning, air: &Air, i: usize, [angle, rate, ends]: [f64; 3]) -> bool {
    let [from, to, late] = t.says[i];
    let whole = libm::floor((ends - from) / TAU);
    let one_more = angle + rate * air.left > (whole + 1.0) * TAU + from;
    let past = ends - whole * TAU;
    let slow = if i == 1 && whole < 2.0 { 2.0 } else { 1.0 };
    let opens = air.left > t.thumb + slow * t.stretched[i][1];
    opens && whole > 0.0 && (past < to || !one_more && past < late)
}

/// How far the skis are round to the right of a way, about `up`, rad.
fn skew(s: &Skier, way: DVec3, up: DVec3) -> f64 {
    let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
    atan2(skis.cross(way).dot(up), skis.dot(way))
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
        grab: None,
    }
}
