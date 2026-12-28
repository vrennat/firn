use super::*;
use crate::math::look_rotation;
use glam::DMat3;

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

fn ball([middle, low, high, inside, outside, turn]: [f64; 6], side: f64) -> Limit {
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
    let spine = ball(t.spine, 1.);
    let mut j = [joint(0, y * 0.09, -y * 0.095, spine, 0); N - 1];
    j[1] = joint(1, y * 0.095, -y * 0.12, spine, 0);
    j[2] = joint(2, y * 0.14, -y * 0.11, ball(t.neck, 1.), 1);
    j[13] = joint(2, -DVec3::Z * 0.19, DVec3::ZERO, Limit::Fixed, 8);
    for (i, side) in [1., -1.].into_iter().enumerate() {
        let arm = 4 + 3 * i;
        let leg = 10 + 2 * i;
        let shoulder = DVec3::new(side * 0.205, 0.095, 0.);
        let hip = DVec3::new(side * 0.105, -0.035, 0.);
        j[arm - 1] = joint(2, shoulder, y * 0.155, ball(t.shoulder, side), 2);
        j[arm] = joint(arm, -y * 0.155, y * 0.135, Limit::Hinge(t.elbow), 3);
        j[arm + 1] = joint(arm + 1, -y * 0.135, y * 0.07, ball(t.wrist, side), 4);
        j[leg - 1] = joint(0, hip, y * 0.215, ball(t.hip, side), 5);
        j[leg] = joint(leg, -y * 0.215, y * 0.215, Limit::Hinge(t.knee), 6);
        j[SKI + i - 1] = joint(leg + 1, -y * 0.215, ANKLE, ball(t.boot, side), 7);
    }
    j
}

impl Ragdoll {
    pub fn with_tuning(s: &CrashStart, tune: CrashTuning) -> Self {
        Self::build(s, tune, SkiPreset::default())
    }

    pub(crate) fn on_skis(s: &CrashStart, skis: SkiPreset) -> Self {
        Self::build(s, CrashTuning::default(), skis)
    }

    pub(super) fn build(s: &CrashStart, tune: CrashTuning, skis: SkiPreset) -> Self {
        let ski = rigid::Ski::new(skis);
        let reach = (ski.ends[1] - ski.ends[0]) * 0.5;
        let joints = skeleton(&tune);
        // Isotropic moments use the transverse radius of gyration. This keeps
        // internal impulse pairs angular-momentum neutral even at large spins.
        let half = [
            0.16, 0.12, 0.18, 0.12, 0.155, 0.135, 0.07, 0.155, 0.135, 0.07, 0.215, 0.215, 0.215,
            0.215, 0.17, reach, reach,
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
            let delta = foot.point(ANKLE) - hip;
            let up = (-delta).normalize_or(s.pelvis.pose.up());
            let forward = foot.forward() - up * up.dot(foot.forward());
            let line = look_rotation(forward.normalize_or(up.any_orthonormal_vector()), up);
            let bend = crate::math::acos((delta.length() / 0.86).min(1.));
            bodies[leg].pose.q = line * DQuat::from_rotation_x(-bend);
            bodies[leg + 1].pose.q = line * DQuat::from_rotation_x(bend);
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
            ski,
            joints,
            order,
            attached: s.attached,
            tune,
            rng: Pcg32::new(s.seed, 10),
            profile: ContactProfile::default(),
            elapsed: 0.,
            quiet: 0.,
            last_contact: None,
            separating_until: 0.,
            speed: s.pelvis.velocity.length(),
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
                    let ankle = rag.boot(i).p;
                    let q = s.feet[i].pose.q;
                    rag.bodies[SKI + i].pose = Pose::new(ankle - q * ANKLE, q);
                }
            }
            rag.solve(0.001);
        }
        for (i, b) in rag.bodies.iter_mut().enumerate() {
            let source = match i {
                0 => s.pelvis,
                10 | 11 | 15 => s.feet[0],
                12 | 13 | 16 => s.feet[1],
                _ => s.upper,
            };
            b.spin = source.spin;
            b.velocity = source.velocity_at(b.pose.p);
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
    let (mass, old, v, _) = totals(bodies);
    let mut inertia = DMat3::ZERO;
    for b in &mut *bodies {
        b.pose.p += centre - old;
        b.velocity += (p - v) / mass;
        let r = b.pose.p - centre;
        inertia += DMat3::IDENTITY * (b.inertia.x + b.mass * r.length_squared())
            - DMat3::from_cols(r * r.x, r * r.y, r * r.z) * b.mass;
    }
    let w = inertia.inverse() * (l - totals(bodies).3);
    for b in bodies {
        b.velocity += w.cross(b.pose.p - centre);
        b.spin += w;
    }
}
