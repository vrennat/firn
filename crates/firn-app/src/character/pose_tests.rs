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

fn on_snow(turn: f64) -> Snapshot {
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
        let held = InputFrame::from_axes(0., stance, extend, flex, Buttons::default());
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

/// Hands and knees of one frame of a flight, seen from the chest.
struct Aloft {
    /// Left and right hand from the chest: left, up, forward.
    hands: [DVec3; 2],
    /// Pole tips from the hands, seen from the hips.
    poles: [DVec3; 2],
    /// Bend of the left knee, rad.
    knee: f64,
    /// Straight down is -1.
    gaze: f64,
}

/// Falls from `height` metres and gives every frame until the snow. `touch`
/// changes what the sim reports.
fn fly(height: f64, touch: impl Fn(u64, &mut Snapshot)) -> Vec<Aloft> {
    let mut anim = Animator::new(&CharacterTuning::default());
    let view = flat();
    for i in 0..60 {
        let mut s = on_snow(0.);
        s.tick = i;
        s.time = i as f64 * view.dt;
        anim.update(&s, &view);
    }
    let mut frames = vec![];
    for i in 1.. {
        let t = i as f64 * view.dt;
        let up = height - 4.905 * t * t;
        if up <= 0. {
            break;
        }
        let mut s = on_snow(0.);
        s.mode = SkierMode::Airborne;
        s.tick = 60 + i;
        s.time = 1. + t;
        s.velocity.y = -9.81 * t;
        let shift = DVec3::Y * up;
        s.pelvis.p += shift;
        s.upper.p += shift;
        s.boots.iter_mut().for_each(|b| b.p += shift);
        s.skis.iter_mut().for_each(|k| k.pose.p += shift);
        touch(i, &mut s);
        let pose = anim.update(&s, &view);
        let skel = anim.skeleton();
        let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let turned = |b| skel.world_bone_rotation(b, &pose.bones);
        let (chest, hips) = (turned(Bone::Spine3), turned(Bone::Pelvis));
        let hand = |b| chest.conjugate() * (at(b) - at(Bone::Spine3));
        let pole = |b| hips.conjugate() * (turned(b) * DVec3::NEG_Y);
        frames.push(Aloft {
            hands: [hand(Bone::HandL), hand(Bone::HandR)],
            poles: [pole(Bone::PoleL), pole(Bone::PoleR)],
            knee: hinge(turned(Bone::ThighL), turned(Bone::ShankL)),
            gaze: (turned(Bone::Head) * DVec3::Z).y,
        });
    }
    frames
}

fn hinge(a: DQuat, b: DQuat) -> f64 {
    (a * DVec3::Y).dot(b * DVec3::Y).clamp(-1., 1.).acos()
}

#[test]
fn a_long_flight_is_compact_and_opens_for_the_snow() {
    let frames = fly(20., |_, _| {});
    let first = &frames[2];
    // 1.2 s up, 0.8 s before the snow.
    let middle = &frames[72];
    let last = frames.last().unwrap();
    for (i, sign) in [(0, 1.), (1, -1.)] {
        let hand = middle.hands[i];
        assert!(sign * hand.x < 0.40, "arms out like a scarecrow: {hand}");
        assert!(hand.y < -0.10 && hand.z > 0.20, "low in front: {hand}");
        let pole = middle.poles[i];
        assert!(pole.z < -0.6 && pole.y < -0.2, "trails behind: {pole}");
        assert!((sign * pole.x).abs() < 0.35, "close to the body: {pole}");
        let open = sign * (last.hands[i].x - hand.x);
        assert!(open > 0.06, "opens for the landing: {open:.3}");
    }
    let bend = |f: &Aloft| f.knee.to_degrees();
    assert!(bend(middle) > bend(first) + 25., "knees come up");
    assert!(bend(last) < bend(middle) - 25., "legs reach for the snow");
    assert!(middle.gaze < -0.35, "eyes on the landing: {}", middle.gaze);
}

#[test]
fn a_little_hop_is_no_flight() {
    let frames = fly(0.8, |_, _| {});
    let knees = frames.iter().map(|f| f.knee.to_degrees());
    let (low, high) = knees.fold((f64::MAX, 0_f64), |(l, h), k| (l.min(k), h.max(k)));
    assert!(
        high - low < 16.,
        "legs pump on a small hop: {low} to {high}"
    );
}

#[test]
fn hands_are_quiet_in_the_air_until_balance_is_lost() {
    // The strain on legs without snow under them jumps from frame to frame.
    let noisy = fly(20., |i, s| {
        s.control.effort = if i % 9 < 3 { 1. } else { 0.2 };
        s.control.edge_target = 0.4 * (i as f64 * 0.9).sin();
    });
    let calm = &noisy[60..90];
    for pair in calm.windows(2) {
        for i in 0..2 {
            let speed = (pair[1].hands[i] - pair[0].hands[i]).length() * 60.;
            assert!(speed < 0.45, "hands shake at {speed:.2} m/s");
        }
    }
    let wide = |f: &Aloft| f.hands[0].x - f.hands[1].x;
    let widest = |frames: &[Aloft]| frames.iter().map(wide).fold(0., f64::max);
    let lost = fly(20., |_, s| {
        let over = DQuat::from_rotation_z(1.25);
        let hips = s.pelvis.p;
        s.pelvis.q = over * s.pelvis.q;
        for pose in [&mut s.upper].into_iter().chain(&mut s.boots) {
            pose.p = hips + over * (pose.p - hips);
            pose.q = over * pose.q;
        }
        for ski in &mut s.skis {
            ski.pose.p = hips + over * (ski.pose.p - hips);
            ski.pose.q = over * ski.pose.q;
        }
    });
    let (calm, lost) = (widest(calm), widest(&lost[60..90]));
    assert!(lost > calm + 0.15, "arms fight for balance: {calm} {lost}");
}

/// Pushing off has to show: hands from in front of the hips to behind them,
/// with both tips in the snow.
#[test]
fn a_push_drives_both_hands_past_the_hips() {
    let mut s = on_snow(0.);
    s.velocity = DVec3::Z * 2.;
    let mut anim = Animator::new(&CharacterTuning::default());
    for _ in 0..60 {
        anim.update(&s, &flat());
    }
    let mut seen = vec![];
    for i in 1..=30 {
        s.control.stroke = f64::from(i) / 30.;
        let pose = anim.update(&s, &flat());
        let skel = anim.skeleton();
        let at = |bone| skel.world_bone_position(bone, pose.origin, &pose.bones);
        let hips = at(Bone::Pelvis).z;
        let hands = [Bone::HandL, Bone::HandR].map(|hand| at(hand).z - hips);
        let tips = [Bone::PoleL, Bone::PoleR].map(|pole| {
            (at(pole) - skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y * skel.pole_len).y
        });
        seen.push((hands, tips));
    }
    let (first, last) = (seen[4], seen[29]);
    println!(
        "hands from {:.2?} to {:.2?} m ahead of the hips",
        first.0, last.0
    );
    for side in 0..2 {
        assert!(first.0[side] > 0.25 && last.0[side] < 0.0);
        for (_, tips) in &seen[5..] {
            assert!(
                tips[side].abs() < 0.03,
                "tip {:.3} m off the snow",
                tips[side]
            );
        }
    }
}
