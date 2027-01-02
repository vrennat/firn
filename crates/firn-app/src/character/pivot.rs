//! Spinning round and round on the snow.
//!
//! The eyes hold the way ahead through a half turn into or out of switch. Kept
//! up from one turn to the next that winds the neck to its stop and whips it
//! back every time, so in a longer spin the head goes round with the body.

use core::f64::consts::PI;
use firn_sim::math::smoothstep;
use glam::DVec3;

/// Slower than this is a turn or a slide, rad/s.
const SPINNING: f64 = 3.;
/// Turned by this much the eyes begin to let go of the way ahead, and have, rad.
const LETS_GO: [f64; 2] = [0.9 * PI, 1.5 * PI];
/// How far the eyes lead the chest round, rad.
const LEAD: f64 = 0.30;

#[derive(Clone, Copy, Debug, Default)]
pub struct Pivot {
    last: Option<DVec3>,
    turned: f64,
    share: f64,
}

impl Pivot {
    /// Goes on by a frame with the hips facing `forward`.
    pub fn step(&mut self, forward: DVec3, on_snow: bool, dt: f64) {
        let way = forward.with_y(0.).normalize_or_zero();
        let turn = (self.last).map_or(0., |last| last.cross(way).y.atan2(last.dot(way)));
        self.last = Some(way);
        let spins = on_snow && turn.abs() > SPINNING * dt && turn * self.turned >= 0.;
        self.turned = if spins {
            (self.turned + turn).clamp(-LETS_GO[1], LETS_GO[1])
        } else {
            self.turned * (-dt / 0.15).exp()
        };
        let to = smoothstep(LETS_GO[0], LETS_GO[1], self.turned.abs());
        self.share += (to - self.share) * (1. - (-dt / 0.12).exp());
    }

    /// How much the head goes with the body, 0 to 1.
    pub fn share(&self) -> f64 {
        self.share
    }

    /// How far the eyes are ahead of the chest, turned to the left, rad.
    pub fn lead(&self) -> f64 {
        LEAD.copysign(self.turned)
    }
}
