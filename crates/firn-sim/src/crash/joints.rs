//! Small-step XPBD. Solve anchors in three dimensions at once, then
//! constrain the relative rotation. Reset multipliers each substep.
use super::{rig::Limit, *};
use crate::math::{atan2, sqrt};
use glam::DMat3;

fn shortest(q: DQuat) -> DQuat {
    if q.w < 0. { -q } else { q }
}

/// Swing, its rotation vector, and twist around the length of the limb.
pub(super) fn swing_twist(rel: DQuat) -> (DQuat, DVec3, f64) {
    let q = shortest(rel);
    let len = sqrt(q.y * q.y + q.w * q.w);
    let twist = if len > 1e-12 {
        DQuat::from_xyzw(0., q.y / len, 0., q.w / len)
    } else {
        DQuat::IDENTITY
    };
    let swing = q * twist.conjugate();
    let size = swing.xyz().length();
    let angle = 2. * atan2(size, len);
    let v = swing.xyz() * (angle / size.max(1e-12));
    (swing, v, 2. * atan2(twist.y, twist.w))
}

impl Limit {
    /// The nearest turn that the joint can do.
    pub(super) fn project(self, rel: DQuat) -> DQuat {
        match self {
            Self::Fixed => DQuat::IDENTITY,
            Self::Hinge([low, high]) => {
                let q = shortest(rel);
                DQuat::from_rotation_x((2. * atan2(q.x, q.w)).clamp(low, high))
            }
            Self::Ball {
                centre,
                pitch,
                roll,
                turn,
                axial,
            } => {
                let (swing, v, b) = swing_twist(centre.conjugate() * rel);
                // An ellipse with another radius in each quarter.
                let most = |v: f64, [low, high]: [f64; 2]| if v < 0. { -low } else { high };
                let (x, z) = (v.x / most(v.x, pitch), v.z / most(v.z, roll));
                let out = sqrt(x * x + z * z);
                let fitted = if out <= 1. && b.abs() <= turn {
                    rel
                } else {
                    let swing = if out > 1. {
                        DQuat::from_scaled_axis(v / out)
                    } else {
                        swing
                    };
                    centre * swing * DQuat::from_rotation_y(b.clamp(-turn, turn))
                };
                // The cone tilts forward at a hip or shoulder. Replacing
                // just the axial part preserves the direction of the limb
                // and therefore the position of the knee or elbow.
                if let Some(stop) = axial
                    && fitted.y.abs() > stop * fitted.w.abs()
                {
                    let q = shortest(fitted);
                    let untwist = DQuat::from_xyzw(0., -q.y, 0., q.w);
                    let end = DQuat::from_xyzw(0., stop.copysign(q.y), 0., 1.);
                    return (q * (untwist * end)).normalize();
                }
                fitted
            }
        }
    }
}

pub(super) fn rotate(q: DQuat, v: DVec3) -> DQuat {
    (DQuat::from_xyzw(0.5 * v.x, 0.5 * v.y, 0.5 * v.z, 1.) * q).normalize()
}

fn outer(r: DVec3) -> DMat3 {
    DMat3::from_cols(r * r.x, r * r.y, r * r.z)
}

impl Ragdoll {
    pub(super) fn linked(&self, i: usize) -> bool {
        i < SKI || self.attached[i - SKI]
    }

    /// Worst angle outside the configured joint envelope, radians.
    pub fn limit_error(&self) -> f64 {
        let mut error: f64 = 0.;
        for i in 1..N {
            if !self.linked(i) {
                continue;
            }
            let j = self.joints[i - 1];
            let rel = self.axes(j.parent).conjugate() * self.axes(i);
            error = error.max(2. * (j.limit.project(rel) * rel.conjugate()).xyz().length());
        }
        error
    }

    pub(super) fn solve(&mut self, h: f64) -> [DVec3; 2] {
        let mut torque = [DVec3::ZERO; 2];
        let mut lambda = [DVec3::ZERO; N];
        let alpha = self.tune.compliance / (h * h);
        let old = self.bodies.map(|b| b.pose);
        let neck = old[2].q.conjugate() * old[3].q;
        let project = |i: usize, limit: Limit, rel: DQuat| {
            // A direct hit can stop the head before the shoulders arrive.
            // Resist the excess turn in the joint solve so the chest takes
            // the opposite torque. The head and chest can each turn at
            // LIMB_SPIN against the body, even in a fast somersault.
            if i == 3 {
                let turn = shortest(rel * neck.conjugate()).xyz();
                let half = LIMB_SPIN * h;
                if turn.length_squared() > half * half {
                    return limit.project(rotate(neck, turn.normalize() * (2. * half)));
                }
            }
            limit.project(rel)
        };
        // Both the floor and the face of a rock can leave anchors apart.
        // Carry the split on all axes. Feeding the sideways displacement
        // back as velocity would deliver the same impact a second time.
        let mut gap = [DVec3::ZERO; N];
        for i in 1..N {
            let j = self.joints[i - 1];
            gap[i] = old[i].point(j.b) - old[j.parent].point(j.a);
        }
        for b in &mut self.bodies {
            b.pose.p += b.velocity * h;
            b.pose.q = rotate(b.pose.q, b.spin * h);
        }
        let (near, count) = self.near(h);
        for pass in 0..self.tune.iterations {
            for pair in &near[..count] {
                self.part(pair);
            }
            for k in 1..N {
                let i = self.order[if pass % 2 == 0 { N - k } else { k }];
                if !self.linked(i) {
                    continue;
                }
                let j = self.joints[i - 1];
                let [a, b] = self.bodies.get_disjoint_mut([j.parent, i]).unwrap();
                let (ia, ib) = (a.inertia.x.recip(), b.inertia.x.recip());
                let ra = a.pose.q * j.a;
                let rb = b.pose.q * j.b;
                let c = b.pose.p - a.pose.p + rb - ra - gap[i];
                let w = a.mass.recip()
                    + b.mass.recip()
                    + ia * ra.length_squared()
                    + ib * rb.length_squared();
                let effective = DMat3::IDENTITY * (w + alpha) - outer(ra) * ia - outer(rb) * ib;
                let delta = effective.inverse() * (c - alpha * lambda[i]);
                lambda[i] += delta;
                a.pose.p += delta / a.mass;
                b.pose.p -= delta / b.mass;
                a.pose.q = rotate(a.pose.q, ra.cross(delta) * ia);
                b.pose.q = rotate(b.pose.q, rb.cross(-delta) * ib);
                let desired = a.pose.q * project(i, j.limit, a.pose.q.conjugate() * b.pose.q);
                let correction = shortest(desired * b.pose.q.conjugate()).xyz() * (2. / (ia + ib));
                a.pose.q = rotate(a.pose.q, -correction * ia);
                b.pose.q = rotate(b.pose.q, correction * ib);
                if i >= SKI {
                    torque[i - SKI] += correction / (h * h);
                }
            }
        }
        // Project the small residual down the tree without turning that
        // geometric correction into velocity. Preserve the solved centroid.
        let mut offset = DVec3::ZERO;
        let mut mass = 0.;
        for &i in &self.order {
            let mut b = self.bodies[i];
            b.velocity = (b.pose.p - old[i].p) / h;
            b.spin = shortest(b.pose.q * old[i].q.conjugate()).xyz() * (2. / h);
            if !self.linked(i) {
                // A loose ski that is pushed off the body has to slow down
                // with it, or it goes on into the body at full speed.
                self.bodies[i] = b;
                continue;
            }
            if i != 0 {
                let j = self.joints[i - 1];
                let p = self.bodies[j.parent].pose;
                b.pose.q = (p.q * project(i, j.limit, p.q.conjugate() * b.pose.q)).normalize();
                let pos = p.point(j.a) - b.pose.q * j.b;
                offset += (b.pose.p - pos) * b.mass;
                b.pose.p = pos;
            }
            self.bodies[i] = b;
            mass += b.mass;
        }
        for i in 0..N {
            if self.linked(i) {
                self.bodies[i].pose.p += offset / mass;
            }
        }
        torque
    }
}
