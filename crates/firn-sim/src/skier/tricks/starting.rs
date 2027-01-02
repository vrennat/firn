//! What the sticks start in the air, and what they leave as steering. The watch on the
//! stick comes first: how long it is over, and whether it was pushed afresh. From that a
//! push may begin a trim, and one that lasts a trick, if there is room for it before the
//! snow. A grab goes on beside all that. By a rail and over a curved wall other rules
//! decide, and they come last in each place.

use glam::DVec3;

use super::{Air, Landed, Trick, TrickTuning, Tricks, Wall, Whole, skew};
use crate::grind::Mode;
use crate::input::InputFrame;
use crate::math::{PI, TAU, clamp, fabs, fmax};
use crate::skier::Skier;
use crate::skier::grabs::Grab;

/// A new push must survive the gap between boots leaving the lip and
/// the last loaded tail. A gradual tightening of a carve is still steering.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Press {
    previous: f64,
    held: f64,
}

impl Press {
    pub(super) fn sample(&mut self, value: f64, age: f64, dt: f64) {
        let dir = value.signum();
        self.held = if fabs(value) <= 0.8 {
            0.0
        } else if self.held * dir > 0.0 {
            self.held + dir * dt
        } else if self.previous * dir < 0.6 && (age < 0.08 || fabs(value) > 0.9) {
            dir * dt
        } else {
            0.0
        };
        self.previous = value;
    }

    pub(super) fn recent(&self, value: f64) -> bool {
        self.held * value > 0.0 && fabs(value) > 0.8 && fabs(self.held) <= 0.18
    }
}

/// The sticks in the air.
pub(super) struct Sticks {
    /// Sideways and ahead, on the way they come down.
    pub stick: [f64; 2],
    /// Which way is pushed for a turn.
    pub over: [bool; 2],
    /// No rail has a say.
    pub free: bool,
    /// A new push may take over from what the stance for a rail made of the turn.
    pub lines_up: bool,
    pub touching: bool,
    /// The spin has a control of its own, which can be held through the takeoff.
    pub apart: bool,
    pub side_spin: bool,
}

/// What a push says about one way of turning.
struct Want {
    /// It asks for a trick, or at least for a trim.
    start: bool,
    trims: bool,
    /// It comes straight after a pop.
    popped: bool,
    /// It only stayed over for long, and a round then goes this fast, rad/s.
    late: Option<f64>,
    /// How long ago it began, s, and which plan it follows.
    since: f64,
    kind: usize,
}

impl Tricks {
    /// Whether a sideways push is still new as the last ski leaves the lip.
    pub fn lip_push(&self, steer: f64) -> bool {
        self.lip_press.recent(steer)
    }

    /// What taps have turned means nothing any more on the snow or in a trick. The
    /// shoulders come back over the skis smoothly.
    pub(super) fn forget(&mut self, dt: f64) {
        self.settling = fmax(self.settling - dt, 0.0);
        for i in 0..2 {
            if !self.on || self.asked[i] {
                self.trimmed[i] -= clamp(self.trimmed[i], -4.0 * dt, 4.0 * dt);
            }
            if !self.on {
                self.nudge[i] = 0.0;
                self.planned = 0.0;
            }
        }
    }

    /// Follows the stick: which way it is pushed for a turn.
    pub(super) fn watch(
        &mut self,
        t: &TrickTuning,
        stick: [f64; 2],
        air: Option<&Air>,
        dt: f64,
    ) -> [bool; 2] {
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
                // Pops and held steering can still start a trick.
                self.fresh[i] = air.is_some_and(|a| i != 0 || a.time > t.steer_grace);
            }
            self.fresh[i] &= air.is_some();
            self.mute[i] = fmax(self.mute[i] - dt, 0.0);
        }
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
        over
    }

    /// Follows the hands. Gives the grab they are done with, if any.
    pub(super) fn grab(
        &mut self,
        s: &Skier,
        input: &InputFrame,
        air: Option<&Air>,
        touching: bool,
        dt: f64,
    ) -> Option<Grab> {
        let (t, lip) = (&s.tune.tricks, &s.tune.ride);
        let sticks = [input.side(), input.body()];
        let flight = s.ride.flight();
        // Over a curved wall there are grabs as well.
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
            flight
                .map(|[_, left]| left)
                .or(air.map(|a| a.left))
                .filter(|_| !touching && s.grind.mode != Mode::On)
        };
        let grab = self.hands.step(&t.grab, sticks, input.buttons, hangs, dt);
        // A thumb needs a moment for that too, and the body another one to open.
        let open = t.thumb + 2.0 / t.grab.quick;
        self.due = self.hands.now.is_some() && hangs.is_some_and(|left| left < open);
        grab
    }

    /// Keep the actual angular momentum at release. The normal flight
    /// controller now handles tuck, opening up and catching the landing.
    /// Let go there, the stance for the rail brings the skis into line, and
    /// a new push takes over from what that has made of it.
    pub(super) fn leave_rail(&mut self, s: &Skier, air: &Air) {
        if !self.on {
            self.begin(s, air);
            self.angle[0] = skew(s, self.way, air.up);
            self.lip = self.angle[0];
        }
        let whole = Whole::of(s);
        self.asked = [true, false];
        self.kept[0] = -whole.spin.dot(air.up) * air.up.dot(whole.inertia * air.up);
    }

    /// Begins what the sticks ask for. Gives how fast a push turns that is still a trim,
    /// but goes over into a trick if it lasts, rad/s.
    pub(super) fn start(
        &mut self,
        s: &Skier,
        input: &InputFrame,
        air: &Air,
        sticks: &Sticks,
    ) -> [f64; 2] {
        let t = &s.tune.tricks;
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
        let mut begins = [0.0; 2];
        for i in 0..2 {
            let want = self.wants(s, air, sticks, i);
            if sticks.free
                && !self.on
                && (want.trims && (air.time + air.left > t.hop || i == 0 && self.low_hop)
                    || i == 0 && sticks.side_spin && want.start)
            {
                self.begin(s, air);
            }
            begins[i] = self.throw(s, air, sticks, &want, i);
        }
        begins
    }

    /// What a push is for.
    fn wants(&self, s: &Skier, air: &Air, sticks: &Sticks, i: usize) -> Want {
        let t = &s.tune.tricks;
        let (stick, over) = (sticks.stick, sticks.over);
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
        let start = match air.wall {
            // Only a pop says that a stick held on a wall means more than the ride. And
            // forward it is held there for speed, so of the flips there is one backward.
            Some(wall) => {
                let may = i == 0 || stick[1] > 0.0;
                // A short hop on the way up can briefly look like the
                // whole flight while the skis are still loaded.
                let trick_air = s.tune.ride.trick_air;
                let clear = trick_air == 0.0 || !sticks.touching || self.on;
                may && over[i]
                    && self.meant
                    && early
                    && air.time > wall.held
                    && long >= trick_air
                    && clear
            }
            None => {
                // A separate spin input can be held through takeoff without the
                // steering grace period. It still needs room to turn and a hard
                // push. Curved walls and rails retain their own takeoff rules.
                let independent = i == 0 && s.grind.mode == Mode::Free && sticks.apart;
                over[i]
                    && (self.fresh[i]
                        || independent
                        || (meant || big || !sticks.side_spin && stays) && early)
            }
        };
        // Any push that began in this flight trims, also a small one of a thumb and one
        // too near the snow for a trick. Who only steers over the lip does not mean it.
        // Behind a rail its stance brings the skis into line, and a trim would end that.
        let grace = if i == 0 { t.steer_grace } else { 0.0 };
        let trims = air.wall.is_none()
            && s.grind.mode == Mode::Free
            && self.pressed[i] > 0.0
            && (self.pressed[i] + grace < air.time
                || over[i] && self.meant
                // What only steers over the lip has no spin of its own.
                || i == 0 && self.low_hop && sticks.apart);
        Want {
            start,
            trims,
            popped: meant && early,
            late: (stays && !meant && !self.fresh[i]).then_some(whole),
            since,
            kind: if stick[1] > 0.0 { 2 * i } else { i },
        }
    }

    /// Throws the skier into a trick. Gives how fast a push turns
    /// that does not count as one yet, rad/s.
    fn throw(&mut self, s: &Skier, air: &Air, sticks: &Sticks, want: &Want, i: usize) -> f64 {
        let t = &s.tune.tricks;
        let stick = sticks.stick[i];
        let least = if want.popped {
            t.ahead
        } else {
            t.room[want.kind]
        };
        let room = air.left + want.since > least && (i == 0 || air.time + air.left > t.hop);
        let [out, over, slowest] = t.plan[want.kind];
        // One who braked a turn until it nearly stood still may throw it on again. One that
        // came off a rail was not thrown yet, and once let go it takes a push to either side.
        let stands = self.thrown[i] == 0.0 && fabs(self.kept[i]) < 0.35 * slowest * t.tight[i];
        let onward = stands && stick * self.angle[i] > 0.0 || self.fast[i] == 0.0;
        // An opposite push should brake first, even during the original
        // throw. Once stopped, the same held thumb supplies one new throw.
        // Never reset the skier's angle or reverse a flip in progress.
        let opposite = sticks.side_spin
            && i == 0
            && self.on
            && self.asked[0]
            && !self.asked[1]
            && stick * self.flung[0] < 0.0
            && want.start;
        if opposite {
            self.thrown[0] = 0.0;
        }
        let stopped = opposite && self.rate[0] * self.flung[0] <= 0.25;
        let again = stopped || (!opposite && air.wall.is_none() && self.fresh[i] && onward);
        let may = sticks.free
            && want.start
            && (room || i == 0 && sticks.side_spin)
            && !(self.on && self.asked[i] && !again && !sticks.lines_up);
        if !may {
            return 0.0;
        }
        let sure = air.wall.is_some() || self.pressed[i] > t.tap[i];
        // Forward or back straight after a pop can hardly be anything but a flip, and a
        // small jump leaves it no time to lose. So that goes as fast as one at once.
        let quick = i == 1 && air.wall.is_none() && want.popped;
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
        // If a full spin at top speed would take longer than the whole
        // hop, pace the first throw for switch. Leave time to accelerate
        // from the trim. Holding past the cue keeps the skier turning.
        let half = sticks.side_spin
            && self.short_hop
            && i == 0
            && !self.asked[0]
            && !self.asked[1]
            && !sticks.over[1]
            && !want.popped
            && air.time + air.left < out + TAU * over / t.fastest[0];
        let launch = if half {
            PI / fmax(time - 0.5 * t.tap[0], 0.1)
        } else {
            round
        };
        let mut fast = clamp(launch, slowest, t.fastest[i]);
        if quick {
            if self.planned == 0.0 {
                self.planned = fast;
            }
            fast = self.planned;
        }
        if !sure {
            return if quick { fast } else { t.trim[i] };
        }
        if !self.on {
            self.begin(s, air);
        }
        self.half = half;
        self.asked[i] = true;
        self.thrown[i] = t.throw - if quick { want.since } else { 0.0 };
        self.nudge[i] = 0.0;
        self.flung[i] = stick.signum();
        self.kept[i] = 0.0;
        self.fast[i] = fast;
        self.late = want.late.is_some();
        if let Some(whole) = want.late {
            self.thrown[i] += t.stays;
            self.fast[i] = whole;
        }
        if let Some(wall) = &air.wall {
            self.throw_off_wall(s, air, wall, stick.signum(), i);
        }
        0.0
    }

    /// A spin is a round more than a plain air, or against the turn of
    /// that the long way round. What turns them the wrong way has to
    /// stop first.
    fn throw_off_wall(&mut self, s: &Skier, air: &Air, wall: &Wall, way: f64, i: usize) {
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
            self.thrown[i] += fmax(-round, 0.0) / s.tune.tricks.torque[0];
        }
    }

    pub(super) fn begin(&mut self, s: &Skier, air: &Air) {
        if let Some(down) = self.down.take() {
            self.over = (down.trick != Trick::default()).then_some((down.trick, Landed::Sketchy));
        }
        self.on = true;
        self.half = false;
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
}

#[cfg(test)]
mod tests {
    use super::Press;

    #[test]
    fn a_firm_push_outlasts_a_loaded_tail_but_a_carve_does_not() {
        for side in [-1., 1.] {
            let mut press = Press::default();
            press.sample(0.45 * side, 0.4, 0.001);
            for tick in 1..=181 {
                press.sample(side, 0.4 + tick as f64 * 0.001, 0.001);
                if tick == 145 {
                    assert!(press.recent(side));
                    assert!(!press.recent(-side));
                }
            }
            assert!(!press.recent(side));
            press.sample(0.55 * side, 1.0, 0.001);
            press.sample(0.85 * side, 1.0, 0.001);
            assert!(!press.recent(side));
            // A quick progressive turn crosses the push threshold too.
            for step in [0.0, 0.53, 0.64, 0.76, 0.85, 1.] {
                press.sample(step * side, 0.05, 0.001);
            }
            assert!(!press.recent(side));
            for step in [0.45, 0.62, 0.73, 0.9, 1.] {
                press.sample(step * side, 1.0, 0.001);
            }
            assert!(!press.recent(side));
        }
    }
}
