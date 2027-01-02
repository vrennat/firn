//! How a turn goes on in the air: around the long axis, over the side axis, and level.
//! For each way the stick first gives a trim. Without a trick there the skier is brought
//! level or square to the landing. In a trick the turning momentum decides, the throw and
//! the stick change it, and close to the snow the last degrees are tidied up.

use glam::{DQuat, DVec3};

use super::{Air, CHEST, Tricks, Wall, Whole, says};
use crate::math::{
    G, PI, TAU, asin, atan2, clamp, cos, exp, fabs, fmax, fmin, lerp, look_rotation, sin,
    smoothstep,
};
use crate::skier::Skier;
use crate::skier::air::attitude;

/// How the skier is turned now.
struct Bearing {
    whole: Whole,
    /// Round to the right, over forward, and sideways.
    axes: [DVec3; 3],
    /// How far they are tipped to a side, rad, and how fast, rad/s, and how much of a flip
    /// is left of that.
    tipped: f64,
    tipping: f64,
    upright: f64,
    /// Turning that comes of the turn itself, rad/s².
    carried: DVec3,
    /// How far the slope they come down on tips forward from what is up now, rad.
    slope: f64,
    /// How firmly a turn is brought to its pace, 1/s.
    firm: f64,
}

impl Bearing {
    /// What a turn at `now`, rad/s, still needs to go at `to`, rad/s².
    fn miss(&self, to: f64, now: f64, i: usize) -> f64 {
        (to - now) * [1.0, self.upright, 1.0][i] * self.firm + self.carried.dot(self.axes[i])
    }
}

/// What the stick does to one way of turning.
struct Push {
    /// How far it is over, 0 to 1, and to which side.
    share: f64,
    way: f64,
    /// How much it has been held on rather than tapped, 0 to 1.
    stays: f64,
    /// A trick may still come of it, and one that has no time to lose.
    undecided: bool,
    at_once: bool,
}

/// How far the body is drawn into a turn or opened out of it.
struct Shape {
    /// Inertia about the axis with that counted in, kg·m².
    now: f64,
    /// The same all stretched out.
    wide: f64,
    /// How much less it is all drawn in, and how far drawn in and opened, 0 to 1.
    draw: f64,
    drawn: f64,
    open: f64,
}

/// What a trick does this tick about one axis.
struct Spin {
    /// Hidden torque, rad/s².
    help: f64,
    /// How far the stick still holds the turn, and how far that folds the skier, 0 to 1.
    held: f64,
    tuck: f64,
}

impl Tricks {
    /// Reads how the bodies are turned, and works out how that is to go on. `begins` says
    /// how fast a push turns of which a trick may still come, rad/s.
    pub(super) fn turn(
        &mut self,
        s: &Skier,
        air: &Air,
        stick: [f64; 2],
        begins: [f64; 2],
        dt: f64,
    ) {
        let t = &s.tune.tricks;
        let b = self.bearing(s, air);
        let [mut spins, flips, level, _, soft] = t.torque;
        if self.late {
            spins = t.late[0];
        } else if self.half && self.thrown[0] > 0.0 {
            // Allow a compact spin to build up to its requested speed in
            // half the throw. The speed and landing limits stay the same.
            spins = fmax(spins, 2.0 * self.fast[0] / t.throw);
        }
        let torque = [spins, flips];
        let mut tuck: f64 = 0.0;
        let mut arms = CHEST;
        let mut help = [0.0; 2];
        for i in 0..2 {
            let push = self.press(s, air, &b, stick[i], begins[i], i, dt);
            if self.asked[i] {
                let spin = self.go_round(s, air, &b, push, torque, i, dt);
                help[i] = spin.help;
                tuck = fmax(tuck, spin.tuck);
                if i == 0 {
                    arms = lerp(t.arms[1], t.arms[0], spin.held);
                    arms = lerp(arms, fmin(arms, t.grab.arms), self.hands.folded);
                }
            } else {
                if push.at_once {
                    tuck = fmax(tuck, t.tuck[i] * push.share);
                }
                help[i] = self.trim(s, air, &b, &push, torque, i, dt);
            }
        }
        self.tuck += clamp(tuck - self.tuck, -t.tuck[2] * dt, t.tuck[2] * dt);
        let now = self.arms.unwrap_or(CHEST);
        self.arms = Some(now + clamp(arms - now, -t.arms_go * dt, t.arms_go * dt));

        let free = b.whole.free();
        let upright = clamp(-t.level[0] * b.tipped, -t.level[1], t.level[1]);
        let help = b.axes[0] * help[0]
            + b.axes[1] * help[1]
            + b.axes[2] * clamp(b.miss(upright, b.tipping, 2), -level, level);
        self.help += (help - self.help) * (1.0 - exp(-dt / soft));
        self.more = free + self.help;
    }

    fn bearing(&mut self, s: &Skier, air: &Air) -> Bearing {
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
        // How far the slope they come down on tips forward from what is up now.
        let n = s.control.flight.landing;
        let slope = if air.wall.is_none() {
            atan2(air.up.cross(n).dot(side), air.up.dot(n))
        } else {
            0.0
        };
        Bearing {
            whole,
            axes,
            tipped,
            tipping,
            upright,
            carried,
            slope,
            firm: s.tune.tricks.torque[3],
        }
    }

    /// A tap turns them a little further or back. Held on, the stick means a tuck or
    /// a brake, and the turn that this gave goes over into that. With no time for a
    /// trick it just ends: a body only bends so far.
    fn press(
        &mut self,
        s: &Skier,
        air: &Air,
        b: &Bearing,
        stick: f64,
        begins: f64,
        i: usize,
        dt: f64,
    ) -> Push {
        let t = &s.tune.tricks;
        let rate = self.rate[i];
        let share = clamp(
            (fabs(stick) - t.means[0]) / (t.means[1] - t.means[0]),
            0.0,
            1.0,
        );
        let way = stick.signum();
        let pressed = if i == 0 && self.low_hop {
            fmin(self.pressed[0], air.time)
        } else {
            self.pressed[i]
        };
        let stays = smoothstep(t.holds[0], t.holds[1], pressed);
        let with = self.asked[i] && way * rate > 0.0;
        let part = if with { fmax(self.opened[i], 0.0) } else { 1.0 };
        // It takes a moment to end.
        let ends = way * (self.trimmed[i] + t.trim[2] * self.nudge[i]);
        let bent = !self.asked[i] && ends > share * t.bends[i];
        let undecided = begins > 0.0;
        let at_once = begins > t.trim[i];
        let fades = match undecided {
            true => 0.0,
            false if bent => 1.0,
            false => stays,
        };
        let pace = if at_once {
            // Still stretched out, the same momentum is less speed.
            let bare = b.axes[i].dot(b.whole.inertia * b.axes[i]);
            begins * fmin(t.tight[i] / bare, 1.0)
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
        Push {
            share,
            way,
            stays,
            undecided,
            at_once,
        }
    }

    /// The hidden torque without a trick this way.
    fn trim(
        &mut self,
        s: &Skier,
        air: &Air,
        b: &Bearing,
        push: &Push,
        torque: [f64; 2],
        i: usize,
        dt: f64,
    ) -> f64 {
        let t = &s.tune.tricks;
        let (angle, rate, nudge) = (self.angle[i], self.rate[i], self.nudge[i]);
        let (way, undecided) = (push.way, push.undecided);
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
        if i == 1 && !undecided && air.wall.is_none() {
            // Whoever still holds it then is getting ready to ski on.
            trimmed *= exp(-push.stays * dt / t.trim[2]);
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
            let square = b.slope - lean * back + trimmed;
            // They follow a moment late.
            let left = fmax(air.left - 1.0 / b.firm, 0.1);
            to = clamp((square - angle) / left, -quick, quick) + nudge;
        }
        // What may still become a trick begins as hard as one.
        let most = if air.wall.is_none() && self.pressed[i] > 0.0 {
            torque[i]
        } else {
            t.torque[2]
        };
        // And a flip gains on it as they fold up.
        let brake = if push.at_once { 0.0 } else { most };
        way * clamp(way * b.miss(to, rate, i), -brake, most)
    }

    /// The hidden torque in a trick this way, and what the body does for it.
    fn go_round(
        &mut self,
        s: &Skier,
        air: &Air,
        b: &Bearing,
        mut push: Push,
        torque: [f64; 2],
        i: usize,
        dt: f64,
    ) -> Spin {
        let t = &s.tune.tricks;
        let rate = self.rate[i];
        let free = air.wall.is_none();
        // A cork is one turn about one slanted axis. What slows the flip slows the spin
        // as much, and both come round together.
        let j = if free && self.asked[1] { 1 } else { i };
        let bare = b.axes[j].dot(b.whole.inertia * b.axes[j]);
        // What came off a rail was not thrown, and is as fast as the bodies make it.
        let [spread, draw] = if self.fast[j] > 0.0 {
            [t.opens[j], t.draws[0]]
        } else {
            [1.0; 2]
        };
        let wide = t.stretched[i][0] * spread;
        let fast = self.fast[j] * fmin(t.tight[j] / bare, 1.0);
        // Thrown is thrown, also when the stick is let go meanwhile: a flip in full, and a
        // spin until it will come round by a half, if there is time for that. With less
        // the skis come down across the hill. Who only steers lets the stick back as well.
        let flung = self.flung[i];
        let going = flung * rate;
        let ends = |rate: f64| flung * self.angle[i] + rate * bare / wide * air.left;
        let most = ends(fmin(going + torque[0] * self.thrown[i], fast));
        let half = free && j == 0 && !self.late && ends(going) < PI && most > 0.75 * PI;
        // A turn that began on a short hop is not carried on once the stick is let go.
        let back = self.half && self.side_hop && i == 0 && j == 0 && free && push.share == 0.0;
        let on = push.share == 0.0 && self.thrown[i] > 0.0 && (i == 1 || half) && !back;
        if on {
            (push.share, push.way) = (1.0, flung);
        }
        let (share, way) = (push.share, push.way);
        self.thrown[i] = if share > 0.0 {
            fmax(self.thrown[i] - dt, 0.0)
        } else {
            0.0
        };
        let along = share > 0.0 && way * rate > -0.5;
        let held = if along && !on { share } else { 0.0 };
        self.open(s, free, held, i, j, dt);
        let drawn = fmax(-self.opened[i], 0.0);
        let open = fmax(self.opened[i], 0.0);
        let now = bare * lerp(1.0, spread, open) * lerp(1.0, draw, drawn);
        let shape = Shape {
            now,
            wide,
            draw,
            drawn,
            open,
        };
        let short = way * b.miss(way * share * fast, rate, i);
        let mut help = if self.thrown[i] > 0.0 {
            // On a big jump the trim it began as is quicker than a flip needs to be, and at
            // speed the wind turns the skis over as well.
            let brake = if free && i == 1 { torque[1] } else { 0.0 };
            self.kept[i] = rate * now;
            way * clamp(short, -brake, torque[i])
        } else {
            let most = torque[i];
            clamp(
                b.miss(self.kept[i] / now + self.nudge[i], rate, i),
                -most,
                most,
            )
        };
        if j != i && fmax(self.thrown[i], self.thrown[j]) > 0.0 {
            self.kept[i] = rate.signum() * fabs(self.kept[j]);
        }
        if held > 0.0 && i == j {
            self.due |= self.lets_go(s, air, b, &push, &shape, fast, torque[i], i);
        }
        let (more, good) = self.land(s, air, b, &push, &shape, i, dt);
        if back {
            help = clamp(
                self.straighten(air.left, torque[0]) + b.carried.dot(b.axes[0]),
                -torque[0],
                torque[0],
            );
            self.kept[0] = rate * now;
        } else if self.thrown[i] == 0.0 {
            help += more;
            self.kept[i] += more * now * dt;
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
        Spin {
            help,
            held,
            tuck: ball * held * (1.0 - ready),
        }
    }

    /// Brings a turn that was let go on a short hop to rest with the skis straight, forward
    /// or backward, by `most` at most, rad/s². It goes where they can still get in the time
    /// that is left, and if that is both, where it takes less effort. That may be the way
    /// back: the push has shown by then, and the swing ends as softly as it can.
    fn straighten(&self, left: f64, most: f64) -> f64 {
        // A little early, for the snow may come sooner than the boots say.
        let time = fmax(left - 0.06, 0.1);
        let (angle, rate) = (self.angle[0], self.rate[0]);
        let try_for = |to: f64| {
            let far = to - angle;
            let short = fmax(fabs(far - rate * time) - 0.5 * most * time * time, 0.0);
            // The least effort over the whole way begins and ends with these.
            let pull = 6.0 * far / (time * time);
            let first = pull - 4.0 * rate / time;
            let last = 2.0 * rate / time - pull;
            (short, fmax(fabs(first), fabs(last)), first)
        };
        let back = libm::floor(angle / PI) * PI;
        let (a, b) = (try_for(back), try_for(back + PI));
        let nearer = if fabs(a.0 - b.0) > 0.05 {
            a.0 < b.0
        } else {
            a.1 <= b.1
        };
        if nearer { a.2 } else { b.2 }
    }

    /// Draws the body into a turn that is held, and opens it out of one that is not.
    fn open(&mut self, s: &Skier, free: bool, held: f64, i: usize, j: usize, dt: f64) {
        let t = &s.tune.tricks;
        // The throw gives the turn its momentum. After that the player can trim it.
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
    }

    /// Whether to tell the player to let go: where they come down if they do so a thumb's
    /// time from now. They turn at `going` now and `fast` at most, rad/s, by a torque of
    /// `most`.
    fn lets_go(
        &self,
        s: &Skier,
        air: &Air,
        b: &Bearing,
        push: &Push,
        shape: &Shape,
        fast: f64,
        most: f64,
        i: usize,
    ) -> bool {
        let t = &s.tune.tricks;
        let thumb = t.thumb;
        let going = push.way * self.rate[i];
        let (soon, turns) = if self.thrown[i] > 0.0 {
            let more = most * fmin(self.thrown[i], thumb);
            let soon = fmin(going + more, fmax(push.share * fast, going));
            (soon, soon * shape.now)
        } else {
            let closer = if i == 0 { t.draws[1] * thumb } else { 0.0 };
            let less = lerp(1.0, shape.draw, fmin(shape.drawn + closer, 1.0));
            let soon = going * lerp(1.0, shape.draw, shape.drawn) / less;
            (soon, fabs(self.kept[i]))
        };
        let slows = t.stretched[i][1];
        let slow = turns / shape.wide;
        let rest = fmax(air.left - thumb, 0.0);
        // Down a slope a frontflip has farther to go and a backflip less.
        let angle = push.way * (self.angle[i] - if i == 1 { b.slope } else { 0.0 });
        let ends = angle
            + 0.5 * (going + soon) * thumb
            + slow * rest
            + (soon - slow) * slows * (1.0 - exp(-rest / slows));
        // Shift the first cue by half a turn without changing the skier's
        // angle or the landing solver.
        let offset = if i == 0 && self.half && ends < TAU {
            PI
        } else {
            0.0
        };
        says(t, air, i, [angle + offset, going, ends + offset])
    }

    /// Brakes a turn the stick is held against, and tidies up the last few degrees before
    /// the snow. Gives the torque for it, rad/s², and how well the landing will fit, 0 to 1.
    fn land(
        &mut self,
        s: &Skier,
        air: &Air,
        b: &Bearing,
        push: &Push,
        shape: &Shape,
        i: usize,
        dt: f64,
    ) -> (f64, f64) {
        let t = &s.tune.tricks;
        let free = air.wall.is_none();
        let (angle, rate, open) = (self.angle[i], self.rate[i], shape.open);
        // Held against the turn the stick brakes it, for good.
        let goes = self.kept[i] / shape.now;
        let mut help = if free && self.thrown[i] == 0.0 {
            -goes.signum()
                * t.brakes[i]
                * smoothstep(0.0, 0.6, -push.way * goes)
                * push.share
                * push.stays
        } else {
            0.0
        };
        let left = self.left(s, air, b, i);
        if left >= lerp(t.reach_from[0], t.reach_from[1], open) || air.time <= t.reach_from[0] {
            return (help, 0.0);
        }
        // On a slope they stand square to it when they are round.
        let angle = if i == 1 {
            angle - b.slope * open
        } else {
            angle
        };
        let ends = angle + rate * left;
        let (most, to, good) = self.aim(s, air, ends, open, i);
        let to = (to - angle) * rate.signum() / fmax(left, lerp(0.1, 0.225, open));
        // Get the skis round a little early to bleed off angular
        // speed before contact. Never turn back to reach the target.
        let ease = if i == 1 {
            fmin(fmax(to - 1.25, 0.) * t.early, most * 0.50 * left)
        } else {
            0.0
        };
        let to = rate.signum() * fmax(to + ease * open, 0.0);
        let tidy = clamp((to - rate) * b.firm, -most, most);
        let tidy = tidy
            * if free {
                f64::from(u8::from(good > 0.0))
            } else {
                good
            };
        help += tidy;
        self.reached[i] += tidy * left * dt;
        (help, good)
    }

    /// Flight times the boots where they are now. In a flip they
    /// may be overhead. Estimate the earlier contact with legs down
    /// just for the rotation. The real boots still take the landing.
    fn left(&self, s: &Skier, air: &Air, b: &Bearing, i: usize) -> f64 {
        if air.wall.is_some() || self.thrown[i] != 0.0 || !self.asked[1] {
            return air.left;
        }
        let n = s.control.flight.landing;
        let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let closing = fmax(4., (air.left * G) * n.y - b.whole.velocity.dot(n));
        let rise = (feet - b.whole.middle).dot(n) + 0.84;
        fmax(0.03, air.left - clamp(rise / closing, 0., 0.34) * 0.94)
    }

    /// Where a turn that would end at `ends`, rad, is brought to: how hard at most, rad/s²,
    /// the angle, and how well it fits, 0 to 1.
    fn aim(&self, s: &Skier, air: &Air, ends: f64, open: f64, i: usize) -> (f64, f64, f64) {
        let t = &s.tune.tricks;
        let step = [PI, TAU][i];
        if air.wall.is_none() {
            // Where they would end by themselves, and how much of that miss
            // they can still make up for.
            let alone = ends - self.reached[i];
            let aim = libm::round(alone / step) * step;
            let miss = alone - aim;
            let most = lerp(t.reach[i][0], t.reach[i][1], open);
            // A flip that is not even half round goes on as it is.
            let good = if i == 1 && aim == 0.0 {
                0.0
            } else {
                1.0 - smoothstep(0.8, 1.3, fabs(miss))
            };
            (
                t.reach_hard[i],
                alone - most * libm::tanh(miss / most),
                good,
            )
        } else {
            let aim = libm::round(ends / step) * step;
            let [most, full, none] = match air.wall {
                Some(wall) if i == 0 => wall.tidy,
                _ => t.wall_flip,
            };
            (most, aim, 1.0 - smoothstep(full, none, fabs(ends - aim)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_let_go_on_a_short_hop_ends_straight_and_softly() {
        for (degrees, rate, time) in [
            (15., 2., 0.35),
            (40., 3., 0.5),
            (70., 4.5, 0.6),
            (-110., -4., 0.5),
        ] {
            let mut tricks = Tricks::default();
            (tricks.angle[0], tricks.rate[0]) = (f64::to_radians(degrees), rate);
            let (mut left, mut most, dt) = (time, 0_f64, 0.002);
            while left > 0.0 {
                let help = tricks.straighten(left, 60.0);
                most = most.max(help.abs());
                tricks.rate[0] += help * dt;
                tricks.angle[0] += tricks.rate[0] * dt;
                left -= dt;
            }
            let off = tricks.angle[0] / PI;
            let off = (off - libm::round(off)) * 180.0;
            assert!(off.abs() < 5.0, "{degrees} {rate} {time}: {off}");
            assert!(tricks.rate[0].abs() < 0.6, "{degrees} {}", tricks.rate[0]);
            assert!(most < 60.0, "{degrees} {most}");
        }
    }
}
