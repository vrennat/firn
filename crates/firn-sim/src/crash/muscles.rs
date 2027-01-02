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
#[derive(Clone, Copy, Debug)]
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
    /// Seconds spent gliding since the last roll or loss of contact.
    pub sliding: f64,
    /// Peak shin clearance above the hip this rest, up to one shin radius.
    pub raised: f64,
    /// On which side of the way ahead the face is while sliding out.
    side: f64,
    /// Strength left after the last blow, 0 to 1.
    pub tone: f64,
    /// Last way ahead over the snow, and the way up from it.
    pub way: DVec3,
    pub normal: DVec3,
    pub reflex: reflex::Reflex,
}

impl Mind {
    pub fn new(first: [DQuat; N]) -> Self {
        Self {
            first,
            tumble: 0.,
            sliding: 0.,
            raised: 0.,
            side: 0.,
            tone: 1.,
            way: DVec3::ZERO,
            normal: DVec3::Y,
            reflex: reflex::Reflex::default(),
        }
    }
}

impl Ragdoll {
    pub(super) fn whole(&self) -> Whole {
        // A matrix defaults to identity. The parallel-axis sum must start
        // at zero or the body has an extra kg m² about every axis.
        let mut w = Whole {
            mass: 0.,
            com: DVec3::ZERO,
            velocity: DVec3::ZERO,
            spin: DVec3::ZERO,
            inertia: DMat3::ZERO,
        };
        for i in self.order {
            if self.linked(i) {
                let b = &self.bodies[i];
                w.mass += b.mass;
                w.com += b.com() * b.mass;
                w.velocity += b.velocity * b.mass;
            }
        }
        w.com /= w.mass;
        w.velocity /= w.mass;
        let mut turning = DVec3::ZERO;
        for i in self.order {
            if self.linked(i) {
                let b = &self.bodies[i];
                let r = b.com() - w.com;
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
            if speed > self.tune.grip_speed {
                self.mind.sliding += h;
            }
            self.rested + h
        } else {
            self.mind.sliding = 0.;
            0.
        };
        let on = smoothstep(t.rolling[0], t.rolling[1], spin);
        self.mind.tumble += (on - self.mind.tumble) * fmin(h / t.notice, 1.);
        self.mind.tone += (1. - self.mind.tone) * fmin(h / t.recover, 1.);
        let down = self
            .last_contact
            .is_some_and(|at| self.elapsed - at <= 1.5 * h);

        let (up, face) = (self.trunk_up(), self.bodies[2].pose.forward());
        let control = self.balance(up, &w, h);
        let brace = control * (1. - smoothstep(t.brace[0], t.brace[1], self.elapsed));
        let slide = (1. - self.mind.tumble) * (1. - brace);
        let chest = self.bodies[2].pose.p;
        let snow = terrain.surface(chest.x, chest.z);
        let under = (snow.height - chest.y) * snow.normal().y + self.tune.radii[2];
        let sunk = smoothstep(0.06, 0.16, under);
        let mut joints = self.pose(n, up, face, speed, sunk).joints();
        // At first the legs hold on to the turn they were in, while the arms
        // already go out to meet the snow.
        for (i, q) in joints.iter_mut().enumerate().skip(1) {
            let hold = if (4..10).contains(&i) { 0. } else { brace };
            *q = q.slerp(self.mind.first[i], hold);
        }
        let height = (w.com.y - ground.height) * n.y;
        self.absorb(&mut joints, &w, brace);
        self.protect(&mut joints, &w, up, height, brace);
        let before = self.work;
        let on_back = smoothstep(0.45, 0.85, face.dot(n)) * smoothstep(0.60, 0.20, up.dot(n));
        // Nobody comes to rest standing on the shoulders.
        let upended = smoothstep(0.45, 0.80, -up.dot(n))
            * smoothstep(1.6, 0.2, self.speed)
            * smoothstep(0.06, 0.30, self.rested);
        self.pull(&joints, on_back, upended, h);
        if down {
            let left = (self.tune.motor_power * h - (self.work - before)).max(0.);
            self.turn(&w, up, face, slide * smoothstep(0., 2., speed), h, left);
            self.tip(&w, up, upended, h);
        }
    }

    pub(super) fn trunk_up(&self) -> DVec3 {
        let b = &self.bodies;
        (b[2].pose.p - b[0].pose.p).normalize_or(b[2].pose.up())
    }

    /// Where the limbs want to be.
    fn pose(&self, n: DVec3, up: DVec3, face: DVec3, speed: f64, sunk: f64) -> Stance {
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
        // Once both heels have released and the roll has settled,
        // the legs no longer need to hold a pair of edges. Let the
        // back meet the slope, with one knee still bent for the slide.
        if self.attached == [false; 2] {
            let glide =
                smoothstep(0.04, 0.22, self.rested) * smoothstep(6., 16., speed) * (1. - head);
            on_back.spine[0] = lerp(on_back.spine[0], -0.20 * (1. - sunk), glide);
            // In deep snow the chin stays in, so the head rides above it.
            on_back.neck[0] = lerp(on_back.neck[0], lerp(0.1, 0.45, sunk), glide);
            for (i, leg) in on_back.legs.iter_mut().enumerate() {
                let reach = if i == a { 1. } else { 0.35 };
                leg[0] = lerp(leg[0], 0.17, glide * reach);
                leg[3] = lerp(leg[3], 0.22, glide * reach);
            }
        }
        // A skier sliding feet first can lean back against the pack once
        // the roll settles. Keep more bend on the side bearing the weight
        // so the upper ski can come down without pushing off the lower one.
        if self.attached == [true; 2] {
            let slide = smoothstep(0.50, 0.85, self.rested)
                * smoothstep(4., 12., speed)
                * smoothstep(0.03, 0.56, -up.dot(self.mind.way));
            on_back.spine[0] -= 0.35 * slide;
            for (leg, side) in on_back.legs.iter_mut().zip(low) {
                let reach = slide * (1. - 0.75 * side);
                leg[0] -= 0.34 * reach;
                leg[3] -= 0.20 * reach;
            }
        }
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
    fn pull(&mut self, joints: &[DQuat; N], on_back: f64, upended: f64, h: f64) {
        let t = &self.tune;
        let tone = self.mind.tone;
        let rest = smoothstep(1.6, 0.2, self.speed)
            * smoothstep(0.06, 0.30, self.rested)
            * (1. - self.mind.tumble);
        // On the back, the sliding tuck can hold both feet in the air
        // indefinitely. Once the slide runs out, let gravity unfold the
        // legs against whatever purchase a ski still has. Keep more
        // support through the spine and the full guard at the neck.
        let settle = rest * on_back;
        // Leave a planted stance alone. Only a shin above the hip needs
        // to unfold. Remember that clearance until the slide resumes so
        // the tuck can't lift the boot again as soon as it drops.
        if settle == 0. {
            self.mind.raised = 0.;
        } else {
            for i in SHANK {
                let offset = self.bodies[i].pose.p - self.bodies[0].pose.p;
                let gap = offset.dot(self.mind.normal) - t.radii[0] - t.radii[i];
                self.mind.raised = fmax(self.mind.raised, smoothstep(0., t.radii[i], gap));
            }
        }
        let settle = fmax(settle * self.mind.raised, upended);
        // Scale damping with the square root of stiffness so relaxed
        // limbs can still swing down under their own weight.
        let soften = |k| (k, crate::math::sqrt(k));
        let arms = soften((1. - 0.96 * rest) * (1. - 0.75 * settle));
        // On a hip or the back, let the shoulder sink without the
        // forearm pulling the elbow to its extension stop. Face down
        // the snow already supports the forearm.
        let face = self.bodies[2].pose.forward().dot(self.mind.normal);
        let elbows = soften(fmax(arms.0, 0.32 * smoothstep(-0.1, 0.3, face)));
        let legs = soften(1. - 0.96 * settle);
        let spine = soften(1. - 0.70 * settle);
        let mut budget = t.motor_power * h;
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
            let target = j.limit.project(joints[i]);
            let off = self.axes(j.parent) * target * self.axes(i).conjugate();
            let [a, b] = self.bodies.get_disjoint_mut([j.parent, i]).unwrap();
            let off = if off.w < 0. { -off } else { off };
            let w = b.spin - a.spin;
            let inv = a.inertia.x.recip() + b.inertia.x.recip();
            let (stiffness, damping) = match i {
                1 | 2 => spine,
                5 | 8 => elbows,
                4 | 6 | 7 | 9 => arms,
                10..=13 => legs,
                _ => (1., 1.),
            };
            let (k, d) = (k * stiffness, d * damping);
            let (k, d) = (k * tone, d * (0.35 + 0.65 * tone));
            // Implicit, so that it settles instead of ringing.
            let torque = (off.xyz() * (2. * k) - w * (d + k * h)) / (1. + inv * h * (d + k * h));
            let mut impulse = torque.clamp_length_max(most * fmax(tone, 0.25)) * h;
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

    /// Standing on the shoulders, push off with the arms and go over the way the
    /// hips already lean, or else onto the back.
    fn tip(&mut self, w: &Whole, up: DVec3, will: f64, h: f64) {
        if will <= 0. {
            return;
        }
        let n = self.mind.normal;
        let back = -self.bodies[2].pose.forward();
        let lean = up.reject_from(n) + back.reject_from(n).normalize_or_zero() * 0.1;
        let axis = up.cross(lean.normalize_or_zero());
        let push = axis * (2.5 * self.tune.mind.turn[2] * will * self.mind.tone * h);
        let change = w.inertia.inverse() * push;
        self.work += change.dot(w.inertia * (w.spin + change * 0.5)).max(0.);
        for i in self.order {
            if self.linked(i) {
                let b = &mut self.bodies[i];
                b.velocity += change.cross(b.com() - w.com);
                b.spin += change;
            }
        }
    }

    /// Hands and hips on the snow bring the feet round to the front, and the
    /// body from its belly onto a hip.
    fn turn(&mut self, w: &Whole, up: DVec3, face: DVec3, will: f64, h: f64, budget: f64) {
        let n = self.mind.normal;
        let t = self.tune.mind;
        let across = self.mind.way.cross(n);
        if self.mind.side == 0. || self.mind.tumble > 0.6 {
            self.mind.side = if face.dot(across) < 0. { -1. } else { 1. };
        }
        let head = -self.mind.way * 0.96 + n * 0.28;
        // With a forearm under the chest there is purchase to turn
        // onto a hip. Don't drive the face straight back into the snow.
        let pressing = smoothstep(0.06, 0.40, self.rested);
        let roll = -n * (1. - 0.48 * pressing) + across * (self.mind.side * 0.86 * pressing);
        let hip = n * 0.85 + across * (0.53 * self.mind.side);
        let look = roll.lerp(hip, smoothstep(-0.66, -0.26, face.dot(n)));
        let pull = (up.cross(head) + face.cross(look) * 0.8) * t.turn[0] - w.spin * t.turn[1];
        let push = pull.clamp_length_max(t.turn[2]) * (will * self.mind.tone * h);
        let mut change = w.inertia.inverse() * push;
        let work = |delta: DVec3| delta.dot(w.inertia * (w.spin + delta * 0.5)).max(0.);
        let cost = work(change);
        if cost > budget {
            change *= budget / cost;
        }
        self.work += work(change);
        for i in self.order {
            if self.linked(i) {
                let b = &mut self.bodies[i];
                b.velocity += change.cross(b.com() - w.com);
                b.spin += change;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rigid_somersault_keeps_its_rate_with_or_without_skis() {
        let mut rag = Ragdoll::from_skier(&trial::cases()[0].start);
        let turn = DVec3::new(4.1, 1.3, -2.7);
        let drift = DVec3::new(2., -6., 18.);
        for b in &mut rag.bodies {
            b.velocity = drift + turn.cross(b.com());
            b.spin = turn;
        }
        for attached in [[true; 2], [false, true], [false; 2]] {
            rag.attached = attached;
            assert!(rag.whole().spin.distance(turn) < 1e-10);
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
            let pose = rag.pose(DVec3::Y, DVec3::X * side, DVec3::Z, 10., 0.);
            assert!(pose.arms[low][3] < pose.arms[1 - low][3]);
            assert!(pose.legs[low][3] < pose.legs[1 - low][3]);
        }
    }
}
