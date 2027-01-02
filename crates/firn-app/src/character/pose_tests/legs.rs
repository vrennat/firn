//! Hips, legs, boots and skis.
use super::*;

#[test]
fn getting_up_eases_a_displaced_ankle_into_the_binding_pose() {
    let mut s = on_snow(0.);
    s.mode = SkierMode::Crashed;
    s.velocity = DVec3::ZERO;
    s.ragdoll[RagdollBone::Pelvis as usize] = s.pelvis;
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut ankle = |s: &Snapshot| {
        let pose = anim.update(s, &flat());
        let skel = anim.skeleton();
        let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let sole = at(Bone::BootR)
            - skel.world_bone_rotation(Bone::BootR, &pose.bones) * firn_sim::skier::ANKLE;
        assert!(sole.distance(at(Bone::SkiR3)) < 0.001);
        at(Bone::BootR)
    };
    // The first support solve can change the ankle target by 30 cm
    // even when the skier was motionless on the snow.
    s.boots[1].p.y += 0.30;
    for _ in 0..24 {
        ankle(&s);
    }
    let start = ankle(&s);
    let mut last = start;
    s.boots[1].p.y -= 0.30;
    for frame in 1..=16 {
        s.rise = f64::from(frame) / 40.;
        let next = ankle(&s);
        assert!(
            last.distance(next) < 0.06,
            "ankle {last} -> {next} at {frame}"
        );
        last = next;
    }
    assert!((start.y - last.y - 0.30).abs() < 0.002);
}

#[test]
fn a_loaded_tip_unwinds_when_the_binding_lets_go() {
    let shape = SkiShape::preset(SkiPreset::AllMountain);
    let mut s = on_snow(0.);
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut tip = |s: &Snapshot| {
        let pose = anim.update(s, &flat());
        let point = |b| {
            anim.skeleton()
                .world_bone_position(b, pose.origin, &pose.bones)
        };
        (point(Bone::SkiL6) - point(Bone::SkiL3)).y
    };
    let nodes = &mut s.skis[0].nodes;
    let ds = shape.length / (nodes.len() - 1) as f64;
    for (i, n) in nodes.iter_mut().enumerate() {
        n.s = shape.tail() + i as f64 * ds;
        n.height = shape.base(n.s) + 0.06 * n.s.max(0.).powi(2);
    }
    let loaded = tip(&s);
    assert!(loaded > 0.04);
    s.mode = SkierMode::Crashed;
    s.skis[0].attached = false;
    s.skis[0].nodes = Default::default();
    let first = tip(&s);
    assert!(
        (0.6 * loaded..loaded).contains(&first),
        "tip {loaded} -> {first}"
    );
    for _ in 0..8 {
        tip(&s);
    }
    assert!(tip(&s).abs() < 0.001);
}

#[test]
fn a_falling_ski_follows_the_unloading_profile_on_and_off_the_boot() {
    use firn_sim::math::smoothstep;
    let shape = SkiShape::preset(SkiPreset::AllMountain);
    for hz in [30, 60, 120, 240] {
        let view = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        let mut s = on_snow(0.);
        let mut anim = Animator::new(&CharacterTuning::default());
        for frame in 0..=hz / 5 {
            s.tick += 1;
            s.time = f64::from(frame) * view.dt;
            if frame > 0 {
                s.mode = SkierMode::Crashed;
                s.skis[1].attached = false;
            }
            // The first fall sample still carries the full bend. Measure
            // the tip and tail relative to the binding as the beam unloads.
            let load = 1. - smoothstep(0., 0.085, s.time - view.dt);
            for ski in &mut s.skis {
                let ds = shape.length / (ski.nodes.len() - 1) as f64;
                for (i, n) in ski.nodes.iter_mut().enumerate() {
                    n.s = shape.tail() + i as f64 * ds;
                    let bend = load * smoothstep(0.15, 0.6, n.s.abs());
                    n.height = shape.base(n.s) + 0.04 * bend;
                    n.twist = 0.10 * bend;
                }
            }
            let pose = anim.update(&s, &view);
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let q = |b| sk.world_bone_rotation(b, &pose.bones);
            for side in 0..2 {
                let mid = Bone::ski_bone(side, 3);
                for end in [0, 6] {
                    let tip = Bone::ski_bone(side, end);
                    let height = (q(mid).conjugate() * (at(tip) - at(mid))).y;
                    let twist = (q(mid).conjugate() * q(tip)).to_scaled_axis().z;
                    assert!(
                        (height - 0.04 * load).abs() < 0.004,
                        "{hz} Hz frame {frame} {tip:?} height {height}"
                    );
                    assert!(
                        (twist - 0.10 * load).abs() < 0.01,
                        "{hz} Hz frame {frame} {tip:?} twist {twist}"
                    );
                }
            }
        }
    }
}

#[test]
fn inside_leg_folds_and_goggles_stay_level_in_both_turns() {
    for sign in [1., -1.] {
        let mut anim = Animator::new(&CharacterTuning::default());
        let s = on_snow(sign * 0.55);
        for _ in 0..59 {
            anim.update(&s, &flat());
        }
        let pose = anim.update(&s, &flat());
        let skel = anim.skeleton();
        let rot = |b| skel.world_bone_rotation(b, &pose.bones);
        let angle = |a, b| crate::character::joints::hinge_bend_angle(rot(a), rot(b)).to_degrees();
        let knees = [
            angle(Bone::ThighL, Bone::ShankL),
            angle(Bone::ThighR, Bone::ShankR),
        ];
        let hips = [
            angle(Bone::Pelvis, Bone::ThighL),
            angle(Bone::Pelvis, Bone::ThighR),
        ];
        let inside = usize::from(sign > 0.);
        eprintln!("turn {sign}: knee {knees:?}, hip {hips:?} degrees");
        assert!(knees[inside] > knees[1 - inside] + 10.);
        assert!(hips[inside] > hips[1 - inside] + 4.);
        let head = rot(Bone::Head);
        assert!((head * DVec3::X).y.abs() < 0.03);
        assert!(sign * (head * DVec3::Z).x < -0.08);
    }
}

#[test]
fn restart_at_distant_pin_rises_from_crouch_over_locked_boots() {
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut crash = on_snow(0.);
    crash.mode = SkierMode::Crashed;
    crash.tick = 500;
    crash.ragdoll[0] = Pose::new(DVec3::new(2100., 840., 400.), DQuat::from_rotation_x(2.4));
    crash.pelvis = crash.ragdoll[0];
    for _ in 0..12 {
        anim.update(&crash, &flat());
    }
    let mut s = on_snow(0.);
    let mut heights = Vec::new();
    for i in 0..12 {
        s.tick = i;
        let pose = anim.update(&s, &flat());
        let skel = anim.skeleton();
        let pos = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        heights.push(pos(Bone::Pelvis).y);
        for (index, bone) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
            assert!((pos(bone) - s.boots[index].p).length() < 0.001);
        }
    }
    assert!(
        heights[0] > 0.55 && heights[11] - heights[0] > 0.18,
        "{heights:?}"
    );
    for pair in heights.windows(2) {
        assert!((-0.003..0.08).contains(&(pair[1] - pair[0])), "{heights:?}");
    }
}

#[test]
fn a_slow_traverse_keeps_the_uphill_knee_above_the_snow() {
    use firn_sim::skier::ANKLE;

    for side in [1., -1.] {
        // Nearly stopped across a steep face, with the uphill leg tucked in.
        let bank = DQuat::from_rotation_z(-side * 0.74);
        let up = bank * DVec3::Y;
        let mut s = on_snow(side * 1.3);
        s.velocity = DVec3::Z * 0.03;
        s.pelvis = Pose::new(DVec3::new(-side * 0.33, 0.64, -0.26), DQuat::IDENTITY);
        s.upper.p = s.pelvis.p + DVec3::new(side * 0.09, 0.34, 0.16);
        for (i, sign) in [1., -1.].into_iter().enumerate() {
            let ski = &mut s.skis[i];
            ski.pose.p = bank * DVec3::new(sign * 0.18, -0.015, -sign * side * 0.05);
            ski.pose.q = bank * ski.pose.q;
            ski.sinkage = 0.045;
            s.boots[i] = Pose::new(ski.pose.point(ANKLE), ski.pose.q);
            s.control.leg_extension[i] = if sign == side { 0.35 } else { 0. };
        }
        let view = AnimView {
            ground: &|x, _| -up.x * x / up.y,
            ..flat()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        for frame in 0..40 {
            s.time = f64::from(frame) * view.dt;
            let pose = anim.update(&s, &view);
            if frame < 30 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |bone| sk.world_bone_position(bone, pose.origin, &pose.bones);
            for (i, knee, boot, ski) in [
                (0, Bone::ShankL, Bone::BootL, Bone::SkiL3),
                (1, Bone::ShankR, Bone::BootR, Bone::SkiR3),
            ] {
                let q = sk.world_bone_rotation(boot, &pose.bones);
                let h = at(knee).dot(up);
                assert!(h > 0.07, "{knee:?} clearance {h} m");
                assert!(at(boot).distance(s.boots[i].p) < 0.001);
                assert!(q.angle_between(s.boots[i].q) < 0.001);
                assert!((at(boot) - q * ANKLE).distance(at(ski)) < 0.001);
            }
        }
    }
}

#[test]
fn steep_descents_keep_the_knees_forward_over_the_cuffs() {
    for (pitch, tip_rise, speed, tuck) in [
        (DQuat::from_rotation_x(0.85), 0., 16., 0.),
        (
            DQuat::from_rotation_z(0.65) * DQuat::from_rotation_x(0.45),
            0.,
            4.,
            0.,
        ),
        // In soft snow the tips can ride above the pitch of the descent.
        (DQuat::from_rotation_x(0.56), 0.17, 28., 0.7),
    ] {
        let forward = pitch * DVec3::Z;
        let mut s = on_snow(0.);
        s.velocity = forward * speed;
        s.control.tuck = tuck;
        s.pelvis.p = DVec3::new(0., 0.78, -0.35);
        s.upper.p = s.pelvis.p + DVec3::new(0., 0.36, 0.12);
        s.control.leg_extension = [0.4; 2];
        bank_pose(&mut s, pitch * DQuat::from_rotation_x(-tip_rise));
        let normal = pitch * DVec3::Y;
        let view = AnimView {
            ground: &|x, z| -(normal.x * x + normal.z * z) / normal.y,
            ..flat()
        };
        for height in [0, 8, 15] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.fit(crate::character::look::Body {
                height,
                ..Default::default()
            });
            for frame in 0..60 {
                s.time = f64::from(frame) * view.dt;
                let pose = anim.update(&s, &view);
                if frame < 30 {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                for (i, knee, boot) in [
                    (0, Bone::ShankL, Bone::BootL),
                    (1, Bone::ShankR, Bone::BootR),
                ] {
                    let lead = (at(knee) - at(boot)).dot(forward) / sk.scale;
                    assert!(
                        (0.06..0.20).contains(&lead),
                        "height {height}, knee lead {lead}"
                    );
                    assert!(at(boot).distance(s.boots[i].p) < 0.001);
                }
            }
        }
    }
}

#[test]
fn a_steep_roll_keeps_the_knees_above_the_boot_cuffs() {
    use firn_sim::skier::ANKLE;

    let pitch = 1.06_f64;
    let slope = DQuat::from_rotation_x(pitch);
    for hz in [30, 60, 120] {
        let view = AnimView {
            ground: &|_, z| -z * pitch.tan(),
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for turn in [-0.52, 0.52] {
            let mut s = on_snow(turn);
            s.pelvis.p = DVec3::new(-0.16 * turn, 0.76, 0.22);
            s.upper.p = s.pelvis.p + DVec3::new(0., 0.36, 0.13);
            for (boot, ski) in s.boots.iter_mut().zip(&s.skis) {
                *boot = Pose::new(ski.pose.point(ANKLE), ski.pose.q);
            }
            bank_pose(&mut s, slope);
            s.velocity = slope * DVec3::Z * 46.;
            let mut anim = Animator::new(&CharacterTuning::default());
            for frame in 0..hz {
                s.time = f64::from(frame) * view.dt;
                s.tick = (s.time * 1000.).round() as u64;
                let pose = anim.update(&s, &view);
                let at = |b| {
                    anim.skeleton()
                        .world_bone_position(b, pose.origin, &pose.bones)
                };
                for (i, knee, boot) in [
                    (0, Bone::ShankL, Bone::BootL),
                    (1, Bone::ShankR, Bone::BootR),
                ] {
                    assert!(at(boot).distance(s.boots[i].p) < 0.001);
                    if frame >= hz / 2 {
                        let shin = s.boots[i].q.conjugate() * (at(knee) - at(boot));
                        let lean = shin.z.atan2(shin.y).to_degrees();
                        assert!(
                            (25.0..55.0).contains(&lean),
                            "{hz} Hz {turn} {i} lean {lean}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_steep_switch_run_keeps_the_boots_in_reach() {
    let mut s = on_snow(0.);
    let slope = DQuat::from_rotation_x(-0.52);
    bank_pose(&mut s, slope);
    s.velocity = slope * DVec3::NEG_Z * 30.;
    // With the body far downhill of the boots, sinking straight down
    // leaves the ankles out of reach as the knees run out of room.
    s.pelvis = Pose::new(DVec3::new(0., 0.58, -0.95), DQuat::from_rotation_x(0.16));
    s.upper.p = s.pelvis.p + DVec3::new(0., 0.35, 0.14);
    let mut anim = Animator::new(&CharacterTuning::default());
    let view = AnimView {
        ground: &|_, z| z * 0.52f64.tan(),
        ..flat()
    };
    for frame in 0..60 {
        s.time = f64::from(frame) * view.dt;
        let pose = anim.update(&s, &view);
        if frame >= 30 {
            let sk = anim.skeleton();
            for (i, foot) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
                let ankle = sk.world_bone_position(foot, pose.origin, &pose.bones);
                assert!(
                    ankle.distance(s.boots[i].p) < 0.001,
                    "{foot:?} at {ankle:?}"
                );
            }
        }
    }
}

#[test]
fn switch_keeps_the_knees_soft_until_asked_to_stand_tall() {
    let mut s = on_snow(0.);
    s.velocity = DVec3::NEG_Z * 22.;
    s.pelvis.p.y = 1.08;
    s.control.leg_extension = [1.; 2];
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut relaxed = 0.;
    for frame in 0..120 {
        s.time = f64::from(frame) / 60.;
        s.control.draw = if frame < 60 { 0. } else { -1. };
        let pose = anim.update(&s, &flat());
        let rot = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
        let knee = rot(Bone::ThighL)
            .angle_between(rot(Bone::ShankL))
            .to_degrees();
        if frame == 59 {
            relaxed = knee;
            assert!((23.0..40.0).contains(&knee), "knee {knee}");
        }
        if frame == 119 {
            assert!(relaxed - knee > 8.0, "relaxed {relaxed}, extended {knee}");
        }
    }
}

#[test]
fn reaching_back_over_a_crest_keeps_the_ankles_on_the_skis() {
    let mut s = on_snow(0.);
    s.pelvis.p = DVec3::new(0., 0.72, 0.74);
    s.upper.p = s.pelvis.p + DVec3::new(0., 0.35, 0.14);
    s.velocity = DVec3::Z * 56.;
    s.control.tuck = 0.5;
    let mut anim = Animator::new(&CharacterTuning::default());
    let view = flat();
    for frame in 0..16 {
        s.time = f64::from(frame) * view.dt;
        let pose = anim.update(&s, &view);
        let sk = anim.skeleton();
        for (i, b) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
            let at = sk.world_bone_position(b, pose.origin, &pose.bones);
            let error = at.distance(s.boots[i].p);
            assert!(error < 0.005, "{frame} {i} {error}");
        }
    }
}

#[test]
fn the_hips_stay_over_the_slope_as_the_skis_leave_a_crest() {
    // Degrees the hips are still tipped forward each frame after takeoff.
    let flight = |grab| {
        let mut s = on_snow(0.);
        s.pelvis.p = DVec3::new(0., 0.72, 0.74);
        s.upper.p = s.pelvis.p + DVec3::new(0., 0.35, 0.14);
        s.velocity = DVec3::Z * 40.;
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut tilt = vec![];
        for frame in 0..150 {
            if frame == 30 {
                s.mode = SkierMode::Airborne;
                s.trick.grab = grab;
                s.skis.iter_mut().for_each(|ski| ski.load = 0.);
            }
            let view = AnimView {
                ground: &|_, _| if frame < 30 { 0. } else { -40. },
                ..flat()
            };
            s.tick += 1;
            s.time += view.dt;
            let pose = anim.update(&s, &view);
            let hips = anim
                .skeleton()
                .world_bone_rotation(Bone::Pelvis, &pose.bones);
            if frame >= 29 {
                tilt.push(-(hips * DVec3::Z).y.asin().to_degrees());
            }
        }
        tilt
    };
    let tilt = flight(None);
    println!("{tilt:.0?}");
    let (crest, rest) = (tilt[0], tilt[120]);
    assert!(crest > rest + 15., "tipped over the crest");
    assert!(tilt[8] > rest + 0.6 * (crest - rest), "and just after it");
    let fastest = tilt.windows(2).map(|w| w[0] - w[1]).fold(0., f64::max);
    assert!(fastest < 0.08 * (crest - rest), "{fastest}");
    let grab = flight(Some(firn_sim::skier::Grab::Safety));
    assert!((grab[30] - grab[120]).abs() < 2., "a grab has the hips");
}

#[test]
fn steep_edges_quiet_brief_splay_without_delaying_the_turn() {
    use firn_sim::skier::ANKLE;

    for (grade, edge) in [(0.97_f64, 1.1), (0.97, -1.1), (0., 1.1), (0.97, 0.25)] {
        let slope = DQuat::from_rotation_x(grade);
        let mut s = on_snow(edge);
        bank_pose(&mut s, slope);
        s.velocity = slope * DVec3::Z * 32.;
        let view = AnimView {
            ground: &|_, z| -z * grade.tan(),
            ..flat()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        for frame in 0..=31 {
            s.tick += 1;
            s.time += view.dt;
            // A shared change of heading and an abrupt 11-degree split.
            let yaw = if frame == 0 { 0. } else { 0.14 };
            let split = match frame {
                0 => 0.,
                31 => 0.096,
                _ => 0.10,
            };
            for (i, side) in [1., -1.].into_iter().enumerate() {
                let ski = &mut s.skis[i].pose;
                ski.q = slope
                    * DQuat::from_rotation_y(yaw + side * split)
                    * DQuat::from_rotation_z(edge);
                s.boots[i] = Pose::new(ski.point(ANKLE), ski.q);
            }
            let pose = anim.update(&s, &view);
            let skel = anim.skeleton();
            let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let [l, r] = [0, 1].map(|i| {
                let mid = at(Bone::ski_bone(i, 3));
                assert!(mid.distance(s.skis[i].pose.p) < 0.0001);
                at(Bone::ski_bone(i, 6)) - mid
            });
            let heading = slope * DQuat::from_rotation_y(yaw);
            assert!((l + r).normalize().distance(heading * DVec3::Z) < 0.0001);
            let spread = (l - r).dot(heading * DVec3::X);
            let raw = 2. * split.sin() * skel.bind[Bone::SkiL6.idx()].p.z;
            if frame == 1 && grade > 0.9 && edge.abs() > 1. {
                assert!((0.1..0.6).contains(&(spread / raw)), "{spread} of {raw}");
            }
            if frame == 30 || grade == 0. || edge.abs() < 1. {
                assert!((spread - raw).abs() < 0.0001, "{spread} vs {raw}");
            }
            let tails = at(Bone::SkiL0) - at(Bone::SkiR0);
            assert!(tails.length() > 0.16);
            if frame == 31 {
                // The two tails are close and starting to open out again.
                // Keeping the previous angle here would pull them together.
                let gap = tails.dot(heading * DVec3::X);
                let expected =
                    0.34 * yaw.cos() + 2. * split.sin() * skel.bind[Bone::SkiL0.idx()].p.z;
                assert!((gap - expected).abs() < 0.0001, "{gap} vs {expected}");
            }
        }
    }
}

#[test]
fn a_boot_holds_the_shin_of_a_deeply_bent_leg_in_a_hard_turn() {
    for sign in [1., -1.] {
        let mut s = on_snow(sign * 0.77);
        s.velocity = DVec3::Z * 27.;
        // Low and far inside, as in a fast carve on a groomer.
        s.pelvis.p = DVec3::new(-0.456 * sign, 0.46, -0.27);
        s.upper.p = DVec3::new(-0.59 * sign, 0.75, -0.15);
        let mut anim = Animator::new(&CharacterTuning::default());
        for frame in 0..90 {
            s.time = f64::from(frame) / 60.;
            s.tick = (s.time * 1000.).round() as u64;
            let pose = anim.update(&s, &flat());
            if frame < 60 {
                continue;
            }
            let skel = anim.skeleton();
            let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let turned = |b| skel.world_bone_rotation(b, &pose.bones);
            for (i, [thigh, knee, boot]) in [
                [Bone::ThighL, Bone::ShankL, Bone::BootL],
                [Bone::ThighR, Bone::ShankR, Bone::BootR],
            ]
            .into_iter()
            .enumerate()
            {
                let shin = s.boots[i].q.conjugate() * (at(knee) - at(boot));
                let tip = shin.x.atan2(shin.y).to_degrees();
                let bend = crate::character::joints::hinge_bend_angle(turned(thigh), turned(knee))
                    .to_degrees();
                if frame == 89 {
                    println!("turn {sign} leg {i}: tips {tip:.1}, bends {bend:.1} degrees");
                }
                assert!(at(boot).distance(s.boots[i].p) < 0.001);
                assert!(tip.abs() < 12., "turn {sign} leg {i}: {tip} degrees");
                if i == usize::from(sign > 0.) {
                    assert!(bend > 80., "the inside leg bends {bend} degrees");
                }
            }
        }
    }
}
