//! When a pole goes out for a plant.
use firn_sim::snapshot::{SimEvent, SkierMode};

use super::{Grip, Plant};
use crate::character::reading::{Frame, Reading};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Timing {
    /// Seconds until another plant.
    cooldown: f64,
    /// Seconds until the skis give a reliable lead on the next turn.
    settle: f64,
}

impl Timing {
    pub fn step(&mut self, f: &Frame, now: &Reading, edge_rate: f64, poles: &mut [Grip; 2]) {
        let (s, tune, dt, speed) = (f.s, f.tune, f.dt, now.speed);
        let tuck = s.control.tuck;
        self.cooldown = (self.cooldown - dt).max(0.0);
        // The skis often flatten and bite again on the same side as
        // the weight comes back onto them. Wait one prediction window
        // before trusting that slope. A real edge change can still fire.
        self.settle = if s.mode == SkierMode::Airborne
            || s.control.stroke > 0.
            || s.events
                .iter()
                .any(|e| matches!(e, SimEvent::Landing { .. }))
        {
            tune.pole_plant_lead_secs
        } else {
            (self.settle - dt).max(0.)
        };
        if s.mode != SkierMode::Skiing
            || s.control.stroke > 0.
            || s.trick.on
            || tuck > 0.45
            || speed < 2.0
            || now.falling
            || s.grind.stance > 0.
        {
            for grip in poles {
                grip.plant = Plant::Free;
            }
            return;
        }

        // Carry the poles through a tuck or a tails-first stride. The
        // alternating skate edges would otherwise call for a plant.
        // Let any tip already planted finish its contact.
        if tuck > 0.02 || s.velocity.dot(s.pelvis.forward()) < -0.18 * speed {
            return;
        }

        let mut trigger_side: Option<usize> = None;

        // 1. Predict upcoming EdgeChange from control.edge_target crossing toward zero.
        let edge_t = s.control.edge_target;
        if self.cooldown <= 0.0 && self.settle <= 0. && edge_t * edge_rate < -0.02 {
            let t_to_zero = -edge_t / edge_rate;
            if t_to_zero > 0.03 && t_to_zero <= tune.pole_plant_lead_secs {
                trigger_side = Some(if edge_t > 0.0 { 0 } else { 1 });
            }
        }

        // 2. Fallback: explicit SimEvent::EdgeChange if prediction didn't already fire.
        if trigger_side.is_none() && self.cooldown <= 0.0 {
            for ev in &s.events {
                if let SimEvent::EdgeChange { right } = ev {
                    trigger_side = Some(if *right { 1 } else { 0 });
                }
            }
        }

        if let Some(side) = trigger_side {
            poles[side].plant = Plant::Reach(0.);
            self.cooldown = tune.poles.again;
        }
    }
}
