//! How far the skis are tipped on edge, to turn the feet back under the body.
//! The balance asks for a push. The snow's bite turns that into an angle, and then the
//! rest overrides it in this order: the arc of the stick, a pivot that flattens the
//! skis, skis that slide sideways, skis that come round from backwards. The last word
//! is how fast an edge may roll. `ankles` adds what each foot does on its own.

use super::balance::Balance;
use super::lean::Leaning;
use super::push::Push;
use super::slowing::Slowing;
use super::turn::Meant;
use super::{Sense, ease};
use crate::math::{G, acos, clamp, fabs, fmax, fmin, lerp, smoothstep};
use crate::skier::Skier;

pub(super) struct Edging {
    /// Wanted edge angle, rad.
    pub edge: f64,
    /// Push the path has to bend by, per kilogram, to the right.
    pub needed: f64,
    /// The side the snow pushes to: 1 right, -1 left.
    pub side: f64,
    /// Sideways pull of the hidden hand that starts the body across, m/s².
    pub carried: f64,
    /// How much the body is winding itself up for a pivot, 0 to 1.
    pub winding: f64,
}

/// What the edges have to give.
struct Pull {
    push: f64,
    needed: f64,
    side: f64,
    /// Force over load, whichever way.
    total: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Edges {
    pub edge: f64,
    carried: f64,
    /// How far the body has wound itself up for a pivot, 0 to 1. At 1 it lets
    /// the skis go.
    wound_up: f64,
    wind_side: f64,
}

impl Edges {
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        meant: &Meant,
        slowing: &Slowing,
        push: &Push,
        lean: &Leaning,
        balance: &Balance,
        first: bool,
        dt: f64,
    ) -> Edging {
        let pull = self.pull(s, f, meant, push, lean, balance, dt);
        let edge = angle(s, f, push, &pull);
        if first {
            self.edge = 0.5 * (f.edge[0] + f.edge[1]);
        }
        let winding = self.wind(s, f, meant.turn, slowing.drift, push.pivot);
        let edge = flatten(s, f, meant.turn.signum(), push.pivot, winding, edge);
        self.roll(s, meant, lean, edge, dt);
        Edging {
            edge: self.edge,
            needed: pull.needed,
            side: pull.side,
            carried: self.carried,
            winding,
        }
    }

    /// The push that keeps the feet under the body.
    fn pull(
        &mut self,
        s: &Skier,
        f: &Sense,
        meant: &Meant,
        push: &Push,
        lean: &Leaning,
        balance: &Balance,
        dt: f64,
    ) -> Pull {
        let t = &s.tune;
        let (turn, bite, gn, buried) = (meant.turn, push.bite, push.weight, push.buried);
        let (y, y_rate, z) = (f.offset.x, f.offset_rate.x, f.tall());
        let w = balance.w;
        // Skis answer late, so look ahead by about that much.
        let soon = y + y_rate * (1.0 / w + t.balance[1]);
        let mut side_push =
            w * w * (soon + (balance.close * (soon - balance.wanted) - balance.coming) / w);
        // To tip over to the other side, the feet would first have to turn harder
        // the old way. The hidden hand starts the body across instead, which
        // also bends the path the new way.
        let to = turn.signum()
            * lean.throw
            * (1.0 - smoothstep(-t.carry[1], t.carry[1], lean.now * turn.signum()));
        self.carried += (to * t.carry[0] * G - self.carried) * ease(dt, t.carry[2]);
        side_push += self.carried;
        // Leaning further needs the feet to turn less than the lean does. Ease
        // the edge for that, but never let go of the snow. Coming back from the
        // other side has no such limit. With the stick over, both edges roll
        // into the turn at once and the outside foot tips the body after them.
        let correction = side_push;
        let opening = t.first_edge * fmin(2.0 * fabs(turn), 1.0);
        let first_edge = lerp(
            -gn * bite.at(t.counter_edge),
            gn * bite.at(opening) * opening.signum(),
            smoothstep(0.0, 0.1, fabs(turn)),
        );
        let bound = |share: f64| share * gn * y / z;
        if lean.want >= 0.0 {
            let share = if y >= 0.0 { t.least_push } else { 5.0 };
            side_push = fmax(side_push, bound(share) + first_edge);
        } else {
            let share = if y <= 0.0 { t.least_push } else { 5.0 };
            side_push = fmin(side_push, bound(share) - first_edge);
        }
        // A buried ski can still push against its sidewall when rolled
        // flat. Let it countersteer instead of insisting on the opening edge.
        side_push = lerp(side_push, correction, buried);
        // The snow must push the body as the legs ask, and the feet as well. The
        // two can differ in sign: a turn starts with the legs pushing the body
        // in while the feet drift out from under it.
        let feet_part = 1.0 - (s.upper.mass + s.pelvis.mass) / s.mass();
        // Sidewall pressure already opposes the feet sliding out from
        // under the body. Feeding the fast load shift into the edge as well
        // can steer the feet away from a falling skier. Keep the static lean.
        let support = lerp(balance.wish, y / z, buried);
        let total = support * (1.0 - feet_part) + side_push / gn * feet_part;
        Pull {
            push: side_push,
            needed: side_push + f.pull_right(),
            side: if total < 0.0 { -1.0 } else { 1.0 },
            total: fabs(total),
        }
    }

    /// To swing the skis sideways, wind the body up first: it turns against
    /// skis that still grip, then stops and takes them along.
    fn wind(&mut self, s: &Skier, f: &Sense, turn: f64, drift: f64, pivot: f64) -> f64 {
        let t = &s.tune;
        let into = turn.signum();
        if drift < 0.05 || turn * self.wind_side <= 0.0 {
            self.wound_up = 0.0;
            self.wind_side = into;
        } else if f.skid * into > 0.05 {
            self.wound_up = 1.0;
        }
        // Skis that trail the path keep pulling it round until they have caught
        // up, so count that turning as already made.
        let coming = t.wind_grip * fmax(-f.skid * into, 0.0) * f.ground();
        let made = s.yaw_momentum(f.normal) * into + coming;
        let done = made / (t.wind[1] * fmin(2.0 * fabs(turn), 1.0) + 0.1);
        self.wound_up = fmax(self.wound_up, clamp(done, 0.0, 1.0));
        pivot * smoothstep(0.0, 0.25, 1.0 - self.wound_up) * f.ground()
    }

    /// Rolls the skis toward `edge`.
    fn roll(&mut self, s: &Skier, meant: &Meant, lean: &Leaning, edge: f64, dt: f64) {
        let t = &s.tune;
        // In a turn that has settled, the weight on the two feet takes care of
        // small upsets. Edges that answered each of them would never lie still.
        // They may still go deeper soon, or the turn would be a weaker one.
        let [_, deepen, flatten, wide] = t.calm;
        let digging = (edge - self.edge) * self.edge > 0.0;
        let patience = if digging { deepen } else { flatten };
        let small = 1.0 - smoothstep(0.0, wide, fabs(edge - self.edge));
        let time = lerp(t.edge_time, patience, small * meant.settled);
        // Roll through the transition at a rate the legs can follow.
        let roll = (edge - self.edge) * ease(dt, time);
        let cross_edge = lerp(t.measured_rates[1], t.cross_edge, meant.open);
        let limit = lerp(t.edge_rate, cross_edge, lean.throw) * dt;
        self.edge += lerp(roll, clamp(roll, -limit, limit), lean.transfer);
    }
}

/// The edge angle that gives a push, and the arc the stick asks for.
fn angle(s: &Skier, f: &Sense, push: &Push, pull: &Pull) -> f64 {
    let t = &s.tune;
    let (side, natural) = (pull.side, push.natural);
    let share = fmax(pull.push * side, 0.0) / push.weight;
    let inward = pull.needed * side;
    // A ski that grips turns at least as hard as `natural`. In a wider turn, or while
    // the lean is still building, it has to drift at the limit of its grip,
    // and the edge angle sets how hard it pushes.
    // Skis sliding along sideways follow no arc at all.
    let sliding = smoothstep(0.35, 0.7, fabs(f.skid)) * smoothstep(1.0, 3.0, f.feet_speed);
    let carving = smoothstep(0.7, 1.1, inward / fmax(natural, 0.05)) * (1.0 - sliding);
    let reserve = lerp(1.0, t.grip_reserve, carving * (1.0 - f.deep));
    let grip_edge = push.bite.edge(reserve * pull.total);
    let margin = t.edge_margin * carving * clamp(share / 0.1, 0.0, 1.0);
    let mut edge = grip_edge + margin;
    if inward > natural {
        let arc = fmin(acos(natural / inward), push.stick_edge);
        let release_arc = lerp(sliding, 1.0, push.buried);
        edge = lerp(fmax(edge, arc), edge, release_arc);
    }
    let [gain, limit] = t.slip_edge;
    edge += carving * clamp(gain * (f.outward(side) - 0.1), 0.0, limit);
    side * fmin(edge, 1.3)
}

/// Takes skis off their edges that would catch.
fn flatten(s: &Skier, f: &Sense, into: f64, pivot: f64, winding: f64, mut edge: f64) -> f64 {
    let t = &s.tune;
    // Once the body is wound up, flatten them. They slide out from under it, which tips
    // it the right way faster than edges can.
    edge *= 1.0 - t.pivot_flat * pivot * (1.0 - winding);
    // Never quite flat: a ski sliding on the wrong edge catches and swings
    // back.
    let floor = lerp(t.swing_edge, t.wind[2], winding);
    edge = lerp(edge, into * fmax(edge * into, floor), pivot);
    // Skis sliding sideways must not dig in the leading edge.
    let slide = f.side_speed;
    if edge * slide > 0.0 {
        let across = fabs(slide) / (fabs(f.speed) + fabs(slide) + 0.5);
        edge *= 1.0 - smoothstep(t.caught[0], t.caught[1], across);
    }
    // Skis that come round from backwards have to be flat, or they catch.
    edge * (1.0 - s.tricks.round().1)
}
