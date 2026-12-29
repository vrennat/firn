//! Arcade assistance lives upstream of the real skis. The guide only
//! shapes controls. Contact, rotations and the verdict still come from Sim.
use super::Slope;
use crate::ride::Ride;
use firn_sim::{
    input::{Buttons, InputFrame},
    snapshot::SkierMode,
};

#[derive(Default)]
pub(super) struct Assist {
    edge: f64,
    takeoff: Option<f64>,
    held: f64,
    gesture: Gesture,
    rotate: Option<[f64; 2]>,
    open: Option<f64>,
    support: f64,
    rail: f64,
}

/// Remember the push, not just the value of the stick on the first
/// airborne tick. Neutral arms an axis again, as does a reversal.
#[derive(Default)]
struct Gesture {
    held: [f64; 2],
    buffered: Option<(f64, [f64; 2])>,
}

impl Gesture {
    fn read(&mut self, t: f64, request: InputFrame, lifted: bool) {
        let axes = [request.steer(), request.stance()];
        let axis = usize::from(axes[1].abs() > axes[0].abs());
        for (held, x) in self.held.iter_mut().zip(axes) {
            if x.abs() < 0.2 || x.signum() != held.signum() {
                *held = 0.;
            }
        }
        let x = axes[axis];
        let peak = self.held[axis].abs();
        // Pushing from a light carve to a hard spin in the same direction
        // is also a new throw. Carrying the same edge over the lip isn't.
        let punch = lifted && axis == 0 && peak < 0.62 && x.abs() >= 0.8;
        if (peak == 0. && x.abs() >= 0.36) || punch {
            let mut turn = [0.; 2];
            turn[axis] = x.signum();
            self.buffered = Some((t, turn));
        }
        if x.abs() >= 0.36 && x.abs() > peak {
            self.held[axis] = x;
        }
    }

    fn take(&mut self, now: f64, takeoff: f64, left: f64) -> Option<[f64; 2]> {
        let (at, turn) = self.buffered?;
        // A steering input on snow could just be the approach. Give
        // the first airborne input a chance to replace it, including
        // at 30 Hz. A fresh throw in flight still starts immediately.
        let approach = at < takeoff && turn[0] != 0.;
        if approach && now - takeoff < 0.05 {
            return None;
        }
        let room = if turn[0] != 0. { 1.32 } else { 1.92 };
        if takeoff - at <= 0.41 && left >= room {
            self.buffered = None;
            Some(turn)
        } else {
            None
        }
    }
}

impl Assist {
    pub fn guide(&mut self, hill: &Slope, ride: &Ride, request: InputFrame) -> InputFrame {
        let s = ride.snapshot();
        let t = s.time;
        let x = request.steer();
        let y = request.stance();
        let mut buttons = request.buttons;
        if !s.grind.on {
            self.rail = t;
        }
        let lifted = s.mode == SkierMode::Airborne;
        let z = s.com.z;
        let big = hill
            .flights
            .iter()
            .any(|f| (f.lip - 9. ..f.catch + 15.).contains(&z));
        self.gesture.read(t, request, lifted);
        let mut out = request;
        if lifted && !s.grind.on {
            let Some(sim) = ride.sim() else {
                return request;
            };
            let left = sim.skier.control.flight.left;
            let takeoff = *self.takeoff.get_or_insert(t);
            self.edge = 0.;
            // A flick just before the lip still throws the trick. A
            // long-held tuck, an ordinary turn and a box hop do not.
            if big && self.rotate.is_none() {
                self.rotate = self.gesture.take(t, takeoff, left);
            }
            if s.trick.due {
                self.open.get_or_insert(t + 0.19);
            }
            if self.open.is_some_and(|at| t >= at) || left < 0.44 {
                return InputFrame::default();
            }
            if !big {
                // The short side hit has time for a grab. Keep steering
                // into it separate from throwing a full rotation.
                let side_hit = hill.fork(z).is_some_and(|f| {
                    (0. ..55.).contains(&(z - f.lip)) && (hill.arc.x(z) - s.com.x) * f.side > 3.
                });
                return if side_hit {
                    InputFrame::default().with_body(request.body(), request.side())
                } else {
                    InputFrame::default()
                };
            }
            let [spin, flip] = self.rotate.unwrap_or_default();
            if spin != 0. {
                buttons = buttons.with(Buttons::AIR_SPIN);
            }
            // Once the rider opens up, ignore a new stick throw during
            // the catch. Keep grabs under the player's right hand.
            if self.open.is_some() && x.abs().max(y.abs()) < 0.18 {
                return InputFrame::default();
            }
            return InputFrame::from_axes(spin, flip, 0., 0., buttons)
                .with_body(request.body(), request.side());
        }
        if self.takeoff.take().is_some() {
            self.support = t + 0.48;
        }
        self.rotate = None;
        self.open = None;
        if s.grind.on {
            self.edge = 0.;
            let tail = (s.grind.end.z - s.grind.at.z) / s.grind.speed.max(1.);
            let entering = (0.052..0.215).contains(&(t - self.rail));
            let sweep = if entering && y.abs() < 0.55 && request.slow() < 0.5 {
                x * 0.84
            } else {
                0.
            };
            self.support = t + 0.34;
            return InputFrame::from_axes(sweep, 0., 0., 0., buttons)
                .with_body(if tail < 0.72 { request.body() } else { 0. }, 0.);
        }
        // Build the lean over several ticks so a left/right reversal
        // cannot fold a knee. Keep full travel between slalom posts.
        let settle = ((t - self.support) / 0.31 + 1.).clamp(0., 1.);
        if x.abs() < 0.22 || x.signum() != self.edge.signum() {
            self.held = t;
        }
        let (sweep, _) = hill.slalom(t);
        let power = 0.48 - 0.055 * (1. - sweep) * ((t - self.held - 0.38) / 0.48).clamp(0., 1.);
        let response = 0.015 + 0.007 * sweep;
        self.edge += ((x * power - self.edge) * response).clamp(-0.012, 0.012);
        let planted = s.skis.iter().any(|ski| ski.load > 20.);
        let ahead = hill
            .flights
            .iter()
            .find(|f| f.lip >= z)
            .map_or(999., |f| f.lip - z);
        let lip = ((ahead - 12.) / 36.).clamp(0., 1.);
        let box_approach = hill
            .nose(z)
            .map_or(1., |r| ((r.lip().top.z - z - 15.) / 45.).clamp(0., 1.));
        let drive = settle * lip * box_approach * if planted { 1. } else { 0.3 };
        out.go = (request.go() * 0.42 * drive * 65535.) as u16;
        // The stick still chooses a line on a rail approach. Only lean
        // and throttle taper for the lip.
        out.steer = (self.edge * settle * 32767.) as i16;
        out.stance = (y * drive * 0.13 * 32767.) as i16;
        out.slow = (request.slow() * 0.2 * drive * 65535.) as u16;
        let launch = request.body() < -0.94 || request.body() > 0.94;
        out.body = (request.body() * drive * if launch { 0.68 } else { 0.44 } * 32767.) as i16;
        out.side = (request.side() * drive * 0.09 * 32767.) as i16;
        out.buttons.0 &= !(Buttons::AIR_SPIN.0 | Buttons::SLIDE.0);
        out.pressure = 0;
        out.split = 0;
        out.lead = 0;
        out
    }
}
