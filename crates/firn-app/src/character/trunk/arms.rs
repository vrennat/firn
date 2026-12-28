//! A hand can swing clear while its pole is still caught behind a tree.
use firn_sim::{
    math::{closest, smoothstep},
    terrain::Obstacle,
};
use glam::{DQuat, DVec3};

use super::{Trunk, snow::Snow};
use crate::character::{
    clear::{self, Thick},
    joints::socket,
    plant,
    skeleton::{RigidTransform, Skeleton},
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Arm {
    shoulder: DQuat,
    bend: f64,
    reach: Option<DVec3>,
    held: Option<DVec3>,
    grip: Option<DVec3>,
    swing: DVec3,
}

/// Swing a point on the arm clear of a plane. The reach and the elbow
/// bend stay fixed, including when both the glove and elbow touch.
fn outside(turn: &mut DQuat, to: DVec3, out: DVec3, distance: f64, weight: f64) {
    let line = *turn * to;
    let need = distance / line.length().max(1e-6);
    if need <= -1. {
        return;
    }
    let angle = line.angle_between(out) - need.min(1.).acos();
    if angle > 0. {
        let axis = line.cross(out).normalize_or_zero();
        *turn = DQuat::from_scaled_axis(axis * (angle * weight)) * *turn;
    }
}

impl Trunk {
    /// Swing the whole arm about the shoulder, keeping the bend in the elbow.
    pub fn sleeve(
        &mut self,
        side: usize,
        joint: RigidTransform,
        upper: DQuat,
        flex: f64,
        skeleton: &Skeleton,
        dt: f64,
    ) -> (DQuat, DQuat) {
        let hinge = DQuat::from_rotation_x(-flex);
        if self.tree.is_none() && !self.guiding {
            return (upper, hinge);
        }
        // The skier can slide out of reach mid-swing. Let the arm
        // finish the turn even after the last tree leaves the query.
        let shoulder = joint.p;
        let trees = self.nearby();
        let elbow = upper * DVec3::NEG_Y * skeleton.upper_arm_len;
        let wrist = elbow + upper * hinge * DVec3::NEG_Y * skeleton.forearm_len;
        let arm = &mut self.arms[side];
        let old = arm.reach.replace(shoulder + wrist);
        let velocity = old.map_or(DVec3::ZERO, |p| (shoulder + wrist - p) / dt);
        // With the shoulder at its stop a straight arm can carry the grip
        // through a tree. Fold the forearm before the knuckles reach it.
        let mut bend = 0_f64;
        for tree in trees.into_iter().flatten() {
            let root = (shoulder - tree.position).with_y(0.);
            let hand = root + wrist.with_y(0.);
            let closing = (-velocity.dot(hand.normalize_or_zero()) * 0.05).clamp(0., 0.16);
            let gap = hand.length() - tree.radius - closing;
            let room = root.length() - tree.radius;
            let held = root + arm.held.unwrap_or_default().with_y(0.) * wrist.length();
            let hand_dir = (root + (arm.shoulder * wrist).with_y(0.)).normalize_or_zero();
            let away = (arm.shoulder * (wrist - elbow)).cross(arm.shoulder * upper * DVec3::X);
            let near = (1. - smoothstep(0., 0.24, gap))
                * (1. - smoothstep(0.28, 0.38, held.length() - tree.radius))
                * (1. - smoothstep(0.75, 1.04, flex))
                * smoothstep(-0.25, 0., (arm.shoulder * wrist).y)
                * smoothstep(0., 0.075, away.dot(hand_dir));
            bend = bend.max(near * (1. - smoothstep(0.40, 0.66, room)) * (2.0 - flex).max(0.));
        }
        arm.bend += (bend - arm.bend).clamp(-7. * dt, 12. * dt);
        let hinge = DQuat::from_rotation_x(-(flex + arm.bend).min(skeleton.limits.elbow_flex.1));
        let wrist = elbow + upper * hinge * DVec3::NEG_Y * skeleton.forearm_len;
        let last = arm.shoulder;
        let mut turn = DQuat::IDENTITY.slerp(last, (-20. * dt).exp());

        // As the skier folds, the cuff or the back of the glove can meet
        // a ski. Rotate from the shoulder so the wrist stays on the arm.
        for base in self.bases.into_iter().flatten() {
            let ski = [base.from, base.to];
            let sleeve = [elbow, wrist].map(|to| shoulder + turn * to);
            let (t, u) = closest(sleeve, ski);
            let p = sleeve[0].lerp(sleeve[1], t);
            let d = p - ski[0].lerp(ski[1], u);
            let need = 0.135 - d.length();
            if need > 0. {
                let outward = (shoulder - ski[0]).reject_from(ski[1] - ski[0]);
                let away = (d + 0.037 * outward.normalize_or_zero()).normalize_or_zero();
                let axis = (p - shoulder).cross(away);
                let correction = axis * (need / (axis.length_squared() + 0.014));
                turn = DQuat::from_scaled_axis(correction.clamp_length_max(0.35)) * turn;
            }
        }

        // The hand target is above the snow before the ragdoll blends
        // in. Check the fitted sleeve too, with room for the knuckles.
        if self.snow.firm > 0. {
            let height = self.snow.height(shoulder);
            for (to, thick) in [(elbow, 0.082), (wrist, 0.11)] {
                outside(&mut turn, to, self.snow.up, thick - height, self.snow.firm);
            }
        }

        // Each point must lie outside the plane tangent to the bark,
        // with extra space for the glove and handle.
        for tree in trees.into_iter().flatten() {
            let delta = (shoulder - tree.position).with_y(0.);
            let Some(out) = delta.try_normalize() else {
                continue;
            };
            let lead = (-velocity.dot(out) * 0.05).clamp(0., 0.24);
            for (to, thick) in [(elbow, 0.115), (wrist, 0.19)] {
                let need = tree.radius + thick + lead - delta.length();
                outside(&mut turn, to, out, need, 1.);
            }
        }
        let turn = DQuat::from_scaled_axis(turn.to_scaled_axis().clamp_length_max(1.1));
        let change = (turn * last.conjugate())
            .to_scaled_axis()
            .clamp_length_max(12. * dt);
        arm.shoulder = (DQuat::from_scaled_axis(change) * last).normalize();
        // Limit the combined swing of the torso, shoulder and pole hand.
        if let Some(previous) = arm.held
            && self.guiding
        {
            let held = (arm.shoulder * wrist).normalize_or(DVec3::NEG_Y);
            let back = DQuat::from_rotation_arc(held, previous).to_scaled_axis();
            let excess = back - back.clamp_length_max(10. * dt);
            arm.shoulder = (DQuat::from_scaled_axis(excess) * arm.shoulder).normalize();
        }
        let limit = |q| joint.q * socket(joint.q.conjugate() * q, false, skeleton.limits);
        let mut actual = limit(arm.shoulder * upper);
        if self.guiding {
            // The shoulder stop and the wrist speed limit can undo part of
            // the turn. Check the fitted elbow and glove, then remember the
            // pose that made it to the screen for the next frame's swing.
            for tree in trees.into_iter().flatten() {
                let root = (shoulder - tree.position).with_y(0.);
                for (target, radius) in [(elbow, 0.14), (wrist, 0.21)] {
                    let link = actual * upper.conjugate() * target;
                    let delta = root + link.with_y(0.);
                    let travel = velocity.with_y(0.).clamp_length_max(8.);
                    let lead =
                        (-delta.dot(travel) / travel.length_squared().max(1e-6)).clamp(0., 0.025);
                    let delta = delta + travel * lead;
                    let need = tree.radius + radius - delta.length();
                    if need > 0. {
                        let out = delta.normalize_or(root.normalize_or_zero());
                        let mut shift = DQuat::IDENTITY;
                        outside(&mut shift, link, out, link.dot(out) + need, 1.);
                        let change = shift.to_scaled_axis().clamp_length_max(9. * dt);
                        actual = limit(DQuat::from_scaled_axis(change) * actual);
                    }
                }
            }
        }
        arm.shoulder = actual * upper.conjugate();
        arm.held = Some((arm.shoulder * wrist).normalize_or(DVec3::NEG_Y));
        (actual, hinge)
    }

    pub fn pole(
        &mut self,
        side: usize,
        mut pole: Pole,
        parts: &[Thick],
        out: DVec3,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) -> DVec3 {
        if !parts.is_empty() {
            pole.clear(parts, out, ground, dt);
        }
        if self.tree.is_none() && !self.guiding {
            return pole.dir;
        }
        let arm = &mut self.arms[side];
        let last = arm.grip.replace(pole.grip);
        let velocity = last.map_or(DVec3::ZERO, |p| (pole.grip - p).with_y(0.) / dt);
        let target = self.tree.map_or(pole.dir, |tree| {
            pole.beside(
                tree,
                self.neighbour,
                velocity * 0.054,
                0.14,
                ground,
                16. * dt,
            )
        });
        let Some(previous) = pole.previous else {
            return target;
        };
        let next = if self.guiding {
            let next = pole.follow(previous, arm.swing, target, parts, out, &self.snow, dt);
            // The grip can carry the shaft into a second tree even
            // while the basket is braking. Guard that shorter sweep.
            let next = self.tree.map_or(next, |tree| {
                let carried = Pole {
                    dir: next,
                    previous: Some(next),
                    ..pole
                };
                carried.beside(
                    tree,
                    self.neighbour,
                    velocity * 0.021,
                    0.084,
                    ground,
                    8. * dt,
                )
            });
            // With the shaft almost flat it is the rim of the basket
            // that touches first. The spike can still bite into powder.
            let up = self.snow.up;
            let cosine = next.dot(up).clamp(-1., 1.);
            let rim = crate::poles::BASKET * cosine + 0.052 * (1. - cosine * cosine).sqrt();
            let lift = rim.max(0.) / up.y.max(0.5);
            let gap = (lift - 0.012) * self.snow.firm - 0.045 * (1. - self.snow.firm);
            let floor = |x, z| ground(x, z) + gap;
            let planted = plant::clear_snow(pole.grip, next, up, pole.length, &floor);
            // A near-vertical pole can reach much farther sideways as the
            // grip comes down. Roll the basket along the snow around the tree.
            self.tree.map_or(planted, |tree| {
                let bottom = Pole {
                    dir: planted,
                    previous: Some(planted),
                    ..pole
                };
                bottom.beside(tree, self.neighbour, DVec3::ZERO, 0.071, &floor, 10. * dt)
            })
        } else {
            target
        };
        arm.swing = (next - previous) / dt;
        next
    }
}

/// The shaft after a swing or a plant, including the direction the player
/// saw in the last frame. Both clearance checks turn about the same grip.
#[derive(Clone, Copy)]
pub struct Pole {
    pub grip: DVec3,
    pub dir: DVec3,
    pub length: f64,
    pub previous: Option<DVec3>,
}

impl Pole {
    /// Turning uphill should not bury the basket any deeper.
    fn turn(&self, target: DVec3, ground: &dyn Fn(f64, f64) -> f64, limit: f64) -> DVec3 {
        let tip = self.grip + self.length * self.dir;
        let gap = (tip.y - ground(tip.x, tip.z)).min(0.);
        let target = plant::clear_snow(self.grip, target, DVec3::Y, self.length, &|x, z| {
            ground(x, z) + gap
        });
        self.previous
            .map_or(target, |old| plant::sweep(old, target, limit))
    }

    fn clear(&mut self, parts: &[Thick], out: DVec3, ground: &dyn Fn(f64, f64) -> f64, dt: f64) {
        let free = clear::pole(self.grip, self.dir, self.length, parts, out);
        let target = self
            .dir
            .lerp(free, 1. - (-36. * dt).exp())
            .normalize_or(self.dir);
        self.dir = self.turn(target, ground, 12. * dt);
    }

    /// A free target can still take the shaft through a knee on the way
    /// there. Keep the swing's momentum, checking the next actual position
    /// against the folded legs and both skis before the tree and snow stops.
    fn follow(
        &self,
        previous: DVec3,
        swing: DVec3,
        target: DVec3,
        parts: &[Thick],
        out: DVec3,
        snow: &Snow,
        dt: f64,
    ) -> DVec3 {
        let coast = previous + swing.reject_from(previous) * dt;
        let steer = |dir: DVec3, accel: f64| {
            (coast + (dir - coast).clamp_length_max(accel * dt * dt)).normalize_or(dir)
        };
        // Save part of the available wrist acceleration to turn around
        // a moving shin. A free swing needs less of it.
        let next = steer(target, 100.);
        let mut free = clear::pole(self.grip, next, self.length, parts, out);
        // When the shaft is nearly upright, a falling hand can bury the
        // tip in one frame. Start opening the angle over the local plane.
        let cosine = (-snow.height(self.grip) / self.length).clamp(-1., 0.);
        if free.dot(snow.up) < cosine {
            let along = free.reject_from(snow.up).normalize_or(out);
            free = (snow.up * cosine + along * (1. - cosine * cosine).sqrt()).normalize_or(free);
        }
        let away = plant::sweep(next, free, 5. * dt);
        plant::sweep(previous, steer(away, 195.), 11. * dt)
    }

    /// Aim for the tangent point on the trunk or, if only the basket can
    /// reach it, the rim. Include the next few centimetres of hand travel.
    fn beside(
        &self,
        mut tree: Obstacle,
        neighbour: Option<Obstacle>,
        travel: DVec3,
        room: f64,
        ground: &dyn Fn(f64, f64) -> f64,
        limit: f64,
    ) -> DVec3 {
        let way = self.dir.with_y(0.);
        if let Some(other) = neighbour {
            // The shaft can be closer to a different trunk than the grip.
            let distance = |o: Obstacle| {
                let to = (o.position - self.grip).with_y(0.);
                let along = (to.dot(way) / way.length_squared().max(1e-6)).clamp(0., self.length);
                (to - way * along).length() - o.radius
            };
            if distance(other) < distance(tree) {
                tree = other;
            }
        }
        let now = (tree.position - self.grip).with_y(0.);
        let old = self.previous.unwrap_or(self.dir);
        let sign = now.cross(old).y.atan2(now.dot(old)).signum();
        let lead = travel.clamp_length_max(0.5);
        let r = tree.radius + room;
        let reach = way.length() * self.length;
        let mut angle: f64 = 0.;
        for delta in [now, now - lead] {
            let distance = delta.length();
            if distance >= reach + r || delta.dot(way) <= 0. {
                continue;
            }
            let half = if reach * reach >= distance * distance - r * r {
                (r / distance).min(1.).asin()
            } else {
                ((distance * distance + reach * reach - r * r) / (2. * distance * reach))
                    .clamp(-1., 1.)
                    .acos()
            };
            let yaw = delta.cross(way).y.atan2(delta.dot(way));
            if yaw.abs() < half {
                angle = angle.max(half - sign * yaw);
            }
        }
        if angle <= 0. {
            return self.dir;
        }
        self.turn(
            DQuat::from_rotation_y(sign * angle) * self.dir,
            ground,
            limit,
        )
    }
}
