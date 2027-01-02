//! What a skier does from the lip to the snow. The simulation carries the body
//! through the air and lands it. Here it comes alive: low before the lip, long
//! and up over it, gathered, opened out on a big one, never quite still, with the
//! stick in shoulders and skis, and reaching for the snow at the end.
//!
//! Legs and skis hang free in the air, so the drawn ones may leave their place in
//! the simulation a little ([`Flight::carry`]). They are back before the snow.

use std::f64::consts::TAU;

use firn_sim::math::{Pose, lerp, smoothstep};
use firn_sim::skier::{Grab, Landed};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::skeleton::{Bone, RigidTransform, Skeleton};
use super::springs::DampedSpring1;
use crate::fall::{normal, touchdown};

/// How the body is held at one point of a flight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stance {
    /// Boots, from where the simulation has them: outwards, up and ahead, m.
    pub boots: [f64; 3],
    /// Tips of the skis up, rad.
    pub tips: f64,
    /// Hips from where the simulation has them: down and back, m.
    pub hips: [f64; 2],
    /// Chest bent forward, rad.
    pub fold: f64,
    /// Hands from the chest: outwards, up and forward, m.
    pub hands: [f64; 3],
    /// Poles from the hands: outwards, down and back.
    pub poles: [f64; 3],
}

impl Stance {
    fn to(&self, other: &Self, share: f64) -> Self {
        let mix = |a: f64, b: f64| lerp(a, b, share);
        let all = |a: [f64; 3], b: [f64; 3]| [0, 1, 2].map(|i| mix(a[i], b[i]));
        Self {
            boots: all(self.boots, other.boots),
            tips: mix(self.tips, other.tips),
            hips: [0, 1].map(|i| mix(self.hips[i], other.hips[i])),
            fold: mix(self.fold, other.fold),
            hands: all(self.hands, other.hands),
            poles: all(self.poles, other.poles),
        }
    }
}

/// The body with a hand on a ski. The side is that of the hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub stance: Stance,
    /// Skis and hips turned to the side of the hand, and the tips together, rad.
    pub turn: f64,
    pub cross: f64,
    /// The boot of the ski that is held, higher than the other by this, m.
    pub lift: f64,
    /// Chest turned and leaning to the side of the hand, rad.
    pub twist: f64,
    pub lean: f64,
}

impl Held {
    fn to(&self, other: &Self, share: f64) -> Self {
        let mix = |a: f64, b: f64| lerp(a, b, share);
        Self {
            stance: self.stance.to(&other.stance, share),
            turn: mix(self.turn, other.turn),
            cross: mix(self.cross, other.cross),
            lift: mix(self.lift, other.lift),
            twist: mix(self.twist, other.twist),
            lean: mix(self.lean, other.lean),
        }
    }
}

/// One grab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GrabPose {
    /// Where the hand holds the ski, from the ankle: outwards, up and ahead, m.
    pub hold: [f64; 3],
    /// At first, and tweaked as far as it goes.
    pub first: Held,
    pub full: Held,
}

/// All of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grabs {
    pub safety: GrabPose,
    pub mute: GrabPose,
    pub tail: GrabPose,
    pub truck: GrabPose,
    /// Seconds with the hand on the ski until the tweak begins, and is whole.
    pub tweak: [f64; 2],
    /// The free hand meanwhile, from the chest: outwards, up and forward, m.
    pub free_hand: [f64; 3],
    /// The elbow of the arm that holds this far outwards, or it goes through the ribs.
    pub elbow: f64,
    /// How fast the hand goes to the ski and back, 1/s.
    pub quick: f64,
}

impl Grabs {
    fn pose(&self, grab: Grab) -> &GrabPose {
        match grab {
            Grab::Safety => &self.safety,
            Grab::Mute => &self.mute,
            Grab::Tail => &self.tail,
            Grab::TruckDriver => &self.truck,
        }
    }
}

/// The stick in the air: a shifty, skis one way and shoulders the other.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shifty {
    /// Turn of the skis and of the hips at full stick, rad.
    pub skis: f64,
    pub hips: f64,
    /// Turn of the chest the other way on a big jump, and with the stick on a
    /// small one, rad.
    pub against: f64,
    pub along: f64,
    /// Lean of the whole body and of the chest, rad, and lift of the hand that is left behind, m.
    pub bank: f64,
    pub lean: f64,
    pub hand: f64,
    /// Spring that carries it: how fast, 1/s, and how damped.
    pub spring: [f64; 2],
}

/// What never quite stands still. All of it is slow.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alive {
    /// Small movements of the hands and of the boots, m, and of the tips, rad.
    pub hands: f64,
    pub boots: f64,
    pub tips: f64,
    /// One boot ahead of the other for the whole flight, m.
    pub lead: f64,
    /// Opened out, one hand is this far higher and ahead of its place, m, and the
    /// other lower and behind.
    pub apart: [f64; 2],
    /// The same for the boots.
    pub step: [f64; 2],
    /// Share of a full shifty that the body turns by itself, opened out.
    pub turn: f64,
    /// Now and then an arm goes out and up to catch the balance, m.
    pub catch: f64,
    /// The hips and the chest roll and turn against each other, rad.
    pub hips: f64,
}

/// Getting low for a lip, to stretch out over it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Load {
    /// How long before the lip, s, and how long before it the legs start to push.
    pub secs: [f64; 2],
    /// How far the ground must drop away below the path until then, m.
    pub drop: [f64; 2],
    /// Hips down, m, chest forward, rad, and hands from the chest: up and forward.
    pub hips: f64,
    pub fold: f64,
    pub hands: [f64; 2],
}

/// Coming up again after a landing, which takes a skier a while.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settle {
    pub secs: f64,
    /// Hips down, m, chest forward, rad, and hands outwards, up and forward, m.
    pub hips: f64,
    pub fold: f64,
    pub hands: [f64; 3],
}

/// Shoulders and eyes in a spin or a flip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turning {
    /// Rates at which the body is as small as it gets, sideways and over, rad/s.
    pub full: [f64; 2],
    /// Wound up against the turn to come in the crouch before a pop, and ahead of the
    /// hips in it, rad.
    pub wind: f64,
    pub lead: f64,
    /// The eyes lead the chest by so much, until the landing is within the second,
    /// rad.
    pub eyes: [f64; 2],
    /// How long the arms work after a landing that was only just held, s.
    pub wobble: f64,
}

/// How the skier is drawn in the air. Lengths belong to a skier of 1.80 m.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlightTuning {
    /// How far ahead the landing is seen, s.
    pub foresee: f64,
    /// Flights from this to that long, s: from a hop that only the knees answer
    /// to a jump with everything in it, and to one with time to open out.
    pub jump: [f64; 2],
    pub big: [f64; 2],
    pub load: Load,
    pub settle: Settle,
    /// Seconds after the lip in which the body stretches, and has drawn together.
    pub gather: [f64; 2],
    /// Share of a big flight in which the body opens out, and has.
    pub open: [f64; 2],
    /// And in which it closes again.
    pub close: [f64; 2],
    /// Time to the snow at which the legs start to reach, and do, s. On a short
    /// flight at most this share of it.
    pub reach: [f64; 2],
    pub reach_share: f64,
    /// The body tips forward by this share of the slope to come, long before the
    /// simulation squares it up to that slope. And by so much for a stick pushed
    /// forward, rad.
    pub dive: [f64; 2],
    /// Over a roll, off a lip, drawn together, opened out, and for the snow.
    pub roll: Stance,
    pub rise: Stance,
    pub tucked: Stance,
    pub float: Stance,
    pub down: Stance,
    /// Small for a spin, and rolled up for a flip.
    pub spin: Stance,
    pub flip: Stance,
    /// Let go of in the middle of either: long legs and wide arms that slow it down.
    pub wide: Stance,
    pub turning: Turning,
    pub grabs: Grabs,
    pub shifty: Shifty,
    pub alive: Alive,
    /// Trunk and thighs are this thick for hands and poles, clothes and all, m.
    pub clear: [f64; 2],
    /// A boot lets the shin lean forward this far, rad. What the legs would need
    /// more is this share tips down, and the rest brings the boot ahead.
    pub ankle: [f64; 2],
    /// How fast the legs and the trunk follow, 1/s.
    pub quick: [f64; 2],
    /// Leaning to the side in the air at which the arms start to fight for
    /// balance, and at which they do nothing else, rad.
    pub lost_from: f64,
    pub lost_full: f64,
}

/// One leg or the trunk on its way to where it should be.
type Part<const N: usize> = [DampedSpring1; N];

fn follow<const N: usize>(part: &mut Part<N>, to: [f64; N], rate: f64, dt: f64) {
    for (spring, to) in part.iter_mut().zip(to) {
        spring.step(to, rate, 1., dt);
    }
}

fn now<const N: usize>(part: &Part<N>) -> [f64; N] {
    part.map(|s| s.pos)
}

/// The flight so far. Every share is 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    /// Seconds since the skis left the snow, to the landing, and both together.
    pub time: f64,
    left: f64,
    whole: f64,
    /// Makes no two flights alike.
    seed: f64,
    /// From a hop to a jump with everything in it.
    size: f64,
    /// Off the snow: hands, head and poles take the stance of a flight.
    pub aloft: f64,
    /// Drawn together, and legs reaching for the snow.
    gathered: f64,
    reach: f64,
    /// The snow is near, whatever the legs do: they have to be in their place.
    near: f64,
    /// Really off balance: the arms fight for it.
    pub fight: f64,
    /// Forearms up for a hard impact, even when the skier is still upright.
    brace: f64,
    /// Left of a landing that was only just held, 1 to 0.
    wobble: f64,
    /// Low before a lip, and still low after a landing: how low that asks for, and is.
    load: f64,
    sunk: f64,
    low: f64,
    /// Where the skis will meet the snow, and how much the eyes are on it.
    landing: Option<DVec3>,
    spot: f64,
    /// How much of a spin and of a flip goes on, and to the right and forward or not.
    whirl: f64,
    ball: f64,
    /// And how small they make themselves for it.
    tuck: f64,
    /// They were small in this flight, and how far they have opened out of it.
    curled: bool,
    wide: f64,
    /// Where the eyes go before they find the landing, and how much they do.
    search: (DVec3, f64),
    /// The legs hang free: how much they may leave their place.
    free: DampedSpring1,
    /// Left and right leg: outwards, up, ahead, turned left and tips up.
    legs: [Part<5>; 2],
    /// Hips down and back, turned left; chest forward, turned left, leaning right.
    trunk: Part<6>,
    /// The whole body tipped forward and to the right, rad.
    lay: Part<2>,
    /// The stick, with some swing in it.
    stick: DampedSpring1,
    /// A hand on a ski, the last grab, how long it is held, s, and which hand: 1 the
    /// left one, -1 the right one.
    grab: DampedSpring1,
    kind: Option<Grab>,
    hand: Option<firn_sim::skier::GrabHand>,
    held: f64,
    side: f64,
    /// Extension of the left and the right leg, whichever is free while the arm on its
    /// side reaches across for a Mute.
    extension: [DampedSpring1; 2],
    /// The legs bring a ski the rest of the way to the hand, seen from the hips, m.
    meets: [DVec3; 2],
    /// Hands and poles as wanted now, for the left and the right.
    hands: [DVec3; 2],
    poles: [f64; 3],
}

/// Slow waves that do not repeat in step with each other.
fn wave(time: f64, hz: f64, phase: f64) -> f64 {
    let at = TAU * (hz * time + phase);
    0.72 * at.sin() + 0.28 * (1.93 * at + 4.1 * phase).sin()
}

/// How much a lip is just ahead: the ground drops away below the path.
fn lip_ahead(c: &Load, s: &Snapshot, skis: DVec3, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
    let speed = s.velocity.length();
    if s.mode != SkierMode::Skiing || speed < 5. || s.grind.stance > 0. {
        return 0.;
    }
    let drop = |secs: f64| {
        let p = skis + s.velocity * secs - DVec3::Y * (4.905 * secs * secs);
        p.y - ground(p.x, p.z)
    };
    let [low, push] = c.secs;
    let ahead = smoothstep(c.drop[0], c.drop[1], drop(low));
    if ahead == 0. {
        return 0.;
    }
    let over = smoothstep(0.2 * c.drop[0], c.drop[0], drop(push));
    ahead * (1. - over) * smoothstep(5., 8., speed)
}

/// How far the shin leans forward in a boot at `p` when the leg hangs from
/// `hip`, rad.
fn lean(skel: &Skeleton, hip: DVec3, p: DVec3, q: DQuat) -> f64 {
    let (thigh, shank) = (skel.thigh_len, skel.shank_len);
    let to = q.conjugate() * (hip - p);
    let far = to
        .length()
        .clamp((thigh - shank).abs() + 0.01, thigh + shank - 1e-3);
    let bend = (shank * shank + far * far - thigh * thigh) / (2. * shank * far);
    to.z.atan2(to.y) + bend.clamp(-1., 1.).acos()
}

/// How far the simulated legs are drawn up from hanging loose, m, and the chest is bent
/// over the hips, rad.
fn folded(s: &Snapshot) -> [f64; 2] {
    let up = s.pelvis.q * DVec3::Y;
    let legs = (s.boots.iter()).map(|b| (s.pelvis.p - b.p).dot(up));
    let chest = s.pelvis.q.conjugate() * (s.upper.q * DVec3::Y);
    [
        (0.86 - 0.5 * legs.sum::<f64>()).clamp(0., 0.4),
        (chest.z.atan2(chest.y) - 0.1).clamp(0., 1.2),
    ]
}

impl Flight {
    /// Goes on by a frame. `pull` is what bends the path, m/s².
    pub fn step(
        &mut self,
        c: &FlightTuning,
        s: &Snapshot,
        pull: DVec3,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        let skis = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        // Straight down from a ski on a steep wall it is far to the snow.
        let gap = (skis.y - ground(skis.x, skis.z)) * normal(ground, skis).y;
        let load = s.skis[0].load + s.skis[1].load;
        // The simulation calls it a flight only after a while. On a hop that is
        // half of it.
        let off = s.mode == SkierMode::Airborne
            || (s.mode == SkierMode::Skiing && load < 1. && gap > 0.05 && s.grind.stance == 0.);
        let up = f64::from(off);
        let ease = |now: &mut f64, to: f64, secs: f64| {
            *now += (to - *now) * (1. - (-dt / secs).exp());
        };
        if off && self.time == 0. {
            self.seed = (s.tick as f64 * 0.618_034).fract();
            self.side = if self.seed < 0.5 { 1. } else { -1. };
            self.whole = 0.;
        }
        if !off && self.time > 0. && s.mode == SkierMode::Skiing {
            self.sunk = self.sunk.max(self.size);
        }
        self.sunk *= (-dt / c.settle.secs).exp();
        // The hips take a moment to get there, however sudden the snow was.
        ease(&mut self.low, self.sunk, 0.05);
        self.time = if off { self.time + dt } else { 0. };

        let end = if off {
            touchdown(skis, s.velocity, pull, ground, c.foresee)
        } else {
            None
        };
        self.landing = end.map(|e| e.place);
        self.left = match end {
            Some(e) => e.secs,
            None if off => c.foresee,
            None => 0.,
        };
        let whole = self.time + self.left;
        if self.whole == 0. {
            self.whole = whole;
        }
        ease(&mut self.whole, whole, 0.12);
        ease(&mut self.aloft, up, if off { 0.09 } else { 0.13 });

        // --- When what happens ---
        let size = smoothstep(c.jump[0], c.jump[1], self.whole);
        self.size = size;
        let big = smoothstep(c.big[0], c.big[1], self.whole);
        let begin = c.reach[0].min(c.reach_share * self.whole).max(0.05);
        let near = 1. - smoothstep(begin * c.reach[1] / c.reach[0], begin, self.left);
        ease(&mut self.near, up * near, 0.05);
        // Not with a hand still on a ski, or tucked up in a trick.
        let near = near * (1. - s.trick.tuck);
        ease(&mut self.reach, up * near, 0.05);
        // Dropping fast along a steep slope is fine. It is the speed into
        // the landing that brings the gloves up. Let the skier finish a grab.
        let threat = end.filter(|e| e.secs < 0.45).map_or(0., |e| {
            let arrival = s.velocity + pull * e.secs;
            let into = -arrival.dot(normal(ground, e.place));
            smoothstep(10.5, 13., into) * smoothstep(0.45, 0.13, e.secs)
        });
        ease(&mut self.brace, threat, 0.07);
        let together = smoothstep(c.gather[0], c.gather[1], self.time);
        ease(
            &mut self.gathered,
            up * size * together * (1. - self.reach),
            0.06,
        );
        let far = self.time / self.whole.max(0.1);
        let opened =
            smoothstep(c.open[0], c.open[1], far) * smoothstep(c.close[1], c.close[0], far);

        // --- What the player asks for ---
        // One hand lets go before another grab begins.
        let grab = s.trick.grab.filter(|_| off);
        use firn_sim::skier::GrabHand;
        let hand = s
            .trick
            .hand
            .filter(|_| grab.is_some() && grab != Some(Grab::TruckDriver));
        let same = grab == self.kind && hand == self.hand;
        let holds = grab.is_some() && (same || self.grab.pos < 0.1);
        if holds && !same || self.grab.pos < 0.02 {
            self.hand = hand;
            self.kind = grab;
            self.held = 0.;
            let ways = [s.trick.rate[0], s.control.stick];
            self.side = match grab {
                _ if hand == Some(GrabHand::Left) => 1.,
                _ if hand == Some(GrabHand::Right) => -1.,
                Some(Grab::Mute | Grab::Tail) => -1.,
                // The hand on the side of a spin or of the stick, or that of this flight.
                Some(Grab::Safety) => {
                    (ways.into_iter().find(|v| v.abs() > 0.25)).map_or(self.side, |v| -v.signum())
                }
                _ => self.side,
            };
        }
        self.held += if holds { dt } else { 0. };
        self.grab.step(f64::from(holds), c.grabs.quick, 1., dt);
        let hold = self.grab.pos.clamp(0., 1.);
        // Make room while letting go of the previous grab. Keep that
        // space on the way out until the glove is past the knee again.
        let cross = grab == Some(Grab::Mute) && (same || hold < 0.85)
            || self.kind == Some(Grab::Mute) && hold > 0.25;
        // It makes room before the hand that is asked for has taken over.
        let reaching = match (grab, hand) {
            (Some(Grab::Mute), Some(GrabHand::Left)) => 1.,
            (Some(Grab::Mute), _) => -1.,
            _ => self.side,
        };
        for (leg, sign) in self.extension.iter_mut().zip([1., -1.]) {
            let free = cross && sign == reaching;
            leg.step(f64::from(free), 1.25 * c.grabs.quick, 1., dt);
        }
        let [from, full] = c.grabs.tweak;
        let tweak = smoothstep(from, full, self.held);
        let mut held = self.kind.map_or(Held::default(), |g| {
            let pose = c.grabs.pose(g);
            pose.first.to(&pose.full, tweak)
        });
        // Most of it the simulated body does itself. Only the rest is drawn on top.
        let [legs, chest] = folded(s);
        held.stance.boots[1] = (held.stance.boots[1] - legs).max(0.);
        held.stance.fold = (held.stance.fold - chest).max(0.);
        // The one that is held by its other hand, across the body.
        let across = if self.kind == Some(Grab::Mute) {
            -1.
        } else {
            1.
        };
        self.stick.step(
            s.control.stick * up * f64::from(!s.trick.on),
            c.shifty.spring[0],
            c.shifty.spring[1],
            dt,
        );
        let stick = self.stick.pos * (1. - self.reach);
        // A trick has the body to itself.
        let trick = s.trick;
        let [spin, flip] = [0, 1].map(|i| trick.rate[i] / c.turning.full[i]);
        ease(&mut self.whirl, spin.abs().min(1.), 0.07);
        ease(&mut self.ball, flip.abs().min(1.), 0.09);
        ease(&mut self.tuck, (trick.tuck * 1.3).min(1.), 0.05);
        // A tap turns them less than that.
        let turns = trick.turned.iter().any(|turned| turned.abs() > 0.6);
        let curled = off && trick.on && (self.curled || turns && trick.tuck > 0.3);
        if curled && !self.curled && spin.abs() > 0.3 && grab.is_none() && hold < 0.1 {
            // The outer arm goes round ahead of the chest and the inner one behind it.
            self.side = spin.signum();
        }
        self.curled = curled;
        let wide = f64::from(self.curled) * smoothstep(0.25, 0., trick.tuck);
        ease(&mut self.wide, wide, 0.07);
        self.search = self.eyes(c, s);

        // --- The stance ---
        let rise = c.roll.to(&c.rise, size);
        let tucked = c.roll.to(&c.tucked, size);
        // Going round, both arms stay where they are.
        let open = big * opened * (1. - hold) * (1. - self.turning());
        let stance = rise
            .to(&tucked, together)
            .to(&c.float, open)
            .to(&c.float, self.turning())
            // A spin folds the body up less than a flip does, and the arms go in all the way.
            .to(&c.spin, self.whirl * (2.4 * self.tuck).min(1.))
            .to(&c.flip, self.ball * self.tuck)
            // However slow it gets, the body shows what slows it.
            .to(&c.wide, self.wide)
            .to(&held.stance, hold)
            .to(&c.down, self.reach * lerp(0.6, 1., size));

        // --- Never still ---
        let a = &c.alive;
        let slow = |hz: f64, k: f64| wave(self.time, hz, self.seed + 0.377 * k);
        let busy = hold.max(self.turning());
        let loose = (0.4 + 0.6 * size) * (1. - 0.6 * self.reach) * (1. - 0.7 * busy);
        let catch = [0, 1].map(|i| {
            let k = i as f64;
            slow(0.46 + 0.09 * k, 3. + k).max(0.).powi(2) * size * loose * a.catch
        });

        let sh = &c.shifty;
        // With nothing asked for, a big one turns a little to its own side as it
        // opens, and back, and so does one with a hand on the boot.
        let own = -self.side * a.turn * open.max(hold) * (1. - self.reach);
        let own = own * (1. - self.stick.pos.abs()).max(0.);
        // First grab down, then roll the same thumb past the diagonal.
        // The same hand stays on the ski. Let the shoulders unwind with
        // the legs near the snow, even if the player still holds on.
        let safety = self.kind == Some(Grab::Safety);
        let roll = if safety && holds {
            let side = s.control.side;
            let past = side.abs() - s.control.draw.abs().max(0.6);
            -side.signum() * smoothstep(0., 0.2, past) * hold * (1. - self.near)
        } else {
            0.
        };
        let turn = (-stick * lerp(0.35, 1., size) + own) * (1. - hold) + 0.65 * roll;
        let grip = self.side * hold;
        // On a short safety the ski and the shoulder travel together.
        // Start gathering as soon as the hand leaves its free position.
        let pickup = if safety && holds { c.grabs.quick } else { 0. };
        // Lead a spinning flip with one shoulder. Fold the knee on that
        // side deeper and leave the other ski a little farther ahead.
        let cork = spin.clamp(-1., 1.) * self.ball * self.tuck * (1. - hold) * (1. - self.reach);
        // Everything is back in its place before the skis touch, or within a tenth of a
        // second when they touch too soon.
        let hang = up * (1. - self.near);
        let leg_rate = c.quick[0] * if off { 1. + self.reach } else { 3. };
        self.free.step(hang, leg_rate, 1., dt);
        // The simulation keeps the skier upright until just before the snow, and
        // then turns them to the slope. This much of it is still to come.
        let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
        let tipped = (s.pelvis.q * DVec3::Y).dot(way).clamp(-1., 1.).asin();
        let slope = self.slope_to_come(s, ground);
        let dive = c.dive[0] * slope * smoothstep(0.05, 0.7, far)
            + c.dive[1] * s.control.stance * (1. - self.reach);
        let calm = f64::from(!trick.on);
        let dive = ((dive - tipped.max(0.)) * size).clamp(-0.3, 0.6) * calm;
        let bank = stick * sh.bank * size;
        follow(
            &mut self.lay,
            [dive * hang, bank * hang],
            leg_rate * if off { 0.6 } else { 1. },
            dt,
        );
        for (i, sign) in [(0, 1.), (1, -1.)] {
            let k = i as f64;
            let lead = sign * (self.side * a.lead + a.boots * slow(0.31, 7.));
            let apart = sign * self.side * (0.35 + 0.65 * open) * (1. - hold);
            let lift = f64::from(sign == self.side * across) * held.lift * hold;
            let free_ski = f64::from(safety && sign != self.side) * hold;
            let extend = (-sign * cork).max(0.);
            let to = [
                stance.boots[0] + 0.3 * a.boots * slow(0.4, 8. + k),
                stance.boots[1]
                    + (a.boots * slow(0.52 + 0.07 * k, 10. + k) + a.step[0] * apart) * loose * size
                    + lift
                    - 3. * a.step[0] * extend
                    - 0.5 * held.lift * free_ski,
                stance.boots[2] + (lead + a.step[1] * apart) * loose * size
                    - 1.5 * a.step[1] * sign * cork
                    + a.step[1] * free_ski * (1. + 1.7 * roll * self.side),
                turn * sh.skis + held.turn * grip - sign * held.cross * hold
                    + 0.5 * a.tips * loose * slow(0.43, 12. + k),
                stance.tips * (1. - 0.55 * free_ski)
                    + a.tips * loose * slow(0.57 + 0.06 * k, 14. + k),
            ];
            follow(
                &mut self.legs[i],
                to.map(|v| v * hang),
                leg_rate + pickup,
                dt,
            );
        }

        // --- Hips and chest ---
        let lip = if off {
            0.
        } else {
            lip_ahead(&c.load, s, skis, ground)
        };
        ease(&mut self.load, lip, 0.06);
        let rock = a.hips * loose * slow(0.38, 17.);
        let tilt = a.hips * loose * slow(0.29, 18.) + 0.35 * (catch[1] - catch[0]);
        let shoulders = lerp(turn * sh.along, -turn * sh.against, size);
        let hips = turn * sh.hips + rock + held.turn * grip;
        let to = [
            stance.hips[0] * up + c.load.hips * self.load + c.settle.hips * self.low,
            stance.hips[1] * up + 0.04 * self.load,
            hips * up,
            // Tipped far forward already, the chest folds less, and the skier
            // still sees where they are going. It only takes the fold away: bending
            // back as well would stand the skier up over every steep roll.
            // A hand on a ski has to stay there.
            (stance.fold
                - (0.8 * (self.lay[0].pos + tipped * calm).max(0.) * (1. - hold))
                    .min(stance.fold.max(0.)))
                * up
                + c.load.fold * self.load
                + c.settle.fold * self.low,
            // From the hips, which turn already.
            (shoulders - 1.6 * rock - hips + held.twist * grip
                - c.turning.lead * spin.clamp(-1., 1.) * (1. - self.reach))
                * up
                + c.turning.wind * s.control.stick * s.control.draw.max(0.) * (1. - up),
            (stick * sh.lean * lerp(0.5, 1., size) + tilt - held.lean * grip) * up,
        ];
        follow(&mut self.trunk, to, c.quick[1] + pickup, dt);

        // --- Hands ---
        let cover = self.brace * self.approach();
        // Open the arms to check a spin. When the rotation runs out
        // before the snow arrives, carry the grips low and forward.
        let coast = self.wide
            * (1. - smoothstep(0.06, 0.32, self.turning()))
            * (1. - hold)
            * (1. - self.reach);
        for (i, sign) in [(0, 1.), (1, -1.)] {
            let k = i as f64;
            let [x, y, z] = stance.hands;
            let x = lerp(x, c.float.hands[0], coast);
            let y = lerp(y, c.roll.hands[1], coast);
            let z = lerp(z, 0.5 * (c.float.hands[2] + c.down.hands[2]), coast);
            let small = a.hands * loose;
            // Opened out or leading a diagonal rotation, one arm is high
            // and ahead and the other low and behind.
            let apart = sign
                * self.side
                * open.max(self.wide)
                * (1. - self.reach)
                * (1. - self.turning())
                * (1. - 0.7 * coast)
                + sign * cork;
            // Skis to the right leave the left hand behind and high.
            let left_behind = (-sign * turn).max(0.);
            let to = DVec3::new(
                x + small * 0.8 * slow(0.83, 20. + k) + catch[i] + 0.7 * sh.hand * left_behind,
                y + small * slow(0.71, 22. + k)
                    + 0.6 * catch[i]
                    + sh.hand * left_behind
                    + 0.05 * self.seed_of(24. + k) * size
                    + a.apart[0] * apart,
                z + small * 0.7 * slow(0.64, 26. + k)
                    - 0.6 * catch[i]
                    - 0.6 * sh.hand * (sign * turn).max(0.)
                    + 0.05 * self.seed_of(28. + k) * size
                    + a.apart[1] * apart,
            );
            let free = f64::from(!self.hand_on(sign)) * hold;
            let to = to.lerp(DVec3::from(c.grabs.free_hand), free);
            let to = to + DVec3::new(0., 0.32, -0.06) * cover;
            self.hands[i] = to * DVec3::new(sign, 1., 1.);
        }
        self.poles = stance.poles;

        // --- Eyes: first along the way, then on the landing ---
        let seen = smoothstep(2.2, 1.2, self.left).max(1. - big);
        self.spot = seen;

        // Lying on the side in the air is off balance, however it came about.
        let side = s.pelvis.left().y.clamp(-1., 1.).asin().abs();
        let lost = smoothstep(c.lost_from, c.lost_full, side);
        // So is a trick that was only just held, for as long as it slows the skier.
        for e in &s.events {
            if let SimEvent::Trick { landed, .. } = e {
                self.wobble = f64::from(*landed == Landed::Sketchy);
            }
        }
        self.wobble = (self.wobble - dt / c.turning.wobble).max(0.);
        ease(
            &mut self.fight,
            (up * lost * calm).max(self.wobble.sqrt()),
            0.12,
        );
    }

    /// In a turn the eyes go ahead of the chest until they find the landing.
    fn eyes(&self, c: &FlightTuning, s: &Snapshot) -> (DVec3, f64) {
        let [front, up] = [DVec3::Z, DVec3::Y].map(|v| s.upper.q * v);
        let way = self.landing.map_or(s.velocity, |p| p - s.com);
        let way = way.normalize_or(front);
        let [lead, seen] = c.turning.eyes;
        let side = s.trick.rate[0].signum();
        // How far the chest still has to turn until it faces the landing.
        let over = up.cross(front);
        let to_go = (-side * way.dot(over)).atan2(way.dot(front));
        let blind = if to_go < 0. { to_go + TAU } else { to_go };
        let blind = smoothstep(seen, seen + 0.3, blind);
        let ahead = DQuat::from_axis_angle(up, -side * lead) * front - up * 0.15;
        // Head back to look for the snow, or chin on the chest.
        let back = front - up * (1.4 * s.trick.rate[1].signum());
        let hidden = 1. - smoothstep(0.2, 0.6, back.normalize().dot(way));
        if self.ball > self.whirl {
            (back.normalize(), self.ball * hidden)
        } else {
            (ahead.normalize(), self.whirl * blind)
        }
    }

    /// How much a spin or a flip has the body to itself, 0 to 1.
    pub fn turning(&self) -> f64 {
        self.whirl.max(self.ball)
    }

    /// How much the skier turns over, so that the horizon says nothing, 0 to 1.
    pub fn over(&self) -> f64 {
        self.ball
    }

    /// Something of this flight's own, -1 to 1.
    fn seed_of(&self, k: f64) -> f64 {
        (TAU * (self.seed * 5.3 + 0.377 * k)).sin()
    }

    /// How steeply the ground falls where the skier lands, along the way, rad.
    fn slope_to_come(&self, s: &Snapshot, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
        let Some(p) = self.landing else {
            return 0.;
        };
        let way = s.velocity.with_y(0.).normalize_or(DVec3::Z) * 3.;
        let height = |p: DVec3| ground(p.x, p.z);
        ((height(p - way) - height(p + way)) / 6.)
            .atan()
            .clamp(0., 0.9)
    }

    /// The snapshot with boots and skis where this flight has them, or None when
    /// they are where the simulation has them. Snow that comes sooner than foreseen
    /// finds them still on their way back, and they go the rest of it then.
    pub fn carry(&self, c: &FlightTuning, skel: &Skeleton, s: &Snapshot) -> Option<Snapshot> {
        let legs = self.legs.each_ref().map(now);
        let lay = now(&self.lay);
        let meets = self.meets.iter().flat_map(|m| m.as_ref());
        let offsets = legs.iter().flatten().chain(&lay).chain(meets);
        if offsets.chain([&self.free.pos]).all(|v| v.abs() < 1e-4) {
            return None;
        }
        let mut own = s.clone();
        let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
        let turn = DQuat::from_axis_angle(DVec3::Y.cross(way), lay[0])
            * DQuat::from_axis_angle(way, lay[1]);
        let tip = |pose: &mut Pose| {
            pose.p = s.com + turn * (pose.p - s.com);
            pose.q = turn * pose.q;
        };
        tip(&mut own.pelvis);
        tip(&mut own.upper);
        for i in 0..2 {
            tip(&mut own.boots[i]);
            if own.skis[i].attached {
                tip(&mut own.skis[i].pose);
            }
        }
        let s = &own.clone();
        let hips = s.pelvis.q.normalize();
        for (i, sign) in [(0, 1.), (1, -1.)] {
            let [out, up, ahead, turn, tips] = legs[i];
            let boot = RigidTransform::new(s.boots[i].p, s.boots[i].q);
            // The free ski levels out as the other comes up to the hand.
            let extend = self.extension[i].pos * self.hanging();
            let q = DQuat::from_axis_angle(hips * DVec3::Y, turn)
                * boot.q
                * DQuat::from_rotation_x(0.68 * extend - tips);
            let meets = self.meets[i] * self.hanging();
            let p = boot.p + hips * (DVec3::new(sign * out, up, ahead) * skel.scale + meets);
            let [down, back, _] = self.hips();
            let thigh = [Bone::ThighL, Bone::ThighR][i];
            let hip = s.pelvis.p
                + hips
                    * (skel.local_offset(Bone::Pelvis, thigh)
                        - DVec3::new(0., down, back) * skel.scale);
            // Draw a tucked boot back and down. Leave a leg that's already
            // clear alone. Distances are from the hip, scaled to the rider.
            let p = if extend > 0. {
                let local = hips.conjugate() * (p - hip);
                let down = (local.y + 0.59 * skel.scale).max(0.);
                let back = (local.z - 0.15 * skel.scale).max(0.);
                p - hips * DVec3::new(0., down, back) * extend
            } else {
                p
            };
            let over = (lean(skel, hip, p, q) - c.ankle[0]).max(0.) * self.free.pos;
            let swing = DQuat::from_axis_angle(q * DVec3::X, -over * (1. - c.ankle[1]));
            let to = RigidTransform::new(
                hip + swing * (p - hip),
                q * DQuat::from_rotation_x(over * c.ankle[1]),
            );
            (own.boots[i].p, own.boots[i].q) = (to.p, to.q);
            let ski = &mut own.skis[i];
            if ski.attached {
                let at = to.compose(
                    boot.inverse()
                        .compose(RigidTransform::new(ski.pose.p, ski.pose.q)),
                );
                (ski.pose.p, ski.pose.q) = (at.p, at.q);
            }
        }
        Some(own)
    }

    /// How much the boots can be away from the simulation.
    pub fn hanging(&self) -> f64 {
        self.free.pos.clamp(0., 1.)
    }

    /// How much of the tall stance of an easy run is left, 0 to 1.
    pub fn tall(&self) -> f64 {
        1. - self.gathered.max(self.low)
    }

    /// Hips down and back, m, and turned left, rad.
    pub fn hips(&self) -> [f64; 3] {
        let [down, back, turn, ..] = now(&self.trunk);
        [down, back, turn]
    }

    /// Chest from the hips: forward, turned left and leaning right, rad.
    pub fn chest(&self) -> DVec3 {
        let [.., fold, turn, lean] = now(&self.trunk);
        DVec3::new(fold, turn, lean)
    }

    /// Both arms are free to prepare for contact after a grab.
    pub fn approach(&self) -> f64 {
        self.reach * self.aloft * (1. - self.grab.pos.clamp(0., 1.))
    }

    /// How much of the usual pole grip remains during a trick.
    pub fn unoccupied(&self) -> f64 {
        1. - self.turning().max(self.grab.pos.clamp(0., 1.))
    }

    /// Empty hands stay low over a roller. Give them to the flight
    /// pose for a long jump, a rotation or a grab.
    pub fn free_hands(&self) -> f64 {
        1. - self.aloft
            * self
                .size
                .max(self.turning())
                .max(self.grab.pos.clamp(0., 1.))
    }

    /// Where a hand goes, seen from the chest, the left one for `side` 0.
    /// `usual` is where it would be on the snow.
    pub fn hand(&self, c: &FlightTuning, side: usize, usual: DVec3, fallen: f64, t: f64) -> DVec3 {
        let sign = [1., -1.][side];
        // Low before a lip the hands go down and back, to come through from there.
        let [up, on] = c.load.hands;
        let usual = usual + DVec3::new(sign * 0.02, up, on) * self.load;
        let [out, up, on] = c.settle.hands;
        let usual = usual + DVec3::new(sign * out, up, on) * self.low;
        if self.aloft < 0.001 && self.fight < 0.001 {
            return usual;
        }
        let phase = t * 4.1 + if side == 0 { 0. } else { 1.8 };
        // They stay in view when the chest folds down over the knees.
        let calm = DQuat::from_rotation_x(-0.55 * self.chest().x) * self.hands[side];
        let fight = DVec3::new(
            sign * (0.13 + 0.06 * phase.sin()),
            0.05 + 0.20 * (sign * fallen).max(0.) + 0.07 * (phase * 1.15).cos(),
            -0.05 + 0.06 * phase.cos(),
        );
        usual.lerp(calm, self.aloft) + fight * self.fight * self.aloft.max(self.wobble.sqrt())
    }

    fn hand_on(&self, sign: f64) -> bool {
        sign == self.side || self.kind == Some(Grab::TruckDriver)
    }

    /// How firmly a hand holds a ski, 0 to 1, whether that is the left one, and where
    /// from its ankle, m.
    pub fn holds(&self, c: &FlightTuning, sign: f64) -> Option<(f64, bool, DVec3)> {
        let grab = self.kind.filter(|_| self.hand_on(sign))?;
        let own = if grab == Grab::Mute { -sign } else { sign };
        let [out, up, ahead] = c.grabs.pose(grab).hold;
        let firm = smoothstep(0.25, 0.85, self.grab.pos) * self.aloft;
        Some((firm, own > 0., DVec3::new(own * out, up, ahead)))
    }

    /// Each leg makes up the distance the hand came up short, in metres.
    /// Update both legs once, even when one hand switches to the opposite ski.
    pub fn reaches(&mut self, shortfall: [Option<DVec3>; 2], dt: f64) {
        for (offset, short) in self.meets.iter_mut().zip(shortfall) {
            if let Some(short) = short {
                let to = *offset - short * (8. * dt).min(1.);
                // An ankle gives little to the side.
                *offset = to.with_x(to.x.clamp(-0.08, 0.08)).clamp_length_max(0.22);
            } else {
                *offset *= (-10. * dt).exp();
            }
        }
    }

    /// Way of the poles from the hands, seen from the hips.
    pub fn pole(&self, sign: f64) -> DVec3 {
        let [out, down, back] = self.poles;
        DVec3::new(sign * out, -down, -back)
    }

    /// Where the eyes go in the air, if anywhere.
    pub fn gaze(&self, head: DVec3, velocity: DVec3) -> Option<DVec3> {
        let landing = self.landing?;
        let flat = velocity.with_y(0.);
        // A little on from where the skis come down. With time to spare the
        // eyes are on the slope below it.
        let near = landing + flat * 0.25;
        let far = landing + flat * 1.6;
        let turn = DQuat::from_rotation_y(-0.35 * self.stick.pos * (1. - self.reach));
        let to = turn * (far.lerp(near, self.spot) - head);
        let (search, share) = self.search;
        Some(head + to.lerp(search * to.length(), share))
    }
}
