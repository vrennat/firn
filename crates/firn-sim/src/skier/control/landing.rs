//! Coming down from a flight: how well the skier is set for the snow, and how much of
//! the fall the hidden hand takes out before the skis touch. `lift` lets the legs take
//! the rest.

use glam::DVec3;

use super::Sense;
use crate::math::{fabs, smoothstep};
use crate::skier::Skier;
use crate::skier::flight::Flight;

pub(super) struct Landing {
    /// The skis point along the path and the body is over them, 0 to 1.
    pub ready: f64,
    /// Pull of the hidden hand against the fall, m/s².
    pub fall: DVec3,
}

impl Landing {
    pub fn step(flight: &mut Flight, s: &Skier, f: &Sense, dt: f64) -> Self {
        let ready = (1.0 - smoothstep(0.5, 0.9, fabs(f.skid)))
            * smoothstep(0.2, 0.6, s.upper.pose.up().dot(f.square));
        let fall = flight.cushion(&s.tune.flight, f.gap, s.velocity(), ready, dt);
        Self { ready, fall }
    }
}
