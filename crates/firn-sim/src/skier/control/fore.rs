//! Keeping the body over the feet, fore and aft. Because an edged ski turns about its
//! load, where the body stands along the skis also steers: this trims a turn that runs
//! wide or tight, sends the feet ahead of a pivot, and lets the body wander while skis
//! that stand sideways brake. A trick that throws the body over lets go of it.

use super::edge::Edging;
use super::lean::Leaning;
use super::posture::Held;
use super::push::Push;
use super::slowing::Slowing;
use super::steering::Heading;
use super::{Sense, ease};
use crate::math::{clamp, fabs, fmax, lerp, smoothstep, tan};
use crate::skier::{ANKLE, Skier};

pub(super) struct Along {
    /// Push of the snow along the skis that the body needs, per kilogram.
    pub push: f64,
    /// How far ahead of the feet the body should still move, m.
    pub off: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Fore {
    /// Fore-aft shift used to steer, m.
    press: f64,
    /// Skis turned sideways have come to rest there, 0 to 1.
    settled: f64,
    /// Smoothed acceleration of the feet along the skis, m/s².
    ahead: f64,
    /// Smoothed turn rate of the skis, rad/s.
    turning: f64,
}

impl Fore {
    /// `stance` is the lean on the front of the skis, -1 to 1.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        stance: f64,
        turn: f64,
        slowing: &Slowing,
        push: &Push,
        lean: &Leaning,
        edging: &Edging,
        heading: &Heading,
        held: &Held,
        dt: f64,
    ) -> Along {
        let t = &s.tune;
        let (drift, ground, into) = (slowing.drift, f.ground(), turn.signum());
        self.steer(s, f, slowing, push, edging, heading, dt);
        self.ahead += (f.feet.dot(f.heading) - self.ahead) * ease(dt, 0.04);
        // Lean into the wind: the legs push against air drag too.
        let wind =
            (s.outside.drag + heading.pole.1).dot(f.heading) / (s.upper.mass + s.pelvis.mass);
        // As the skis turn under a leaning body, "inside" becomes "ahead". Hold
        // the body back by that much. Uses the slow part of the turn only: a
        // response to every twitch of the skis would feed the twitch.
        self.turning += (f.yaw_rate - self.turning) * ease(dt, 0.12);
        let swing = -self.turning * (2.0 * f.offset_rate.x + self.turning * f.offset.y);
        let a_ahead = self.ahead + clamp(swing, -5.0, 5.0) * ground;
        // Skis still to be swung round by some angle: what is ahead of the feet
        // now is downhill of them then, and what is beside them will be ahead.
        // Send the feet forward first, so the body ends up on the uphill side.
        let short_of = clamp((heading.skid - f.skid) * into, 0.0, 1.0);
        let left_to_swing = short_of * (drift * (1.0 - self.settled));
        let behind = fmax(f.offset.x * into, 0.0) + t.pivot_back;
        // Braking on skis turned sideways, the load along them steers. Holding
        // their angle moves the body by a few centimetres a second, so let it
        // wander rather than have both fight over the same pressure.
        let braking = drift * fmax(self.settled, 1.0 - smoothstep(0.15, 0.5, short_of));
        let x_want = f.tall() * (a_ahead - f.pull_ahead() - wind) / push.weight * ground
            + t.stance_centre
            + -ANKLE.z
            + t.stance_travel * stance
            + self.press
            - behind * tan(left_to_swing);
        let off = x_want - f.offset.y;
        let off = off - clamp(off, -t.brake_room, t.brake_room) * braking;
        let ahead = t.stance[0] * off
            - t.stance[1] * lean.gentle * f.offset_rate.y * (1.0 - t.brake_loose * braking);
        let ahead = ahead * held.balance;
        Along {
            push: a_ahead + ahead - f.pull_ahead() - wind,
            off,
        }
    }

    /// A little weight on the tails keeps edged skis from swinging round.
    /// Twisting the legs only borrows turning from the body, so a lasting
    /// error is steered by moving the load: back lets the tips swing out of
    /// the turn, forward pulls them in.
    fn steer(
        &mut self,
        s: &Skier,
        f: &Sense,
        slowing: &Slowing,
        push: &Push,
        edging: &Edging,
        heading: &Heading,
        dt: f64,
    ) {
        let t = &s.tune;
        let (drift, skid, rate) = (slowing.drift, heading.skid, heading.rate);
        let [by_skid, by_rate, most] = t.press;
        let nose_in = edging.side
            * (by_skid * ((f.skid - skid) * heading.follow + heading.astray)
                + by_rate * (f.yaw_rate - rate));
        // Deep snow holds the skis' heading harder, and takes more of it.
        let trim = lerp(-t.tail_trim, t.deep_trim, f.deep) * (1.0 - drift);
        // Moving the body back first needs the load forward, which would feed
        // the swing of a pivot. So wait until the skis have come to rest there.
        let near = fabs(f.skid - skid) < 0.2 && fabs(f.yaw_rate - rate) < 0.8;
        let resting = push.pivot < 0.5 && near;
        self.settled = if drift < 0.05 {
            0.0
        } else {
            clamp(self.settled + f64::from(resting) * dt / 0.2, 0.0, 1.0)
        };
        let nose_in = nose_in * lerp(1.0, t.deep_press, f.deep) * (1.0 - drift);
        let press = (trim - clamp(nose_in, -most, most))
            * smoothstep(t.press_edge[0], t.press_edge[1], fabs(edging.edge))
            * heading.moving;
        self.press += (press * f.ground() - self.press) * ease(dt, 0.25);
    }
}
