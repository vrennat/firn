//! How the skier gathers their feet and ducks a passing branch.
use firn_sim::{
    math::smoothstep,
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::DVec3;

use super::{
    skeleton::RigidTransform,
    springs::{DampedSpring1, DampedSpring3},
};

/// A sleeping ragdoll can have an ankle resting away from the target
/// of the first support solve. Carry that difference into the knee bend.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Gather {
    resting: Option<[DVec3; 2]>,
    offset: [DVec3; 2],
    hips: Option<DampedSpring3>,
}

impl Gather {
    pub fn ankles(&mut self, s: &Snapshot, feet: &mut [RigidTransform; 2]) {
        if s.mode != SkierMode::Crashed {
            *self = Self::default();
        } else if s.rise == 0. {
            self.resting = Some(feet.map(|b| b.p - s.pelvis.p));
        } else if s.rise < 0.25 {
            if let Some(before) = self.resting.take() {
                self.offset = std::array::from_fn(|i| {
                    let delta = before[i] - (feet[i].p - s.pelvis.p);
                    delta * smoothstep(0.04, 0.10, delta.length())
                });
            }
            let weight = 1. - smoothstep(0., 0.25, s.rise);
            for (i, boot) in feet.iter_mut().enumerate() {
                if s.skis[i].attached {
                    boot.p += self.offset[i] * weight;
                }
            }
        }
    }

    /// A sliding hip can still be sinking when the legs start pushing up.
    /// Carry its incoming velocity into the first bend, before fitting
    /// the knees. Leave the support under the boots where it is.
    pub fn hips(&mut self, s: &Snapshot, hip: &mut DVec3, dt: f64) {
        if s.mode != SkierMode::Crashed || s.rise >= 0.17 {
            self.hips = None;
            return;
        }
        let spring = self.hips.get_or_insert_with(|| DampedSpring3::new(*hip));
        if s.rise == 0. {
            spring.vel = (*hip - spring.pos) / dt;
            spring.pos = *hip;
            return;
        }
        spring.step(*hip, 60., 1., dt);
        // Absorb at most 18 mm. Ease into that limit so crossing it
        // at speed doesn't put a second jolt into the slide.
        let shift = spring.pos - *hip;
        let give = 0.018;
        let weight = 1. - smoothstep(0.05, 0.17, s.rise);
        *hip += shift * (weight * give / (give * give + shift.length_squared()).sqrt());
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Guard {
    shoulders: [DampedSpring1; 2],
    pressure: [f64; 2],
    until: [f64; 2],
}

impl Guard {
    pub fn step(&mut self, s: &Snapshot, dt: f64) {
        let mut hits = [0_f64; 2];
        if s.mode == SkierMode::Skiing {
            for event in &s.events {
                let (side, force) = match *event {
                    SimEvent::BranchBrush {
                        position,
                        intensity,
                        side,
                    } => {
                        // Low shrubs touching the skis use the same event.
                        let high = smoothstep(-0.35, 0.15, position.y - s.pelvis.p.y);
                        (side, high * intensity)
                    }
                    SimEvent::ObstacleHit {
                        position,
                        speed,
                        rock: false,
                    } => {
                        let from = (position - s.pelvis.p).with_y(0.).normalize_or_zero();
                        (
                            -from.dot(s.pelvis.left()),
                            0.65 * smoothstep(0.2, 1.5, speed),
                        )
                    }
                    _ => continue,
                };
                for (p, sign) in hits.iter_mut().zip([1., -1.]) {
                    *p = p.max(force * (0.5 - sign * side).clamp(0., 1.));
                }
            }
        }
        for (i, hit) in hits.into_iter().enumerate() {
            let before = self.pressure[i];
            // Reports from one branch arrive 85 ms apart. Hold it
            // aside between reports, letting each arm relax on its own.
            if hit > 0. {
                self.pressure[i] = hit;
                self.until[i] = s.time + 0.10;
            } else if s.time >= self.until[i] || s.mode != SkierMode::Skiing {
                self.pressure[i] = 0.;
            }
            // Contacts arrive as a batch for the elapsed frame. Put
            // the change halfway through it, not a whole frame early.
            let shoulder = &mut self.shoulders[i];
            for pressure in [before, self.pressure[i]] {
                let rate = if pressure > shoulder.pos { 40. } else { 16. };
                shoulder.step(pressure, rate, 1., 0.5 * dt);
            }
        }
    }

    /// Duck, pull the near shoulder back, lean away from the bough.
    pub fn chest(&self) -> DVec3 {
        let [l, r] = self.shoulders.map(|s| s.pos);
        DVec3::new(0.12 * l.max(r), 0.15 * (l - r), 0.16 * (l - r))
    }

    pub fn glove(&self, side: usize, sign: f64) -> DVec3 {
        let near = self.shoulders[side].pos;
        let far = self.shoulders[1 - side].pos;
        DVec3::new(
            sign * (0.062 * far - 0.135 * near),
            0.14 * near,
            -0.13 * near,
        )
    }
}
