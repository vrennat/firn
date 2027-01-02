//! Hands without poles.
use super::*;

#[test]
fn empty_hands_hang_at_rest_and_balance_beside_the_hips_in_a_turn() {
    use crate::character::look::Part;

    for turn in [0., -0.6, 0.6] {
        let still = turn == 0.;
        let grade: f64 = if still { 0. } else { 0.70 };
        let slope = DQuat::from_rotation_x(grade);
        let mut s = on_snow(turn);
        bank_pose(&mut s, slope);
        s.velocity = DVec3::ZERO;
        let view = AnimView {
            ground: &|_, z| -z * grade.tan(),
            ..flat()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.requested.part_mut(Part::Poles).style = crate::character::people::NO_POLES;
        for frame in 0..90 {
            s.tick += 1;
            s.time += view.dt;
            // Both skis leave the snow briefly over a roller. A hand
            // should not reach out for a handle as they touch down.
            if !still {
                let t = f64::from(frame - 48) * view.dt;
                let air = (0.0..0.20).contains(&t);
                s.mode = if air {
                    SkierMode::Airborne
                } else {
                    SkierMode::Skiing
                };
                let mut velocity = DVec3::Z * 26.;
                if air {
                    velocity.y = 9.81 * grade.cos() * (0.10 - t);
                }
                s.velocity = slope * velocity;
                for ski in &mut s.skis {
                    ski.load = if air { 0. } else { 400. };
                }
            }
            let pose = anim.update(&s, &view);
            if frame < 45 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let q = |b| sk.world_bone_rotation(b, &pose.bones);
            for (side, [shoulder, elbow, wrist, fingers, _]) in ARMS.into_iter().enumerate() {
                let hand = q(Bone::Spine3).conjugate() * (at(wrist) - at(Bone::Spine3));
                let bend = (at(elbow) - at(shoulder))
                    .angle_between(at(wrist) - at(elbow))
                    .to_degrees();
                let knee = [Bone::ShankL, Bone::ShankR][side];
                let thigh = [Bone::ThighL, Bone::ThighR][side];
                let arm = [at(wrist), at(fingers) - q(wrist) * DVec3::Y * 0.08];
                let leg = [at(thigh), at(knee)];
                let (u, v) = firn_sim::math::closest(arm, leg);
                let gap = arm[0].lerp(arm[1], u).distance(leg[0].lerp(leg[1], v));
                let (ahead, high) = if still { (0.14, -0.42) } else { (0.25, -0.32) };
                assert!(
                    hand.z < ahead && hand.y < high,
                    "{wrist:?} at {frame} {hand:?}"
                );
                assert!((16.0..65.0).contains(&bend), "{elbow:?} bend {bend}");
                assert!(gap > 0.145, "{wrist:?} to {knee:?} {gap}");
            }
            assert_eq!(anim.diagnostics().pole_planted, [false; 2]);
        }
    }
}

#[test]
fn empty_hands_stay_low_through_a_shallow_tuck_in_a_carve() {
    let grade: f64 = 0.30;
    let slope = DQuat::from_rotation_x(grade);
    for turn in [-0.65, 0.65] {
        let mut s = on_snow(turn);
        bank_pose(&mut s, slope);
        s.velocity = slope * DVec3::Z * 20.;
        let view = AnimView {
            ground: &|_, z| -z * grade.tan(),
            ..flat()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.requested
            .part_mut(crate::character::look::Part::Poles)
            .style = crate::character::people::NO_POLES;
        let mut low = [DVec3::ZERO; 2];
        let mut lift = [0_f64; 2];
        for frame in 0..90 {
            s.time += view.dt;
            s.tick += 1;
            // A brief compression as the skis load, then release.
            s.control.tuck = 0.28 * (1. - (f64::from(frame - 60) / 18.).abs()).max(0.);
            let pose = anim.update(&s, &view);
            if frame < 42 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let chest = sk.world_bone_rotation(Bone::Spine3, &pose.bones);
            for (side, [shoulder, _, wrist, ..]) in ARMS.into_iter().enumerate() {
                let hand = chest.conjugate() * (at(wrist) - at(shoulder));
                if frame == 42 {
                    low[side] = hand;
                }
                lift[side] = lift[side].max(hand.y - low[side].y);
            }
        }
        for rise in lift {
            assert!((0.04..0.19).contains(&rise), "turn {turn}, lift {lift:?}");
        }
    }
}

#[test]
fn the_free_arm_settles_during_a_side_slide_without_unfolding_the_elbow() {
    use crate::character::skeleton::RigidTransform;
    use crate::character::trunk::{FreeArm, Trunk};

    let slope = DQuat::from_rotation_x(0.32);
    let up = slope * DVec3::Y;
    let skeleton = Skeleton::default();
    for (side, sign) in [1., -1.].into_iter().enumerate() {
        let joint = RigidTransform::new(
            up * 0.40,
            slope * DQuat::from_rotation_z(sign * 0.65) * DQuat::from_rotation_x(-1.20),
        );
        let upper = joint.q * DQuat::from_rotation_z(sign * 1.02) * DQuat::from_rotation_x(-0.22);
        let trace = |height| {
            let mut trunk = Trunk::default();
            trunk.snow.up = up;
            trunk.snow.firm = 1.;
            let sleeve = [0.25, 0.50].map(|z| slope * DVec3::new(-sign * 0.32, height, z));
            [0.; 60].map(|_| {
                let arm = FreeArm {
                    joint,
                    upper,
                    flex: 0.76,
                    wrist: DQuat::IDENTITY,
                    elbow_room: 0.,
                    brace: Some((sleeve, 0.65)),
                };
                let (arm, bend) = trunk.free_arm(side, arm, &skeleton, None, 1. / 60.);
                assert!(bend.angle_between(DQuat::from_rotation_x(-0.76)) < 1e-6);
                let elbow = joint.p - arm * DVec3::Y * skeleton.upper_arm_len;
                let hand = elbow - arm * bend * DVec3::Y * skeleton.forearm_len;
                assert!(elbow.dot(up) > 0.12);
                hand.dot(up)
            })
        };
        let free = trace(0.36);
        let slide = trace(0.07);
        assert!(free[59] > 0.75);
        assert_eq!(&slide[..6], &free[..6]);
        assert!(slide[59] < 0.60, "wrist still raised {}", slide[59]);
        assert!(slide.windows(2).all(|w| (w[1] - w[0]).abs() < 0.04));
    }
}

#[test]
fn an_empty_glove_brushes_the_snow_before_the_fall() {
    for (side, sign) in [1., -1.].into_iter().enumerate() {
        for hz in [30, 60, 120, 240] {
            let view = AnimView {
                dt: 1. / f64::from(hz),
                ..flat()
            };
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.requested
                .part_mut(crate::character::look::Part::Poles)
                .style = crate::character::people::NO_POLES;
            let [shoulder, elbow, wrist, fingers, _] = ARMS[side];
            let mut lowest = f64::INFINITY;
            let mut fastest = 0_f64;
            let mut last = None;
            for frame in 1..=hz + hz / 2 {
                let mut s = on_snow(0.);
                s.time = f64::from(frame) * view.dt;
                s.tick = frame as u64;
                s.velocity = DVec3::Z * 19.;
                // The hips and chest tip over the loaded edge faster
                // than the trailing hand can follow its target.
                let roll = -sign * (4. * (s.time - 1.)).clamp(0., 1.27);
                let tip = DQuat::from_rotation_z(roll);
                for part in [&mut s.pelvis, &mut s.upper] {
                    part.p = tip * part.p;
                    part.q = tip * part.q;
                }
                let pose = anim.update(&s, &view);
                if frame < hz {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                let hand = sk.world_bone_rotation(wrist, &pose.bones);
                let middle = at(fingers) - hand * DVec3::Y * 0.08;
                lowest = lowest.min(middle.y);
                if let Some(p) = last {
                    fastest = fastest.max(at(wrist).distance(p) / view.dt);
                }
                last = Some(at(wrist));
                assert!((at(elbow).distance(at(shoulder)) - sk.upper_arm_len).abs() < 1e-5);
                assert!((at(wrist).distance(at(elbow)) - sk.forearm_len).abs() < 1e-5);
            }
            assert!(
                (-0.005..0.065).contains(&lowest),
                "{hz} Hz {wrist:?}: {lowest}"
            );
            assert!(fastest < 10., "{hz} Hz {wrist:?}: {fastest} m/s");
        }
    }
}

#[test]
fn empty_hands_trail_a_change_of_direction_and_settle() {
    let swing = |sign: f64| {
        let mut s = on_snow(0.);
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.requested
            .part_mut(crate::character::look::Part::Poles)
            .style = crate::character::people::NO_POLES;
        let view = flat();
        let mut out = [[DVec3::ZERO; 2]; 2];
        for frame in 0..108 {
            s.tick += 1;
            s.time += view.dt;
            let seconds = f64::from((frame - 42).clamp(0, 15)) * view.dt;
            s.velocity = DVec3::new(sign * seconds * 9., 0., 20.);
            let pose = anim.update(&s, &view);
            if frame != 57 && frame != 107 {
                continue;
            }
            let sk = anim.skeleton();
            let rot = |b| sk.world_bone_rotation(b, &pose.bones);
            for (side, [_, elbow, wrist, fingers, _]) in ARMS.into_iter().enumerate() {
                let axis = rot(wrist) * DVec3::NEG_Y;
                assert!(axis.angle_between(rot(elbow) * DVec3::NEG_Y) < 0.35);
                assert!(rot(wrist).angle_between(rot(fingers)) < 1e-5);
                out[usize::from(frame == 107)][side] = axis;
            }
        }
        out
    };
    let [left, after_left] = swing(1.);
    let [right, after_right] = swing(-1.);
    for i in 0..2 {
        let lag = right[i].x - left[i].x;
        assert!((0.08..0.45).contains(&lag), "side {i}, lag {lag}");
        assert!(after_left[i].distance(after_right[i]) < 0.01);
    }
}

#[test]
fn empty_hands_swing_forward_through_a_half_tuck_on_either_edge() {
    let grade: f64 = 0.34;
    let slope = DQuat::from_rotation_x(grade);
    let forward = slope * DVec3::Z;
    let view = AnimView {
        ground: &|_, z| -z * grade.tan(),
        ..flat()
    };
    for turn in [-0.65, 0.65] {
        let mut s = on_snow(turn);
        bank_pose(&mut s, slope);
        s.velocity = forward * 15.;
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.requested
            .part_mut(crate::character::look::Part::Poles)
            .style = crate::character::people::NO_POLES;
        for frame in 0..96 {
            s.time += view.dt;
            s.tick += 1;
            s.control.tuck = (f64::from(frame - 24) / 60.).clamp(0., 0.55);
            let pose = anim.update(&s, &view);
            if frame < 54 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            for [shoulder, elbow, wrist, ..] in ARMS {
                let upper = at(elbow) - at(shoulder);
                let lower = at(wrist) - at(elbow);
                let bend = upper.angle_between(lower).to_degrees();
                let reach = (at(wrist) - at(shoulder)).dot(forward);
                assert!(reach > 0.04, "{wrist:?} at {frame}: {reach} m ahead");
                assert!(bend < 120., "{elbow:?} at {frame}: {bend} degrees");
            }
        }
    }
}

#[test]
fn empty_hands_clear_the_legs_while_braking_or_compressing_in_a_tuck() {
    let view = flat();
    for (side, sign) in [1., -1.].into_iter().enumerate() {
        let mut brake = on_snow(sign * 0.85);
        brake.velocity = DVec3::new(15. * sign, 0., 15.);
        brake.pelvis = Pose::new(
            DVec3::new(-sign * 0.36, 0.54, -0.60),
            DQuat::from_rotation_z(sign * 0.65),
        );
        // Sit back across the skis with the chest facing downhill.
        brake.upper = Pose::new(
            brake.pelvis.p + DVec3::new(-sign * 0.08, 0.30, 0.20),
            DQuat::from_rotation_y(sign * 0.5) * DQuat::from_rotation_x(0.75),
        );
        brake.control.stance = -0.5;
        brake.control.effort = 0.8;

        let mut tuck = on_snow(sign * 0.1);
        tuck.velocity = DVec3::Z * 15.;
        tuck.control.tuck = 1.;
        tuck.control.stance = -1.;
        tuck.pelvis.p = DVec3::new(0., 0.64, -0.22);
        tuck.upper = Pose::new(
            tuck.pelvis.p + DVec3::new(0., 0.33, 0.20),
            DQuat::from_rotation_x(0.70),
        );
        for mut s in [tuck, brake] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.requested
                .part_mut(crate::character::look::Part::Poles)
                .style = crate::character::people::NO_POLES;
            let [_, elbow, wrist, ..] = ARMS[side];
            for frame in 0..72 {
                s.time += view.dt;
                s.tick += 1;
                let pose = anim.update(&s, &view);
                if frame < 48 {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                let arm = [at(elbow), at(wrist)];
                let thigh = at([Bone::ThighL, Bone::ThighR][side]);
                let knee = at([Bone::ShankL, Bone::ShankR][side]);
                let (a, b) = firn_sim::math::closest(arm, [thigh, knee]);
                let gap = arm[0].lerp(arm[1], a).distance(thigh.lerp(knee, b));
                let forward = sk.world_bone_rotation(Bone::Spine3, &pose.bones) * DVec3::Z;
                let reach = (at(wrist) - at(Bone::Spine3)).dot(forward);
                let tuck = s.control.tuck;
                assert!(gap > 0.18, "{elbow:?} to leg {gap}, tuck {tuck}");
                assert!(reach > 0.15, "{wrist:?} reach {reach}, tuck {tuck}");
            }
        }
    }
}

#[test]
fn hands_clear_both_thighs_when_running_switch_at_speed() {
    let grade: f64 = -0.50;
    let slope = DQuat::from_rotation_x(grade);
    let view = AnimView {
        ground: &|_, z| -z * grade.tan(),
        ..flat()
    };
    let bare = crate::character::people::NO_POLES;
    for (side, poles) in [(-1., bare), (1., bare), (-1., 0), (1., 0)] {
        let mut s = on_snow(0.);
        bank_pose(&mut s, slope);
        // The boots are uphill of the hips on a steep, tails-first run.
        s.pelvis = Pose::new(DVec3::new(0., 0.61, -0.84), DQuat::from_rotation_x(0.12));
        s.upper = Pose::new(
            s.pelvis.p + DVec3::new(0., 0.35, 0.18),
            DQuat::from_rotation_x(0.58),
        );
        s.velocity = slope * DVec3::new(side * 0.5, 0., -31.);
        s.control.leg_extension = [1., 1.];
        s.control.effort = 0.55;
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.requested
            .part_mut(crate::character::look::Part::Poles)
            .style = poles;
        for frame in 0..72 {
            s.time += view.dt;
            s.tick += 1;
            let pose = anim.update(&s, &view);
            if frame < 48 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let q = |b| sk.world_bone_rotation(b, &pose.bones);
            assert!((q(Bone::Head) * DVec3::Z).x * side > 0.6);
            for [_, elbow, wrist, fist, _] in ARMS {
                let fingers = at(fist) - q(wrist) * DVec3::Y * 0.08;
                for [hip, knee] in [[Bone::ThighL, Bone::ShankL], [Bone::ThighR, Bone::ShankR]] {
                    let leg = [at(hip), at(knee)];
                    for arm in [[at(elbow), at(wrist)], [at(wrist), fingers]] {
                        let (u, v) = firn_sim::math::closest(arm, leg);
                        let gap = arm[0].lerp(arm[1], u).distance(leg[0].lerp(leg[1], v));
                        assert!(
                            gap > 0.18,
                            "side {side}, poles {poles}, {wrist:?} to {hip:?}: {gap} m"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_tuck_without_poles_turns_both_palms_to_the_snow() {
    let grade: f64 = 0.35;
    let slope = DQuat::from_rotation_x(grade);
    let up = slope * DVec3::Y;
    let view = AnimView {
        ground: &|_, z| -z * grade.tan(),
        ..flat()
    };
    for worn in [0., 1.] {
        let mut s = on_snow(0.15);
        bank_pose(&mut s, slope);
        s.velocity = slope * DVec3::Z * 26.;
        s.control.tuck = 1.;
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.worn = worn;
        anim.requested
            .part_mut(crate::character::look::Part::Poles)
            .style = crate::character::people::NO_POLES;
        for frame in 0..72 {
            s.time += view.dt;
            s.tick += 1;
            let pose = anim.update(&s, &view);
            if frame < 48 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            for (sign, [_, elbow, wrist, ..]) in [1., -1.].into_iter().zip(ARMS) {
                let hand = sk.world_bone_rotation(wrist, &pose.bones);
                let back = hand * DVec3::X * sign;
                let bend = (at(wrist) - at(elbow)).angle_between(hand * DVec3::NEG_Y);
                assert!(back.dot(up) > 0.65, "{wrist:?} back {back:?}, worn {worn}");
                assert!(bend < 0.14, "{wrist:?} bend {bend}, worn {worn}");
            }
            let span = at(Bone::HandL).distance(at(Bone::HandR));
            assert!(
                (0.25..0.42).contains(&span),
                "wrist span {span}, worn {worn}"
            );
        }
    }
}

#[test]
fn a_relaxed_glide_keeps_one_empty_glove_ahead_of_the_other() {
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.requested
        .part_mut(crate::character::look::Part::Poles)
        .style = crate::character::people::NO_POLES;
    let mut s = on_snow(0.);
    s.velocity = DVec3::Z * 16.;
    let view = flat();
    let mut delta = DVec3::ZERO;
    for frame in 0..120 {
        s.tick += 1;
        s.time += view.dt;
        let pose = anim.update(&s, &view);
        if frame < 30 {
            continue;
        }
        let sk = anim.skeleton();
        let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
        let chest = sk.world_bone_rotation(Bone::Spine3, &pose.bones);
        delta += chest.conjugate() * (at(Bone::HandL) - at(Bone::HandR));
    }
    delta /= 90.;
    assert!((0.025..0.085).contains(&delta.z), "{delta:?}");
    assert!((0.01..0.05).contains(&delta.y), "{delta:?}");
}
