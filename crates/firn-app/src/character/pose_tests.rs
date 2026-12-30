use super::{AnimView, Animator, Bone, CharacterTuning, Look, skeleton::Skeleton};
use firn_sim::{
    math::{PI, Pcg32, Pose},
    ski::{SkiPreset, SkiShape},
    snapshot::{RagdollBone, SimEvent, SkierMode, Snapshot},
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
            // Unwind the parent's cumulative Y twist so the segment swing is
            // measured in the pelvis-aligned pitch/roll plane.
            let prev = relative(Bone::Pelvis, a);
            let pn = prev.w.hypot(prev.y);
            let prev_tw = if pn < 1e-8 {
                DQuat::IDENTITY
            } else {
                DQuat::from_xyzw(0., prev.y / pn, 0., prev.w / pn)
            };
            let aligned = prev_tw * q * prev_tw.conjugate();
            let n = aligned.w.hypot(aligned.y);
            let sw = if n < 1e-8 {
                aligned.to_scaled_axis()
            } else {
                let tw = DQuat::from_xyzw(0., aligned.y / n, 0., aligned.w / n);
                (aligned * tw.conjugate()).to_scaled_axis()
            };
            let mp = if sw.x >= 0.0 {
                lim.spine_pitch.1
            } else {
                -lim.spine_pitch.0
            };
            assert!(
                (sw.x / mp).hypot(sw.z / lim.spine_roll) <= 1.0 + 1e-4,
                "frame {i}, {b:?} spine bend {sw:?}"
            );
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

pub(super) fn on_snow(turn: f64) -> Snapshot {
    let mut s = Snapshot {
        velocity: DVec3::Z * 6.,
        pelvis: Pose::new(
            DVec3::new(-0.42 * turn, 0.89, -0.10),
            DQuat::from_rotation_z(0.35 * turn),
        ),
        upper: Pose::new(
            DVec3::new(-0.50 * turn, 1.28, 0.02),
            DQuat::from_rotation_x(0.46),
        ),
        ..Default::default()
    };
    s.control.edge_target = turn;
    for (i, sign) in [1., -1.].into_iter().enumerate() {
        let ski = &mut s.skis[i];
        ski.pose = Pose::new(DVec3::X * (sign * 0.17), DQuat::from_rotation_z(turn));
        ski.attached = true;
        ski.hardness = 0.9;
        ski.edge_angle = turn;
        s.boots[i] = Pose::new(ski.pose.p + DVec3::Y * 0.14, ski.pose.q);
    }
    s
}

fn flat() -> AnimView<'static> {
    AnimView {
        look_ahead: None,
        ground: &|_, _| 0.,
        dt: 1. / 60.,
    }
}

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
fn a_change_of_effort_modulates_the_next_breath() {
    let mut s = on_snow(0.);
    let mut easy = Animator::new(&CharacterTuning::default());
    let view = flat();
    for frame in 0..60 {
        s.time = 61.5 + f64::from(frame) * view.dt;
        easy.update(&s, &view);
    }
    let mut hard = easy.clone();
    let mut most = 0_f64;
    for frame in 0..90 {
        s.time = 62.5 + f64::from(frame) * view.dt;
        let mut pitch = |anim: &mut Animator, effort| {
            s.control.effort = effort;
            let pose = anim.update(&s, &view);
            anim.skeleton()
                .world_bone_rotation(Bone::Spine3, &pose.bones)
        };
        let diff = pitch(&mut easy, 0.).angle_between(pitch(&mut hard, 1.));
        if frame == 0 {
            assert!(diff < 0.001, "chest skipped {diff} rad in one frame");
        }
        most = most.max(diff);
    }
    assert!(most > 0.005, "the breathing rate never changed");
}

#[test]
fn the_near_glove_yields_to_a_bough_but_not_to_a_low_shrub() {
    for (i, sign) in [(0, 1.), (1, -1.)] {
        let mut s = on_snow(0.);
        let mut clear = Animator::new(&CharacterTuning::default());
        for _ in 0..60 {
            clear.update(&s, &flat());
        }
        let mut brush = clear.clone();
        let mut low = clear.clone();
        let near = [Bone::HandL, Bone::HandR][i];
        let mut most = 0_f64;
        for frame in 0..60 {
            s.time += flat().dt;
            let mut hand = |anim: &mut Animator, height: Option<f64>| {
                s.events.clear();
                if let Some(y) = height
                    && (frame == 0 || frame == 5)
                {
                    s.events.push(SimEvent::BranchBrush {
                        position: DVec3::new(sign, y, 0.),
                        intensity: 0.8,
                        side: -sign,
                    });
                }
                let pose = anim.update(&s, &flat());
                anim.skeleton()
                    .world_bone_position(near, pose.origin, &pose.bones)
            };
            let reference = hand(&mut clear, None);
            assert!(hand(&mut low, Some(0.12)).distance(reference) < 0.001);
            let guard = hand(&mut brush, Some(1.25)) - reference;
            if frame == 0 || frame == 59 {
                assert!(guard.length() < 0.01, "glove at {frame}: {guard}");
            }
            if frame == 5 {
                assert!(
                    -sign * guard.x > 0.03 && guard.y > 0.05,
                    "late glove: {guard}"
                );
            }
            most = most.max(-sign * guard.x);
        }
        assert!(most > 0.045, "{near:?} came in only {most} m");
    }
}

#[test]
fn baskets_pin_before_both_edge_changes_and_release_at_speed() {
    for sign in [1., -1.] {
        let mut s = on_snow(0.);
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut pin = None;
        let mut frames = 0;
        let side = usize::from(sign < 0.);
        for i in 0..60 {
            s.tick = i;
            s.time = i as f64 / 60.;
            s.control.edge_target = sign * (0.6 - s.time);
            for body in [&mut s.pelvis, &mut s.upper]
                .into_iter()
                .chain(&mut s.boots)
            {
                body.p += s.velocity / 60.;
            }
            let pose = anim.update(&s, &flat());
            let diag = anim.diagnostics();
            assert!(!diag.pole_planted[1 - side]);
            if diag.pole_planted[side] {
                if pin.is_none() {
                    assert!((0.45..0.6).contains(&s.time));
                }
                let skel = anim.skeleton();
                let pole = [Bone::PoleL, Bone::PoleR][side];
                let tip = skel.world_bone_position(pole, pose.origin, &pose.bones)
                    - skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y * skel.pole_len;
                let mark = *pin.get_or_insert(diag.pole_tip_world[side]);
                assert!((tip - mark).length() < 1e-5 && tip.y.abs() < 1e-4);
                frames += 1;
            }
        }
        assert!((2..=9).contains(&frames), "contact lasted {frames} frames");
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
        let angle = |a, b| super::animate::hinge_bend_angle(rot(a), rot(b)).to_degrees();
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
fn a_carve_leaves_room_to_flex_both_elbows_with_and_without_a_helmet_camera() {
    // A steep bank and a small adjustment on soft snow both used to
    // straighten an arm. Mirror the turns so each hand has to lead.
    for sign in [-1., 1.] {
        for (grade, turn, hardness, worn) in [(0.65_f64, 0.7, 0.6, 0.), (0.4, 0.25, 0.16, 1.)] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.worn = worn;
            let mut s = on_snow(sign * turn);
            let slope = DQuat::from_rotation_x(grade);
            let view = AnimView {
                ground: &|_, z| -z * grade.tan(),
                ..flat()
            };
            s.velocity = slope * DVec3::Z * 24.;
            s.control.effort = 0.4;
            s.control.edge_target *= 0.5;
            for ski in &mut s.skis {
                ski.hardness = hardness;
                ski.pose.q = slope * ski.pose.q;
            }
            for part in [&mut s.pelvis, &mut s.upper]
                .into_iter()
                .chain(&mut s.boots)
            {
                part.p = slope * part.p;
                part.q = slope * part.q;
            }
            for frame in 0..60 {
                s.tick += 1;
                s.time += view.dt;
                let pose = anim.update(&s, &view);
                if frame < 30 {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                let q = |b| sk.world_bone_rotation(b, &pose.bones);
                let span = at(Bone::HandL).distance(at(Bone::HandR));
                assert!(span < 0.95 * sk.scale, "turn {turn}, wrist span {span}");
                for (shoulder, elbow, wrist, pole) in [
                    (Bone::UpperArmL, Bone::ForearmL, Bone::HandL, Bone::PoleL),
                    (Bone::UpperArmR, Bone::ForearmR, Bone::HandR, Bone::PoleR),
                ] {
                    let arm = at(elbow) - at(shoulder);
                    let bend = arm.angle_between(at(wrist) - at(elbow)).to_degrees();
                    assert!(bend > 30., "{elbow:?} flexion {bend} degrees");
                    let drop = -arm.dot(q(Bone::Spine3) * DVec3::Y);
                    assert!(drop > 0.16 * sk.scale, "{elbow:?} drop {drop}");
                    let grip = at(wrist) + q(wrist) * sk.local_offset(wrist, pole);
                    assert!(grip.distance(at(pole)) < 1e-5);
                }
            }
        }
    }
}

const ARMS: [[Bone; 5]; 2] = {
    use Bone::*;
    [
        [UpperArmL, ForearmL, HandL, FistL, PoleL],
        [UpperArmR, ForearmR, HandR, FistR, PoleR],
    ]
};

fn bank_pose(s: &mut Snapshot, slope: DQuat) {
    for part in [&mut s.pelvis, &mut s.upper]
        .into_iter()
        .chain(&mut s.boots)
        .chain(s.skis.iter_mut().map(|ski| &mut ski.pose))
    {
        part.p = slope * part.p;
        part.q = slope * part.q;
    }
}

#[test]
fn empty_hands_hang_at_rest_and_balance_beside_the_hips_in_a_turn() {
    use super::look::Part;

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
        anim.requested.part_mut(Part::Poles).style = super::people::NO_POLES;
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
        anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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
fn an_empty_glove_brushes_the_snow_before_the_fall() {
    for (side, sign) in [1., -1.].into_iter().enumerate() {
        for hz in [30, 60, 120, 240] {
            let view = AnimView {
                dt: 1. / f64::from(hz),
                ..flat()
            };
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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
        anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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
        anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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
            anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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
fn empty_hands_clear_both_thighs_when_running_switch_at_speed() {
    let grade: f64 = -0.50;
    let slope = DQuat::from_rotation_x(grade);
    let view = AnimView {
        ground: &|_, z| -z * grade.tan(),
        ..flat()
    };
    for side in [-1., 1.] {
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
        anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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
                        assert!(gap > 0.18, "side {side}, {wrist:?} to {hip:?}: {gap} m");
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
        anim.requested.part_mut(super::look::Part::Poles).style = super::people::NO_POLES;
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

fn held_pole(sk: &Skeleton, pose: &crate::mesh::SkinPose, side: usize) -> [DVec3; 2] {
    let [arm, elbow, wrist, fist, pole] = ARMS[side];
    let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
    let q = |b| sk.world_bone_rotation(b, &pose.bones);
    let grip = at(pole);
    let axis = q(pole) * DVec3::NEG_Y;
    let tip = grip + axis * sk.pole_len;
    assert!(grip.distance(at(wrist) + q(wrist) * sk.local_offset(wrist, pole)) < 1e-5);
    assert!(
        axis.dot(q(fist) * DVec3::NEG_Z) > 0.999,
        "{pole:?} rolled out of the glove"
    );
    let start = grip + axis * 0.12;
    for (a, b, radius) in [(arm, elbow, 0.075), (elbow, wrist, 0.06)] {
        let (u, v) = firn_sim::math::closest([start, tip], [at(a), at(b)]);
        let gap = start.lerp(tip, u).distance(at(a).lerp(at(b), v));
        assert!(gap > radius, "{pole:?} to {a:?} {gap}");
    }
    [grip, tip]
}

// The outside pole used to pass through a sleeve as the hands came
// together on a steep pitch. Measure the shaft beyond the handle.
#[test]
fn a_high_tuck_keeps_the_grips_below_the_chin_and_the_shafts_outside_the_sleeves() {
    for sign in [-1., 1.] {
        let angle = 0.65_f64;
        let slope = DQuat::from_rotation_x(angle);
        let normal = slope * DVec3::Y;
        let forward = slope * DVec3::Z;
        let view = AnimView {
            ground: &|_, z| -z * angle.tan(),
            ..flat()
        };
        let mut s = on_snow(sign * 0.12);
        s.pelvis.p = DVec3::new(-sign * 0.06, 0.84, -0.19);
        s.pelvis.q *= DQuat::from_rotation_x(-0.13);
        s.upper = Pose::new(
            s.pelvis.p + DVec3::new(0., 0.38, 0.10),
            DQuat::from_rotation_x(0.33),
        );
        s.velocity = forward * 33.;
        s.control.tuck = 0.85;
        s.control.effort = 0.4;
        for ski in &mut s.skis {
            ski.hardness = 0.14;
        }
        bank_pose(&mut s, slope);
        for worn in [0., 1.] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.worn = worn;
            for frame in 0..72 {
                s.time += view.dt;
                s.tick += 1;
                let pose = anim.update(&s, &view);
                if frame < 48 {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                for (side, [_, elbow, _, _, pole]) in ARMS.into_iter().enumerate() {
                    let [grip, tip] = held_pole(sk, &pose, side);
                    let reach = grip - at(Bone::Head);
                    assert!(
                        reach.dot(forward) > 0.24 && (-0.23..-0.04).contains(&reach.dot(normal)),
                        "{pole:?} reach {reach:?}"
                    );
                    assert!(grip.y > at(elbow).y - 0.06, "{pole:?} dropped below elbow");
                    assert!(tip.dot(normal) > 0.15);
                }
            }
        }
    }
}

// A full tuck in Helmet extends the arms far enough for the trailing
// shafts to fold the knuckles back over the cuffs.
#[test]
fn helmet_tuck_keeps_the_thumbs_up_and_the_grips_seated_through_release() {
    let angle = 16.7_f64.to_radians();
    let slope = DQuat::from_rotation_x(angle);
    let up = slope * DVec3::Y;
    for hz in [60, 240] {
        let view = AnimView {
            ground: &|_, z| -z * angle.tan(),
            dt: 1. / f64::from(hz),
            ..flat()
        };
        let mut s = on_snow(0.);
        bank_pose(&mut s, slope);
        s.velocity = slope * DVec3::Z * 21.56;
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.fit(super::look::Body {
            height: 11,
            ..Default::default()
        });
        anim.worn = 1.;
        let mut previous = [None; 2];
        for frame in 0..=2 * hz {
            s.time += view.dt;
            s.tick += 1;
            let released = f64::from((frame - hz).max(0)) * view.dt;
            s.control.tuck = (-released / 0.15).exp();
            let pose = anim.update(&s, &view);
            if frame < hz {
                continue;
            }
            let sk = anim.skeleton();
            let q = |b| sk.world_bone_rotation(b, &pose.bones);
            for (side, [_, _, wrist, fist, pole]) in ARMS.into_iter().enumerate() {
                let fingers = q(fist);
                let cap = q(pole) * DVec3::Y;
                if frame == hz {
                    let [_, tip] = held_pole(sk, &pose, side);
                    let clearance = tip.dot(up);
                    let curl = q(wrist).angle_between(fingers);
                    assert!(
                        cap.dot(up) > 0.35 && curl < 0.27 && clearance > 0.15,
                        "{wrist:?} cap {}, curl {curl}, clearance {clearance}",
                        cap.dot(up)
                    );
                }
                assert!(
                    cap.dot(fingers * DVec3::Z) > 0.999,
                    "{fist:?} at {released}"
                );
                if let Some(last) = previous[side].replace(fingers) {
                    let speed = fingers.angle_between(last) / view.dt;
                    assert!(speed < 10., "{fist:?} {speed} rad/s at {released}");
                }
            }
        }
    }
}

// A slow traverse in soft snow can put the uphill shoulder close to
// the surface. The basket still needs a place to rest beside the skis.
#[test]
fn the_uphill_arm_folds_over_a_resting_pole_on_either_edge() {
    for side in [-1., 1.] {
        let angle = side * 0.92_f64;
        let slope = DQuat::from_rotation_z(angle);
        let up = slope * DVec3::Y;
        let view = AnimView {
            ground: &|x, _| angle.tan() * x,
            ..flat()
        };
        let mut s = on_snow(-side * 0.87);
        s.velocity = 0.25 * DVec3::Z;
        s.pelvis = Pose::new(
            DVec3::new(0.48 * side, 0.18, -0.28),
            DQuat::from_rotation_x(0.12) * DQuat::from_rotation_z(-0.71 * side),
        );
        s.upper = Pose::new(
            s.pelvis.p + DVec3::new(0.18 * side, 0.30, 0.17),
            DQuat::from_rotation_z(-0.48 * side) * DQuat::from_rotation_x(0.62),
        );
        for (i, sign) in [1., -1.].into_iter().enumerate() {
            let ski = &mut s.skis[i];
            ski.hardness = 0.52;
            ski.sinkage = 0.22;
            s.boots[i].p = DVec3::new(0.14 * sign, -0.13, 0.04 * side * sign);
            ski.pose.p = s.boots[i].p - ski.pose.q * DVec3::Y * 0.14;
        }
        bank_pose(&mut s, slope);
        let index = usize::from(side < 0.);
        let [arm, elbow, _, _, pole] = ARMS[index];
        let knee = if side > 0. {
            Bone::ShankL
        } else {
            Bone::ShankR
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        for frame in 0..72 {
            s.time += view.dt;
            s.tick += 1;
            let pose = anim.update(&s, &view);
            if frame < 48 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let [grip, tip] = held_pole(sk, &pose, index);
            let height = grip.dot(up);
            let drop = at(arm).y - at(elbow).y;
            let reach = grip.z - at(arm).z;
            assert!(height > 0.13, "{pole:?} clearance {height}");
            assert!(drop > 0.06, "{arm:?} drop {drop}");
            assert!(reach > 0.20, "{pole:?} reach {reach}");
            assert!(tip.dot(up).abs() < 0.05, "{pole:?} tip {tip:?}");
            let thigh = [at(Bone::Pelvis), at(knee)];
            let (u, v) = firn_sim::math::closest([grip, tip], thigh);
            let gap = grip.lerp(tip, u).distance(thigh[0].lerp(thigh[1], v));
            assert!(gap > 0.125, "{pole:?} to {knee:?} {gap}");
        }
    }
}

#[test]
fn balance_and_tuck_change_the_rendered_pose() {
    let settled = |edge, tuck| {
        let mut s = on_snow(0.);
        s.control.edge_target = edge;
        s.control.tuck = tuck;
        let mut anim = Animator::new(&CharacterTuning::default());
        for _ in 0..59 {
            anim.update(&s, &flat());
        }
        let pose = anim.update(&s, &flat());
        let position = |b| {
            anim.skeleton()
                .world_bone_position(b, pose.origin, &pose.bones)
        };
        if tuck > 0.99 {
            let chest = Pose::new(
                position(Bone::Spine3),
                anim.skeleton()
                    .world_bone_rotation(Bone::Spine3, &pose.bones),
            );
            for elbow in [Bone::ForearmL, Bone::ForearmR] {
                let p = chest.inv_point(position(elbow));
                assert!(p.x.abs() > 0.19 && p.z > 0.18, "elbow inside jacket {p:?}");
            }
        }
        [
            position(Bone::HandL),
            position(Bone::HandR),
            position(Bone::Head),
        ]
    };
    let [l, r, head] = settled(0., 0.);
    let [left, right, _] = settled(0.65, 0.);
    assert!(left.x > l.x + 0.05 && right.y > r.y + 0.05);
    let [l, r, low] = settled(0., 1.);
    assert!(low.y < head.y - 0.12 && (l - r).length() < 0.30);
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
fn held_controls_remain_visible_after_cruise_adapts() {
    use firn_sim::{
        input::{Buttons, InputFrame},
        sim::{Sim, Spawn},
        snow::SnowPreset,
        terrain::Terrain,
        test_hill::Plane,
    };

    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let n = hill.surface(0., 0.).normal();
    let view = AnimView {
        dt: 0.016,
        look_ahead: None,
        ground: &|x, z| hill.height(x, z),
    };
    let pose = |stance, extend, flex| {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::Z,
                speed: 10.,
                ..Spawn::default()
            },
            Default::default(),
        );
        let mut anim = Animator::new(&CharacterTuning::default());
        let held =
            InputFrame::from_axes(0., stance, 0., flex, Buttons::default()).with_body(extend, 0.);
        let mut height = 0.;
        let mut pitch = 0.;
        let mut knee = 0.;
        // Allow three time constants for the cruise correction to settle.
        for frame in 0..200 {
            let input = if frame < 45 {
                InputFrame::default()
            } else {
                held
            };
            for _ in 0..16 {
                sim.step(&hill, &input);
            }
            let snap = sim.snapshot();
            assert_eq!(snap.mode, SkierMode::Skiing);
            let pose = anim.update(snap, &view);
            if frame >= 180 {
                let skel = anim.skeleton();
                let hips = skel.world_bone_position(Bone::Pelvis, pose.origin, &pose.bones);
                let feet = 0.5 * (snap.boots[0].p + snap.boots[1].p);
                let chest = skel.world_bone_rotation(Bone::Spine3, &pose.bones) * DVec3::Y;
                let thigh = skel.world_bone_rotation(Bone::ThighL, &pose.bones);
                let shin = skel.world_bone_rotation(Bone::ShankL, &pose.bones);
                knee += thigh.angle_between(shin).to_degrees() / 20.;
                height += (hips - feet).dot(n) / 20.;
                pitch += chest.dot(DVec3::X.cross(n)).asin().to_degrees() / 20.;
            }
        }
        (height, pitch, knee)
    };
    let (rest, _, relaxed) = pose(0., 0., 0.);
    let (up, _, extended) = pose(0., 1., 0.);
    let (down, _, flexed) = pose(0., 0., 1.);
    let (_, fore, _) = pose(1., 0., 0.);
    let (_, aft, _) = pose(-1., 0., 0.);
    eprintln!(
        "held hips {down:.3} / {rest:.3} / {up:.3} m, knees {flexed:.1} / {relaxed:.1} / {extended:.1} deg, chest {aft:.1} to {fore:.1} deg"
    );
    assert!(up - rest > 0.025 && rest - down > 0.07);
    assert!(extended < relaxed - 8. && flexed > relaxed + 15.);
    assert!(fore - aft > 10.);
}

#[test]
fn real_turns_and_tuck_keep_boot_frames_locked() {
    use firn_sim::{
        pilot::{Pilot, Plan},
        sim::{Sim, Spawn},
        terrain::Terrain,
        test_hill::{Lane, TestHill},
    };
    let hill = TestHill::default();
    let mut peak = 0.0_f64;
    for plan in [
        Plan::Links {
            stick: 0.6,
            across: 0.4,
        },
        Plan::Schuss,
    ] {
        let mut pilot = Pilot::new(plan, 42);
        let mut sim = Sim::new(
            &hill,
            Spawn {
                x: Lane::Groomed.centre(),
                z: 45.,
                speed: 10.,
                heading: DVec3::Z,
            },
            Default::default(),
        );
        let mut anim = Animator::new(&CharacterTuning::default());
        for frame in 0..150 {
            for _ in 0..16 {
                let input = pilot.drive(&sim, &hill);
                sim.step(&hill, &input);
            }
            let s = sim.snapshot();
            assert_ne!(s.mode, SkierMode::Crashed);
            let pose = anim.update(
                s,
                &AnimView {
                    dt: 0.016,
                    look_ahead: None,
                    ground: &|x, z| hill.height(x, z),
                },
            );
            let skel = anim.skeleton();
            for (i, bone) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
                let pos = skel.world_bone_position(bone, pose.origin, &pose.bones);
                let angle = skel
                    .world_bone_rotation(bone, &pose.bones)
                    .angle_between(s.boots[i].q);
                let error = (pos - s.boots[i].p).length();
                peak = peak.max(error);
                assert!(
                    error < 0.001 && angle < 0.001,
                    "{plan:?} frame {frame} boot {i}: {error} m, {angle} rad"
                );
            }
        }
    }
    eprintln!("600 live boot samples, peak error {peak} m");
}

#[test]
fn poles_ride_clear_of_the_snow_until_one_is_dragged() {
    let heights = |speed: f64, pull: f64| {
        let mut s = on_snow(0.);
        s.velocity = DVec3::Z * speed;
        s.control.pole = pull;
        let mut anim = Animator::new(&CharacterTuning::default());
        for _ in 0..59 {
            anim.update(&s, &flat());
        }
        let pose = anim.update(&s, &flat());
        let skel = anim.skeleton();
        [Bone::PoleL, Bone::PoleR].map(|pole| {
            let grip = skel.world_bone_position(pole, pose.origin, &pose.bones);
            (grip - skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y * skel.pole_len).y
        })
    };
    for speed in [4., 12., 25.] {
        for up in heights(speed, 0.) {
            assert!((0.08..0.6).contains(&up), "{up:.3} m up at {speed} m/s");
        }
        let [left, right] = heights(speed, 40.);
        assert!(left > 0.08 && right.abs() < 0.01, "{left:.3} {right:.3}");
        let [left, right] = heights(speed, -40.);
        assert!(right > 0.08 && left.abs() < 0.01, "{left:.3} {right:.3}");
    }
}

/// Pushing off has to show: hands from in front of the hips to behind them,
/// with both tips in the snow.
#[test]
fn a_push_drives_both_hands_past_the_hips() {
    for hz in [30, 60, 120] {
        let frame = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for speed in [0., 2., 6.] {
            let mut s = on_snow(0.);
            s.velocity = DVec3::Z * speed;
            let mut anim = Animator::new(&CharacterTuning::default());
            for _ in 0..hz {
                anim.update(&s, &frame);
            }
            let mut high = 0.;
            for i in 1..=hz / 2 {
                s.control.stroke = 2. * f64::from(i) / f64::from(hz);
                let pose = anim.update(&s, &frame);
                let skel = anim.skeleton();
                let at = |bone| skel.world_bone_position(bone, pose.origin, &pose.bones);
                let hips = at(Bone::Pelvis).y;
                if i == 1 {
                    high = hips;
                } else if i == hz / 3 {
                    let dip = high - hips;
                    assert!((0.02..0.05).contains(&dip), "{hz} Hz, dip {dip} m");
                }
                for (hand, pole) in [(Bone::HandL, Bone::PoleL), (Bone::HandR, Bone::PoleR)] {
                    let ahead = at(hand).z - at(Bone::Pelvis).z;
                    if i == (hz + 6) / 12 {
                        assert!(
                            ahead > 0.25,
                            "{hand:?} reach {ahead} m at {speed} m/s, {hz} Hz"
                        );
                    }
                    if i == hz / 2 {
                        assert!(
                            ahead < 0.,
                            "{hand:?} finish {ahead} m at {speed} m/s, {hz} Hz"
                        );
                    }
                    // The first 100 ms are the swing down into contact.
                    if i * 10 >= hz {
                        let axis = skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y;
                        let tip = at(pole) - axis * skel.pole_len;
                        assert!(
                            tip.y.abs() < 0.006,
                            "{pole:?} tip {tip:?} at {speed} m/s, {hz} Hz frame {i}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn ponytail_drapes_in_switch_and_streams_in_a_tuck() {
    let mut s = on_snow(0.);
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut tip = DVec3::ZERO;
    for frame in 0..180 {
        s.time = f64::from(frame) / 60.;
        s.velocity = DVec3::Z * if frame < 90 { -13.4 } else { 24. };
        s.control.tuck = if frame < 90 { 0. } else { 1. };
        let pose = anim.update(&s, &flat());
        let skel = anim.skeleton();
        let at = |bone| skel.world_bone_position(bone, pose.origin, &pose.bones);
        let end = at(Bone::Hair2)
            - skel.world_bone_rotation(Bone::Hair2, &pose.bones) * DVec3::Y * 0.085 * skel.scale;
        let prev = tip;
        tip = (end - at(Bone::Hair0)) / skel.scale;
        if (60..90).contains(&frame) {
            assert!(tip.y < -0.18, "switch frame {frame}: {tip}");
        }
        if frame >= 90 {
            assert!(
                tip.distance(prev) < 0.045,
                "snap at {frame}: {prev} -> {tip}"
            );
        }
    }
    assert!(tip.z < -0.16, "tuck: {tip}");
}

// On level snow the alternating edges of a skating stride can look
// like turns to the pole-plant predictor. Start with a real pivot so
// the animator has to pick up the change of direction itself.
#[test]
fn switch_skating_carries_both_poles_through_the_stride() {
    use firn_sim::{
        input::{Buttons, InputFrame},
        sim::{Sim, Spawn},
        snow::SnowPreset,
        test_hill::Plane,
    };
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    for (turn, hz) in [(-1., 60), (1., 60), (-1., 240), (1., 240)] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                speed: 6.,
                heading: DVec3::Z,
                ..Default::default()
            },
            Default::default(),
        );
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut stepped = [false; 2];
        let mut swing = (f64::INFINITY, f64::NEG_INFINITY);
        let mut last = [None; 2];
        for frame in 0..6250 * hz / 1000 {
            let ms = frame * 1000 / hz;
            let pivot = (450..1950).contains(&ms);
            let side = if (450..550).contains(&ms) { turn } else { 0. };
            let button = if pivot {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let skate = ms >= 2250;
            let go = if skate { 1. } else { 0. };
            let input = InputFrame::from_axes(side, 0., go, 0., button);
            let steps = (frame + 1) * 1000 / hz - ms;
            for _ in 0..steps {
                sim.step(&hill, &input);
            }
            let s = sim.snapshot();
            let view = AnimView {
                dt: f64::from(steps) * 0.001,
                ..flat()
            };
            let pose = anim.update(s, &view);
            if !skate {
                continue;
            }
            assert_eq!(s.mode, SkierMode::Skiing);
            let forward = s.pelvis.forward();
            assert!(s.velocity.dot(forward) < -2.);
            assert_eq!(s.control.stroke, 0.);
            let split = (s.boots[0].p - s.boots[1].p).dot(forward);
            if split.abs() > 0.04 {
                stepped[usize::from(split < 0.)] = true;
            }
            assert_eq!(
                anim.diagnostics().pole_planted,
                [false; 2],
                "pivot {turn}, frame {frame}"
            );
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let gaze = sk.world_bone_rotation(Bone::Head, &pose.bones) * DVec3::Z;
            assert!(
                gaze.dot(s.velocity) > 0.,
                "lost sight of the path at {frame}"
            );
            let lead = usize::from(gaze.dot(s.pelvis.q * DVec3::X) < 0.);
            for (i, [arm, elbow, wrist, _, pole]) in ARMS.into_iter().enumerate() {
                let [grip, tip] = held_pole(sk, &pose, i);
                assert!(tip.y > 0.04, "{pole:?} tip {tip:?} at frame {frame}");
                let upper = at(elbow) - at(arm);
                // As the pushing ski unloads the effort can change in
                // a few milliseconds. The elbow still has to swing.
                if let Some(prev) = last[i].replace(upper) {
                    let rate = upper.distance(prev) / view.dt;
                    assert!(
                        rate < 1.5,
                        "{elbow:?} jumped at {rate} m/s at {ms} ms, {hz} Hz"
                    );
                }
                let bend = upper.angle_between(at(wrist) - at(elbow));
                assert!(bend.to_degrees() > 30., "{arm:?} locked at {frame}");
                if i == lead {
                    assert!(
                        (grip - at(Bone::Pelvis)).dot(forward) < 0.,
                        "{pole:?} led with the wrong hand at {frame}"
                    );
                }
            }
            let reach = (at(Bone::HandL) - at(Bone::HandR)).dot(forward);
            swing = (swing.0.min(reach), swing.1.max(reach));
        }
        assert_eq!(stepped, [true; 2]);
        assert!(swing.1 - swing.0 > 0.15, "stiff arms: {swing:?}");
    }
}

// Starting tails first after a stop, a lingering glance into the last turn
// used to pick the far shoulder and then whip across as the skis came round.
#[test]
fn a_slow_switch_start_looks_toward_the_traverse_on_either_side() {
    for sign in [-1., 1.] {
        for (hz, speed) in [(60, 1.8), (240, 1.8), (60, 1.4)] {
            let view = AnimView {
                dt: 1. / f64::from(hz),
                ..flat()
            };
            let mut s = on_snow(0.);
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut peak = 0_f64;
            let mut last = None;
            let mut worst = 1_f64;
            for frame in 0..=3 * hz {
                s.time = f64::from(frame) * view.dt;
                s.tick = frame as u64;
                let t = s.time - 1.5;
                let away = (t / 0.5).clamp(0., 1.);
                let turn = ((t - 0.9) / 0.6).clamp(0., 1.);
                let angle = sign * 2.7 * (1. - turn);
                s.velocity =
                    DQuat::from_rotation_y(angle) * DVec3::Z * (0.2 + (speed - 0.2) * away);
                s.control.edge_target = if t < 0.35 { sign } else { 0. };
                let pose = anim.update(&s, &view);
                let head = anim.skeleton().world_bone_rotation(Bone::Head, &pose.bones);
                if let Some(previous) = last.replace(head) {
                    peak = peak.max(head.angle_between(previous) / view.dt);
                }
                if (0.9..=1.4).contains(&t) {
                    worst = worst.min((head * DVec3::Z).dot(s.velocity.normalize()));
                }
            }
            assert!(
                worst > 0.5 && peak < 9.5,
                "side {sign}, {hz} Hz, {speed} m/s, gaze dot travel {worst}, peak {peak} rad/s"
            );
        }
    }
}

#[test]
fn steep_descents_keep_the_knees_forward_over_the_cuffs() {
    for (pitch, speed) in [
        (DQuat::from_rotation_x(0.85), 16.),
        (
            DQuat::from_rotation_z(0.65) * DQuat::from_rotation_x(0.45),
            4.,
        ),
    ] {
        let forward = pitch * DVec3::Z;
        let mut s = on_snow(0.);
        s.velocity = forward * speed;
        s.pelvis.p = DVec3::new(0., 0.78, -0.35);
        s.upper.p = s.pelvis.p + DVec3::new(0., 0.36, 0.12);
        s.control.leg_extension = [0.4; 2];
        bank_pose(&mut s, pitch);
        let normal = pitch * DVec3::Y;
        let view = AnimView {
            ground: &|x, z| -(normal.x * x + normal.z * z) / normal.y,
            ..flat()
        };
        for height in [0, 8, 15] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.fit(super::look::Body {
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
fn switch_follows_a_committed_turn_or_the_downhill_side_of_a_traverse() {
    for hz in [30, 60, 240] {
        let view = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for traverse in [false, true] {
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut last = None;
            let mut peak = 0_f64;
            let mut crosses = 0;
            let mut side = 0.;
            for frame in 0..hz * 4 {
                let t = f64::from(frame) * view.dt;
                // Reverse briefly, then make two real changes of direction.
                let sign = if (1.0..1.1).contains(&t) || (1.4..2.7).contains(&t) {
                    -1.
                } else {
                    1.
                };
                let mut s = on_snow(0.);
                s.time = t;
                s.velocity = DVec3::NEG_Z * 22.;
                s.control.stick = if traverse { 0. } else { -sign };
                for ski in &mut s.skis {
                    ski.pose.q = DQuat::from_rotation_z(-sign * 0.48);
                    ski.edge_angle = if traverse { 0. } else { -sign * 0.48 };
                }
                let pose = anim.update(&s, &view);
                let rot = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
                let head = rot(Bone::Head);
                if let Some(previous) = last.replace(head) {
                    peak = peak.max(head.angle_between(previous) / view.dt);
                }
                let gaze = (head * DVec3::Z).x;
                if gaze.abs() > 0.5 && side != gaze.signum() {
                    if side != 0. {
                        crosses += 1;
                    }
                    side = gaze.signum();
                }
                if (0.9..1.4).contains(&t) || (2.45..2.7).contains(&t) || t >= 3.75 {
                    let expected = if t < 1.4 { 1. } else { sign };
                    assert!(
                        gaze * expected > 0.6 && (rot(Bone::Spine3) * DVec3::Z).x * expected > 0.4,
                        "{hz} Hz traverse {traverse} at {t}, gaze {gaze}"
                    );
                }
            }
            assert_eq!(crosses, 2);
            assert!(peak < 9.5, "{hz} Hz traverse {traverse}, peak {peak} rad/s");
        }
    }
}

#[test]
fn a_small_drift_each_way_in_switch_keeps_the_same_shoulder() {
    let mut s = on_snow(0.);
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut side = 0.;
    for frame in 0..180 {
        s.time = f64::from(frame) / 60.;
        s.velocity = DVec3::new((s.time * 12.).cos() * 0.36, 0., -16.);
        let pose = anim.update(&s, &flat());
        let facing = anim.skeleton().world_bone_rotation(Bone::Head, &pose.bones) * DVec3::Z;
        if frame == 48 {
            side = facing.x.signum();
        }
        if frame >= 48 {
            assert!(
                facing.x * side > 0.6,
                "shoulder changed at {frame}: {facing}"
            );
        }
    }
}

#[test]
fn a_pole_push_recovers_without_whipping_the_basket_past_the_skier() {
    let mut s = on_snow(0.);
    s.velocity = DVec3::Z * 2.;
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut previous = None::<[DVec3; 2]>;
    for i in 0..135 {
        s.time = f64::from(i) / 60.;
        s.control.stroke = if (60..90).contains(&i) {
            f64::from(i - 59) / 30.
        } else {
            0.
        };
        let pose = anim.update(&s, &flat());
        let skel = anim.skeleton();
        let tips = [Bone::PoleL, Bone::PoleR].map(|pole| {
            skel.world_bone_position(pole, pose.origin, &pose.bones)
                - skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y * skel.pole_len
        });
        if i >= 60 {
            for (a, b) in previous.unwrap().into_iter().zip(tips) {
                assert!(
                    a.distance(b) < 0.30,
                    "basket travelled {} m at frame {i}",
                    a.distance(b)
                );
            }
        }
        previous = Some(tips);
    }
}

/// The mesh is made for the body and the skis that a new player gets.
#[test]
fn the_first_skier_has_the_bones_of_the_first_mesh() {
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.update(&on_snow(0.), &flat());
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let made = Skeleton::fitted([ski.tail(), ski.tip()], Look::default().body);
    for (bone, (has, made)) in Bone::ALL
        .into_iter()
        .zip(anim.skeleton().bind.iter().zip(&made.bind))
    {
        assert!(
            has.p.distance(made.p) < 1e-9,
            "{bone:?}: {} for {}",
            has.p,
            made.p
        );
    }
}

/// Snow and pole plants of the run before stay behind, also when the body changes with it.
#[test]
fn a_restart_in_another_body_starts_afresh() {
    for back in [false, true] {
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut s = on_snow(0.);
        s.tick = 500;
        s.mode = SkierMode::Crashed;
        s.events.push(SimEvent::Crash { energy: 12000. });
        anim.update(&s, &flat());
        s.mode = SkierMode::Skiing;
        for i in 0..40 {
            s.tick += 16;
            s.events = match i {
                20 => vec![SimEvent::EdgeChange { right: true }],
                _ => vec![],
            };
            let pose = anim.update(&s, &flat());
            assert!(pose.packed_snow > 0.2);
            if anim.diagnostics().pole_planted[1] {
                break;
            }
        }
        assert!(anim.diagnostics().pole_planted[1]);
        anim.requested.body.height = 2;
        s.events.clear();
        if back {
            s.tick = 100;
        } else {
            s.tick += 16;
            s.events.push(SimEvent::Restart);
        }
        let pose = anim.update(&s, &flat());
        assert_eq!(pose.packed_snow, 0., "back in time: {back}");
        assert_eq!(anim.diagnostics().pole_planted, [false; 2]);
    }
}

/// Going for speed from turn to turn the poles stay along the body. The player saw them flick
/// forward at every change of edge.
#[test]
fn no_pole_is_planted_between_turns_at_full_go() {
    for (tuck, planted) in [(0., true), (0.3, false)] {
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut s = on_snow(0.);
        s.control.tuck = tuck;
        let mut touched = false;
        for i in 0..60 {
            s.tick += 16;
            s.events = match i {
                20 => vec![SimEvent::EdgeChange { right: true }],
                _ => vec![],
            };
            anim.update(&s, &flat());
            touched |= anim.diagnostics().pole_planted[1];
        }
        assert_eq!(touched, planted, "tuck {tuck}");
    }
}

#[test]
fn settling_the_skis_does_not_call_for_a_pole_plant() {
    for hz in [30, 60, 120, 240] {
        let view = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        // The last sample in flight, a landing wholly between pictures,
        // or the end of a double pole push.
        for (mode, stroke, landed) in [
            (SkierMode::Airborne, 0., false),
            (SkierMode::Skiing, 0., true),
            (SkierMode::Skiing, 1.9, false),
        ] {
            for right in [false, true] {
                let mut anim = Animator::new(&CharacterTuning::default());
                let mut s = on_snow(0.);
                let side = if right { 1. } else { -1. };
                s.mode = mode;
                s.velocity = DVec3::Z * 20.;
                s.control.stroke = stroke;
                s.control.edge_target = -side * 0.18;
                anim.update(&s, &view);
                s.mode = SkierMode::Skiing;
                s.control.stroke = 0.;
                for i in 0..hz / 2 {
                    s.tick += 1;
                    s.time += view.dt;
                    // Both edges flatten briefly and then bite on the same side.
                    let peak = if stroke > 0. { 0.13 } else { 0.06 };
                    let dip = (1. - (s.time - peak).abs() / 0.06).max(0.);
                    s.control.edge_target = side * (0.21 * dip - 0.18);
                    if i == 0 && landed {
                        s.events.push(SimEvent::Landing { speed: 1. });
                    }
                    anim.update(&s, &view);
                    s.events.clear();
                    assert_eq!(
                        anim.diagnostics().pole_planted,
                        [false; 2],
                        "{hz} Hz, {mode:?}, stroke {stroke}, landed {landed}, t={}",
                        s.time,
                    );
                }
            }
        }
    }
}

#[test]
fn a_real_edge_change_at_touchdown_still_gets_a_plant() {
    for right in [false, true] {
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut s = on_snow(0.);
        s.mode = SkierMode::Airborne;
        anim.update(&s, &flat());
        s.mode = SkierMode::Skiing;
        s.events.push(SimEvent::Landing { speed: 1. });
        s.events.push(SimEvent::EdgeChange { right });
        let mut planted = [false; 2];
        for _ in 0..20 {
            s.tick += 1;
            anim.update(&s, &flat());
            s.events.clear();
            for (seen, down) in planted.iter_mut().zip(anim.diagnostics().pole_planted) {
                *seen |= down;
            }
        }
        assert_eq!(planted, [!right, right]);
    }
}
