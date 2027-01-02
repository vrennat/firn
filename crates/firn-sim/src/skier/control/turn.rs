//! How far the skier means to turn. It follows the stick no faster than a person can,
//! adds the weight thrown to a side, and lets a stop end across the slope. It also
//! tells how settled the turn is. No later step changes `turn`: `push` caps what comes
//! of it by the grip, and `slowing` can make a skid of it.

use super::sticks::Asked;
use super::{Sense, ease};
use crate::math::{G, clamp, fabs, fmax, fmin, lerp, smoothstep, sqrt};
use crate::skier::{Skier, SkierTuning};
use crate::terrain::Terrain;

/// Air that counts as a whole flight, and the time on the snow until nothing of it is
/// left in the legs, s. A bump is much shorter than the first.
const TAKE_OFF: f64 = 0.4;
const FOOTING: f64 = 0.6;

/// Letting go of one side to go to the other takes no thought.
/// Small corrections stay gentle.
pub(super) fn keen(t: &SkierTuning, stick: f64) -> f64 {
    smoothstep(t.keen[0], t.keen[1], fabs(stick))
}

pub(super) struct Meant {
    /// The turn, -1 to 1, to the right of the way the boots point.
    pub turn: f64,
    /// Weight thrown to the right, -1 to 1.
    pub shift: f64,
    /// How much more push, turning and help with it that weight is worth.
    pub harder: f64,
    pub tighter: f64,
    pub helped: f64,
    /// How far the stick points uphill, 0 to 1.
    pub across: f64,
    /// How far a held stop is through with turning, and stands on its edges, 0 to 1.
    pub plant: f64,
    pub standing: f64,
    /// The ground bends up under the skis.
    pub bends: bool,
    /// How long the stick has been at rest, and the body in this turn, both 0 to 1.
    pub settled: f64,
    pub even: f64,
    /// How much this is open snow, away from jumps, pipes and landings, 0 to 1.
    pub open: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Turn {
    /// Stick after the human reaction limit, -1 to 1.
    pub turn: f64,
    /// The right stick to the side on the snow, where the body's weight has moved by now.
    shift: f64,
    /// Where the stick last came to rest, and how long ago, s. While the body still
    /// leans against the turn, nothing is at rest.
    rest: [f64; 2],
    /// How long the body has leaned into this turn, s. Below 0 for a while after an upset.
    even: f64,
    /// How much of a flight is still in the legs: 1 in the air, 0 once they have
    /// stood on the snow for a while.
    aloft: f64,
}

impl Turn {
    /// `drift` is how far the skis were being swung sideways in the last tick.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        asked: &Asked,
        side: f64,
        drift: f64,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> Meant {
        let t = &s.tune;
        let ground = f.ground();
        let stick = asked.stick;
        let direction = s.tricks.direction();
        let back = f64::from(u8::from(stick * self.turn < 0.0)) * keen(t, stick);
        let open = self.open(s, asked, ground, terrain, dt);
        let turn_rate = lerp(t.measured_rates[0], t.turn_rate, open);
        let most = turn_rate * lerp(1.0, t.cross_turn, back) * dt;
        let [across, plant, standing] = stand(s, f, asked, drift);
        // Weight thrown to a side turns that way, or opens a turn the other way.
        // A thumb that pulls down to crouch is never quite straight, and a rail or a
        // curved wall steers for itself.
        let over = side
            * direction
            * smoothstep(0.1, 0.45, fabs(side))
            * f64::from(u8::from(s.ride.stick.is_none()))
            * ground
            * (1.0 - asked.slow);
        self.shift += (over - self.shift) * ease(dt, t.shift.time);
        let shift = self.shift;
        let to = clamp(stick + t.shift.turn * shift, -1.0, 1.0);
        self.turn += clamp(to * (1.0 - standing) - self.turn, -most, most);
        // Into a turn that is there already it digs in deeper than the stick alone.
        let deeper = fmax(shift * self.turn.signum(), 0.0)
            * smoothstep(0.4, 0.9, fabs(self.turn))
            * (1.0 - drift);
        let [harder, tighter, helped] = t.shift.deeper.map(|share| share * deeper);
        // Not where the ground bends up under the skis.
        let bends = !s.ride.on() && -f.tilting.dot(f.travel) > t.keen_bend[1] * G;
        let [settled, even] = self.settle(s, f, to, bends, dt);
        Meant {
            turn: self.turn,
            shift,
            harder,
            tighter,
            helped,
            across,
            plant,
            standing,
            bends,
            settled,
            even,
            open,
        }
    }

    /// Keep the run-in and the bottom of a pipe on the same response
    /// as its walls. Changing on contact moves the next takeoff. Ease
    /// into that response locally so a pipe doesn't slow a whole resort.
    /// After a flight the quick response comes back with the footing. All of it at
    /// the first touch tips over a skier who still sinks in.
    fn open(
        &mut self,
        s: &Skier,
        asked: &Asked,
        ground: f64,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> f64 {
        self.aloft = if ground < 0.5 {
            fmin(self.aloft + dt / TAKE_OFF, 1.0)
        } else {
            fmax(self.aloft - dt / FOOTING, 0.0)
        };
        let measured = ground < 0.5
            || s.tricks.spin().is_some()
            || s.tricks.settling()
            || asked.legs.pop > 0.
            || asked.slide.brake >= 0.1;
        let room = if measured {
            0.
        } else if let Some(shapes) = terrain.shapes() {
            let p = s.pelvis.pose.p;
            let room = shapes
                .list
                .iter()
                .map(|wall| wall.outside(p.x, p.z))
                .fold(80., fmin);
            smoothstep(40., 80., room)
        } else {
            1.
        };
        room * (1.0 - self.aloft)
    }

    /// How long the turn has gone on undisturbed: with the stick `to` one side at rest,
    /// and with the body leaning into it.
    fn settle(&mut self, s: &Skier, f: &Sense, to: f64, bends: bool, dt: f64) -> [f64; 2] {
        let t = &s.tune;
        let ground = f.ground();
        let [held, since] = self.rest;
        let [still, start, end] = t.settle;
        // Nothing is at rest in the air, or where the ground bends up.
        let upset = ground < 0.5 || bends || f.lean * self.turn < 0.0;
        self.rest = if upset || fabs(to - held) > still {
            [to, 0.0]
        } else {
            [held, since + dt]
        };
        let meant = keen(t, self.turn);
        let settled = smoothstep(start, end, self.rest[1]) * meant;
        // The thumb need not lie still for this one. A new turn is even as soon as the
        // body leans into it, but after a landing or a hard bump the legs need all their
        // quickness for longer. Backward the balance stays quick: the gentle one made
        // more falls there, at 25 m/s in cold powder most of all.
        self.even = if ground < 0.5 || bends || s.tricks.direction() < 0.0 {
            -0.5
        } else if f.lean * self.turn < 0.0 {
            fmin(self.even + dt, 0.0)
        } else {
            self.even + dt
        };
        [settled, smoothstep(0.0, 0.15, self.even) * meant]
    }
}

/// How far the stick points across the hill, how far a held stop is through with
/// turning, and how well it stands there.
fn stand(s: &Skier, f: &Sense, asked: &Asked, drift: f64) -> [f64; 3] {
    let t = &s.tune;
    let (h, right) = (f.heading, f.right);
    let upright = s.tricks.upright(f.normal);
    let stick = asked.stick;
    // A held stop ends with the skier standing across the slope.
    // Ease out of the pivot onto the uphill edges. A centred stick
    // with LT still means sideslip, and steering alone steps around.
    let stopping = fmax(asked.slow, drift * asked.legs.extend);
    let downhill = fmax(0.025, sqrt(h.y * h.y + right.y * right.y));
    let across = smoothstep(0.25, 0.9, right.y * stick.signum() / downhill);
    let plant = stopping
        * smoothstep(0.55, 0.9, fabs(stick))
        * across
        * (1.0 - smoothstep(0.5, t.brake_fade, f.travel.length()));
    // Stay braced on a slick slope if the relaxed edges cannot hold it.
    let slope = fabs(right.y) / fmax(upright, 0.02);
    let room = smoothstep(slope, slope + 0.3, f.grip / t.grip_reserve);
    let standing = smoothstep(0.9, 1.0, plant) * fmax(room, f.soft);
    [across, plant, standing]
}
