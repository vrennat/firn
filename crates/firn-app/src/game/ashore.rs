//! The short fade between the water and the shore.
use super::GameSession;
use firn_sim::math::smoothstep;

/// How long the picture takes to clear again on the shore, s.
pub(super) const ASHORE: f64 = 0.5;

impl GameSession {
    /// How far the picture is covered while the skier is brought ashore, 0 to 1.
    pub(crate) fn water_fade(&self) -> f32 {
        let left = self.ride.sim().and_then(|s| s.ashore_in());
        let going = left.map_or(0., |left| smoothstep(0.3, 0., left));
        going.max(smoothstep(0., ASHORE, self.segment.ashore)) as f32
    }
}
