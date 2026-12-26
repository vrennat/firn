//! What the skier does while falling: throws the arms out to where they go
//! down, guards the head when tumbling, and turns the feet ahead to slide out on
//! hip and back. Joints pull toward a pose, and the limbs give way to the snow.
use super::*;
use crate::math::{fmax, fmin, lerp, smoothstep};
use crate::terrain::Terrain;
use glam::DMat3;

/// Angles of all joints, radians. Forward bends, limbs held away from the body
/// and turns to the outside are positive.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stance {
    /// Bent forward, to the left, and turned to the left, over its whole length.
    pub spine: [f64; 3],
    pub neck: [f64; 3],
    /// Shoulder forward, out and turned, and elbow.
    pub arms: [[f64; 4]; 2],
    /// Hip forward, out and turned, knee, and boot.
    pub legs: [[f64; 5]; 2],
}

impl Stance {
    fn each(&self, other: &Self, f: impl Fn(f64, f64) -> f64) -> Self {
        fn zip<const K: usize>(a: [f64; K], b: [f64; K], f: impl Fn(f64, f64) -> f64) -> [f64; K] {
            core::array::from_fn(|i| f(a[i], b[i]))
        }
        Self {
            spine: zip(self.spine, other.spine, &f),
            neck: zip(self.neck, other.neck, &f),
            arms: core::array::from_fn(|i| zip(self.arms[i], other.arms[i], &f)),
            legs: core::array::from_fn(|i| zip(self.legs[i], other.legs[i], &f)),
        }
    }

    pub fn mix(&self, other: &Self, t: f64) -> Self {
        self.each(other, |a, b| lerp(a, b, t))
    }

    /// How each body lies against the one it hangs on, by its own number.
    pub fn joints(&self) -> [DQuat; N] {
        let mut q = [DQuat::IDENTITY; N];
        let (x, y, z) = (
            DQuat::from_rotation_x,
            DQuat::from_rotation_y,
            DQuat::from_rotation_z,
        );
        let [bend, left, turn] = self.spine.map(|v| 0.5 * v);
        q[1] = x(bend) * z(-left) * y(turn);
        q[2] = q[1];
        let [bend, left, turn] = self.neck;
        q[3] = x(bend) * z(-left) * y(turn);
        for (i, side) in [1., -1.].into_iter().enumerate() {
            let [on, out, turn, elbow] = self.arms[i];
            q[4 + 3 * i] = x(-on) * z(side * out) * y(side * turn);
            q[5 + 3 * i] = x(-elbow);
            q[6 + 3 * i] = x(-0.1);
            let [on, out, turn, knee, boot] = self.legs[i];
            q[10 + 2 * i] = x(-on) * z(side * out) * y(side * turn);
            q[11 + 2 * i] = x(knee);
            q[SKI + i] = x(-boot);
        }
        q
    }
}

/// How the fall looks from outside.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Whole {
    pub mass: f64,
    pub com: DVec3,
    pub velocity: DVec3,
    /// Spin of the body as if it were one stiff piece, rad/s.
    pub spin: DVec3,
    pub inertia: DMat3,
}

/// What the skier makes of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mind {
    /// The joints when it began.
    first: [DQuat; N],
    /// Tumbling over and over 1, sliding 0.
    pub tumble: f64,
    /// On which side of the way ahead the face is while sliding out.
    side: f64,
    /// Strength left after the last blow, 0 to 1.
    pub tone: f64,
    /// Last way ahead over the snow, and the way up from it.
    pub way: DVec3,
    pub normal: DVec3,
}

impl Mind {
    pub fn new(first: [DQuat; N]) -> Self {
        Self {
            first,
            tumble: 0.,
            side: 0.,
            tone: 1.,
            way: DVec3::ZERO,
            normal: DVec3::Y,
        }
    }
}

impl Ragdoll {
    pub(super) fn whole(&self) -> Whole {
        let mut w = Whole::default();
        for i in self.order {
            if self.linked(i) {
                let b = &self.bodies[i];
                w.mass += b.mass;
                w.com += b.pose.p * b.mass;
                w.velocity += b.velocity * b.mass;
            }
        }
        w.com /= w.mass;
        w.velocity /= w.mass;
        let mut turning = DVec3::ZERO;
        for i in self.order {
            if self.linked(i) {
                let b = &self.bodies[i];
                let r = b.pose.p - w.com;
                turning += r.cross((b.velocity - w.velocity) * b.mass) + b.spin * b.inertia.x;
                w.inertia += DMat3::IDENTITY * (b.inertia.x + b.mass * r.length_squared())
                    - DMat3::from_cols(r * r.x, r * r.y, r * r.z) * b.mass;
            }
        }
        w.spin = w.inertia.inverse() * turning;
        w
    }

    /// Looks at the fall and acts on it for `h` seconds.
    pub(super) fn act(&mut self, terrain: &dyn Terrain, h: f64) {
        let t = self.tune.mind;
        let w = self.whole();
        let ground = terrain.surface(w.com.x, w.com.z);
        let n = ground.normal();
        self.mind.normal = n;
        let along = w.velocity - n * w.velocity.dot(n);
        let speed = along.length();
        if speed > 0.8 || self.mind.way == DVec3::ZERO {
            let down = n * n.y - DVec3::Y;
            self.mind.way = along.normalize_or(down.normalize_or(DVec3::Z));
        }
        self.speed = w.velocity.length();
        let spin = w.spin.length();
        self.rested = if self.grip > 0.5 && spin < 3. {
            self.rested + h
        } else {
            0.
        };
        let on = smoothstep(t.rolling[0], t.rolling[1], spin);
        self.mind.tumble += (on - self.mind.tumble) * fmin(h / t.notice, 1.);
        self.mind.tone += (1. - self.mind.tone) * fmin(h / t.recover, 1.);
        let down = self.last_contact.is_some_and(|at| self.elapsed - at < 0.1);

        let (up, face) = (self.trunk_up(), self.bodies[2].pose.forward());
        let brace = 1. - smoothstep(t.brace[0], t.brace[1], self.elapsed);
        let slide = (1. - self.mind.tumble) * (1. - brace);
        let mut joints = self.reflex(n, up, face, along, w.spin, brace);
        self.clear_targets(&mut joints);
        self.pull(&joints, h);
        if down {
            self.turn(&w, n, up, face, slide * smoothstep(0., 2., speed), h);
        }
    }

    /// Joint targets before clearing the space between limbs.
    fn reflex(
        &self,
        n: DVec3,
        up: DVec3,
        face: DVec3,
        along: DVec3,
        spin: DVec3,
        brace: f64,
    ) -> [DQuat; N] {
        let speed = along.length();
        // Fold at the waist on impact, then open again as the skier
        // recovers. The first blow may have come from a tree in midair.
        let mut target = self.pose(n, up, face, speed);
        let rolling = smoothstep(3., 6., spin.length()) * smoothstep(6., 14., speed);
        let guard = rolling * brace.max(1. - self.mind.tone);
        target.spine[0] = lerp(target.spine[0], 0.86, guard);
        target.neck[0] = lerp(target.neck[0], 0.58, guard);
        let mut joints = target.joints();
        // At first the legs hold on to the turn they were in, while the arms
        // already go out to meet the snow.
        for (i, q) in joints.iter_mut().enumerate().skip(1) {
            let hold = match i {
                1..=3 => brace * (1. - rolling),
                4..=9 => 0.,
                _ => brace,
            };
            *q = q.slerp(self.mind.first[i], hold);
        }
        // A ski trailing in the snow pulls the leg long. It can still
        // fold under a load from the front, or once the binding opens.
        for (i, linked) in self.attached.into_iter().enumerate() {
            if linked && rolling > 0. {
                let back = (self.bodies[0].pose.p - self.boot(i).p).dot(self.mind.way);
                let drag = smoothstep(0.08, 0.5, back) * rolling;
                let thigh = 10 + i * 2;
                joints[thigh] = joints[thigh].slerp(DQuat::from_rotation_x(-0.12), drag);
                joints[thigh + 1] = joints[thigh + 1].slerp(DQuat::from_rotation_x(0.30), drag);
            }
        }
        let lean = up - n * up.dot(n) + along * 0.02;
        for (arm, side) in [(4, 1.), (7, -1.)] {
            let chest = self.bodies[2].pose;
            // The near arm goes for the snow, the other one up for balance.
            let near = smoothstep(-0.25, 0.35, side * chest.left().dot(lean.normalize_or(n)));
            let out = chest.left() * (side * 0.8);
            let reach = (lean.normalize_or(n) - n * 0.6 + out * 0.5 + chest.forward() * 0.3) * near
                + (out + n * 0.7 + chest.forward() * 0.2) * (1. - near);
            // Aim ahead of the falling shoulder, including its velocity
            // about the hips. Translation alone misses a sideways roll.
            let ahead = lean + spin.cross(up) * 0.12;
            let low = smoothstep(-0.25, 0.35, side * chest.left().dot(ahead - n));
            let catch = (ahead.normalize_or(n) * 0.5 - n * 1.15 + out * 0.65) * low
                + (out * 0.45 + n * 0.25 + chest.forward() * 0.85) * (1. - low);
            let aim = chest.q.conjugate() * reach.lerp(catch, rolling).normalize_or(-chest.up());
            let q = DQuat::from_rotation_arc(-DVec3::Y, aim);
            let weight = brace.max(rolling * low);
            joints[arm] = joints[arm].slerp(q, weight);
            let elbow = DQuat::from_rotation_x(lerp(-0.45, lerp(-1.55, -0.28, low), rolling));
            joints[arm + 1] = joints[arm + 1].slerp(elbow, weight);
        }
        joints
    }

    pub(super) fn trunk_up(&self) -> DVec3 {
        let b = &self.bodies;
        (b[2].pose.p - b[0].pose.p).normalize_or(b[2].pose.up())
    }

    /// Where the limbs want to be.
    fn pose(&self, n: DVec3, up: DVec3, face: DVec3, speed: f64) -> Stance {
        // On the back 1, on the belly 0.
        let back = smoothstep(-0.35, 0.25, face.dot(n));
        // The side that lies on the snow stretches out, the other one bends.
        let left = self.bodies[2].pose.left().dot(n).clamp(-1., 1.);
        let low = [fmax(-left, 0.), fmax(left, 0.)];
        let mut on_back = Stance {
            spine: [0.55, 0.25 * left, 0.],
            neck: [0.45, 0., 0.],
            arms: low.map(|low| [0.5 - 0.2 * low, 1.05 - 0.2 * low, 0.2, 0.75 + 0.5 * low]),
            legs: low.map(|low| [0.95 - 0.25 * low, 0.20, 0.10, 0.95 - 0.35 * low, 0.26]),
        };
        // Head first he covers it.
        let head = smoothstep(0.1, 0.7, up.dot(self.mind.way)) * smoothstep(2., 6., speed);
        for arm in &mut on_back.arms {
            *arm = core::array::from_fn(|k| lerp(arm[k], [2.1, 0.5, 0., 1.7][k], head));
        }
        // The two sides never do quite the same.
        let (a, b) = if self.order[4] == 4 { (0, 1) } else { (1, 0) };
        let mut on_belly = Stance {
            spine: [-0.15, 0., 0.],
            neck: [-0.5, 0., 0.],
            arms: [[1.7, 0.75, 0.2, 1.2]; 2],
            legs: [[0.10, 0.25, 0.1, 0.65, 0.26]; 2],
        };
        on_belly.arms[b] = [1.9, 0.6, 0.2, 1.0];
        on_belly.legs[b] = [0.25, 0.22, 0.1, 0.45, 0.26];
        // Guard the head with the high arm. On the way over, let the low
        // forearm open to break the next contact and the trailing leg run
        // long until the hip catches up with it.
        let mut rolling = Stance {
            spine: [0.55, 0., 0.],
            neck: [0.55, 0., 0.],
            arms: [[1.2, 0.55, 0.1, 1.55]; 2],
            legs: [[1.05, 0.22, 0.05, 1.15, 0.26]; 2],
        };
        rolling.arms[b] = [0.8, 1.15, 0.1, 1.0];
        rolling.legs[a] = [0.75, 0.30, 0.05, 0.80, 0.26];
        for (i, side) in low.into_iter().enumerate() {
            let reaching =
                0.8 * smoothstep(2., 8., speed) * smoothstep(0.2, 0.85, self.mind.tumble);
            let catch = reaching * side * (1. - head);
            let arm = &mut rolling.arms[i];
            arm[1] = lerp(arm[1], 1.25, catch);
            arm[3] = lerp(arm[3], 0.48, catch);
            let shin = self.bodies[11 + 2 * i].pose.p;
            let behind = (self.bodies[0].pose.p - shin).dot(self.mind.way);
            let trail = smoothstep(0.1, 0.55, behind) * reaching;
            let leg = &mut rolling.legs[i];
            leg[0] = lerp(leg[0], 0.32, trail);
            leg[3] = lerp(leg[3], 0.42, trail);
        }
        on_belly.mix(&on_back, back).mix(&rolling, self.mind.tumble)
    }

    /// Pulls every joint toward its place, as far as the strength goes.
    fn pull(&mut self, joints: &[DQuat; N], h: f64) {
        let t = &self.tune;
        // Keep enough flexion to protect the head during a roll,
        // even before deliberate control has recovered.
        let tone = self.mind.tone.max(0.35 * self.mind.tumble);
        let mut budget = t.motor_power * h;
        let (pairs, count) = self.touching();
        for &i in &self.order[1..] {
            if !self.linked(i) {
                continue;
            }
            let j = self.joints[i - 1];
            let [k, d, most] = t.muscles[j.muscle];
            if k == 0. {
                continue;
            }
            // Boots are stiff whatever the skier does.
            let tone = if i >= SKI { 1. } else { tone };
            let (a, b) = (&self.bodies[j.parent], &self.bodies[i]);
            let target = joints[i];
            let off = a.pose.q * target * b.pose.q.conjugate();
            let off = if off.w < 0. { -off } else { off };
            let w = b.spin - a.spin;
            let inv = a.inertia.x.recip() + b.inertia.x.recip();
            let (k, d) = (k * tone, d * (0.35 + 0.65 * tone));
            // Implicit, so that it settles instead of ringing.
            // Keep viscous braking even when a contact blocks the drive.
            let drive = self.free_torque(i, off.xyz() * (2. * k), &pairs[..count]);
            let torque = (drive - w * (d + k * h)) / (1. + inv * h * (d + k * h));
            let mut impulse = torque.clamp_length_max(most * fmax(tone, 0.25)) * h;
            let cost = impulse.dot(w + impulse * (0.5 * inv));
            if cost > budget {
                impulse *= budget / cost;
            }
            let positive = impulse.dot(w + impulse * (0.5 * inv)).max(0.);
            budget = (budget - positive).max(0.);
            self.work += positive;
            let [a, b] = self.bodies.get_disjoint_mut([j.parent, i]).unwrap();
            a.spin -= impulse / a.inertia.x;
            b.spin += impulse / b.inertia.x;
        }
    }

    /// Hands and hips on the snow bring the feet round to the front, and the
    /// body from its belly onto a hip.
    fn turn(&mut self, w: &Whole, n: DVec3, up: DVec3, face: DVec3, will: f64, h: f64) {
        let t = self.tune.mind;
        let across = self.mind.way.cross(n);
        if self.mind.side == 0. || self.mind.tumble > 0.6 {
            self.mind.side = if face.dot(across) < 0. { -1. } else { 1. };
        }
        let head = -self.mind.way * 0.96 + n * 0.28;
        let look = if face.dot(n) < -0.45 {
            -n
        } else {
            n * 0.85 + across * (0.53 * self.mind.side)
        };
        let pull = (up.cross(head) + face.cross(look) * 0.8) * t.turn[0] - w.spin * t.turn[1];
        let push = pull.clamp_length_max(t.turn[2]) * (will * self.mind.tone * h);
        let change = w.inertia.inverse() * push;
        self.work += fmax(change.dot(w.inertia * (w.spin + change * 0.5)), 0.);
        for i in self.order {
            if self.linked(i) {
                let b = &mut self.bodies[i];
                b.velocity += change.cross(b.pose.p - w.com);
                b.spin += change;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upper_arm_guards_the_head_while_the_other_reaches_for_snow() {
        let mut rag = Ragdoll::from_skier(&trial::cases()[0].start);
        for (low, side) in [(0, 1.), (1, -1.)] {
            rag.bodies[2].pose.q = DQuat::from_rotation_z(-side * core::f64::consts::FRAC_PI_2);
            let goal = rag.reflex(
                DVec3::Y,
                DVec3::X * side,
                DVec3::Z,
                DVec3::Z * 20.,
                DVec3::Y * (side * 7.),
                1.,
            );
            let bend = |i: usize| goal[i].angle_between(DQuat::IDENTITY);
            assert!(bend(5 + 3 * low) < 0.5);
            assert!(bend(8 - 3 * low) > 1.3);
            assert!(bend(1) + bend(2) > 0.8);
        }
    }

    #[test]
    fn a_roll_opens_the_low_elbow_and_leaves_the_trailing_leg_long() {
        let mut rag = Ragdoll::from_skier(&trial::cases()[0].start);
        rag.mind.tumble = 1.;
        rag.mind.way = DVec3::Z;
        for (low, side) in [(0, 1.), (1, -1.)] {
            rag.bodies[2].pose.q = DQuat::from_rotation_z(-side * core::f64::consts::FRAC_PI_2);
            let hip = rag.bodies[0].pose.p;
            rag.bodies[11 + 2 * low].pose.p = hip - DVec3::Z * 0.6;
            rag.bodies[13 - 2 * low].pose.p = hip + DVec3::Z * 0.6;
            let pose = rag.pose(DVec3::Y, DVec3::X * side, DVec3::Z, 10.);
            assert!(pose.arms[low][3] < pose.arms[1 - low][3]);
            assert!(pose.legs[low][3] < pose.legs[1 - low][3]);
        }
    }
}
