//! How the two feet share the load, so that the body does not tip. What the feet cannot
//! do sideways comes out of the push that `balance` asked for, and what the boots cannot
//! do fore and aft goes to the hips, through `posture`, in the next tick. A skater's
//! lifted foot and deep snow limit how one-sided it gets.

use glam::DVec3;

use super::balance::Balance;
use super::posture::Held;
use super::slowing::Slowing;
use super::steering::Heading;
use super::{Sense, ease};
use crate::math::{clamp, fabs, fmax, fmin, lerp, smoothstep};
use crate::skier::Skier;

/// Force on the body and torque on the feet as they leave the snow.
pub(super) struct Shared {
    /// Of both legs together.
    pub force: DVec3,
    pub torque: [DVec3; 2],
    /// Of the left foot and the right.
    pub shares: [f64; 2],
    /// From the middle of the body to each ankle, m.
    pub arm: [DVec3; 2],
}

/// The torques that go with the force of the legs.
struct Moments {
    /// On the body: what it needs, and what the legs give whatever the load does.
    body: DVec3,
    fixed: DVec3,
    /// From the middle of the body to the load, m.
    middle: DVec3,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct Load {
    /// Load on the right foot, 0 to 1.
    share: f64,
    /// How far short the boots fall of the fore-aft balance needed, -1 to 1.
    pub hip: f64,
    /// Smoothed fore-aft push on the body that goes with pressing the tips, N.
    kick: f64,
}

impl Load {
    /// Edge angle of the ski that carried more in the last tick, rad.
    pub fn loaded(&self, f: &Sense) -> f64 {
        f.edge[usize::from(self.share > 0.5)]
    }

    /// `pressure` is the extra share the player puts on the right foot, `inner` what
    /// holds the feet apart and `loaded` the edge angle of the ski that carries more.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        pressure: f64,
        slowing: &Slowing,
        pivot: f64,
        balance: &Balance,
        heading: &Heading,
        held: &Held,
        axis: [DVec3; 2],
        inner: [DVec3; 2],
        loaded: f64,
        mut force: DVec3,
        mut torque: [DVec3; 2],
        dt: f64,
    ) -> Shared {
        let (n, h, right) = (f.normal, f.heading, f.right);
        let com = s.ankle(0) * 0.5
            + s.ankle(1) * 0.5
            + right * f.offset.x
            + h * f.offset.y
            + n * f.offset.z;
        let com = com - s.skate.shifted(right, h, n)[0];
        let arm = [s.ankle(0) - com, s.ankle(1) - com];
        let fixed = arm[0].cross(inner[0]) + arm[1].cross(inner[1]) - torque[0] - torque[1];
        let body = held.upper + held.pelvis;
        let shares = self.share(s, f, pressure, arm, force, body, fixed);
        let moments = Moments {
            body,
            fixed,
            middle: arm[0] * shares[0] + arm[1] * shares[1],
        };
        if f.ground() > 0.5 {
            force = sideways(f, &moments, balance.range, force);
        }
        let hinge = [0, 1].map(|i| {
            let forward = s.feet[i].pose.forward();
            axis[i].cross(forward).normalize_or(-right)
        });
        let (force, given) = self.boots(
            s, f, slowing, pivot, balance, heading, &moments, hinge, shares, loaded, force, dt,
        );
        for i in 0..2 {
            torque[i] += hinge[i] * (given * f.ground() * shares[i]);
        }
        Shared {
            force,
            torque,
            shares,
            arm,
        }
    }

    /// Loads the feet so that the push on them does not tip the body over sideways.
    fn share(
        &mut self,
        s: &Skier,
        f: &Sense,
        pressure: f64,
        arm: [DVec3; 2],
        force: DVec3,
        body: DVec3,
        fixed: DVec3,
    ) -> [f64; 2] {
        let h = f.heading;
        let spread = (arm[1] - arm[0]).cross(force).dot(h);
        let mut right_share = 0.5;
        if fabs(spread) > 1.0 {
            right_share = (body.dot(h) - fixed.dot(h) - arm[0].cross(force).dot(h)) / spread;
        }
        // Redistribute the same total push before applying the usual
        // contact, deep-snow and leg limits. A free ski cannot carry weight.
        right_share += pressure;
        let least = 0.22 * f.deep;
        let lo = fmax(least, 1.0 - f.contact[0]);
        let hi = fmin(1.0 - least, f.contact[1]);
        right_share = if lo < hi {
            clamp(right_share, lo, hi)
        } else {
            0.5
        };
        let [off_left, off_right] = s.skate.steps.map(|step| step.light);
        self.share = lerp(lerp(right_share, 1.0, off_left), 0.0, off_right);
        [1.0 - self.share, self.share]
    }

    /// Fore-aft: press the front or back of the skis. The boot flexes about
    /// the ski's own side axis, square to the leg. On an edged ski that also
    /// turns the ski, just as moving the load along the edge does, so it
    /// costs the leg no twist. Gives the force and the torque both boots flex with.
    fn boots(
        &mut self,
        s: &Skier,
        f: &Sense,
        slowing: &Slowing,
        pivot: f64,
        balance: &Balance,
        heading: &Heading,
        moments: &Moments,
        hinge: [DVec3; 2],
        shares: [f64; 2],
        loaded: f64,
        mut force: DVec3,
        dt: f64,
    ) -> (DVec3, f64) {
        let t = &s.tune;
        let (h, left) = (f.heading, -f.right);
        let middle = moments.middle;
        let mass = s.upper.mass + s.pelvis.mass;
        let per_flex = fmax((hinge[0] * shares[0] + hinge[1] * shares[1]).dot(left), 0.3);
        let per = middle.cross(h).dot(left);
        let slides = f.ground() > 0.5 && fabs(per) > 0.2;
        if slides {
            let ahead = press(s, f, slowing.drift, pivot, balance.sideways, heading);
            let tips = ahead * force.dot(f.normal) * heading.moving;
            let push = clamp(tips * per_flex / per, -400.0, 400.0);
            // The feet slide the other way, and `fore` asks the body to
            // follow them. Ask for that much more, or two thirds is taken back.
            self.kick += (push - self.kick) * ease(dt, 0.04);
            force += h * (push + self.kick * mass / (s.mass() - mass));
        }
        let flexing = (middle.cross(force).dot(left) + moments.fixed.dot(left)
            - moments.body.dot(left))
            / per_flex;
        // Pressed too far forward or back, an edged ski lifts its other end out
        // of the groove and spins.
        let edged = smoothstep(0.05, 0.25, fabs(loaded));
        let reach = lerp(t.press_reach[0], t.press_reach[1], edged);
        // Leave half a boot sole between the centre of pressure and the
        // end of the sidecut. A skiboard runs out of leverage much sooner.
        let shape = &s.skis[0].shape;
        let reach = fmin(
            reach,
            (fmin(shape.wide_tip, shape.wide_tail) - 0.15).max(0.),
        );
        let strongest = fmin(t.boot_flex * 2.0, reach * force.length());
        let given = clamp(flexing, -strongest, strongest);
        let short = flexing - given;
        if slides {
            force += h * clamp(-short * per_flex / per, -900.0, 900.0);
        }
        self.hip += (clamp(short / 120.0, -1.0, 1.0) - self.hip) * ease(dt, 0.03);
        (force, given)
    }
}

/// If the feet cannot supply the moment, give up some sideways force
/// instead of letting the body roll. `range` is what the edges allow of the load.
fn sideways(f: &Sense, moments: &Moments, range: [f64; 2], force: DVec3) -> DVec3 {
    let (h, right) = (f.heading, f.right);
    let miss = moments.body.dot(h) - moments.fixed.dot(h) - moments.middle.cross(force).dot(h);
    let per = moments.middle.cross(right).dot(h);
    if fabs(per) <= 0.2 {
        return force;
    }
    let load = fmax(force.dot(f.normal), 0.0);
    let now = force.dot(right);
    let to = clamp(now + miss / per, range[0] * load, range[1] * load);
    force + right * (to - now)
}

/// Pressing the front of the skis moves the snow's side push forward, which
/// turns everything at once. The hips move back meanwhile, so it only
/// bridges the time until the body itself has moved. Pressing with the
/// boots alone would tip the body over instead. How far to move the load ahead, m.
fn press(s: &Skier, f: &Sense, drift: f64, pivot: f64, sideways: f64, heading: &Heading) -> f64 {
    let t = &s.tune;
    let [by_rate, by_skid, most, free] = t.quick_press;
    let astray = f.skid - heading.skid;
    let free = free * (1.0 - drift);
    let over = astray - clamp(astray, -free, free);
    let most = lerp(most, t.pivot_press, drift);
    let by_rate = lerp(by_rate, t.swing_press, drift);
    let swing = by_rate * (f.yaw_rate - heading.rate) + by_skid * over * heading.follow;
    clamp(-swing * sideways.signum(), -most, most)
        * smoothstep(0.05 * (1.0 - pivot), 0.25 - 0.19 * pivot, fabs(sideways))
}
