//! How far the body leans for that push, and how fast it tips there. The snow of the
//! last moment limits the lean here, and it is never more than `push` allows. Powder,
//! landings and settled turns slow the tipping down, and a stick held well over speeds
//! it up. `balance` turns the tipping into a force and `edge` into a turn of the feet.

use super::push::Push;
use super::slowing::Slowing;
use super::turn::{Meant, keen};
use super::{Sense, ease};
use crate::math::{G, atan2, clamp, exp, fabs, fmax, fmin, lerp, smoothstep, sqrt};
use crate::skier::Skier;

pub(super) struct Leaning {
    /// The lean now, the one to get to, and where it should be by now, rad.
    pub now: f64,
    pub want: f64,
    pub led: f64,
    /// How fast `led` changes, rad/s.
    pub pace: f64,
    /// How fast the body should be tipping, rad/s, and its smoothed change.
    pub tipping: [f64; 2],
    /// How recently the skier tipped across a loaded ski, 0 to 1, and how much the legs
    /// and edges still take care of that.
    pub recent: f64,
    pub transfer: f64,
    /// Thrown from one turn into the next, 0 to 1.
    pub throw: f64,
    /// How hard the ground bends up under the skier, m/s².
    pub hollow: f64,
    /// How firmly to balance: 1 with all the quickness there is.
    pub gentle: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Lean {
    /// Wanted lean, rad.
    pub want: f64,
    /// Sideways push the snow has been giving, per kilogram, + right.
    borne: f64,
    /// How recently the skier tipped across a loaded ski, 0 to 1.
    transfer: f64,
    tipping: [f64; 2],
    /// Where the lean should be by now, rad.
    led: f64,
}

/// How quickly the body may tip.
struct Quickness {
    /// Share of the way left each second, 1/s, and the hardest it speeds up, rad/s².
    brisk: f64,
    most: f64,
    /// How far the plan may run ahead of the body, rad/s.
    slack: f64,
}

impl Lean {
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        meant: &Meant,
        slowing: &Slowing,
        push: &Push,
        first: bool,
        dt: f64,
    ) -> Leaning {
        let t = &s.tune;
        let (turn, drift, ground) = (meant.turn, slowing.drift, f.ground());
        self.want = self.wanted(s, f, meant, slowing, push, first, dt);
        let now = atan2(f.offset.x, f.tall());
        // Crossing from an opposing lean takes time. Keep both legs moving
        // together until the new outside ski takes the load.
        let crossing = smoothstep(0.0, 0.1, -now * turn);
        self.transfer = fmax(crossing, self.transfer * exp(-dt / 0.45));
        let crossed = smoothstep(0.1, 0.5, self.transfer);
        let transfer = crossed * ground * (1.0 - drift);
        // On a curved wall they stand square to it and it does not count.
        let hollow = if s.ride.on() {
            0.0
        } else {
            fmax(-f.tilting.dot(f.travel), 0.0)
        };
        // With the stick well over they mean it, and throw themselves into the
        // turn. At walking pace the skis are only placed, and pressed down at the
        // foot of a steep face nobody can hurry.
        let pressed = smoothstep(t.keen_bend[0] * G, t.keen_bend[1] * G, hollow);
        let eager = keen(t, turn)
            * smoothstep(3.0, 6.0, f.travel.length())
            * ground
            * (1.0 - drift)
            * (1.0 - pressed);
        let [brisk, most, slack] = [0, 1, 2].map(|i| lerp(t.lean_rate[i], t.keen_lean[i], eager));
        let pace = lerp(1.0, t.deep_lean, f.deep) * lerp(1.0, 1.55, slowing.hard_skid);
        // Deep snow gives way now more and now less. A body that has the lean of the
        // turn and still runs after that sets the legs swinging. After a landing or
        // over a bump they need all their quickness.
        let gentle = 1.0 - t.deep_gentle * f.mired() * meant.even;
        let settling = lerp(gentle, 1.0, smoothstep(0.1, 0.25, fabs(self.want - now)));
        let quick = Quickness {
            brisk: brisk * pace * settling,
            most: most * pace,
            slack,
        };
        let quick = self.tip(s, f, now, quick, transfer, push.pivot, dt);
        let pace = self.lead(s, now, &quick, first || ground < 0.5, dt);
        Leaning {
            now,
            want: self.want,
            led: self.led,
            pace,
            tipping: self.tipping,
            recent: self.transfer,
            transfer,
            // From one turn into the next the ski rolls quicker, too, and the hand helps.
            throw: crossed * eager,
            hollow,
            gentle,
        }
    }

    /// Lean on what the snow gives and a little more. A body that leans on a
    /// push that never comes falls in. But the snow gives what the lean asks
    /// of it, and a skier who gives in to every lull sets the turn swinging.
    fn wanted(
        &mut self,
        s: &Skier,
        f: &Sense,
        meant: &Meant,
        slowing: &Slowing,
        plan: &Push,
        first: bool,
        dt: f64,
    ) -> f64 {
        let t = &s.tune;
        let (push, gn) = (plan.push, plan.weight);
        let memory = t.calm[0];
        let given = f.snow.dot(f.right);
        self.borne = if first {
            plan.line
        } else {
            let less = (given - self.borne) * push < 0.0;
            let time = if less {
                lerp(0.1, memory, meant.settled)
            } else {
                0.1
            };
            self.borne + (given - self.borne) * ease(dt, time)
        };
        let [slow, quick] = t.trust;
        let trust = lerp(slow, quick, smoothstep(5.0, 10.0, f.feet_speed));
        // Skis set across the slide push back as hard as they are edged.
        let trust = lerp(trust, fmax(trust, t.stop_trust), slowing.drift);
        // A slow sideslip already has a loaded uphill edge. Let it
        // engage as we release the trigger, even at walking speed.
        let trust = fmax(
            trust,
            0.3 * plan.steady * smoothstep(0.5, 1.5, plan.slipping),
        );
        let most = fmax(self.borne * push.signum(), 0.0) + trust * gn;
        let most = lerp(most, fmin(most, t.pivot_push * gn), slowing.coming_up);
        atan2(clamp(push, -most, most), gn)
    }

    /// The body cannot jump to a new lean. Tip toward it as fast as can still
    /// be stopped in time. Gives back how quickly it may go on from there.
    fn tip(
        &mut self,
        s: &Skier,
        f: &Sense,
        now: f64,
        mut quick: Quickness,
        transfer: f64,
        pivot: f64,
        dt: f64,
    ) -> Quickness {
        let (y, y_rate, z) = (f.offset.x, f.offset_rate.x, f.tall());
        let now_rate = (y_rate * z - y * f.offset_rate.z) / (y * y + z * z);
        let fast = quick.toward(self.want - now);
        let old = self.tipping[0];
        // From neutral, unloaded legs can tip quickly at the start, but
        // deceleration and changes of direction need time to catch the body.
        // Use a continuous gain even when a small sway takes the rate past zero.
        let along = old * fast.signum();
        let gains =
            smoothstep(0.0, 0.15, fabs(fast) - along) * (1.0 - smoothstep(0.0, 0.15, -along));
        let open = gains * (1.0 - transfer) * (1.0 - pivot);
        quick.most *= lerp(1.0, s.tune.lean_start, open);
        let most = quick.most;
        let tip = old + clamp(fast - old, -most * dt, most * dt);
        // Never plan far from what the body is really doing.
        let tip = clamp(tip, now_rate - quick.slack, now_rate + quick.slack);
        let change = clamp((tip - old) / dt, -most, most);
        self.tipping = [
            tip,
            self.tipping[1] + (change - self.tipping[1]) * ease(dt, 0.03),
        ];
        quick
    }

    /// The same, for a body that did just what it was told. It starts from
    /// the real one whenever that is close.
    fn lead(&mut self, s: &Skier, now: f64, quick: &Quickness, afresh: bool, dt: f64) -> f64 {
        let ahead = self.led + (now - self.led) * ease(dt, s.tune.steady.follow);
        let pace = quick.toward(self.want - ahead);
        self.led = if afresh { now } else { ahead + pace * dt };
        pace
    }
}

impl Quickness {
    /// Fastest tipping, rad/s, that still stops in time.
    fn toward(&self, to_go: f64) -> f64 {
        to_go.signum()
            * fmin(
                self.brisk * fabs(to_go),
                sqrt(1.6 * self.most * fabs(to_go)),
            )
    }
}
