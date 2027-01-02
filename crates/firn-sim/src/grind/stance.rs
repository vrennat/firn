//! How a skier stands on a rail: low, over the feet, facing the far end.
//!
//! The same muscles as on snow do the work. A hidden hand turns hips, chest and
//! skis to where they belong, and the rail's own hold keeps the skis under the
//! body.

use glam::{DQuat, DVec3};

use super::{Grind, Mode, Rail};
use crate::math::{G, clamp, cos, fabs, fmax, fmin, lerp, look_rotation, sin, smoothstep};
use crate::ski::Body;
use crate::skier::{Drive, Hand, Skier};

/// `b` in place of `a` as far as `w` says.
pub(super) fn mix(a: &Drive, b: &Drive, w: f64) -> Drive {
    let v = |a: DVec3, b: DVec3| a.lerp(b, w);
    let mut plan = a.plan;
    plan.upper = v(plan.upper, b.plan.upper);
    plan.guide *= 1.0 - w;
    plan.lift *= 1.0 - w;
    Drive {
        force: [v(a.force[0], b.force[0]), v(a.force[1], b.force[1])],
        torque: [v(a.torque[0], b.torque[0]), v(a.torque[1], b.torque[1])],
        pelvis: v(a.pelvis, b.pelvis),
        grounded: lerp(a.grounded, b.grounded, w),
        plan,
        pole: (a.pole.0, a.pole.1 * (1.0 - w)),
        // The stance on a rail turns both feet to where they belong itself.
        parallel: a.parallel * (1.0 - w),
        heading: v(a.heading, b.heading).normalize_or(b.heading),
        tuck: a.tuck * (1.0 - w),
    }
}

/// Torque that turns a body to where it belongs.
fn turn(body: &Body, to: DQuat, spin: DVec3, [firm, damp]: [f64; 2]) -> DVec3 {
    let q = body.pose.q;
    let mut miss = to * q.conjugate();
    if miss.w < 0.0 {
        miss = -miss;
    }
    let back = q.conjugate();
    let miss = back * miss.to_scaled_axis();
    let spin = back * (spin - body.spin);
    q * (body.inertia * (miss * firm + spin * damp))
}

/// Most the shoulders are turned against the skis, before `follow` takes its share, rad.
const OPEN: f64 = 1.47;

impl Grind {
    /// Half the distance the feet should be apart.
    pub(super) fn half_stance(&self, rail: &Rail) -> f64 {
        let [wide, narrow, across] = self.tune.stance;
        // A skier who spins pulls the feet in.
        let spins = smoothstep(2.0, 6.0, fabs(self.turning.rate));
        let across = lerp(across, self.tune.close, spins);
        let straight = if rail.narrow() { narrow } else { wide };
        let mut side = fabs(sin(self.turning.yaw));
        if rail.narrow() && self.mode == Mode::Aim {
            // Feet need a moment to come together. Skis that spin past straight on the way
            // down would land with one of them beside the rail.
            let soon = self.turning.yaw + self.turning.rate * self.tune.gather;
            side = fmin(side, fabs(sin(soon)));
        }
        // On a narrow one the boots stay close until they are well past straight.
        let side = if rail.narrow() { side * side } else { side };
        lerp(straight, across, side)
    }

    /// Where hips and chest should face, with the forward bend of the trunk.
    fn body_pose(&self, share: f64, bend: f64) -> DQuat {
        let f = &self.frame;
        let yaw = self.turning.yaw - (1.0 - share) * OPEN * self.turning.lag[0];
        let (c, d) = (cos(yaw), sin(yaw));
        look_rotation(f.along * c + f.left * d, f.up) * DQuat::from_rotation_x(bend)
    }

    /// What the muscles should do to stand on the rail, or to get ready for it.
    pub(super) fn stand(&self, s: &Skier) -> Drive {
        let t = &self.tune;
        let f = &self.frame;
        let [ahead, ski_left] = self.ski_axes();
        let mass = s.upper.mass + s.pelvis.mass;
        let feet_mass = s.feet[0].mass + s.feet[1].mass;
        let body = (s.upper.com() * s.upper.mass + s.pelvis.com() * s.pelvis.mass) / mass;
        let body_v = (s.upper.velocity * s.upper.mass + s.pelvis.velocity * s.pelvis.mass) / mass;
        let ankle = [s.ankle(0), s.ankle(1)];
        let ankle_v = [0, 1].map(|i| s.feet[i].velocity_at(ankle[i]));
        let feet = (ankle[0] + ankle[1]) * 0.5;
        let feet_v = (ankle_v[0] + ankle_v[1]) * 0.5;
        let (d, dv) = (body - feet, body_v - feet_v);
        let weight = [0, 1].map(|i| smoothstep(5.0, 120.0, self.load[i]));
        let held = fmin(weight[0] + weight[1], 1.0);

        // Up: legs that give over kinks and landings.
        let gn = G * f.up.y;
        let path = f.bend * (self.speed * self.speed);
        let [low, ready, tall] = t.height;
        let (h, rising) = (d.dot(f.up), dv.dot(f.up));
        let tucked = self.hop.is_some_and(|p| p.tucked);
        let popping = (self.hop).filter(|p| !tucked && p.time < t.pop[1] && h < tall - 0.01);
        // As the outside ski slips off, extend the loaded leg before the
        // hips sink too low to meet the snow beside the rail.
        let lean = fabs(self.lean);
        let to = if held > 0.5 {
            lerp(low, tall, smoothstep(0.1, 0.35, lean))
        } else {
            ready
        };
        let mut up = gn + path.dot(f.up) + t.up[0] * (to - h) - t.up[1] * rising;
        if let Some(hop) = popping {
            up = gn + clamp((hop.up - rising) / 0.03, 0.0, 30.0);
        }
        let up = clamp(up, 0.0, t.most_up * G);

        // Across: over the skis, leaning into a bend.
        let aside = (body - f.p).dot(f.left);
        let soon = self.turn.dot(f.left) * self.speed * self.speed;
        let inward = fmax(h, 0.5) * soon / gn;
        let balancing = smoothstep(0.25, 0.55, lean);
        // One ski can ride the crown with its mate in space. Balance
        // over the actual support instead of the gap between the feet.
        let support = if self.mode == Mode::On
            && self.turning.resting()
            && self.beside.contains(&true)
            && held > 0.
        {
            (self.at - f.p).dot(f.left)
        } else {
            self.slot
        };
        let press = self.balance.reach() * ahead;
        let to = lerp(support + press.dot(f.left), aside, balancing) + inward;
        let side = if self.hop.is_some_and(|h| h.side != 0.0) {
            // Off to the side the body goes along with the feet.
            -t.side[0] * d.dot(f.left) - t.side[1] * dv.dot(f.left)
        } else {
            let bend = path.dot(f.left);
            let total = bend + t.side[0] * (to - aside) - t.side[1] * body_v.dot(f.left);
            self.balance.check(
                total,
                bend,
                ahead.dot(f.left),
                d.dot(ahead),
                fmax(h, 0.5),
                mass,
            )
        };

        // Along: over the middle of both feet.
        let fore = t.fore[0]
            * (t.lead * fabs(sin(self.turning.yaw)) + press.dot(f.along) - d.dot(f.along))
            - t.fore[1] * dv.dot(f.along);
        let stood = (f.up * up + f.left * side + f.along * fore) * mass;

        // With nothing under the skis the same muscles only move body and feet
        // against each other.
        let both = mass * feet_mass / (mass + feet_mass);
        // The feet reach down after a rail that falls away, and up over its start.
        let reach = if self.mode == Mode::On {
            let lifted = if tucked { t.lifted } else { 0. };
            clamp(h + self.high - lifted, low - lifted, tall)
        } else {
            ready - self.lift
        };
        // Skis that are light for a moment come only partly to where the lean for the bend
        // wants them.
        let beside = if self.mode == Mode::On && !self.flies() {
            lerp(inward, d.dot(f.left), t.keeps)
        } else {
            0.0
        };
        let to = f.up * reach + f.left * beside - d;
        let hung = (f.up * (t.reaching[0] * to.dot(f.up) - t.reaching[1] * rising)
            + f.left * (t.side[0] * to.dot(f.left) - t.side[1] * dv.dot(f.left))
            + f.along * (t.fore[0] * to.dot(f.along) - t.fore[1] * dv.dot(f.along)))
            * both;
        let force = if popping.is_some() {
            stood
        } else {
            hung.lerp(stood, if tucked { 0.0 } else { held })
        };

        // The foot nearer to the body's weight carries more of it. A foot that
        // is off the end already carries nothing.
        let half = self.half;
        let mut share = 0.5 + 0.5 * clamp(d.dot(ski_left) / half, -0.9, 0.9);
        if held > 0.0 {
            let even = weight[0] / (weight[0] + weight[1]);
            let room = if self.beside.contains(&true) {
                // A ski out past the edge cannot carry the body.
                0.
            } else {
                lerp(t.lame, 0.5, fmin(weight[0], weight[1]))
            };
            share = lerp(share, fmin(fmax(share, even - room), even + room), held);
        }
        let shares = [share, 1.0 - share];
        let heels = fmax(-soon / gn * f.left.dot(ahead), 0.0);
        // A quick spin flings a bent chest out and down, so the skier stands up for it.
        let spins = t.rises * smoothstep(2.0, 6.0, fabs(self.turning.rate));
        let bend = (t.bend).map(|b| b * fmax(1.0 - t.erect * heels, 0.0) * (1.0 - spins));

        // The feet keep their distance and stay level with each other. One that hangs beside
        // the top comes up over its edge, or it could not turn onto it.
        let hangs = match self.beside {
            [true, false] if self.mode == Mode::On => t.over,
            [false, true] if self.mode == Mode::On => -t.over,
            _ => 0.0,
        };
        let apart = ankle[0] - ankle[1] - ski_left * (2.0 * half) - f.up * hangs;
        let turning = (ahead * -self.turning.rate) * (2.0 * half);
        let drift = ankle_v[0] - ankle_v[1] - turning;
        let spread = (apart * 900.0 + drift * 50.0) * (0.25 * feet_mass);

        // Skis flat on the rail, the edge that leads a little up.
        let tilt = f.up - f.along * (t.tilt * fabs(sin(self.turning.yaw)));
        let ski = look_rotation(ahead, tilt);
        let spin = f.along.cross(f.bend) * self.speed + f.up * self.turning.rate;
        let torque = [0, 1].map(|i| {
            turn(&s.feet[i], ski, spin, t.ski) + ski_left * self.balance.flex(i, self.load[i])
        });

        let follow = |share: f64| spin - f.up * ((1.0 - share) * OPEN * self.turning.lag[1]);
        let mut out = Drive {
            force: [force * shares[0] + spread, force * shares[1] - spread],
            torque,
            pelvis: turn(
                &s.pelvis,
                self.body_pose(t.follow[0], bend[0]),
                follow(t.follow[0]),
                t.body,
            ),
            grounded: if popping.is_some() { 1.0 } else { held },
            heading: ahead,
            ..Drive::default()
        };
        out.plan.upper = turn(
            &s.upper,
            self.body_pose(t.follow[1], bend[1]),
            follow(t.follow[1]),
            t.body,
        );
        out
    }

    /// What the hidden hand adds to that.
    pub(super) fn steady(&self, s: &Skier, drive: &Drive, given: [DVec3; 2], skiing: Hand) -> Hand {
        let t = &self.tune;
        let w = self.weight;
        let [skis, body] = t.hand;
        let up = self.frame.up;
        // Twisting both skis at once is more than legs can do on their own.
        let wish = self.ski_twist(s);
        // Legs that start a turn push hips and chest the other way, and a hard touch folds
        // the chest over the waist. The shoulders still go round with the skis.
        let mine = Hand {
            pelvis: (drive.pelvis - given[0]).clamp_length_max(body),
            upper: (drive.plan.upper - given[1]).clamp_length_max(body),
            skis: up * clamp(wish, -skis, skis),
            ..Hand::default()
        };
        // A skier who has lost it is on their own.
        let mine = if self.lost() { Hand::default() } else { mine };
        let v = |a: DVec3, b: DVec3| a.lerp(b, w);
        Hand {
            push: skiing.push * (1.0 - w),
            pelvis: v(skiing.pelvis, mine.pelvis),
            upper: v(skiing.upper, mine.upper),
            skis: v(skiing.skis, mine.skis),
            hold: skiing.hold * (1.0 - w),
            guide: skiing.guide * (1.0 - w),
            catch: skiing.catch * (1.0 - w),
        }
    }

    /// Torque about the rail's normal that both skis lack to follow their plan.
    fn ski_twist(&self, s: &Skier) -> f64 {
        let up = self.frame.up;
        let ahead = self.ski_axes()[0];
        let both: DVec3 = [0, 1]
            .map(|i| {
                turn(
                    &s.feet[i],
                    look_rotation(ahead, up),
                    up * self.turning.rate,
                    self.tune.ski,
                )
            })
            .iter()
            .sum();
        0.7 * both.dot(up)
    }
}
