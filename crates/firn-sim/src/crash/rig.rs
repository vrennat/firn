use super::*;

use glam::DMat3;

pub(super) const HIP_TURN: f64 = 0.80;

#[derive(Debug, Clone, Copy)]
pub(super) enum Limit {
    Fixed,
    Hinge([f64; 2]),
    /// How far it goes from `centre`: back and forward, to the right and to the
    /// left, and turned to either side.
    Ball {
        centre: DQuat,
        pitch: [f64; 2],
        roll: [f64; 2],
        turn: f64,
        /// Tangent of half the maximum twist measured from the parent,
        /// independent of the flexed centre of the swing cone.
        axial: Option<f64>,
    },
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Joint {
    pub parent: usize,
    pub a: DVec3,
    pub b: DVec3,
    pub limit: Limit,
    /// Row of `CrashTuning::muscles`.
    pub muscle: usize,
}

fn ball(
    [middle, low, high, inside, outside, turn]: [f64; 6],
    side: f64,
    axial: Option<f64>,
) -> Limit {
    let roll = if side > 0. {
        [-inside, outside]
    } else {
        [-outside, inside]
    };
    Limit::Ball {
        centre: DQuat::from_rotation_x(middle),
        pitch: [low, high],
        roll,
        turn,
        axial: axial.map(|stop| crate::math::tan(0.5 * stop)),
    }
}

fn skeleton(t: &CrashTuning) -> [Joint; N - 1] {
    let y = DVec3::Y;
    let joint = |parent, a, b, limit, muscle| Joint {
        parent,
        a,
        b,
        limit,
        muscle,
    };
    let spine = ball(t.spine, 1., None);
    let mut j = [joint(0, y * 0.09, -y * 0.095, spine, 0); N - 1];
    j[1] = joint(1, y * 0.095, -y * 0.12, spine, 0);
    j[2] = joint(2, y * 0.14, -y * 0.11, ball(t.neck, 1., None), 1);
    j[13] = joint(2, -DVec3::Z * 0.19, DVec3::ZERO, Limit::Fixed, 8);
    for (i, side) in [1., -1.].into_iter().enumerate() {
        let arm = 4 + 3 * i;
        let leg = 10 + 2 * i;
        let shoulder = DVec3::new(side * 0.205, 0.095, 0.);
        let hip = crate::skier::HIP[i];
        j[arm - 1] = joint(
            2,
            shoulder,
            y * 0.155,
            ball(t.shoulder, side, Some(1.70)),
            2,
        );
        j[arm] = joint(arm, -y * 0.155, y * 0.135, Limit::Hinge(t.elbow), 3);
        j[arm + 1] = joint(arm + 1, -y * 0.135, y * 0.07, ball(t.wrist, side, None), 4);
        j[leg - 1] = joint(0, hip, y * 0.215, ball(t.hip, side, Some(HIP_TURN)), 5);
        j[leg] = joint(leg, -y * 0.215, y * 0.215, Limit::Hinge(t.knee), 6);
        j[SKI + i - 1] = joint(leg + 1, -y * 0.215, ANKLE, ball(t.boot, side, None), 7);
    }
    j
}

impl Ragdoll {
    pub fn with_tuning(s: &CrashStart, tune: CrashTuning) -> Self {
        let shape = crate::ski::SkiShape::preset(Default::default());
        Self::enter(s, tune, board::Board::new(&shape))
    }

    pub(crate) fn with_rail_seats(mut self, seats: bool) -> Self {
        self.rail_seats = seats;
        self
    }

    pub(crate) fn equipped(s: &CrashStart, shape: &crate::ski::SkiShape) -> Self {
        Self::enter(s, CrashTuning::default(), board::Board::new(shape))
    }

    fn enter(s: &CrashStart, mut tune: CrashTuning, board: board::Board) -> Self {
        // A legacy run can have a different equipped mass. Its torso carries
        // the difference. Leave the two legs, boots and skis alone.
        let total = s.upper.mass + s.pelvis.mass + s.feet[0].mass + s.feet[1].mass;
        let load =
            tune.masses[10..14].iter().sum::<f64>() + tune.masses[SKI] + tune.masses[SKI + 1];
        let torso = tune.masses[..10].iter().sum::<f64>() + tune.masses[14];
        if total > load && total != torso + load {
            let scale = (total - load) / torso;
            for i in (0..10).chain([14]) {
                tune.masses[i] *= scale;
            }
        }
        let mut rag = Self::fit(s, tune, Box::new(board));
        rag.transfer = Some(Box::new(transfer::Transfer::new(&mut rag, s)));
        rag
    }

    pub(super) fn fit(s: &CrashStart, tune: CrashTuning, board: Box<board::Board>) -> Self {
        let joints = skeleton(&tune);
        // Isotropic moments use the transverse radius of gyration. This keeps
        // internal impulse pairs angular-momentum neutral even at large spins.
        let ski = (board.ends().1.z - board.ends().0.z) * 0.5;
        let half = [
            0.16, 0.12, 0.18, 0.12, 0.155, 0.135, 0.07, 0.155, 0.135, 0.07, 0.215, 0.215, 0.215,
            0.215, 0.17, ski, ski,
        ];
        let mut bodies: [Body; N] = core::array::from_fn(|i| {
            let m = tune.masses[i];
            let r = tune.radii.get(i).copied().unwrap_or(0.05);
            Body {
                pose: s.pelvis.pose,
                velocity: DVec3::ZERO,
                spin: DVec3::ZERO,
                mass: m,
                inertia: DVec3::splat(m * (half[i] * half[i] / 3. + r * r * 0.4)),
                centre: DVec3::ZERO,
            }
        });
        bodies[1].pose.q = s.pelvis.pose.q.slerp(s.upper.pose.q, 0.5);
        for body in &mut bodies[2..] {
            body.pose.q = s.upper.pose.q;
        }
        for (i, side) in [1., -1.].into_iter().enumerate() {
            let arm = 4 + 3 * i;
            bodies[arm].pose.q *=
                DQuat::from_rotation_z(side * 0.52) * DQuat::from_rotation_x(-0.22);
            bodies[arm + 1].pose.q = bodies[arm].pose.q * DQuat::from_rotation_x(-0.98);
            bodies[arm + 2].pose.q = bodies[arm + 1].pose.q;
            let leg = 10 + 2 * i;
            let foot = s.feet[i].pose;
            let hip = s.pelvis.pose.point(joints[leg - 1].a);
            [bodies[leg].pose.q, bodies[leg + 1].pose.q] =
                rise::leg(hip, foot.point(ANKLE), foot.forward());
            bodies[SKI + i].pose = foot;
        }
        for i in 1..N {
            let j = joints[i - 1];
            if i < SKI || s.attached[i - SKI] {
                bodies[i].pose.p = bodies[j.parent].pose.point(j.a) - bodies[i].pose.q * j.b;
            }
        }
        // Reflect traversal too: a sequential solver otherwise always favours the left limb.
        let mut order = core::array::from_fn(|i| i);
        if s.pelvis.velocity.x < 0. || (s.pelvis.velocity.x == 0. && s.pelvis.spin.z < 0.) {
            for (a, b) in [(4, 7), (5, 8), (6, 9), (10, 12), (11, 13), (15, 16)] {
                order.swap(a, b);
            }
        }
        let mut rag = Self {
            bodies,
            transfer: None,
            board,
            joints,
            order,
            attached: s.attached,
            cuffs: [None; 2],
            tune,
            rail_seats: true,
            rng: Pcg32::new(s.seed, 10),
            profile: ContactProfile::default(),
            elapsed: 0.,
            quiet: 0.,
            last_contact: None,
            separating_until: 0.,
            speed: s.pelvis.velocity.length(),
            hip_velocity: s.pelvis.velocity,
            grip: 0.,
            worst: 0.,
            hits: 0,
            rested: 0.,
            asked: false,
            rise: None,
            mind: Mind::new([DQuat::IDENTITY; N]),
            blows: Default::default(),
            overload: [0.; 2],
            work: 0.,
            displaced: 0.,
            trace: Default::default(),
        };
        // Fit the limits before assigning momentum. Keep returning the skis
        // to their incoming angles so the knees and hips share the correction.
        // Otherwise a buried tip can lift the whole rig on the first tick.
        for _ in 0..6 {
            for b in &mut rag.bodies {
                b.spin = DVec3::ZERO;
                b.velocity = DVec3::ZERO;
            }
            for i in 0..2 {
                if rag.attached[i] {
                    let ankle = rag.bodies[SHANK[i]].pose.point(binding::ANKLE_ON_SHIN);
                    let q = s.feet[i].pose.q;
                    rag.bodies[SKI + i].pose = Pose::new(ankle - q * ANKLE, q);
                }
            }
            rag.solve(0.001);
        }
        let mut ordered = order.map(|i| rag.bodies[i]);
        match_momentum(
            &mut ordered,
            &[
                s.upper,
                s.pelvis,
                s.feet[order[15] - 15],
                s.feet[order[16] - 15],
            ],
        );
        rag.bodies = order.map(|i| ordered[i]);
        let mut first = [DQuat::IDENTITY; N];
        for i in 1..N {
            let parent = rag.bodies[joints[i - 1].parent].pose.q;
            first[i] = parent.conjugate() * rag.bodies[i].pose.q;
        }
        rag.mind = Mind::new(first);
        rag
    }
}

fn totals(bodies: &[Body]) -> (f64, DVec3, DVec3, DVec3) {
    let (mut mass, mut centre, mut linear, mut angular) =
        (0., DVec3::ZERO, DVec3::ZERO, DVec3::ZERO);
    for b in bodies {
        mass += b.mass;
        centre += b.com() * b.mass;
        linear += b.velocity * b.mass;
        let q = b.pose.q;
        angular += b.com().cross(b.velocity * b.mass) + q * (b.inertia * (q.conjugate() * b.spin));
    }
    (mass, centre / mass, linear, angular)
}

// Match the centroid before solving for the least-energy rigid velocity
// correction. Otherwise a small change of shape at speed creates a large spin.
fn match_momentum(bodies: &mut [Body], input: &[Body]) {
    let (_, centre, p, l) = totals(input);
    let (_, old, _, _) = totals(bodies);
    for (i, b) in bodies.iter_mut().enumerate() {
        b.pose.p += centre - old;
        let source = match i {
            0 => input[1],
            10 | 11 | 15 => input[2],
            12 | 13 | 16 => input[3],
            _ => input[0],
        };
        b.spin = source.spin;
        b.velocity = source.velocity_at(b.pose.p);
        if (10..14).contains(&i) {
            // A tip can be stopped while the hip still travels at full
            // speed. The thigh moves with the hip more than the shank.
            let hip = if i % 2 == 0 { 0.75 } else { 0.25 };
            b.velocity = b.velocity.lerp(input[1].velocity_at(b.pose.p), hip);
            b.spin = b.spin.lerp(input[1].spin, hip);
        }
    }
    // Preserve the velocity and spin at both contact patches. Correct the
    // linked flesh about its own centroid, or a change of shape kicks a ski
    // sideways before it even meets the snow.
    let (mass, body_centre, _, _) = totals(&bodies[..SKI]);
    let dv = (p - totals(bodies).2) / mass;
    let mut inertia = DMat3::ZERO;
    for b in &mut bodies[..SKI] {
        b.velocity += dv;
        let r = b.pose.p - body_centre;
        inertia += DMat3::IDENTITY * (b.inertia.x + b.mass * r.length_squared())
            - DMat3::from_cols(r * r.x, r * r.y, r * r.z) * b.mass;
    }
    let inverse = inertia.inverse();
    let w = inverse * (l - totals(bodies).3);
    for b in &mut bodies[..SKI] {
        b.velocity += w.cross(b.pose.p - body_centre);
        b.spin += w;
    }
    let kinetic = |parts: &[Body]| parts.iter().map(Body::kinetic).sum::<f64>();
    let excess = kinetic(bodies) - kinetic(input);
    if excess > 1e-8 {
        trim_motion(&mut bodies[..SKI], body_centre, inverse, excess);
    }
}

/// Redistributing the mass carried at the boots can reduce the inertia
/// about the hips. Keep the least energy motion for the required momenta
/// and spend only the remainder on motion relative to that rigid turn.
/// These relative velocities sum to zero linear and angular momentum.
fn trim_motion(parts: &mut [Body], centre: DVec3, inverse: DMat3, excess: f64) {
    let (mass, _, p, _) = totals(parts);
    let velocity = p / mass;
    let mut turning = DVec3::ZERO;
    for b in parts.iter() {
        let r = b.com() - centre;
        turning += r.cross((b.velocity - velocity) * b.mass) + b.spin * b.inertia.x;
    }
    let spin = inverse * turning;
    let rigid = |b: &Body| velocity + spin.cross(b.com() - centre);
    let mut relative = 0.;
    for b in parts.iter() {
        relative += b.mass * b.velocity.distance_squared(rigid(b))
            + b.inertia.x * b.spin.distance_squared(spin);
    }
    let keep = crate::math::sqrt((1. - 2. * excess / relative.max(1e-12)).max(0.));
    for b in parts {
        b.velocity = rigid(b).lerp(b.velocity, keep);
        b.spin = spin.lerp(b.spin, keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_hip_or_shoulder_cannot_borrow_twist_from_flexion() {
        let tune = CrashTuning::default();
        let joints = skeleton(&tune);
        for (index, side) in [(0, 1.), (1, -1.)] {
            for (i, angles, stop) in [
                (10 + 2 * index, tune.hip, 0.80),
                (4 + 3 * index, tune.shoulder, 1.70),
            ] {
                let [centre, low, high, _, out, turn] = angles;
                let limit = joints[i - 1].limit;
                for pitch in [low, 0., high] {
                    for twist in [-turn, turn] {
                        let q = DQuat::from_rotation_x(centre)
                            * DQuat::from_scaled_axis(DVec3::new(pitch, 0., out * side))
                            * DQuat::from_rotation_y(twist);
                        for rel in [q, -q] {
                            let fitted = limit.project(rel);
                            let (_, _, rotation) = joints::swing_twist(fitted);
                            assert!(rotation.abs() <= stop + 1e-10, "body {i}, {rotation}");
                            assert!(fitted.dot(limit.project(fitted)).abs() > 1. - 1e-10);
                            assert!(fitted.dot(limit.project(-rel)).abs() > 1. - 1e-10);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_caught_ski_does_not_buy_extra_limb_motion() {
        let mut checked = 0;
        for case in trial::cases() {
            let s = case.start;
            let input = [s.upper, s.pelvis, s.feet[0], s.feet[1]];
            let rag = Ragdoll::from_skier(&s);
            let energy = |parts: &[Body]| parts.iter().map(Body::kinetic).sum::<f64>();
            let b = rag.bodies();
            let (_, com, p, l) = totals(&input);
            let (_, centre, linear, angular) = totals(b);
            assert!(com.distance(centre) < 1e-9 && p.distance(linear) < 1e-8);
            assert!(l.distance(angular) < 1e-8);
            for (i, foot) in s.feet.iter().enumerate() {
                let sole = foot.pose.p;
                assert_eq!(b[SKI + i].spin, foot.spin);
                assert!(
                    b[SKI + i]
                        .velocity_at(sole)
                        .distance(foot.velocity_at(sole))
                        < 1e-8
                );
            }
            if energy(b) <= energy(&input) + 1e-7 {
                continue;
            }
            // The more compact rig would need too much kinetic energy
            // even as one rigid body. Dropping a tip or a somersault to
            // pay for that is worse. Require the minimum in that case.
            for part in &b[1..SKI] {
                assert!(part.spin.distance(b[0].spin) < 1e-7, "{}", case.name);
                assert!(part.velocity.distance(b[0].velocity_at(part.com())) < 1e-7);
            }
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[test]
    fn binding_recoil_keeps_both_momenta_and_spends_only_the_spring() {
        let cases = trial::cases();
        for case in cases.iter().step_by(17) {
            let mut rag = Ragdoll::from_skier(&case.start);
            for i in 0..2 {
                if !rag.attached[i] {
                    continue;
                }
                let (m, at, p, l) = totals(rag.bodies());
                let [speed, spin] = rag.tune.pop;
                let ski = rag.bodies[SKI + i];
                let stored = 0.5 * (ski.mass * speed * speed + ski.inertia.x * spin * spin);
                let energy = rag.mechanical_energy();
                let work = rag.motor_work();
                rag.attached[i] = false;
                rag.throw_ski(i);
                let (mass, com, linear, angular) = totals(rag.bodies());
                assert_eq!((m, at), (mass, com));
                assert!(p.distance(linear) < 1e-9);
                assert!(l.distance(angular) < 1e-9);
                let used = rag.motor_work() - work;
                assert!(used <= stored + 1e-9);
                assert!(rag.mechanical_energy() - energy <= used + 1e-9);
                assert_ne!(rag.bodies[SKI + i].velocity, ski.velocity);
            }
        }
    }
}
