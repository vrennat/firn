//! The simulation owns the crash and the place to stand. Make room on
//! the drawn skier for the long ends of the skis, the sleeves and poles.
use firn_sim::{
    crash::Ragdoll,
    math::{Pose, smoothstep},
    ski::{SkiPreset, SkiShape},
    skier::ANKLE,
    snapshot::{RagdollBone, SimEvent, SkierMode, Snapshot},
    terrain::{Obstacle, ObstacleKind, Terrain},
};
use glam::{DQuat, DVec3};

use super::{
    plant,
    skeleton::{RigidTransform, Skeleton},
    springs::DampedSpring3,
};

/// A hand and a pole can reach past the tips of the skis, m.
const REACH: f64 = 2.4;

/// Horizontal offset to the closest point, including both ends of the ski.
fn closest(shape: &SkiShape, base: DVec3, forward: DVec3) -> DVec3 {
    let way = forward.with_y(0.);
    let along = (-base.dot(way) / way.length_squared().max(1e-6)).clamp(shape.tail(), shape.tip());
    base.with_y(0.) + way * along
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Trunk {
    tree: Option<Obstacle>,
    neighbour: Option<Obstacle>,
    recoil: DampedSpring3,
    heels: [DampedSpring3; 2],
    planted: DampedSpring3,
    shoulders: [DQuat; 2],
    loose: [DampedSpring3; 2],
    guiding: bool,
    pub slide: DVec3,
}

impl Trunk {
    pub fn nearby(&self) -> [Option<Obstacle>; 2] {
        [self.tree, self.neighbour]
    }

    pub fn prepare(&mut self, s: &Snapshot, hill: &dyn Terrain, skis: SkiPreset, dt: f64) {
        let down = s.mode == SkierMode::Crashed;
        if !down {
            // A tail can still be behind the tree as steering resumes.
            // Keep only the trunks from this fall until both are clear.
            let Some(tree) = self.tree else {
                if self.guiding {
                    *self = Self::default();
                }
                return;
            };
            let near =
                |o: &Obstacle| (s.pelvis.p - o.position).with_y(0.).length() <= REACH + o.radius;
            self.neighbour = self.neighbour.filter(near);
            if !near(&tree) {
                self.tree = self.neighbour.take();
            }
            if s.mode != SkierMode::Skiing || self.tree.is_none() {
                *self = Self::default();
                return;
            }
        }
        if !down || s.events.contains(&SimEvent::BackUp) {
            // A second fall can start in the very frame of the handoff.
            // Carry only the pressure still visible at the planted skis.
            self.guiding = false;
            self.recoil = DampedSpring3::default();
            self.heels = [DampedSpring3::default(); 2];
            if !down {
                return;
            }
        }
        let shape = SkiShape::preset(skis);
        let (back, heels) = self.sweep(s, hill, &shape);
        // As the tips turn past the trunk the space they need can
        // disappear in one frame. Carry the hips through that turn.
        let rate = 24. - 16. * smoothstep(0.20, 0.42, s.rise);
        // Don't let a change of support between two trunks reverse
        // the entire recoil in one frame.
        let back = if self.neighbour.is_some() {
            self.recoil.pos + (back - self.recoil.pos).clamp_length_max(0.55)
        } else {
            back
        };
        self.recoil.step(back, rate, 1., dt);
        for (heel, want) in self.heels.iter_mut().zip(heels) {
            heel.step(want, rate, 1., dt);
        }
        self.guiding |= self.recoil.pos.length_squared() >= 1e-8;
        for (i, ski) in s.skis.iter().enumerate() {
            if !ski.attached {
                self.dropped(i, ski.pose, s.rise, &shape, hill, dt);
            }
        }
    }

    pub fn settle(
        &mut self,
        s: &Snapshot,
        boots: [RigidTransform; 2],
        skis: SkiPreset,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        self.slide = DVec3::ZERO;
        if self.tree.is_none() && !self.guiding {
            return;
        }
        let down = s.mode == SkierMode::Crashed;
        let rise = if down { s.rise } else { 1. };
        let recoil = self.recoil.pos * (1. - smoothstep(0.46, 1., rise));
        let edge = if let Some(tree) = self.tree {
            let shape = SkiShape::preset(skis);
            let up = smoothstep(0.42, 0.69, rise);
            let seated = smoothstep(0.48, 0.73, recoil.length());
            let mut push = self.edge(s, boots, &shape, tree, recoil, up);
            if let Some(other) = self.neighbour {
                let second = self.edge(s, boots, &shape, other, recoil, up);
                if second.length_squared() > push.length_squared() {
                    push = second;
                }
            }
            // Catch the edge on impact, before the hips finish recoiling.
            let catch = (0.10 + 0.24 * smoothstep(0.12, 0.46, recoil.length()))
                * (1. - smoothstep(0., 0.16, rise));
            push.clamp_length_max(catch)
                .lerp(push, seated + up * (1. - seated))
        } else {
            DVec3::ZERO
        };
        // Yield quickly to contact. Let go more slowly when the tail
        // finally slides off the bark and the skier is free to turn.
        let approach = edge.length() - self.planted.pos.length();
        let rate = if !down && approach < 0. {
            21.
        } else {
            42. + 44. * smoothstep(0.015, 0.10, approach)
        };
        let target = self.planted.pos + (edge - self.planted.pos).clamp_length_max(0.13);
        self.planted.step(target, rate, 1., dt);
        let push = recoil + self.planted.pos;
        if push.length_squared() < 1e-8 {
            return;
        }
        let hip = s.pelvis.p;
        let to = hip + push;
        let climb = ground(to.x, to.z) - ground(hip.x, hip.z);
        let span = push.length();
        self.slide = push.with_y(climb.clamp(-span, span));
    }

    /// During the tumble, reserve the arc the skis will sweep on the
    /// way up. Take some of the movement in each knee before sliding back.
    fn sweep(&mut self, s: &Snapshot, hill: &dyn Terrain, shape: &SkiShape) -> (DVec3, [DVec3; 2]) {
        let hip = s.pelvis.p;
        let at = if s.skis.iter().any(|ski| ski.attached) {
            hip.lerp((s.boots[0].p + s.boots[1].p) * 0.5, 0.45)
        } else {
            hip
        };
        let reach = shape.tip() + 0.36;
        let back = 0.77 + 0.09 * smoothstep(0., 0.14, s.rise);
        let mut recoil = DVec3::ZERO;
        let mut heels = [DVec3::ZERO; 2];
        let mut nearest = f64::INFINITY;
        let mut second = f64::INFINITY;
        self.tree = None;
        self.neighbour = None;
        hill.obstacles(at.x, at.z, REACH, &mut |tree| {
            if tree.kind != ObstacleKind::Tree
                || !tree.is_whole()
                || hip.y >= tree.position.y + tree.height
            {
                return;
            }
            let away = (at - tree.position).with_y(0.);
            let distance = away.length() - tree.radius;
            if distance < nearest {
                self.neighbour = self.tree;
                second = nearest;
                self.tree = Some(*tree);
                nearest = distance;
            } else if distance < second {
                self.neighbour = Some(*tree);
                second = distance;
            }
            if distance >= reach {
                return;
            }
            let out = away.normalize_or((hip - tree.position).with_y(0.).normalize_or_zero());
            let gap = |p: DVec3| (p - tree.position).dot(out) - tree.radius;
            let mut room = (0.66 - gap(hip)).min(back);
            for (i, (boot, ski)) in s.boots.iter().zip(&s.skis).enumerate() {
                room = room.max((0.29 - gap(boot.p)).min(back + 0.05));
                if !ski.attached {
                    continue;
                }
                let along = boot.forward().dot(out);
                let end = (shape.tip() * along).min(shape.tail() * along);
                let depth = -gap(boot.point(-ANKLE)) - end;
                // With the knee already folded, the rest of a long shovel
                // has to come clear with the hips. Distances are in metres.
                let folded = 1. - smoothstep(0.39, 0.60, boot.p.distance(hip));
                let extra = folded * (shape.tip() - 0.64);
                room = room.max((depth + 0.27).min(back + extra));
                let forward = (hip - boot.p).dot(out);
                let tuck = (depth - 0.45).min(forward + 0.04).min(0.33);
                if tuck > heels[i].length() {
                    heels[i] = out * tuck;
                }
            }
            let room = room.min(reach - distance);
            if room > recoil.length() {
                recoil = out * room;
            }
        });
        if let (Some(first), Some(other)) = (self.tree, self.neighbour) {
            recoil = self.between([first, other], at, recoil, s, shape, hill);
        }
        (recoil, heels)
    }

    /// A recoil that clears one trunk can put the skier through another.
    /// Reserve the room for the head, shoulders and knees on both sides.
    fn between(
        &self,
        trees: [Obstacle; 2],
        at: DVec3,
        recoil: DVec3,
        s: &Snapshot,
        shape: &SkiShape,
        hill: &dyn Terrain,
    ) -> DVec3 {
        let other = (at + recoil - trees[1].position).with_y(0.).length() - trees[1].radius;
        let weight = (1. - smoothstep(0.86, 1.5, other)) * (1. - smoothstep(0.30, 0.65, s.rise));
        if weight <= 0. {
            return recoil;
        }
        // Aim the turn where the skier will be in a fifth of a second,
        // allowing for a short slip downhill while still on the snow.
        let down = hill
            .surface(at.x, at.z)
            .normal()
            .with_y(0.)
            .normalize_or_zero();
        let slide = (s.velocity.with_y(0.) * 0.2 + down * 0.34).clamp_length_max(0.55);
        let support = at + self.recoil.pos * 0.25 + slide;
        let head = s.ragdoll[RagdollBone::Head as usize].p;
        let sides = trees.map(|tree| {
            let out = (support - tree.position).with_y(0.).normalize_or_zero();
            let room = |p: DVec3| (p - tree.position).dot(out) - tree.radius;
            let mut need = (0.42 - room(s.pelvis.p))
                .max(0.40 - room(s.upper.p))
                .max(0.33 - room(head));
            for (boot, ski) in s.boots.iter().zip(&s.skis) {
                // Leave some of the swing to the knee and the final edge
                // check. A free boot only needs room for the boot itself.
                let along = boot.forward().dot(out);
                let reach = if ski.attached {
                    -0.60 * (shape.tail() * along).min(shape.tip() * along)
                } else {
                    0.
                };
                need = need.max(0.23 + reach - room(boot.p));
            }
            (out, need)
        });
        // Project onto the two tangent planes in turn. A correction for
        // the second can consume some clearance on the first.
        let mut safe = recoil;
        for _ in 0..3 {
            for (out, need) in sides {
                safe += out * (need - safe.dot(out)).max(0.);
            }
        }
        recoil.lerp(safe.clamp_length_max(1.18), weight)
    }

    /// Once the feet are coming down, clear the actual span of the ski.
    /// Measure from its last shifted position so it stays on the same
    /// side of the trunk even when the simulated tail passes through it.
    fn edge(
        &self,
        s: &Snapshot,
        boots: [RigidTransform; 2],
        shape: &SkiShape,
        tree: Obstacle,
        recoil: DVec3,
        up: f64,
    ) -> DVec3 {
        let mut push = DVec3::ZERO;
        let mut check = |near: DVec3, out: DVec3| {
            let room = tree.radius + 0.13 - near.dot(out) + self.planted.pos.dot(out);
            if room > push.length() {
                push = out * room;
            }
        };
        // Until the binding is back in sight only the boot can ask
        // the body to move. A loose ski has its own path.
        let pair = [0, 1].map(|i| {
            let ski = &s.skis[i];
            let (base, forward) = if ski.attached {
                (boots[i].point(-ANKLE), boots[i].q * DVec3::Z)
            } else if s.rise >= Ragdoll::SKI_RETURN[1] {
                (ski.pose.p, ski.pose.forward())
            } else {
                return None;
            };
            Some((
                (base - tree.position).with_y(0.) + recoil + self.planted.pos,
                forward.with_y(0.),
            ))
        });
        let tumble = if s.mode == SkierMode::Crashed {
            1. - smoothstep(0., 0.17, s.rise)
        } else {
            0.
        };
        for (base, way) in pair.into_iter().flatten() {
            let near = closest(shape, base, way);
            // Through the tumble a tip can swing all the way across a
            // sapling between frames. Take the shove towards the boot,
            // then let the edge slide along the bark as it comes down.
            let rim = near.length() - tree.radius;
            let fold = (1. - smoothstep(0.10, 0.30, rim)) * tumble;
            let mut out = near.normalize_or_zero();
            if fold > 0. {
                out = out.lerp(base.normalize_or_zero(), fold).normalize_or_zero();
            }
            check(near, out);
        }
        // Check the space between the two tails as well. Pushing each
        // side in turn can leave the trunk wedged between parallel skis.
        if up > 0.
            && let [Some(left), Some(right)] = pair
            && left.1.dot(right.1) > 0.80
        {
            for end in [shape.tip(), shape.tail()] {
                let [a, b] = [left, right].map(|(base, way)| base + way * end);
                let axis = b - a;
                let along = (-a.dot(axis) / axis.length_squared().max(1e-6)).clamp(0., 1.);
                let near = a + axis * along;
                check(near, near.normalize_or_zero());
            }
        }
        push.clamp_length_max(0.36 + 0.17 * up)
    }

    /// The cuff can still be catching up when the hips stop moving.
    /// Keep its turn bounded until the skier is back on both feet.
    pub fn turn_rate(&self, rise: f64) -> Option<f64> {
        (self.guiding && rise > 0.).then(|| 6. + 9. * smoothstep(0.4, 0.7, rise))
    }

    /// Project the pull on the heel onto the knee hinge. A radian of
    /// flexion moves the ankle about 40 cm along this tangent.
    pub fn fold(&self, side: usize, lower: DQuat, rise: f64) -> f64 {
        let pull = self.heels[side].pos * (1. - smoothstep(0.30, 0.53, rise));
        (2.5 * pull.dot(lower * DVec3::NEG_Z)).max(0.)
    }

    /// Start a released ski at the binding, then let its own path take over.
    pub fn bound(&mut self, side: usize, offset: DVec3) {
        self.loose[side] = DampedSpring3::new(if self.tree.is_some() {
            offset
        } else {
            DVec3::ZERO
        });
    }

    /// A dropped ski can stop against the bark while the skier slides on.
    /// Keep its height over the snow as it slips around the trunk.
    pub fn loose(&self, side: usize, rise: f64) -> DVec3 {
        let [away, here] = Ragdoll::SKI_RETURN;
        self.loose[side].pos + self.slide * smoothstep(away, here, rise)
    }

    fn dropped(
        &mut self,
        side: usize,
        ski: Pose,
        rise: f64,
        shape: &SkiShape,
        hill: &dyn Terrain,
        dt: f64,
    ) {
        let shift = &mut self.loose[side];
        if rise >= Ragdoll::SKI_RETURN[0] {
            // The ski is out of sight. The return starts at the boot.
            *shift = DampedSpring3::default();
            return;
        }
        shift.step(DVec3::ZERO, 22., 1., dt);
        let at = ski.p + shift.pos;
        let mut slip = DVec3::ZERO;
        hill.obstacles(at.x, at.z, shape.tip() + 0.08, &mut |tree| {
            if tree.kind != ObstacleKind::Tree
                || !tree.is_whole()
                || at.y >= tree.position.y + tree.height
            {
                return;
            }
            let near = closest(shape, at - tree.position, ski.forward());
            let depth = tree.radius + 0.072 - near.length();
            if depth > slip.length() {
                let out = near.normalize_or((at - tree.position).with_y(0.).normalize_or_zero());
                slip = out * depth;
            }
        });
        if let Some(out) = slip.try_normalize() {
            let depth = slip.length();
            let slip = if rise > 0. {
                slip
            } else {
                slip.clamp_length_max(7. * dt)
            };
            let climb = hill.height(at.x + slip.x, at.z + slip.z) - hill.height(at.x, at.z);
            shift.pos += slip.with_y(climb.clamp(-depth, depth));
            shift.vel -= out * shift.vel.dot(out).min(0.);
        }
    }

    /// Swing the whole arm about the shoulder, keeping the bend in
    /// the elbow. Carry the previous turn through a head-on contact.
    pub fn sleeve(
        &mut self,
        side: usize,
        shoulder: DVec3,
        upper: DQuat,
        hinge: DQuat,
        skeleton: &Skeleton,
        dt: f64,
    ) -> Option<DQuat> {
        let first = self.tree?;
        let elbow = upper * DVec3::NEG_Y * skeleton.upper_arm_len;
        let wrist = elbow + upper * hinge * DVec3::NEG_Y * skeleton.forearm_len;
        let last = self.shoulders[side];
        let mut turn = DQuat::IDENTITY.slerp(last, (-20. * dt).exp());
        // Each point must lie outside the plane tangent to the bark,
        // with extra space for the glove and handle.
        for tree in std::iter::once(first).chain(self.neighbour) {
            let delta = (shoulder - tree.position).with_y(0.);
            let Some(out) = delta.try_normalize() else {
                continue;
            };
            for (to, thick) in [(elbow, 0.115), (wrist, 0.19)] {
                let line = turn * to;
                let need = (tree.radius + thick - delta.length()) / line.length().max(1e-6);
                if need <= -1. {
                    continue;
                }
                let swing = line.angle_between(out) - need.min(1.).acos();
                if swing > 0. {
                    turn =
                        DQuat::from_scaled_axis(line.cross(out).normalize_or_zero() * swing) * turn;
                }
            }
        }
        let turn = DQuat::from_scaled_axis(turn.to_scaled_axis().clamp_length_max(0.78));
        let change = (turn * last.conjugate())
            .to_scaled_axis()
            .clamp_length_max(8. * dt);
        self.shoulders[side] = (DQuat::from_scaled_axis(change) * last).normalize();
        (self.shoulders[side] != DQuat::IDENTITY).then_some(self.shoulders[side])
    }

    /// Sweep the basket around the trunk on the side it came from.
    pub fn pole(
        &self,
        grip: DVec3,
        last: Option<DVec3>,
        dir: DVec3,
        length: f64,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) -> DVec3 {
        let Some(mut tree) = self.tree else {
            return dir;
        };
        let way = dir.with_y(0.);
        if let Some(other) = self.neighbour {
            // The shaft can be closer to a different trunk than the grip.
            let distance = |o: Obstacle| {
                let to = (o.position - grip).with_y(0.);
                let along = (to.dot(way) / way.length_squared().max(1e-6)).clamp(0., length);
                (to - way * along).length() - o.radius
            };
            if distance(other) < distance(tree) {
                tree = other;
            }
        }
        let delta = (tree.position - grip).with_y(0.);
        let distance = delta.length();
        let r = tree.radius + 0.10;
        let reach = way.length() * length;
        if distance >= reach + r || delta.dot(way) <= 0. {
            return dir;
        }
        // In plan view either the shaft reaches the tangent point on
        // the trunk, or only the basket needs to swing around the rim.
        let half = if reach * reach >= distance * distance - r * r {
            (r / distance).min(1.).asin()
        } else {
            ((distance * distance + reach * reach - r * r) / (2. * distance * reach))
                .clamp(-1., 1.)
                .acos()
        };
        let angle = |v: DVec3| delta.cross(v).y.atan2(delta.dot(v));
        let yaw = angle(way);
        if yaw.abs() >= half {
            return dir;
        }
        let old = last.unwrap_or(dir);
        let target = DQuat::from_rotation_y(angle(old).signum() * half - yaw) * dir;
        // Turning uphill shouldn't bury the basket any deeper.
        let tip = grip + length * dir;
        let gap = tip.y - ground(tip.x, tip.z);
        let target = plant::clear_snow(grip, target, DVec3::Y, length, &|x, z| {
            ground(x, z) + gap.min(0.)
        });
        plant::sweep(old, target, 14. * dt)
    }
}
