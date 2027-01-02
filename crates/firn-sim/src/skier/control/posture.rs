//! How the skier holds the upper body and the hips: bent for the snow, upright in a
//! long flight, folded up for a grab, thrown round to start a trick. It never steers.
//! `force` answers for the balance of what is decided here, and `load` keeps the
//! torques from tipping the skier over.

use glam::{DQuat, DVec3};

use super::edge::Edging;
use super::lean::Leaning;
use super::length::Length;
use super::push::Push;
use super::slowing::Slowing;
use super::steering::Heading;
use super::turn::Meant;
use super::{Sense, ease};
use crate::math::{atan2, clamp, cos, fabs, fmax, fmin, lerp, look_rotation, sin, smoothstep};
use crate::skier::Skier;
use crate::skier::flight::Flight;

pub(super) struct Held {
    /// Torque on the pelvis and on the upper body.
    pub pelvis: DVec3,
    pub upper: DVec3,
    /// How much of the balance is left while a body is thrown over, 0 to 1.
    pub balance: f64,
    /// How much this is a flight with nothing to do yet, 0 to 1.
    pub calm: f64,
    /// How far the skier is folded up, 0 to 1, and the legs with it, m.
    pub balled: f64,
    pub drawn: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Posture {
    /// Smoothed angle of the ground's push back from the slope normal, rad.
    plumb: f64,
    /// How firmly the skis have been carrying the body, 0 to 1.
    laden: f64,
    /// How far the trunk leaned ahead of the path when they last did, rad.
    poise: f64,
    /// How much the path they last left was a steep one, 0 to 1.
    plunge: f64,
}

impl Posture {
    /// `stance` is the lean on the front of the skis and `hip` how far short the boots
    /// fell of the fore-aft balance in the last tick, both -1 to 1.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        flight: &Flight,
        stance: f64,
        hip: f64,
        meant: &Meant,
        slowing: &Slowing,
        length: &Length,
        push: &Push,
        lean: &Leaning,
        edging: &Edging,
        heading: &Heading,
        first: bool,
        dt: f64,
    ) -> Held {
        let t = &s.tune;
        let n = f.normal;
        let ground = f.ground();
        let trick = s.tricks.spin();
        // The way the ground pushes, fore and aft. Coming in to land it will have to
        // hold the body against the wind.
        let held = lerp(
            -s.outside.drag.dot(f.heading) / s.mass(),
            f.pull_ahead() - f.feet.dot(f.heading),
            ground,
        );
        let calm = flight.calm(&t.flight);
        let push_back = atan2(held, push.weight) * (1.0 - calm);
        self.plumb += (clamp(push_back, -0.5, 0.8) - self.plumb) * ease(dt, 0.15);
        // Bent forward is for the snow. In a long flight they stand up.
        // So do they for a spin off a wall, where the arms only count that way.
        let calm = if trick.is_some() && s.ride.up.is_some() {
            1.0
        } else {
            calm
        };
        let [low, rest, _] = t.leg;
        let (balled, [drawn, chest, hips]) = s.tricks.posture(&t.tricks);
        let twist = twist(s, f, slowing.drift, heading.rate);
        let flexed = clamp((rest - length.leg) / (rest - low), 0.0, 1.0);
        let bend = lerp(t.bend[0] + 0.22 * flexed, t.flight.bend, calm);
        let bend = lerp(bend, chest, balled);
        let back = t.upright * self.plumb;
        // When the boots cannot press any further forward, bending at the hips
        // holds the body back, and straightening pushes it on.
        let hip = t.hip_bend * hip;
        let [pelvis_roll, upper_roll] =
            [0, 1].map(|i| t.body_roll[i] * lean.now + t.shift.tip[i] * meant.shift * ground);
        let pitch = bend + 0.12 * stance + hip - back;
        let free = trick.is_some() || balled > 0.0 || s.ride.on();
        let pitch = self.keep_lean(s, f, flight, pitch, free, first, dt);
        let upper_to = posture(f, upper_roll, pitch, twist);
        let pelvis_to = posture(
            f,
            pelvis_roll,
            lerp(t.bend[1] + 0.10 * flexed, hips, balled) - back,
            0.5 * twist,
        );
        let frame_spin = trick.map_or(-n * f.yaw_rate * ground, |(spin, _)| spin);
        let on_upper = servo(
            s.upper.pose.q,
            upper_to,
            s.upper.spin - frame_spin,
            t.waist_servo,
            t.waist_twist,
        );
        let on_pelvis = servo(
            s.pelvis.pose.q,
            pelvis_to,
            s.pelvis.spin - frame_spin,
            t.pelvis_servo,
            t.pelvis_twist,
        );
        // Winding up: as hard as the skis can hold without turning away.
        let into = meant.turn.signum();
        let holds = 1.0 - smoothstep(0.04, 0.08, -f.skid * into);
        let free_yaw = on_upper.dot(n);
        let on_upper = on_upper - n * (edging.winding * (free_yaw + into * t.wind[0] * holds));
        let (upper, pelvis, balance) = throw(s, f, on_upper, on_pelvis);
        Held {
            pelvis,
            upper,
            balance,
            calm,
            balled,
            drawn,
        }
    }

    /// On a steep face, skis that go light over a roll give the body
    /// nothing to push on, and standing up there tips it back off the
    /// path. Hold the trunk as it left the snow until they carry it again.
    /// In a longer flight it comes up in time for the landing. Who is `free` of
    /// this, in a trick or on a rail, bends by `pitch` all the same.
    fn keep_lean(
        &mut self,
        s: &Skier,
        f: &Sense,
        flight: &Flight,
        pitch: f64,
        free: bool,
        first: bool,
        dt: f64,
    ) -> f64 {
        let borne = f.ground() * (1.0 - f.brushing(&s.tune));
        self.laden += (borne - self.laden) * ease(dt, 0.08);
        let level = f.heading.with_y(0.0).normalize_or(f.heading);
        let ahead = |up: DVec3| atan2(up.dot(level), up.y);
        let v = s.velocity();
        // Backwards the path falls away behind the skier, and with next to no
        // speed along the skis it counts as level.
        let along = v.dot(level);
        let path = atan2(-v.y * along, along * along + 1.0);
        let now = ahead(s.upper.pose.up()) - path;
        self.poise = if first {
            now
        } else {
            lerp(self.poise, now, borne)
        };
        // A body that drops onto gentler snow also moves steeply for a moment,
        // so the slope has to be steep as well. Near walking speed there is no
        // path to stay with.
        let steep =
            smoothstep(0.35, 0.49, fmin(path, ahead(f.normal))) * smoothstep(4.0, 7.0, along);
        self.plunge = lerp(self.plunge, steep, borne);
        let heeds = if free {
            1.0
        } else {
            fmax(fmax(self.laden, flight.settled()), 1.0 - self.plunge)
        };
        lerp(self.poise + path - ahead(f.normal), pitch, heeds)
    }
}

/// Which way a part of the body should point, leaned, bent and twisted that far.
fn posture(f: &Sense, roll: f64, pitch: f64, yaw: f64) -> DQuat {
    let n = f.normal;
    let up = n * cos(roll) + f.right * sin(roll);
    let q = look_rotation(f.heading, up);
    DQuat::from_axis_angle(n, -yaw) * q * DQuat::from_rotation_x(pitch)
}

/// How far the shoulders are turned against the skis, rad.
fn twist(s: &Skier, f: &Sense, drift: f64, rate: f64) -> f64 {
    let t = &s.tune;
    // In a pivot the chest keeps facing down the path.
    let counter = lerp(t.counter, t.pivot_counter, drift);
    let twist = -clamp(0.22 * rate, -0.4, 0.4) * (1.0 - drift) - counter * clamp(f.skid, -1.2, 1.2);
    let lead = s.tricks.lead(&t.tricks);
    if s.tricks.spin().is_some() {
        lead
    } else {
        twist + lead
    }
}

/// Off for a trick: thrown round and over against the skis. Gives the torques and how
/// much of the balance is left.
fn throw(s: &Skier, f: &Sense, on_upper: DVec3, on_pelvis: DVec3) -> (DVec3, DVec3, f64) {
    let (n, left) = (f.normal, -f.right);
    let [round, over] = s.tricks.throws();
    // Meanwhile nothing holds the body back, until the waist is at its end.
    let chest = s.upper.pose.up();
    let bent = atan2(chest.dot(f.heading), chest.dot(n)) + 0.1 * s.upper.spin.dot(left);
    let [back, most] = if over < 0.0 { [0.0, 0.4] } else { [0.6, 1.0] };
    let over = over * (1.0 - smoothstep(back, most, bent * over.signum()));
    let [_, twists, bends] = s.tune.tricks.push_off;
    let let_go = |torque: DVec3| {
        torque - n * (torque.dot(n) * fabs(round)) - left * (torque.dot(left) * fabs(over))
    };
    let on_upper = let_go(on_upper) - n * (twists * round) + left * (bends * over);
    (on_upper, let_go(on_pelvis), 1.0 - fabs(over))
}

/// Muscle torque that turns `from` toward `to`. Tilting the spine and twisting
/// about it are separate, so a twisted body is not also pushed over sideways.
fn servo(from: DQuat, to: DQuat, spin: DVec3, tilt: [f64; 2], twist: [f64; 2]) -> DVec3 {
    let (spine, want) = (from * DVec3::Y, to * DVec3::Y);
    let lean = DQuat::from_rotation_arc(spine, want);
    let ahead = lean * (from * DVec3::Z);
    let face = to * DVec3::Z;
    let turn = atan2(ahead.cross(face).dot(want), ahead.dot(face));
    let about = spin.dot(spine);
    lean.to_scaled_axis() * tilt[0] - (spin - spine * about) * tilt[1]
        + spine * (turn * twist[0] - about * twist[1])
}
