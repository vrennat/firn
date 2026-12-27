//! Contact poses. The simulation owns the hit, the fall and the place
//! to stand. Make room for the skier and the long ends of the skis.
use firn_sim::{
    math::smoothstep,
    ski::{SkiPreset, SkiShape},
    skier::ANKLE,
    snapshot::{SimEvent, SkierMode, Snapshot},
    terrain::{ObstacleKind, Terrain},
};
use glam::{DQuat, DVec3};

use super::{
    skeleton::RigidTransform,
    springs::{DampedSpring1, DampedSpring3},
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Trunk {
    recoil: DampedSpring3,
}

impl Trunk {
    /// An attached tip sweeps a much wider arc than a boot. Recoil a
    /// little on impact, push back farther as the knees fold, and settle
    /// into the simulated stance before the skier takes control again.
    pub fn clear(
        &mut self,
        s: &Snapshot,
        hill: &dyn Terrain,
        skis: SkiPreset,
        last: [Option<DQuat>; 2],
        dt: f64,
    ) -> Option<Snapshot> {
        if s.mode != SkierMode::Crashed || s.rise >= 0.9 || !s.skis.iter().any(|ski| ski.attached) {
            *self = Self::default();
            return None;
        }
        let shape = SkiShape::preset(skis);
        let hip = s.pelvis.p;
        // Centre the sweep between hips and ankles. The skier can be
        // lying across the fall line with a ski still pointing down it.
        let at = hip.lerp((s.boots[0].p + s.boots[1].p) * 0.5, 0.45);
        let reach = shape.tip() + 0.18;
        let mut near = DVec3::ZERO;
        hill.obstacles(at.x, at.z, reach, &mut |tree| {
            if tree.kind == ObstacleKind::Tree
                && tree.is_whole()
                && hip.y < tree.position.y + tree.height
            {
                let away = (at - tree.position).with_y(0.);
                let out = away.normalize_or_zero();
                // Leave a little room to pivot, but stop moving back
                // once both ends of each ski are past the trunk.
                let mut room: f64 = 0.;
                for (boot, ski) in s.boots.iter().zip(&s.skis) {
                    if ski.attached {
                        let center = boot.point(-ANKLE) - tree.position;
                        let along = boot.forward().dot(out);
                        let end = (shape.tip() * along).min(shape.tail() * along);
                        room = room.max(tree.radius + 0.25 - center.dot(out) - end);
                    }
                }
                let room = room.min(reach + tree.radius - away.length());
                if room > near.length() {
                    near = out * room;
                }
            }
        });
        let back = 0.28 + 0.32 * smoothstep(0., 0.14, s.rise);
        // As the tips turn past the trunk, the room they need can
        // disappear in one frame. Keep the hips moving through the turn.
        let rate = 24. - 16. * smoothstep(0.18, 0.42, s.rise);
        self.recoil.step(near.clamp_length_max(back), rate, 1., dt);
        let push = self.recoil.pos * (1. - smoothstep(0.34, 0.90, s.rise));
        if push.length_squared() < 1e-8 {
            return None;
        }
        let to = hip + push;
        let climb = hill.height(to.x, to.z) - hill.height(hip.x, hip.z);
        let span = push.length();
        let slide = push.with_y(climb.clamp(-span, span));
        let mut pose = s.clone();
        // Slide in one piece. Moving an ankle even a little farther
        // than the hip can flip a knee at full extension.
        pose.pelvis.p += slide;
        pose.upper.p += slide;
        pose.com += slide;
        for part in &mut pose.ragdoll {
            part.p += slide;
        }
        for (i, boot) in pose.boots.iter_mut().enumerate() {
            boot.p += slide;
            if s.skis[i].attached
                && s.rise > 0.
                && let Some(old) = last[i]
            {
                // Turn the cuffs slowly until the knees have made room
                // for the shovels, then let them catch up with the stance.
                let turn = (6. + 9. * smoothstep(0.4, 0.7, s.rise)) * dt;
                let angle = old.angle_between(boot.q);
                if angle > turn {
                    boot.q = old.slerp(boot.q, turn / angle);
                }
            }
        }
        Some(pose)
    }
}

/// A sleeping ragdoll can have an ankle resting away from the target
/// of the first support solve. Carry that difference into the knee bend.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Gather {
    resting: Option<[DVec3; 2]>,
    offset: [DVec3; 2],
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
