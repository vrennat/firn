//! Which way the skis point and how fast they come round. On the snow the path sets
//! the rate. In the air a trick, a wall or the flight does. Then these override it, in
//! this order: a swing into or out of a skid, a body that must come up first, and skis
//! that slide round after a landing backwards.
//!
//! Besides twisting the legs, this drags a pole in hard stops and tells the hidden hand
//! (`steady`) how far to bend the path and how hard to brake.

use glam::DVec3;

use super::edge::Edging;
use super::lean::Leaning;
use super::push::Push;
use super::slowing::Slowing;
use super::sticks::Asked;
use super::turn::Meant;
use super::{Sense, ease};
use crate::math::{atan2, clamp, cos, fabs, fmax, fmin, lerp, smoothstep, sqrt};
use crate::skier::flight::Flight;
use crate::skier::steady::Guide;
use crate::skier::{ANKLE, Skier};

pub(super) struct Heading {
    /// Wanted angle of the skis to the direction of travel, rad, and how much further
    /// into the turn to hold them in deep snow.
    pub skid: f64,
    pub point: f64,
    /// Wanted turn rate, rad/s to the right.
    pub rate: f64,
    /// How much the skis are to follow the path, 0 to 1.
    pub follow: f64,
    /// How much they wait for the body to come up, 0 to 1.
    pub first_up: f64,
    /// How much the snow steers the skis, 0 to 1.
    pub moving: f64,
    /// How far slipping skis have swung from where the slip began, rad.
    pub astray: f64,
    /// Torque of the legs on the skis, N·m to the right.
    pub steer: f64,
    /// Pull of the hidden hand, m/s².
    pub guide: DVec3,
    /// A pole tip pressed into the snow: where, and the snow's drag on it.
    pub pole: (DVec3, DVec3),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Steering {
    /// Wanted angle of the skis to the direction of travel, rad.
    pub skid: f64,
    /// Push of the snow on the dragged pole, N. Positive on the right hand's.
    pub pole: f64,
    astray: f64,
    guide: Guide,
}

impl Steering {
    /// `poles` is false for a player who skis without them.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        flight: &Flight,
        asked: &Asked,
        meant: &Meant,
        slowing: &Slowing,
        push: &Push,
        lean: &Leaning,
        edging: &Edging,
        poles: bool,
        dt: f64,
    ) -> Heading {
        let t = &s.tune;
        let (turn, drift, direction) = (meant.turn, slowing.drift, s.tricks.direction());
        let ground = f.ground();
        let moving = smoothstep(0.5, 2.5, f.speed.abs() + fabs(f.outward(edging.side)) * 0.5);
        // Slipping straight sideways, the snow steers the skis just as well.
        let moving = fmax(moving, smoothstep(0.3, 1.2, fabs(f.side_speed)));
        let loose = 1.0 - smoothstep(0.5, 1.0, fabs(push.turn) / fmax(push.natural, 0.05));
        // Skis turned sideways slow the feet at once, and an upright body would
        // tip over them. Swing them only as far as the lean is ready for.
        let ready = smoothstep(0.0, t.pivot_lean, lean.now * turn.signum());
        self.skid = turn * direction * lerp(t.skid[0] * loose, t.skid[1], drift * ready);
        // Skis slipping sideways with the stick centred stay across the hill.
        let across = push.steady * fmax(slowing.slip, smoothstep(0.5, 0.9, fabs(f.skid)));
        let follow = 1.0 - across;
        self.astray = clamp((self.astray + f.yaw_rate * dt) * across, -0.4, 0.4);
        let guide = self.help(s, f, asked, meant, slowing, push, lean, edging, dt);
        let bent = (self.guide.adds[0] + edging.carried) / fmax(f.feet_speed, 2.0);
        let gliding = clamp(
            direction * edging.needed * cos(f.skid) / fmax(f.feet_speed, 2.0) + bent,
            -2.5,
            2.5,
        ) * follow;
        // At a standstill the stick steps the skis round.
        let on_snow = lerp(turn * direction * 1.2, gliding, moving);
        let in_air = match (s.tricks.spin(), s.ride.up) {
            (Some((_, rate)), _) => rate,
            (None, Some(_)) => turn * t.ride.swing,
            (None, None) => flight.swing(&t.flight, turn * direction, f.skid),
        };
        let rate = lerp(in_air, on_snow, ground);
        let (rate, first_up) = swing(s, f, self.skid, slowing, push, edging, rate);
        // Landed backwards they let the skis slide round.
        let [round, backward] = [s.tricks.round().0, s.tricks.round().1 * ground];
        let rate = lerp(rate, round, backward);
        let mut heading = Heading {
            skid: self.skid,
            // In deep snow a ski that lags behind the turn slides in under the
            // skier and dives, so point it a little into the turn and hold it there.
            point: t.deep_point * f.deep * clamp(edging.needed / 5.0, -1.0, 1.0),
            rate,
            follow: follow * (1.0 - backward),
            first_up,
            moving,
            astray: self.astray,
            steer: 0.0,
            guide,
            pole: self.drag(s, f, slowing, edging, rate, poles, dt),
        };
        heading.steer = twist(s, f, push, edging, &heading);
        heading
    }

    /// How far the hidden hand bends the path and slows a stop. It
    /// may only follow what the skis are seen to do.
    fn help(
        &mut self,
        s: &Skier,
        f: &Sense,
        asked: &Asked,
        meant: &Meant,
        slowing: &Slowing,
        push: &Push,
        lean: &Leaning,
        edging: &Edging,
        dt: f64,
    ) -> DVec3 {
        let t = &s.tune;
        let (stick, set_edge) = (asked.stick, asked.slide.edge);
        let (direction, mired) = (s.tricks.direction(), f.mired());
        // Start scrubbing speed as soon as the bases slide diagonally.
        // Waiting until the pivot is complete gives even a strong skid a
        // long dead spot, especially with a half-deflected stick.
        let sliding = smoothstep(0.18, 0.95, f.skid * stick.signum() * direction);
        // In powder the skis cannot swing far enough to measure a
        // skid. Give a half turn a partial check, saving a hard stop
        // for a full slash, as on the piste.
        let set = smoothstep(
            t.slashed[0],
            fmax(t.slashed[1], t.slashed[0] + 1e-3),
            slowing.skid_into,
        );
        let slash = slowing.meant * mired * fabs(stick) * set;
        let stopping = [
            slowing.meant * (1.0 - mired) * sliding * set_edge,
            slash * set_edge,
        ];
        self.guide.step(
            &t.steady,
            f,
            push.intent * direction * (1.0 + meant.tighter) * set_edge,
            stopping,
            [edging.carried, t.carry[3] * lean.throw + meant.helped],
            dt,
        )
    }

    /// A pole dragged on one side turns the whole body toward that side. It
    /// is the only steering that does not cost any fore-aft balance.
    fn drag(
        &mut self,
        s: &Skier,
        f: &Sense,
        slowing: &Slowing,
        edging: &Edging,
        rate: f64,
        poles: bool,
        dt: f64,
    ) -> (DVec3, DVec3) {
        let t = &s.tune;
        let (n, h, right) = (f.normal, f.heading, f.right);
        let path = (h * f.speed + right * f.side_speed).normalize_or(h);
        let abeam = path.cross(n);
        let chest_right = (-s.upper.pose.left()).reject_from(n).normalize_or(right);
        let reach = t.pole[1] * chest_right.dot(abeam);
        let glides = smoothstep(1.0, 3.0, f.feet_speed) * f.ground();
        // For hard stops only: in ordinary turns the snow on the skis does all
        // the turning.
        let wish = t.pole[2] * (rate - f.yaw_rate) * slowing.drift * (1.0 - edging.winding);
        let most = t.pole[0] * glides * smoothstep(0.2, 0.5, reach);
        let drag = clamp(wish / fmax(reach, 0.2), -most, most);
        if poles {
            self.pole += (drag - self.pole) * ease(dt, 0.05);
        } else {
            self.pole = 0.;
        }
        let feet = (s.ankle(0) + s.ankle(1)) * 0.5 - n * ANKLE.y;
        let tip = feet
            + right * f.offset.x
            + h * f.offset.y
            + chest_right * (t.pole[1] * self.pole.signum());
        (tip, -path * fabs(self.pole))
    }
}

/// Swinging the skis sideways and back: as fast as can still be stopped in time. Gives
/// the new turn rate and how much the skis wait.
fn swing(
    s: &Skier,
    f: &Sense,
    skid: f64,
    slowing: &Slowing,
    push: &Push,
    edging: &Edging,
    rate: f64,
) -> (f64, f64) {
    let t = &s.tune;
    let (drift, ground) = (slowing.drift, f.ground());
    let [quick, brakes] = t.swing;
    let toward =
        |to_go: f64| to_go.signum() * fmin(quick * fabs(to_go), sqrt(2.0 * brakes * fabs(to_go)));
    let late = push.lagging * (1.0 - drift) * (1.0 - f.deep);
    // Coming out of a stop is the same the other way round. Skis that swing
    // back under a body that still leans over them leave it behind, on legs
    // at full stretch. So they wait for it, but never quite stop: skis held
    // across the path are what the body leans on.
    let [free, stuck, wait] = t.swing_back;
    let over = f.lean * f.skid.signum();
    let first_up = wait
        * smoothstep(free, stuck, over)
        * smoothstep(0.35, 0.7, fabs(f.skid))
        * (1.0 - drift)
        * ground;
    let plan = toward(skid - f.skid) * drift * (1.0 - edging.winding) - toward(f.skid) * late;
    ((rate + plan * ground) * (1.0 - first_up), first_up)
}

/// Torque of the legs on the skis.
fn twist(s: &Skier, f: &Sense, push: &Push, edging: &Edging, heading: &Heading) -> f64 {
    let t = &s.tune;
    let firmly = lerp(1.0, t.deep_steer, f.deep);
    // Twisting against buried skis winds up the torso. `ankles` keeps damping each
    // ski against the other so that they still track each other.
    let firmly = lerp(firmly, t.bank_steer, push.buried);
    let off = (heading.skid + heading.point - f.skid) * heading.follow * (1.0 - heading.first_up);
    let steer = firmly * t.yaw_servo[0] * (off - heading.astray) * heading.moving * f.ground();
    let steer = steer + firmly * t.yaw_servo[1] * (heading.rate - f.yaw_rate);
    let steer = steer * s.tricks.swings();
    // Twisting the legs turns the upper body the other way, and a waist only
    // turns so far. What it stores comes back at the start of the next turn.
    let chest = s.upper.pose.forward();
    let wound = atan2(chest.dot(f.right), chest.dot(f.heading)) * steer.signum();
    steer * clamp(1.0 + wound / t.waist_room, 0.0, 1.0) * (1.0 - edging.winding)
}
