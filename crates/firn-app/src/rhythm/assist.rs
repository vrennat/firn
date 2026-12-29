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
    air: bool,
    held: f64,
    run_in: [f64; 2],
    rotate: Option<[f64; 2]>,
    open: Option<f64>,
    support: f64,
    rail: f64,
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
        let mut out = request;
        if lifted && !s.grind.on {
            let Some(sim) = ride.sim() else {
                return request;
            };
            let left = sim.skier.control.flight.left;
            self.air = true;
            self.edge = 0.;
            // A small hop over a box, or a late nudge on landing, must
            // not be enough to start a flip. Commit to one axis per air.
            // Holding a tuck or a long carve through take-off is not
            // a throw. A reversal or a fresh push in the air is.
            for (held, axis) in self.run_in.iter_mut().zip([x, y]) {
                if axis.abs() < 0.32 || axis.signum() != held.signum() {
                    *held = 0.;
                }
            }
            let throw = if x.abs() >= y.abs() {
                self.run_in[0].abs() < 0.55 || buttons.has(Buttons::AIR_SPIN)
            } else {
                self.run_in[1].abs() < 0.55
            };
            if big && self.rotate.is_none() && left > 2.33 && throw && x.abs().max(y.abs()) > 0.55 {
                self.rotate = Some(if x.abs() >= y.abs() {
                    [x.signum(), 0.]
                } else {
                    [0., y.signum()]
                });
            }
            if s.trick.due {
                self.open.get_or_insert(t + 0.19);
            }
            if !big || self.open.is_some_and(|at| t >= at) || left < 0.44 {
                return InputFrame::default();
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
        if self.air {
            self.support = t + 0.48;
        }
        self.air = false;
        self.run_in = [x, y];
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
        let power = 0.48 - 0.30 * (1. - sweep) * ((t - self.held - 0.38) / 0.48).clamp(0., 1.);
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
        out.steer = (self.edge * drive.max(sweep * settle) * 32767.) as i16;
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
