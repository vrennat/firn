use super::{AnimView, Animator, Bone, CharacterTuning};
use firn_sim::{
    math::{PI, Pcg32, Pose},
    snapshot::{RagdollBone, SkierMode, Snapshot},
};
use glam::{DQuat, DVec3};

fn random_rotation(rng: &mut Pcg32) -> DQuat {
    DQuat::from_rotation_x(rng.range(-PI, PI))
        * DQuat::from_rotation_y(rng.range(-PI, PI))
        * DQuat::from_rotation_z(rng.range(-PI, PI))
}

#[test]
fn rendered_limits_hold_for_opposing_and_random_bodies() {
    let mut rng = Pcg32::new(42, 13);
    let mut anim = Animator::new(&CharacterTuning::default());
    let view = AnimView {
        look_ahead: None,
        ground: &|_, _| 0.,
        dt: 1. / 60.,
    };
    let mut max_twist = 0.0_f64;
    let mut max_bend = 0.0_f64;
    for i in 0..4096 {
        let mut snap = Snapshot {
            time: i as f64 * view.dt,
            tick: i,
            velocity: DVec3::Z * 12.,
            pelvis: Pose::new(DVec3::Y, random_rotation(&mut rng)),
            upper: Pose::new(DVec3::Y * 1.4, random_rotation(&mut rng)),
            ..Default::default()
        };
        if i % 8 == 0 {
            snap.upper.q = snap.pelvis.q * DQuat::from_rotation_y(PI);
        }
        snap.control.tuck = rng.unit();
        snap.control.edge_target = rng.range(-1.3, 1.3);
        for boot in &mut snap.boots {
            boot.p = DVec3::new(rng.range(-1., 1.), rng.range(-0.5, 1.5), rng.range(-1., 1.));
            boot.q = random_rotation(&mut rng);
        }
        if i % 48 >= 24 {
            snap.mode = SkierMode::Crashed;
            for body in &mut snap.ragdoll {
                body.q = random_rotation(&mut rng);
            }
            snap.ragdoll[RagdollBone::Pelvis as usize] = snap.pelvis;
            snap.ragdoll[RagdollBone::Chest as usize] = snap.upper;
        }
        let pose = anim.update(&snap, &view);
        let skel = anim.skeleton();
        let lim = skel.limits;
        let rot = |b| skel.world_bone_rotation(b, &pose.bones);
        let pos = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let relative = |a, b| rot(a).conjugate() * rot(b);
        let twist = |q: DQuat| 2. * q.y.abs().atan2(q.w.abs());
        let total = twist(relative(Bone::Pelvis, Bone::Spine3));
        max_twist = max_twist.max(total);
        assert!(total <= PI / 4. + 1e-5, "frame {i}, twist {total}");
        for (a, b) in [
            (Bone::Pelvis, Bone::Spine1),
            (Bone::Spine1, Bone::Spine2),
            (Bone::Spine2, Bone::Spine3),
        ] {
            let q = relative(a, b);
            assert!(twist(q) <= PI / 12. + 1e-5);
            let bend = (q * DVec3::Y).y.clamp(-1., 1.).acos();
            max_bend = max_bend.max(bend);
            assert!(bend <= lim.spine_roll + 1e-5);
        }
        let head = relative(Bone::Spine3, Bone::Head);
        let f = head * DVec3::Z;
        let pitch = (-f.y).asin();
        assert!(pitch >= lim.head_pitch.0 - 1e-5 && pitch <= lim.head_pitch.1 + 1e-5);
        assert!(f.x.atan2(f.z).abs() <= lim.head_yaw + 1e-5);
        assert!((head * DVec3::X).y.atan2((head * DVec3::Y).y).abs() <= lim.head_roll + 1e-5);
        for (parent, upper, lower, end, leg) in [
            (Bone::Pelvis, Bone::ThighL, Bone::ShankL, Bone::BootL, true),
            (Bone::Pelvis, Bone::ThighR, Bone::ShankR, Bone::BootR, true),
            (
                Bone::ClavicleL,
                Bone::UpperArmL,
                Bone::ForearmL,
                Bone::HandL,
                false,
            ),
            (
                Bone::ClavicleR,
                Bone::UpperArmR,
                Bone::ForearmR,
                Bone::HandR,
                false,
            ),
        ] {
            let (centre, cone, axial, sign, range, l1, l2) = if leg {
                (
                    0.87,
                    lim.hip_cone,
                    0.96,
                    1.,
                    lim.knee_flex,
                    skel.thigh_len,
                    skel.shank_len,
                )
            } else {
                (
                    0.85,
                    lim.shoulder_cone,
                    1.65,
                    -1.,
                    lim.elbow_flex,
                    skel.upper_arm_len,
                    skel.forearm_len,
                )
            };
            let socket = DQuat::from_rotation_x(centre) * relative(parent, upper);
            assert!((socket * DVec3::Y).y >= cone.cos() - 1e-5);
            assert!(twist(socket) <= axial + 1e-5);
            let hinge = relative(upper, lower);
            let flex = sign * 2. * (hinge.x * hinge.w.signum()).atan2(hinge.w.abs());
            assert!(hinge.y.hypot(hinge.z) < 1e-5);
            assert!(
                flex >= range.0 - 1e-5 && flex <= range.1 + 1e-5,
                "frame {i}, {lower:?} flex {flex}"
            );
            assert!((pos(lower) - pos(upper) + rot(upper) * DVec3::Y * l1).length() < 1e-5);
            assert!((pos(end) - pos(lower) + rot(lower) * DVec3::Y * l2).length() < 1e-5);
        }
    }
    eprintln!(
        "4096 poses, peak spine twist {:.2}°, peak segment bend {:.2}°",
        max_twist.to_degrees(),
        max_bend.to_degrees()
    );
}
