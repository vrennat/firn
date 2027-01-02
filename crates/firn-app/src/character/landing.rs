//! The knees give under a landing and come up again once, without a bounce.
//! After a big one the skier shakes it off.
use core::f64::consts::PI;

use firn_sim::math::smoothstep;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};

use super::{CharacterTuning, motion::Last, springs::DampedSpring1};
use crate::fall::normal;

/// All of it belongs to one run.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Landing {
    comp: DampedSpring1,
    /// The hips on their way down to it: nobody drops at once.
    dip: DampedSpring1,
    chest: DampedSpring1,
    pub shake: Shake,
}

/// Turn of the head and the hands, there and back a few times.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Shake {
    delay: f64,
    elapsed: f64,
    pub active: bool,
    size: f64,
}

/// The shake in one frame: head to the side and over, rad, and hands, m.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Shaken {
    pub yaw: f64,
    pub roll: f64,
    pub hands: f64,
}

impl Landing {
    /// `last` is the frame before `s`.
    pub fn step(
        &mut self,
        s: &Snapshot,
        last: &Last,
        tune: &CharacterTuning,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        let impact_speed = impact(s, last, ground);
        let (land, shake) = (tune.land, tune.shake);
        if impact_speed > land.from && s.mode != SkierMode::Crashed {
            let least = land.least[0] * smoothstep(land.from, land.least[1], impact_speed);
            let severity = ((impact_speed - land.hard[0]) / land.hard[1]).clamp(least, 1.0);
            let target_peak = tune.landing_compress_depth * severity;
            // Exact initial velocity for overdamped/critically damped impulse response
            // reaching `target_peak` once and recovering strictly monotonically with zero bounce.
            let w = tune.landing_omega.max(1.0);
            let z = tune.landing_zeta.max(1.02);
            let root = (z * z - 1.0).sqrt();
            let r1 = -w * (z - root);
            let r2 = -w * (z + root);
            let t_peak = (r2 / r1).ln() / (r1 - r2);
            let unit_peak = ((r1 * t_peak).exp() - (r2 * t_peak).exp()) / (r1 - r2);
            let needed_vel = if unit_peak > 1e-6 {
                target_peak / unit_peak
            } else {
                target_peak * w * core::f64::consts::E
            };
            self.comp.vel = self.comp.vel.max(needed_vel);

            // Big landings schedule a crisp, small shake-off once recovered.
            if impact_speed >= shake.from {
                self.shake.delay = shake.wait;
                self.shake.elapsed = 0.0;
                self.shake.active = false;
                self.shake.size =
                    ((impact_speed - shake.size[0]) / shake.size[1]).clamp(shake.size[2], 1.0);
            }
        }

        // Step overdamped landing absorber (zeta >= 1.02 => guaranteed single peak, zero oscillation).
        let w = tune.landing_omega.max(1.0);
        let z = tune.landing_zeta.max(1.02);
        self.comp.step(0.0, w, z, dt);
        self.comp.pos = self.comp.pos.max(0.0);
        self.dip.step(self.comp.pos, land.dip, 1.0, dt);

        // Torso/arms follow-through lags slightly behind pelvis compression, also overdamped.
        self.chest
            .step(self.comp.pos, w * land.chest[0], land.chest[1], dt);
        self.chest.pos = self.chest.pos.max(0.0);

        self.shake.step(s, shake.secs, dt);
        if s.mode != SkierMode::Crashed && s.events.contains(&SimEvent::BackUp) {
            (self.shake.delay, self.shake.size) = shake.risen.into();
        }
    }

    /// How far the hips are down, m.
    pub fn dip(&self) -> f64 {
        self.dip.pos
    }

    /// The same for the chest and the arms, which come a little later.
    pub fn chest(&self) -> f64 {
        self.chest.pos
    }
}

/// Speed into the snow in this frame, m/s.
fn impact(s: &Snapshot, last: &Last, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
    let landed = (s.events.iter())
        .filter_map(|e| match e {
            SimEvent::Landing { speed } => Some(*speed),
            _ => None,
        })
        .reduce(f64::max);
    landed.unwrap_or_else(|| {
        if last.mode == SkierMode::Airborne && s.mode == SkierMode::Skiing {
            // Only what goes into the snow. Down along a steep wall is no impact.
            -last.velocity.dot(normal(ground, s.com))
        } else {
            0.0
        }
    })
}

impl Shake {
    fn step(&mut self, s: &Snapshot, secs: f64, dt: f64) {
        if self.delay > 0.0 {
            self.delay = (self.delay - dt).max(0.0);
            if self.delay <= 0.0 && s.mode == SkierMode::Skiing {
                self.active = true;
                self.elapsed = 0.0;
            }
        } else if self.active {
            self.elapsed += dt;
            if self.elapsed >= secs || s.mode != SkierMode::Skiing {
                self.active = false;
                self.elapsed = 0.0;
            }
        }
    }

    pub fn now(&self, tune: &CharacterTuning) -> Shaken {
        if !self.active {
            return Shaken::default();
        }
        let u = (self.elapsed / tune.shake.secs).clamp(0.0, 1.0);
        let env = (PI * u).sin().powi(2) * self.size;
        let osc = (u * 2.0 * core::f64::consts::TAU).sin();
        Shaken {
            yaw: tune.shake.head[0] * env * osc,
            roll: tune.shake.head[1] * env * osc,
            hands: tune.shake.hands[0] * env * osc,
        }
    }
}
