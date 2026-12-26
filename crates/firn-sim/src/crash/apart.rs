//! Keeps limbs, trunk and skis out of each other.
use super::*;
use crate::math::{closest, fmin};

/// Parts that can meet. Neighbours along a limb are kept apart by their joint.
const PAIRS: [(usize, usize); 58] = [
    // Legs.
    (10, 12),
    (11, 13),
    (10, 13),
    (12, 11),
    // Knees and shins against the trunk and the head.
    (10, 2),
    (12, 2),
    (11, 2),
    (13, 2),
    (11, 0),
    (13, 0),
    (11, 3),
    (13, 3),
    (10, 3),
    (12, 3),
    // Forearms and hands against the rest.
    (5, 0),
    (8, 0),
    (5, 1),
    (8, 1),
    (5, 2),
    (8, 2),
    (6, 0),
    (9, 0),
    (6, 1),
    (9, 1),
    (6, 2),
    (9, 2),
    (6, 3),
    (9, 3),
    (5, 3),
    (8, 3),
    (5, 8),
    (6, 9),
    (6, 10),
    (9, 12),
    (6, 12),
    (9, 10),
    (5, 10),
    (8, 12),
    (4, 0),
    (7, 0),
    // Skis against each other and everything but their own leg.
    (15, 16),
    (15, 13),
    (16, 11),
    (15, 12),
    (16, 10),
    (15, 10),
    (16, 12),
    (15, 0),
    (16, 0),
    (15, 2),
    (16, 2),
    (15, 3),
    (16, 3),
    (15, 14),
    (16, 14),
    (15, 5),
    (16, 8),
    (15, 1),
];

/// Overlaps from before open this fast, m/s.
const EASE: f64 = 0.8;

/// The axis of a part, a little shorter than the part. From left to right for
/// a mirrored fall, so that it comes out the same.
fn axis(pose: Pose, i: usize, mirrored: bool) -> [DVec3; 2] {
    if i >= SKI {
        let at = |z| pose.point(DVec3::new(0., 0.03, z));
        return [at(-0.84), at(0.80)];
    }
    let (a, z) = snow::segment(i);
    let (a, z) = if mirrored && a.x != 0. {
        (z, a)
    } else {
        (a, z)
    };
    [pose.point(a), pose.point(z)]
}

fn nearest(x: [DVec3; 2], y: [DVec3; 2]) -> [DVec3; 2] {
    let (s, t) = closest(x, y);
    [x[0].lerp(x[1], s), y[0].lerp(y[1], t)]
}

/// A pair close enough to look at in this step, and the room it must keep.
#[derive(Clone, Copy, Default)]
pub(super) struct Near {
    a: usize,
    b: usize,
    room: f64,
    way: DVec3,
    point: DVec3,
}

impl Ragdoll {
    /// Finds the pairs that could touch during the next step.
    pub(super) fn near(&self, h: f64) -> ([Near; PAIRS.len()], usize) {
        self.pairs(h, 0.06)
    }

    fn pairs(&self, h: f64, margin: f64) -> ([Near; PAIRS.len()], usize) {
        let mut list = [Near::default(); PAIRS.len()];
        let mut count = 0;
        let mirrored = self.order[4] != 4;
        for (a, b) in PAIRS {
            let (a, b) = (self.order[a], self.order[b]);
            if a >= SKI && b >= SKI && !(self.attached[0] || self.attached[1]) {
                continue;
            }
            let (one, two) = (&self.bodies[a], &self.bodies[b]);
            let size = |i: usize| if i >= SKI { 0.88 } else { 0.30 };
            let r = self.tune.width(a) + self.tune.width(b);
            let gap = one.pose.p.distance_squared(two.pose.p);
            let reach = size(a) + size(b) + 0.1;
            if gap > reach * reach {
                continue;
            }
            let (x, y) = (axis(one.pose, a, mirrored), axis(two.pose, b, mirrored));
            let [p, q] = nearest(x, y);
            let d = q - p;
            let gap = d.length();
            if gap > r + margin {
                continue;
            }
            // A brush on the way out needs no reaction. Blocking
            // the drive there can hold the other ski against the leg.
            if margin == 0. && d.dot(two.velocity_at(q) - one.velocity_at(p)) > 0. {
                continue;
            }
            list[count] = Near {
                a,
                b,
                room: fmin(r, gap + EASE * h),
                way: d,
                point: p,
            };
            count += 1;
        }
        (list, count)
    }

    pub(super) fn touching(&self) -> ([Near; PAIRS.len()], usize) {
        self.pairs(0., 0.)
    }

    /// At contact only the component pointing into the other part
    /// must go. The point's velocity along the normal for a joint
    /// rotation w is w dot (arm cross normal).
    pub(super) fn free_torque(&self, i: usize, mut torque: DVec3, touching: &[Near]) -> DVec3 {
        let joint = self.joints[i - 1];
        let parent = self.bodies[joint.parent].pose;
        let pivot = parent.point(joint.a);
        for pair in touching {
            let on_a = self.linked(pair.a) && limb(pair.a).contains(&i);
            let on_b = self.linked(pair.b) && limb(pair.b).contains(&i);
            if on_a == on_b {
                continue;
            }
            let away = if on_a { -pair.way } else { pair.way };
            // Both closest points lie on the same normal, so either
            // gives the same moment arm.
            let mut axis = (pair.point - pivot).cross(away);
            if matches!(joint.limit, rig::Limit::Hinge(_)) {
                let hinge = parent.left();
                axis = hinge * axis.dot(hinge);
            }
            let into = torque.dot(axis);
            if into < 0. {
                torque -= axis * (into / axis.length_squared().max(1e-16));
            }
        }
        torque
    }

    /// Pushes a pair apart that has come too close, position by position.
    pub(super) fn part(&mut self, near: &Near) {
        let mirrored = self.order[4] != 4;
        let [one, two] = self.bodies.get_disjoint_mut([near.a, near.b]).unwrap();
        let (x, y) = (
            axis(one.pose, near.a, mirrored),
            axis(two.pose, near.b, mirrored),
        );
        let [p, q] = nearest(x, y);
        let d = q - p;
        // Limbs that have crossed go back the way they came.
        let gap = if d.dot(near.way) < 0. {
            -d.length()
        } else {
            d.length()
        };
        if gap >= near.room {
            return;
        }
        let n = if gap < 0. { -d } else { d }.normalize_or(near.way.normalize_or(DVec3::Y));
        let (ra, rb) = ((p - one.pose.p).cross(n), (q - two.pose.p).cross(n));
        let (ia, ib) = (one.inertia.x.recip(), two.inertia.x.recip());
        let weight = one.mass.recip()
            + two.mass.recip()
            + ra.length_squared() * ia
            + rb.length_squared() * ib;
        let push = fmin(near.room - gap, 0.02) / weight;
        one.pose.p -= n * (push / one.mass);
        two.pose.p += n * (push / two.mass);
        one.pose.q = joints::rotate(one.pose.q, ra * (-push * ia));
        two.pose.q = joints::rotate(two.pose.q, rb * (push * ib));
    }
}

/// Joints that can move a contact point on a limb. The wrist and
/// binding keep their grip, so move them at the elbow or knee.
fn limb(i: usize) -> &'static [usize] {
    match i {
        4 => &[4],
        5 | 6 => &[5, 4],
        7 => &[7],
        8 | 9 => &[8, 7],
        10 => &[10],
        11 | 15 => &[11, 10],
        12 => &[12],
        13 | 16 => &[13, 12],
        _ => &[],
    }
}

impl Ragdoll {
    fn place_targets(&self, goal: &[DQuat; N]) -> [Pose; N] {
        let mut poses = [Pose::IDENTITY; N];
        poses[0] = self.bodies[0].pose;
        for &i in &self.order[1..] {
            let j = self.joints[i - 1];
            let parent = poses[j.parent];
            let q = parent.q * goal[i];
            poses[i] = Pose::new(parent.point(j.a) - q * j.b, q);
        }
        poses
    }

    /// Project in joint space before the muscles start spending work.
    /// Each correction follows the gradient of the capsule separation.
    /// A common ancestor moves both ends together and cannot open the gap.
    pub(super) fn clear_targets(&self, goal: &mut [DQuat; N]) {
        for (joint, q) in self.joints.iter().zip(&mut goal[1..]) {
            *q = joint.limit.project(*q);
        }
        let mirror = self.order[4] != 4;
        for _ in 0..3 {
            let poses = self.place_targets(goal);
            let axes: [[DVec3; 2]; N] = core::array::from_fn(|i| axis(poses[i], i, mirror));
            let mut change = [DVec3::ZERO; N];
            let mut clear = true;
            for (a, b) in PAIRS {
                let (a, b) = (self.order[a], self.order[b]);
                if !self.linked(a) || !self.linked(b) {
                    continue;
                }
                let width = self.tune.width(a) + self.tune.width(b);
                let [p, q] = nearest(axes[a], axes[b]);
                let d = p - q;
                if d.length_squared() >= width * width {
                    continue;
                }
                let n = d.normalize_or(poses[0].left() * if mirror { -1. } else { 1. });
                let mut gradients = [(0, DVec3::ZERO); 4];
                let mut count = 0;
                let mut norm = 0.;
                for (i, other, point, away) in [(a, b, p, n), (b, a, q, -n)] {
                    for &k in limb(i) {
                        if limb(other).contains(&k) {
                            continue;
                        }
                        let j = self.joints[k - 1];
                        let parent = poses[j.parent];
                        let arm = point - parent.point(j.a);
                        let mut gradient = parent.q.conjugate() * arm.cross(away);
                        if matches!(j.limit, rig::Limit::Hinge(_)) {
                            gradient = DVec3::X * gradient.x;
                        }
                        gradients[count] = (k, gradient);
                        norm += gradient.length_squared();
                        count += 1;
                    }
                }
                let step = (width - d.length()) / (norm + 0.0004);
                for &(i, gradient) in &gradients[..count] {
                    change[i] += gradient * step;
                }
                clear = false;
            }
            if clear {
                break;
            }
            for &i in &self.order[1..] {
                if change[i].length_squared() > 1e-12 {
                    let q = joints::rotate(goal[i], change[i].clamp_length_max(0.24));
                    goal[i] = self.joints[i - 1].limit.project(q);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_only_removes_the_closing_part_of_a_shoulder_torque() {
        let rag = Ragdoll::from_skier(&trial::cases()[0].start);
        let pivot = rag.bodies[2].pose.point(rag.joints[3].a);
        let pair = Near {
            a: 5,
            b: 2,
            point: pivot - DVec3::Y * 0.3,
            way: -DVec3::X * 0.1,
            room: 0.1,
        };
        let pull = |v| rag.free_torque(4, v, &[pair]);
        assert!(pull(DVec3::X - DVec3::Z).distance(DVec3::X) < 1e-9);
        assert_eq!(pull(DVec3::Z), DVec3::Z);
    }

    #[test]
    fn the_motor_clears_a_forearm_aimed_at_the_waist() {
        let rag = Ragdoll::from_skier(&trial::cases()[0].start);
        for (arm, sign) in [(4, 1.), (7, -1.)] {
            let mut target = [DQuat::IDENTITY; N];
            target[arm] = DQuat::from_rotation_z(-0.24 * sign);
            target[arm + 1] = DQuat::from_rotation_x(-0.1);
            let room = |goal: &[DQuat; N]| {
                let pose = rag.place_targets(goal);
                let [p, q] = nearest(axis(pose[arm + 1], arm + 1, false), axis(pose[0], 0, false));
                p.distance(q) - rag.tune.width(arm + 1) - rag.tune.width(0)
            };
            assert!(room(&target) < -0.04);
            rag.clear_targets(&mut target);
            assert!(room(&target) > -0.003, "gap {}", room(&target));
            for (j, q) in rag.joints.iter().zip(&target[1..]) {
                assert!(j.limit.project(*q).angle_between(*q) < 1e-6);
            }
        }
    }
}
