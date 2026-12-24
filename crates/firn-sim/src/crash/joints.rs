//! Small-step XPBD. Solve anchors in three dimensions at once, then
//! constrain the relative rotation. Reset multipliers each substep.
use super::{rig::Limit, *};
use crate::math::{atan2, sqrt};
use glam::DMat3;

fn shortest(q: DQuat) -> DQuat {
    if q.w < 0. { -q } else { q }
}

impl Limit {
    pub(super) fn project(self, rel: DQuat) -> DQuat {
        match self {
            Self::Hinge(max) => {
                let q = shortest(rel);
                let angle = 2. * atan2(q.x, q.w);
                DQuat::from_rotation_x(angle.clamp(max.min(0.), max.max(0.)))
            }
            Self::Ball {
                centre,
                angles: [s, t],
            } => {
                let q = shortest(centre.conjugate() * rel);
                let len = sqrt(q.y * q.y + q.w * q.w);
                let twist = if len > 1e-12 {
                    DQuat::from_xyzw(0., q.y / len, 0., q.w / len)
                } else {
                    DQuat::IDENTITY
                };
                let swing = q * twist.conjugate();
                let v = swing.xyz().length();
                let a = 2. * atan2(v, len);
                let b = 2. * atan2(twist.y, twist.w);
                if a <= s && b.abs() <= t {
                    return rel;
                }
                let swing = if a > s {
                    DQuat::from_axis_angle(swing.xyz() / v, s)
                } else {
                    swing
                };
                centre * swing * DQuat::from_rotation_y(b.clamp(-t, t))
            }
        }
    }
}

fn rotate(q: DQuat, v: DVec3) -> DQuat {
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
            let rel = self.bodies[j.parent].pose.q.conjugate() * self.bodies[i].pose.q;
            error = error.max(2. * (j.limit.project(rel) * rel.conjugate()).xyz().length());
        }
        error
    }

    pub(super) fn motors(&mut self, h: f64) {
        let t = &self.tune;
        let speed = self.bodies[0].velocity.length();
        let drive = if self.limp > 0. {
            0.
        } else {
            0.55 + 0.45 / (1. + speed * 0.12)
        };
        let mut budget = t.motor_power * h;
        for &i in &self.order[1..] {
            if !self.linked(i) {
                continue;
            }
            let j = self.joints[i - 1];
            let [a, b] = self.bodies.get_disjoint_mut([j.parent, i]).unwrap();
            let error = shortest(a.pose.q * j.target * b.pose.q.conjugate()).xyz() * 2.;
            let w = b.spin - a.spin;
            let inv = a.inertia.x.recip() + b.inertia.x.recip();
            let drag = t.motor_damping * (0.24 + drive) * j.strength;
            // Implicit dashpot cannot reverse relative spin even for the hands.
            let torque = (error * (t.motor_stiffness * drive * j.strength) - w * drag)
                / (1. + inv * drag * h);
            let mut impulse = torque.clamp_length_max(t.motor_torque * j.strength) * h;
            let cost = impulse.dot(w + impulse * (0.5 * inv));
            if cost > budget {
                impulse *= budget / cost;
            }
            let positive = impulse.dot(w + impulse * (0.5 * inv)).max(0.);
            budget = (budget - positive).max(0.);
            self.work += positive;
            a.spin -= impulse / a.inertia.x;
            b.spin += impulse / b.inertia.x;
        }
    }

    pub(super) fn solve(&mut self, h: f64) -> [DVec3; 2] {
        let mut torque = [DVec3::ZERO; 2];
        let mut lambda = [DVec3::ZERO; N];
        let alpha = self.tune.compliance / (h * h);
        let old = self.bodies.map(|b| b.pose);
        // Last tick's split floor corrections can leave anchors apart.
        // Solve only this step's motion. The final projection below closes
        // the old gaps without feeding them back as velocity.
        let mut gap = [DVec3::ZERO; N];
        for i in 1..N {
            let j = self.joints[i - 1];
            gap[i].y = old[i].point(j.b).y - old[j.parent].point(j.a).y;
        }
        for b in &mut self.bodies {
            b.pose.p += b.velocity * h;
            b.pose.q = rotate(b.pose.q, b.spin * h);
        }
        for pass in 0..self.tune.iterations {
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
                let desired = a.pose.q * j.limit.project(a.pose.q.conjugate() * b.pose.q);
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
            if !self.linked(i) {
                continue;
            }
            let mut b = self.bodies[i];
            b.velocity = (b.pose.p - old[i].p) / h;
            b.spin = shortest(b.pose.q * old[i].q.conjugate()).xyz() * (2. / h);
            if i != 0 {
                let j = self.joints[i - 1];
                let p = self.bodies[j.parent].pose;
                b.pose.q = (p.q * j.limit.project(p.q.conjugate() * b.pose.q)).normalize();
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

impl Ragdoll {
    /// Keep knees, boots and hands from passing straight through one another.
    /// A closing-speed constraint is dissipative even at the first overlap.
    pub(super) fn separate(&mut self, h: f64) {
        for (a, b, y) in [
            (10, 12, -0.16),
            (11, 13, -0.215),
            (6, 9, 0.),
            (6, 3, 0.),
            (9, 3, 0.),
            (5, 2, 0.),
            (8, 2, 0.),
        ] {
            let gap = self.tune.radii[a] + self.tune.radii[b];
            let [a, b] = self
                .bodies
                .get_disjoint_mut([self.order[a], self.order[b]])
                .unwrap();
            let x = a.pose.point(DVec3::Y * y);
            let z = b.pose.point(DVec3::Y * y);
            let n = (z - x).normalize_or_zero();
            let p = (x + z) * 0.5;
            let speed = (a.velocity_at(p) - b.velocity_at(p)).dot(n);
            if speed <= 0. || speed * h + gap < (z - x).length() {
                continue;
            }
            let ra = (p - a.pose.p).cross(n);
            let rb = (p - b.pose.p).cross(n);
            let j = speed
                / (a.mass.recip()
                    + b.mass.recip()
                    + ra.length_squared() / a.inertia.x
                    + rb.length_squared() / b.inertia.x);
            a.velocity -= n * (j / a.mass);
            b.velocity += n * (j / b.mass);
            a.spin -= ra * (j / a.inertia.x);
            b.spin += rb * (j / b.inertia.x);
        }
    }
}
