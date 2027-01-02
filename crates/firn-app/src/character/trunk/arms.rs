//! A hand can swing clear while its pole is still caught behind a tree.
use firn_sim::{
    math::{closest, smoothstep},
    terrain::Obstacle,
};
use glam::{DQuat, DVec3};

use super::{Trunk, palm::pads, snow::Snow};
use crate::character::{
    clear::{self, Thick},
    joints::socket,
    people::head_and_hand_scale,
    plant,
    skeleton::{RigidTransform, Skeleton},
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Arm {
    shoulder: DQuat,
    bend: f64,
    rest: f64,
    reach: Option<DVec3>,
    held: Option<DVec3>,
    grip: Option<DVec3>,
    swing: DVec3,
}

impl Arm {
    fn off_skis(
        &self,
        bases: [Option<Thick>; 2],
        shoulder: DVec3,
        elbow: DVec3,
        wrist: DVec3,
        dt: f64,
    ) -> DQuat {
        let mut turn = DQuat::IDENTITY.slerp(self.shoulder, (-20. * dt).exp());

        // As the skier folds, the cuff or the back of the glove can meet
        // a ski. Rotate from the shoulder so the wrist stays on the arm.
        for base in bases.into_iter().flatten() {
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
        turn
    }

    fn follow(&mut self, turn: DQuat, dt: f64) {
        let last = self.shoulder;
        let turn = DQuat::from_scaled_axis(turn.to_scaled_axis().clamp_length_max(1.1));
        let change = (turn * last.conjugate())
            .to_scaled_axis()
            .clamp_length_max(12. * dt);
        self.shoulder = (DQuat::from_scaled_axis(change) * last).normalize();
    }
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

/// Angle about the snow normal to clear a sleeve. The closest point can
/// slide off the elbow on the first turn. Check again to avoid overshooting.
fn past_sleeve(axis: DVec3, sleeve: [DVec3; 2], thick: f64, pads: [(DVec3, f64); 3]) -> f64 {
    let mut angle = 0_f64;
    for _ in 0..2 {
        let swing = DQuat::from_axis_angle(axis, angle);
        let mut next = 0_f64;
        for (to, radius) in pads {
            let p = swing * to;
            let (_, t) = closest([p, p], sleeve);
            let out = p - sleeve[0].lerp(sleeve[1], t);
            let need = thick + radius - out.length();
            let lever = axis.cross(p).dot(out.normalize_or_zero());
            if lever > 0. {
                // Fade the correction where turning barely helps.
                next = next.max(angle + need * lever / (lever * lever + 0.0025));
            }
        }
        if next == 0. {
            return 0.;
        }
        angle = next.min(0.25);
    }
    angle
}

/// A skier without poles. The wrist angle is relative to the forearm,
/// including the physical bend of the wrist during a fall.
pub struct FreeArm {
    pub joint: RigidTransform,
    pub upper: DQuat,
    pub flex: f64,
    pub wrist: DQuat,
    pub elbow_room: f64,
    /// The forearm underneath the skier and how much weight it carries.
    pub brace: Option<([DVec3; 2], f64)>,
}

impl Trunk {
    /// Apply contact to the fitted arm. The target is sprung, so the hand
    /// can reach the snow before the target, even before a fall starts.
    pub fn free_arm(
        &mut self,
        side: usize,
        arm: FreeArm,
        skeleton: &Skeleton,
        slope: Option<(DVec3, DVec3, f64)>,
        dt: f64,
    ) -> (DQuat, DQuat) {
        let FreeArm {
            joint,
            upper,
            flex,
            wrist,
            elbow_room,
            brace,
        } = arm;
        if self.tree.is_some() || self.guiding {
            return self.sleeve(side, joint, upper, flex, skeleton, dt);
        }
        let hinge = DQuat::from_rotation_x(-flex);
        // While skiing use the snow already sampled for this hand.
        // Once down, use the same support plane as the rest of the body.
        let (up, height, firm) = match slope {
            Some((point, up, firm)) => (up, (joint.p - point).dot(up), firm),
            None => (self.snow.up, self.snow.height(joint.p), self.snow.firm),
        };
        let scale = skeleton.scale;
        let elbow = upper * DVec3::NEG_Y * skeleton.upper_arm_len;
        let lower = upper * hinge;
        let cuff = elbow + lower * DVec3::NEG_Y * skeleton.forearm_len;
        let arm = &mut self.arms[side];
        let hand_scale = f64::from(head_and_hand_scale(scale as f32));
        let mut turn = if slope.is_some() || firm == 0. {
            *arm = Arm::default();
            if firm == 0.
                || (height + cuff.dot(up) > 0.20 * hand_scale
                    && height + elbow.dot(up) > 0.11 * scale)
            {
                return (upper, hinge);
            }
            DQuat::IDENTITY
        } else {
            // A raised hand can stay overhead for an entire side slide.
            // Wait for the other sleeve to take weight, then let the free
            // arm settle from the shoulder without opening the elbow.
            let support = brace.map_or(0., |(sleeve, weight)| {
                let [a, b] = sleeve.map(|p| self.snow.height(p));
                smoothstep(0., 0.2, weight) * (1. - smoothstep(0.11, 0.23, a.min(b) / scale))
            });
            arm.rest += (support - arm.rest) * (1. - (-4. * dt).exp());
            let reach = cuff / scale;
            // Leave a hand close to shoulder level alone as it comes down.
            let high = (3.2 * (reach.dot(up) - 0.19)).clamp(0., 0.86);
            let raised = smoothstep(0., 0.4, (lower * DVec3::NEG_Y).dot(up));
            // The turn dies away if the arm points straight up and
            // there is no preferred direction in the plane of the snow.
            let axis = up.cross(reach);
            let settled = smoothstep(0.40, 0.90, arm.rest);
            let angle = firm * high * raised * settled.min(support);
            let drop = DQuat::from_scaled_axis(axis * (angle / axis.length().max(0.34)));
            // Remember the swing around an attached ski. Contact with the
            // snow below is immediate and need not be held for another frame.
            let away = arm.off_skis(self.bases, joint.p, drop * elbow, drop * cuff, dt);
            arm.follow(away, dt);
            arm.shoulder * drop
        };
        let mut support = |to, radius: f64| {
            outside(&mut turn, to, up, radius - height, firm);
        };
        // A thin sleeve lets the elbow settle lower. Extra loft above
        // the shell compresses under the weight of the arm.
        support(elbow, (0.082 + elbow_room.min(0.)) * scale);
        support(cuff, 0.055 * scale);
        // The low point moves across the fingers and thumb as the palm
        // turns. Keep the elbow and wrist angles as the shoulder yields.
        let palm = lower * wrist;
        let pads = pads(side, cuff, palm, hand_scale);
        for (to, radius) in pads {
            support(to, radius);
        }
        if let Some((sleeve, weight)) = brace {
            // Swing the thumb clear of the opposite elbow in the plane
            // of the snow. Each pad stays at its fitted height.
            let axis = if side == 0 { up } else { -up };
            let sleeve = sleeve.map(|p| p - joint.p);
            let thick = (0.078 * (1. + 0.17 * skeleton.girth) + elbow_room) * scale;
            let pads = pads.map(|(p, r)| (turn * p, r));
            let angle = past_sleeve(axis, sleeve, thick, pads);
            turn = DQuat::from_axis_angle(axis, angle * weight) * turn;
        }
        let shoulder = joint.q.conjugate() * turn * upper;
        (joint.q * socket(shoulder, false, skeleton.limits), hinge)
    }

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
        // On the open slope the back of the glove can hit the snow
        // before the hand in the simulation. Keep supporting the cuff.
        if self.tree.is_none() && !self.guiding && self.snow.firm == 0. {
            self.arms[side] = Arm::default();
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
        let mut turn = arm.off_skis(self.bases, shoulder, elbow, wrist, dt);

        // The hand target is above the snow before the ragdoll blends
        // in. Leave room below the wrist for the knuckles and grip.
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
            // Reserve room for the fingers to turn with the grip before
            // the shoulder reaches its stop on the far side of the gap.
            for (to, thick) in [(elbow, 0.115), (wrist, 0.25)] {
                let need = tree.radius + thick + lead - delta.length();
                outside(&mut turn, to, out, need, 1.);
            }
        }
        arm.follow(turn, dt);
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
                        // A fast recoil can use up the glove clearance before
                        // the next swing. Let the arm yield as that space closes.
                        let rate = 9. + 6. * smoothstep(0.04, 0.12, need);
                        let change = shift.to_scaled_axis().clamp_length_max(rate * dt);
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
        let free = self.tree.is_none() && !self.guiding;
        if free && pole.swings {
            return pole.loose(parts, out, &self.snow, ground, dt);
        }
        if !parts.is_empty() {
            pole.clear(parts, out, ground, dt);
        }
        if free {
            return pole.on_snow(pole.dir, &self.snow, ground);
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
            return pole.on_snow(target, &self.snow, ground);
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
            let rim = crate::poles::BASKET * cosine + pole.radius * (1. - cosine * cosine).sqrt();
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
            pole.on_snow(target, &self.snow, ground)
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
    pub radius: f64,
    pub previous: Option<DVec3>,
    /// It hangs from its strap in a fall, and nobody is getting up on it.
    pub swings: bool,
}

impl Pole {
    /// On the open slope the strap has already stopped the spike. When
    /// the shaft lies flat the rim can still be a full radius underground.
    /// Pivot at the hand so the basket rests on the snow at its own position.
    fn on_snow(&self, dir: DVec3, snow: &Snow, ground: &dyn Fn(f64, f64) -> f64) -> DVec3 {
        // Snow firmness is reset outside a fall. Leave deliberate plants
        // and a basket that sinks into soft powder to the existing swing.
        if snow.firm == 0. {
            return dir;
        }
        self.lay(dir, snow, ground)
    }

    /// The nearest way with the basket on the snow, and in powder a little in it.
    fn lay(&self, dir: DVec3, snow: &Snow, ground: &dyn Fn(f64, f64) -> f64) -> DVec3 {
        let reach = self.length - crate::poles::BASKET + 0.0035;
        let center = self.grip + dir * reach;
        // A roller can have different slopes under the hips and basket.
        if center.y - ground(center.x, center.z) > self.radius * 2. + crate::poles::BASKET {
            return dir;
        }
        let up = crate::fall::normal(ground, center);
        let cosine = dir.dot(up).clamp(-1., 1.);
        let rim = self.radius * (1. - cosine * cosine).sqrt();
        let gap = (rim - 0.004) * snow.firm - 0.045 * (1. - snow.firm);
        let floor = |x, z| ground(x, z) + gap / up.y.max(0.4);
        let supported = plant::clear_snow(self.grip, dir, up, reach, &floor);
        let tip = |x, z| ground(x, z) - 0.006 - 0.039 * (1. - snow.firm);
        plant::clear_snow(self.grip, supported, up, self.length, &tip)
    }

    /// A pole that swings from its strap in a fall. First where it can be, out of the
    /// body and on the snow, and then one turn towards that from where it was drawn.
    /// With a turn for each of them they would hold each other up inside a leg.
    fn loose(
        &self,
        parts: &[Thick],
        out: DVec3,
        snow: &Snow,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) -> DVec3 {
        let free = clear::pole(self.grip, self.dir, self.length, parts, out);
        let laid = self.lay(free, snow, ground);
        let tip = |dir: DVec3| self.grip + dir * self.length;
        let up = crate::fall::normal(ground, tip(laid));
        let round = clear::along_snow(self.grip, laid, self.length, parts, out, up);
        let target = self.lay(round, snow, ground);
        let Some(last) = self.previous else {
            return target;
        };
        // A basket that the falling hand has pushed under comes up faster, but not while
        // the glove is under as well: both are out of sight then.
        let under = |p: DVec3| ground(p.x, p.z) - p.y;
        let quick = under(tip(last)) > 0.05 && under(self.grip) < 0.;
        let limit = if quick { 24. } else { 12. };
        plant::sweep(last, target, limit * dt)
    }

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
        // A grip crossing from one folded knee to the other needs room
        // to start turning before the second contact. Let either pass
        // use just over half the swing, still capped from the last pose.
        let avoid = 6. * dt;
        let swing = 11. * dt;
        let away = plant::sweep(next, free, avoid);
        let carried = plant::sweep(previous, steer(away, 195.), swing);
        // Momentum can still carry the end of the shaft through the other
        // knee. Spend only the remaining turn about the grip, before the
        // basket meets the tree or the snow.
        let clear = clear::pole(self.grip, carried, self.length, parts, out);
        plant::sweep(previous, plant::sweep(carried, clear, avoid), swing)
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

#[test]
fn basket_rim_tracks_the_snow_during_an_open_slope_fall() {
    let mut trunk = Trunk::default();
    for grade in [0., 0.64, -0.35] {
        let up = DVec3::new(0., 1., grade).normalize();
        let ground = |_: f64, z: f64| -grade * z;
        trunk.snow.up = up;
        for radius in [0, 1, 2].map(crate::character::people::basket_radius) {
            let length = 1.2;
            let grip = up * 0.12;
            let dir = (DVec3::X * (1.0_f64 - 0.01).sqrt()) - up * 0.1;
            let pole = Pole {
                grip,
                length,
                dir,
                radius,
                previous: Some(dir),
                swings: false,
            };
            let mut clearance = |firm| {
                trunk.snow.firm = firm;
                let axis = trunk.pole(0, pole, &[], DVec3::X, &ground, 1. / 60.);
                assert!((axis.length() - 1.).abs() < 1e-8);
                let normal = axis.dot(up);
                let middle = grip + axis * (length - crate::poles::BASKET + 0.0035);
                middle.dot(up) - radius * (1. - normal * normal).sqrt()
            };
            let hard = clearance(1.);
            let powder = clearance(0.);
            assert!(
                (-0.009..0.006).contains(&hard),
                "grade {grade} rim {radius} gap {hard}"
            );
            assert!(powder < hard - 0.006);
        }
    }
}

#[test]
fn a_glove_can_support_the_handle_away_from_trees() {
    let mut trunk = Trunk::default();
    let skeleton = Skeleton::default();
    trunk.snow.up = DVec3::Y;
    let shoulder = RigidTransform::new(DVec3::Y * 0.21, DQuat::from_rotation_z(1.2));
    let mut wrist_height = |firm| {
        trunk.snow.firm = firm;
        let (upper, hinge) = trunk.sleeve(0, shoulder, shoulder.q, 0.12, &skeleton, 1. / 60.);
        let reach =
            DVec3::NEG_Y * skeleton.upper_arm_len + hinge * DVec3::NEG_Y * skeleton.forearm_len;
        (shoulder.p + upper * reach).y
    };
    assert!(wrist_height(0.) < 0.025);
    for _ in 0..6 {
        wrist_height(1.);
    }
    assert!(wrist_height(1.) > 0.095);
}

#[test]
fn a_free_sleeve_still_clears_an_attached_ski_on_the_open_slope() {
    let mut trunk = Trunk::default();
    trunk.snow.up = DVec3::Y;
    trunk.snow.firm = 1.;
    let ski = Thick {
        from: DVec3::new(-0.8, 0.35, 0.46),
        to: DVec3::new(0.8, 0.35, 0.46),
        thick: 0.096,
    };
    trunk.bases[0] = Some(ski);
    let skeleton = Skeleton::default();
    let joint = RigidTransform::new(DVec3::Y * 0.40, DQuat::IDENTITY);
    let arm = FreeArm {
        joint,
        upper: DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2),
        flex: 0.08,
        wrist: DQuat::IDENTITY,
        elbow_room: 0.,
        brace: None,
    };
    let (upper, hinge) = trunk.free_arm(0, arm, &skeleton, None, 1. / 60.);
    let elbow = joint.p + upper * DVec3::NEG_Y * skeleton.upper_arm_len;
    let wrist = elbow + upper * hinge * DVec3::NEG_Y * skeleton.forearm_len;
    let (t, u) = closest([elbow, wrist], [ski.from, ski.to]);
    let room = elbow.lerp(wrist, t).distance(ski.from.lerp(ski.to, u));
    assert!(room > 0.12, "sleeve to ski {room} m");
}

#[test]
fn a_short_skiers_fingers_reach_farther_than_the_scaled_arm() {
    use crate::character::look::Body;

    let mut trunk = Trunk::default();
    trunk.snow.up = DVec3::Y;
    trunk.snow.firm = 1.;
    let body = Body {
        height: 0,
        ..Body::default()
    };
    let skeleton = Skeleton::fitted([-0.88, 0.88], body);
    let joint = RigidTransform::new(DVec3::Y * 0.40, DQuat::IDENTITY);
    let wrist = DQuat::from_rotation_x(0.42);
    let arm = FreeArm {
        joint,
        upper: DQuat::from_rotation_x(-0.81),
        flex: 0.08,
        wrist,
        elbow_room: 0.,
        brace: None,
    };
    let (upper, hinge) = trunk.free_arm(1, arm, &skeleton, None, 1. / 60.);
    let elbow = joint.p + upper * DVec3::NEG_Y * skeleton.upper_arm_len;
    let lower = upper * hinge;
    let cuff = elbow + lower * DVec3::NEG_Y * skeleton.forearm_len;
    // The outside tip of a mitten on the shortest body.
    let tip = cuff + lower * wrist * DVec3::new(0.009, -0.149, -0.024);
    assert!((0.0..0.015).contains(&tip.y), "fingers {tip:?}");
}

#[test]
fn a_free_mitten_slides_beside_the_supporting_sleeve_without_lifting() {
    let hill = DQuat::from_rotation_z(0.32);
    let skeleton = Skeleton::default();
    let joint = RigidTransform::new(hill * DVec3::Y * 0.60, hill);
    let wrist = DQuat::from_rotation_x(0.50);
    for (side, sign) in [1., -1.].into_iter().enumerate() {
        let sleeve = [0.29, 0.57].map(|z| hill * DVec3::new(-0.025 * sign, 0.067, z));
        let fit = |weight| {
            let mut trunk = Trunk::default();
            trunk.snow.up = hill * DVec3::Y;
            trunk.snow.firm = 1.;
            let arm = FreeArm {
                joint,
                upper: hill * DQuat::from_rotation_x(-0.25),
                flex: 0.65,
                wrist,
                elbow_room: -0.013,
                brace: Some((sleeve, weight)),
            };
            let (upper, hinge) = trunk.free_arm(side, arm, &skeleton, None, 1. / 60.);
            let elbow = joint.p + upper * DVec3::NEG_Y * skeleton.upper_arm_len;
            let lower = upper * hinge;
            let cuff = elbow + lower * DVec3::NEG_Y * skeleton.forearm_len;
            let thumb = cuff + lower * wrist * DVec3::new(-0.014 * sign, -0.105, 0.079);
            let (_, along) = closest([thumb, thumb], sleeve);
            let gap = thumb.distance(sleeve[0].lerp(sleeve[1], along));
            assert!(hinge.angle_between(DQuat::from_rotation_x(-0.65)) < 1e-6);
            (gap, thumb.dot(trunk.snow.up), cuff)
        };
        let (before, height, start) = fit(0.);
        let (half, _, _) = fit(0.5);
        let (after, rested, end) = fit(1.);
        assert!(
            before < 0.04 && before < half && half < after,
            "thumb to sleeve axis {before} -> {half} -> {after} m"
        );
        assert!(after > 0.078, "thumb to sleeve axis {after} m");
        assert!((rested - height).abs() < 1e-6);
        assert!(end.distance(start) < 0.06);
    }
}

#[test]
fn a_resting_free_arm_keeps_its_bend_and_leaves_room_for_the_mitten() {
    let mut trunk = Trunk::default();
    trunk.snow.up = DVec3::Y;
    trunk.snow.firm = 1.;
    let skeleton = Skeleton::default();
    let joint = RigidTransform::new(
        DVec3::Y * 0.06,
        DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2),
    );
    for (side, sign) in [1., -1.].into_iter().enumerate() {
        for bend in [0.08, 0.42] {
            let wrist = DQuat::from_rotation_x(0.47);
            let arm = FreeArm {
                joint,
                upper: joint.q,
                flex: bend,
                wrist,
                elbow_room: -0.013,
                brace: None,
            };
            let (upper, hinge) = trunk.free_arm(side, arm, &skeleton, None, 1. / 60.);
            let elbow = joint.p + upper * DVec3::NEG_Y * skeleton.upper_arm_len;
            let lower = upper * hinge;
            let cuff = elbow + lower * DVec3::NEG_Y * skeleton.forearm_len;
            let tip = cuff + lower * wrist * DVec3::new(-sign * 0.008, -0.15, -0.035);
            assert!(hinge.angle_between(DQuat::from_rotation_x(-bend)) < 1e-6);
            assert!((0.068..0.078).contains(&elbow.y), "elbow {elbow:?}");
            assert!(tip.y >= 0., "fingers {tip:?}");
            if bend < 0.1 {
                assert!(tip.y < 0.02, "raised glove {tip:?}");
            } else {
                assert!(tip.y > 0.12, "pulled down off the forearm {tip:?}");
            }
        }
    }
}
