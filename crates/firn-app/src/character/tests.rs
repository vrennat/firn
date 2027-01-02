//! Stage 7 verification tests (SPEC section 16).

use firn_sim::demo::DemoSim;
use firn_sim::math::Pose;
use firn_sim::snapshot::{RAGDOLL_BODIES, RagdollBone, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::{Lane, TestHill};
use glam::{DQuat, DVec3, Mat3, Mat4};

use super::CharacterTuning;
use super::animate::{AnimView, Animator};
use super::joints::hinge_bend_angle;
use super::skeleton::Bone;

fn assert_rigid_matrix(m: Mat4, label: &str) {
    let cols = m.to_cols_array_2d();
    for c in 0..4 {
        for r in 0..4 {
            assert!(
                cols[c][r].is_finite(),
                "{label}: non-finite entry ({r},{c})"
            );
        }
    }
    assert!(
        (cols[0][3]).abs() < 1e-5
            && (cols[1][3]).abs() < 1e-5
            && (cols[2][3]).abs() < 1e-5
            && (cols[3][3] - 1.0).abs() < 1e-5,
        "{label}: bottom row not [0,0,0,1]: [{}, {}, {}, {}]",
        cols[0][3],
        cols[1][3],
        cols[2][3],
        cols[3][3]
    );
    let r = Mat3::from_mat4(m);
    let rt_r = r.transpose() * r;
    let id = Mat3::IDENTITY;
    for c in 0..3 {
        for row in 0..3 {
            let err = (rt_r.col(c)[row] - id.col(c)[row]).abs();
            assert!(err < 1e-3, "{label}: R^T R not identity (err={err})");
        }
    }
    let det = r.determinant();
    assert!(
        (det - 1.0).abs() < 1e-3,
        "{label}: determinant not +1 (det={det})"
    );
}

#[test]
fn stage7_demo_60s_foot_lock_limits_continuity_and_rigidity() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let hill = TestHill::default();
    let mut sim = DemoSim::new(Lane::Groomed.centre(), 30.0, 14.0);

    // Warm up one sim tick so Snapshot is populated.
    sim.step(&hill);

    let ground = |x: f64, z: f64| hill.height(x, z);
    let dt = 1.0 / 60.0;
    let total_frames = 3_600usize; // 60 seconds at 60 Hz
    let ticks_per_frame = 17usize; // ~16.7 ms

    let mut max_foot_err = 0.0f64;
    let mut max_knee_accel = 0.0f64;
    let mut max_elbow_accel = 0.0f64;
    let mut plant_count = 0usize;
    let mut prev_planted = [false; 2];

    let mut prev_knee = [[0.0f64; 2]; 2]; // [hist_idx][side]
    let mut prev_elbow = [[0.0f64; 2]; 2];
    let lim = anim.skeleton().limits;

    for frame in 0..total_frames {
        for _ in 0..ticks_per_frame {
            sim.step(&hill);
        }
        let snap = sim.snapshot();
        let view = AnimView {
            look_ahead: None,
            ground: &ground,
            dt,
        };
        let pose = anim.update(snap, &view);

        assert_eq!(pose.bones.len(), super::hair::END);
        assert!(pose.origin.is_finite());
        assert!(pose.snow_cling.is_finite());

        // Check rigidity of all bone matrices every 10th frame.
        if frame % 10 == 0 {
            for (b_idx, &m) in pose.bones.iter().enumerate() {
                assert_rigid_matrix(
                    m,
                    &format!("frame {frame} bone {b_idx} {:?}", Bone::ALL.get(b_idx)),
                );
            }
        }

        // 1. Foot lock within 1 mm (0.001 m).
        let skel = anim.skeleton();
        for (side, bone) in [(0usize, Bone::BootL), (1usize, Bone::BootR)] {
            let boot_pos = skel.world_bone_position(bone, pose.origin, &pose.bones);
            let err = (boot_pos - snap.boots[side].p).length();
            max_foot_err = max_foot_err.max(err);
            assert!(
                err < 0.001,
                "frame {frame} side {side}: foot lock error {err:.6} m exceeds 1 mm"
            );
        }

        // 2. Joint limits: knees, elbows, spine, neck/head.
        let mut cur_knee = [0.0; 2];
        let mut cur_elbow = [0.0; 2];
        for (side, (b_th, b_sh, b_ua, b_fa)) in [
            (Bone::ThighL, Bone::ShankL, Bone::UpperArmL, Bone::ForearmL),
            (Bone::ThighR, Bone::ShankR, Bone::UpperArmR, Bone::ForearmR),
        ]
        .iter()
        .enumerate()
        {
            let q_th = skel.world_bone_rotation(*b_th, &pose.bones);
            let q_sh = skel.world_bone_rotation(*b_sh, &pose.bones);
            let knee_ang = hinge_bend_angle(q_th, q_sh);
            assert!(
                knee_ang >= lim.knee_flex.0 - 0.02 && knee_ang <= lim.knee_flex.1 + 0.02,
                "frame {frame} side {side}: knee angle {knee_ang:.3} out of {:?}",
                lim.knee_flex
            );
            cur_knee[side] = knee_ang;

            let q_ua = skel.world_bone_rotation(*b_ua, &pose.bones);
            let q_fa = skel.world_bone_rotation(*b_fa, &pose.bones);
            let elbow_ang = hinge_bend_angle(q_ua, q_fa);
            assert!(
                elbow_ang >= lim.elbow_flex.0 - 0.02 && elbow_ang <= lim.elbow_flex.1 + 0.02,
                "frame {frame} side {side}: elbow angle {elbow_ang:.3} out of {:?}",
                lim.elbow_flex
            );
            cur_elbow[side] = elbow_ang;
        }

        // Check total head angle relative to Spine3 stays within combined neck+head limits.
        let q_s3 = skel.world_bone_rotation(Bone::Spine3, &pose.bones);
        let q_hd = skel.world_bone_rotation(Bone::Head, &pose.bones);
        let head_angle = q_s3.angle_between(q_hd);
        assert!(
            head_angle < 1.65,
            "frame {frame}: head relative rotation {head_angle:.3} exceeds neck limit"
        );

        // 3. Continuity: angular acceleration bound (skip first 3 frames of cold start).
        if frame >= 3 {
            for side in 0..2 {
                let k_acc = ((cur_knee[side] - 2.0 * prev_knee[0][side] + prev_knee[1][side])
                    / (dt * dt))
                    .abs();
                let e_acc = ((cur_elbow[side] - 2.0 * prev_elbow[0][side] + prev_elbow[1][side])
                    / (dt * dt))
                    .abs();
                max_knee_accel = max_knee_accel.max(k_acc);
                max_elbow_accel = max_elbow_accel.max(e_acc);
            }
        }
        prev_knee[1] = prev_knee[0];
        prev_knee[0] = cur_knee;
        prev_elbow[1] = prev_elbow[0];
        prev_elbow[0] = cur_elbow;

        // Track pole plants & snow pinning.
        let diag = anim.diagnostics();
        for side in 0..2 {
            if diag.pole_planted[side] && !prev_planted[side] {
                plant_count += 1;
                let tip = diag.pole_tip_world[side];
                let gy = ground(tip.x, tip.z);
                assert!(
                    (tip.y - gy).abs() < 1e-4,
                    "planted pole tip not on ground: tip.y={} ground={}",
                    tip.y,
                    gy
                );
            }
        }
        prev_planted = diag.pole_planted;
    }

    assert!(
        max_foot_err < 0.001,
        "max foot error {max_foot_err:.6} m >= 1 mm"
    );
    // Smooth angular acceleration well below snap threshold (200 rad/s^2).
    assert!(
        max_knee_accel < 200.0,
        "knee angular acceleration spike: {max_knee_accel:.2} rad/s^2"
    );
    assert!(
        max_elbow_accel < 200.0,
        "elbow angular acceleration spike: {max_elbow_accel:.2} rad/s^2"
    );
    assert!(
        plant_count >= 10,
        "expected predictive pole plants across 60s of turns, got {plant_count}"
    );
}

#[test]
fn pelvis_drops_minimum_distance_to_lock_boots_when_overextended() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let hill = TestHill::default();
    let mut sim = DemoSim::new(Lane::Groomed.centre(), 30.0, 10.0);
    sim.step(&hill);

    let mut snap = sim.snapshot().clone();
    // Raise pelvis 0.35 m too high so legs cannot reach without pelvis drop.
    snap.pelvis.p.y += 0.35;
    snap.upper.p.y += 0.35;

    let ground = |x: f64, z: f64| hill.height(x, z);
    let pose = anim.update(
        &snap,
        &AnimView {
            look_ahead: None,
            ground: &ground,
            dt: 1.0 / 60.0,
        },
    );
    let skel = anim.skeleton();
    let pelvis_pos = skel.world_bone_position(Bone::Pelvis, pose.origin, &pose.bones);
    assert!(
        pelvis_pos.y < snap.pelvis.p.y - 0.15,
        "pelvis should drop when legs cannot reach"
    );
    for (side, bone) in [(0usize, Bone::BootL), (1usize, Bone::BootR)] {
        let boot_pos = skel.world_bone_position(bone, pose.origin, &pose.bones);
        let err = (boot_pos - snap.boots[side].p).length();
        assert!(err < 0.001, "boot {side} lock error {err:.6} m");
    }
}

#[test]
fn springs_are_stable_and_framerate_independent_from_240hz_to_15hz() {
    let tuning = CharacterTuning::default();
    let ground = |_x: f64, _z: f64| 0.0;

    let run_at_dt = |dt: f64| -> Vec<DVec3> {
        let mut anim = Animator::new(&tuning);
        let total_time = 1.5;
        let steps = (total_time / dt).round() as usize;
        let mut last_pose = None;
        for i in 0..steps {
            let t = i as f64 * dt;
            let speed = 5.0 + 10.0 * t;
            let mut snap = Snapshot {
                tick: i as u64 + 1,
                time: t,
                mode: SkierMode::Skiing,
                // Accelerating forward into a right turn.
                velocity: DVec3::new(-2.0 * (t * 2.0).sin(), 0.0, speed),
                pelvis: Pose::new(DVec3::new(0.0, 0.90, 0.0), DQuat::IDENTITY),
                upper: Pose::new(DVec3::new(0.0, 1.30, 0.08), DQuat::from_rotation_x(0.30)),
                boots: [
                    Pose::new(DVec3::new(0.15, 0.14, -0.03), DQuat::IDENTITY),
                    Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
                ],
                ..Snapshot::default()
            };
            snap.skis[0].pose = Pose::new(DVec3::new(0.15, 0.0, 0.0), DQuat::IDENTITY);
            snap.skis[1].pose = Pose::new(DVec3::new(-0.15, 0.0, 0.0), DQuat::IDENTITY);
            snap.skis[0].attached = true;
            snap.skis[1].attached = true;
            last_pose = Some(anim.update(
                &snap,
                &AnimView {
                    look_ahead: None,
                    ground: &ground,
                    dt,
                },
            ));
        }
        let pose = last_pose.unwrap();
        let skel = anim.skeleton();
        let spring_bones = [
            Bone::Scarf0,
            Bone::Scarf1,
            Bone::Scarf2,
            Bone::Scarf3,
            Bone::Hood,
        ];
        spring_bones
            .iter()
            .map(|&b| {
                assert_rigid_matrix(pose.bones[b.idx()], &format!("dt={dt} {b:?}"));
                skel.world_bone_position(b, pose.origin, &pose.bones)
            })
            .collect()
    };

    let ref_240 = run_at_dt(1.0 / 240.0);
    for dt in [1.0 / 120.0, 1.0 / 60.0, 1.0 / 30.0, 1.0 / 15.0] {
        let res = run_at_dt(dt);
        for (idx, (a, b)) in ref_240.iter().zip(res.iter()).enumerate() {
            let diff = (*a - *b).length();
            assert!(
                diff < 0.03,
                "spring bone {idx} diverged at dt={dt:.4}: diff={diff:.4} m"
            );
        }
    }
}

#[test]
fn ragdoll_blends_smoothly_and_detached_ski_moves_independently() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let ground = |_x: f64, _z: f64| 0.0;

    let mut snap = Snapshot {
        tick: 1,
        time: 0.016,
        mode: SkierMode::Skiing,
        pelvis: Pose::new(DVec3::new(0.0, 0.90, 0.0), DQuat::IDENTITY),
        upper: Pose::new(DVec3::new(0.0, 1.30, 0.06), DQuat::from_rotation_x(0.25)),
        boots: [
            Pose::new(DVec3::new(0.15, 0.14, -0.03), DQuat::IDENTITY),
            Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
        ],
        ..Snapshot::default()
    };
    snap.skis[0].pose = Pose::new(DVec3::new(0.15, 0.0, 0.0), DQuat::IDENTITY);
    snap.skis[1].pose = Pose::new(DVec3::new(-0.15, 0.0, 0.0), DQuat::IDENTITY);
    snap.skis[0].attached = true;
    snap.skis[1].attached = true;

    let dt = 1.0 / 60.0;
    let p_ski = anim.update(
        &snap,
        &AnimView {
            look_ahead: None,
            ground: &ground,
            dt,
        },
    );
    let skel = anim.skeleton().clone();
    let mut prev_pelvis = skel.world_bone_position(Bone::Pelvis, p_ski.origin, &p_ski.bones);

    // Switch to crashed ragdoll lying sideways on the snow; left ski detaches 2 m away.
    snap.mode = SkierMode::Crashed;
    snap.events.push(SimEvent::Crash { energy: 450.0 });
    snap.skis[0].attached = false;
    snap.skis[0].pose = Pose::new(DVec3::new(2.2, 0.02, 1.4), DQuat::from_rotation_y(0.9));
    let tumble = DQuat::from_rotation_z(1.25) * DQuat::from_rotation_x(0.5);
    for i in 0..RAGDOLL_BODIES {
        snap.ragdoll[i] = Pose::new(DVec3::new(0.3, 0.35 + 0.05 * (i % 4) as f64, 0.2), tumble);
    }
    snap.ragdoll[RagdollBone::Pelvis as usize] = Pose::new(DVec3::new(0.15, 0.32, 0.1), tumble);

    let mut max_step = 0.0f64;
    let mut last_pose = p_ski;
    for k in 0..15 {
        snap.tick += 1;
        snap.time += dt;
        snap.events.clear();
        let pose = anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        let cur_pelvis = skel.world_bone_position(Bone::Pelvis, pose.origin, &pose.bones);
        max_step = max_step.max((cur_pelvis - prev_pelvis).length());
        prev_pelvis = cur_pelvis;
        if k == 1 {
            // Mid-blend: weight strictly between 0 and 1 (no instant pop).
            let w = anim.diagnostics().ragdoll_weight;
            assert!(w > 0.01 && w < 0.99, "expected gradual blend, got w={w}");
        }
        last_pose = pose;
    }

    // After 0.25 s (> 0.15 s blend), fully in ragdoll and detached ski is at (2.2, 0.02, 1.4).
    assert!((anim.diagnostics().ragdoll_weight - 1.0).abs() < 1e-6);
    assert!(
        max_step < 0.20,
        "ragdoll blend popped by {max_step:.3} m in one frame"
    );
    let ski_l_center = skel.world_bone_position(Bone::SkiL3, last_pose.origin, &last_pose.bones);
    assert!((ski_l_center - snap.skis[0].pose.p).length() < 0.01);

    // Restart: blend smoothly back to skiing over 0.15 s.
    snap.mode = SkierMode::Skiing;
    snap.events.push(SimEvent::Restart);
    for _ in 0..12 {
        snap.tick += 1;
        snap.time += dt;
        snap.events.clear();
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
    }
    assert!(anim.diagnostics().ragdoll_weight < 1e-4);
}

#[test]
fn crash_coating_depends_on_the_snow_available_and_thaws_at_rest() {
    for fps in [30, 60, 120] {
        let dt = 1. / f64::from(fps);
        let view = AnimView {
            look_ahead: None,
            ground: &|_, _| 0.,
            dt,
        };
        for (surface, range) in [
            (SurfaceKind::Rock, 0.0..=0.0),
            (SurfaceKind::Ice, 0.08..=0.18),
            (SurfaceKind::Crust, 0.20..=0.36),
            (SurfaceKind::Powder, 0.95..=1.0),
        ] {
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut s = Snapshot {
                mode: SkierMode::Crashed,
                velocity: DVec3::Z * 24.,
                ..Snapshot::default()
            };
            for ski in &mut s.skis {
                ski.surface = surface;
            }
            s.events.push(SimEvent::Crash { energy: 12000. });
            // Several blows and a long slide must not turn ice into powder.
            for i in 0..fps * 3 {
                if i % (fps / 3) == 0 {
                    s.events.push(SimEvent::BodyImpact {
                        position: DVec3::ZERO,
                        speed: 5.,
                    });
                }
                s.tick += 1;
                s.time += dt;
                anim.update(&s, &view);
                s.events.clear();
            }
            let coat = anim.update(&s, &view);
            assert!(
                range.contains(&coat.packed_snow),
                "{surface:?} at {fps} fps: {}",
                coat.packed_snow
            );
            assert_eq!(coat.snow_cling, coat.packed_snow);
            // Crossing onto a hard patch should not wipe off existing snow.
            for ski in &mut s.skis {
                ski.surface = SurfaceKind::Ice;
            }
            s.velocity = DVec3::ZERO;
            for _ in 0..fps * 3 {
                s.tick += 1;
                s.time += dt;
                anim.update(&s, &view);
            }
            let rested = anim.update(&s, &view);
            if surface != SurfaceKind::Rock {
                let loss = coat.packed_snow - rested.packed_snow;
                assert!(
                    (0.03..0.08).contains(&loss),
                    "{surface:?} at {fps} fps: {loss}"
                );
            }
        }
    }
}

#[test]
fn crash_snow_follows_the_hit_and_stays_on_the_cloth_through_a_roll() {
    use std::f64::consts::FRAC_PI_2;

    for fps in [30, 60, 120] {
        let dt = 1. / f64::from(fps);
        let view = AnimView {
            look_ahead: None,
            ground: &|_, _| 0.,
            dt,
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut s = Snapshot {
            mode: SkierMode::Crashed,
            velocity: DVec3::Z * 12.,
            ..Snapshot::default()
        };
        let chest = RagdollBone::Chest as usize;
        let hips = RagdollBone::Pelvis as usize;
        s.ragdoll[chest].p = DVec3::Y * 1.2;
        s.ragdoll[hips].p = DVec3::Y * 0.8;
        s.events.push(SimEvent::Crash { energy: 12000. });
        let mut step = |s: &mut Snapshot| {
            s.tick += 1;
            s.time += dt;
            let coat = anim.update(s, &view).contact_snow;
            s.events.clear();
            coat
        };
        let clean = [glam::Vec4::ZERO; 2];
        assert_eq!(step(&mut s), clean, "the body is still in the air");
        // First the right arm hits, with the hips still clear of the snow.
        s.ragdoll[chest].p = DVec3::Y * 0.16;
        s.events.push(SimEvent::BodyImpact {
            position: DVec3::new(-0.32, 0., 0.),
            speed: 7.,
        });
        let [low, high] = step(&mut s);
        assert!(high.y > 0.18 && high.x == 0., "{high}");
        assert_eq!(low, glam::Vec4::ZERO);

        // Slide on the left shoulder and the back of the hips, then roll
        // onto the front. Each side keeps the patches it actually picked up.
        s.ragdoll[chest].q = DQuat::from_rotation_z(-FRAC_PI_2);
        s.ragdoll[hips] = Pose::new(DVec3::Y * 0.15, DQuat::from_rotation_x(-FRAC_PI_2));
        for _ in 0..fps / 2 {
            step(&mut s);
        }
        s.ragdoll[chest].q = DQuat::from_rotation_x(FRAC_PI_2);
        for _ in 0..fps / 2 {
            step(&mut s);
        }
        s.mode = SkierMode::Skiing;
        let [low, high] = step(&mut s);
        assert!(
            low.w > 0.95 && low.z < 0.01 && low.x < 0.01 && low.y < 0.01,
            "{low}"
        );
        assert!(
            high.x > 0.65 && high.y > 0.17 && high.z > 0.65 && high.w < 0.01,
            "{high}"
        );
        s.events.push(SimEvent::Restart);
        assert_eq!(step(&mut s), clean);
    }
}

#[test]
fn getting_up_keeps_packed_snow_through_the_first_turns() {
    for fps in [30, 60, 120] {
        let dt = 1. / f64::from(fps);
        let view = AnimView {
            look_ahead: None,
            ground: &|_, _| 0.,
            dt,
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut s = Snapshot {
            mode: SkierMode::Crashed,
            velocity: DVec3::Z * 12.,
            ..Snapshot::default()
        };
        s.events.push(SimEvent::Crash { energy: 12000. });
        for frame in 0..(5 * fps) {
            s.tick += 1;
            s.time += dt;
            if frame == 2 * fps {
                s.events.push(SimEvent::BackUp);
                s.mode = SkierMode::Skiing;
            }
            s.rise = if (fps..2 * fps).contains(&frame) {
                f64::from(frame - fps) * dt
            } else {
                0.
            };
            let cling = anim.update(&s, &view).snow_cling;
            s.events.clear();
            if frame == fps {
                assert!(cling > 0.95);
            } else if frame == 4 * fps {
                assert!(
                    (0.72..0.96).contains(&cling),
                    "{fps} fps, two seconds up: {cling}"
                );
            }
        }
        s.events.push(SimEvent::Restart);
        assert_eq!(anim.update(&s, &view).snow_cling, 0.);
    }
}

#[test]
fn only_high_spray_reaches_the_jacket_in_deep_powder() {
    let view = AnimView {
        look_ahead: None,
        ground: &|_, _| 0.,
        dt: 1. / 60.,
    };
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut s = Snapshot {
        mode: SkierMode::Skiing,
        velocity: DVec3::Z * 12.,
        ..Snapshot::default()
    };
    for ski in &mut s.skis {
        ski.attached = true;
        ski.surface = SurfaceKind::Powder;
        ski.sinkage = 0.22;
        ski.spray_rate = 12.;
    }
    let mut step = |s: &mut Snapshot| {
        s.tick += 1;
        s.time += view.dt;
        anim.update(s, &view)
    };
    for _ in 0..180 {
        step(&mut s);
    }
    let low = step(&mut s);
    assert!(low.snow_cling > 0.7);
    assert_eq!(low.high_spray, 0.);
    // Hold speed, sinkage and mass flux fixed. A sliding edge lifts the fan.
    s.skis[0].slip_speed = 11.;
    for _ in 0..120 {
        step(&mut s);
    }
    let high = step(&mut s);
    assert!(high.high_spray > 0.3 && high.high_spray <= high.snow_cling);
    s.skis[0].slip_speed = 0.;
    assert!((0.3..high.high_spray).contains(&step(&mut s).high_spray));
    // Body warmth clears the thin sleeve dusting while deep snow keeps
    // feeding the boots. The next turn can still load the sleeves again.
    for _ in 0..240 {
        step(&mut s);
    }
    let thawed = step(&mut s);
    assert!(thawed.high_spray < 0.1, "{}", thawed.high_spray);
    assert_eq!(thawed.snow_cling, high.snow_cling);
    s.skis[0].slip_speed = 11.;
    assert!(step(&mut s).high_spray > thawed.high_spray);
    s.skis[0].slip_speed = 0.;
    s.events.push(SimEvent::Restart);
    assert_eq!(step(&mut s).high_spray, 0.);
}

#[test]
fn snow_cling_rises_on_crash_and_powder_then_fades_over_20s() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let ground = |_x: f64, _z: f64| 0.0;
    let dt = 1.0 / 20.0;

    let mut snap = Snapshot {
        pelvis: Pose::new(DVec3::new(0.0, 0.90, 0.0), DQuat::IDENTITY),
        upper: Pose::new(DVec3::new(0.0, 1.30, 0.05), DQuat::IDENTITY),
        boots: [
            Pose::new(DVec3::new(0.15, 0.14, -0.03), DQuat::IDENTITY),
            Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
        ],
        ..Snapshot::default()
    };

    // 1. Deep powder increases snow cling.
    snap.mode = SkierMode::Skiing;
    for s in &mut snap.skis {
        s.surface = SurfaceKind::Powder;
        s.sinkage = 0.22;
        s.spray_rate = 8.0;
    }
    for _ in 0..40 {
        snap.tick += 1;
        snap.time += dt;
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
    }
    let after_powder = anim.diagnostics().snow_cling;
    assert!(
        after_powder > 0.25,
        "expected powder cling > 0.25, got {after_powder}"
    );

    // 2. Crash drives snow cling near 1.0.
    snap.mode = SkierMode::Crashed;
    snap.events.push(SimEvent::Crash { energy: 500.0 });
    for _ in 0..20 {
        snap.tick += 1;
        snap.time += dt;
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        snap.events.clear();
    }
    let after_crash = anim.diagnostics().snow_cling;
    assert!(
        after_crash > 0.90,
        "expected crash cling > 0.90, got {after_crash}"
    );

    // 3. Firm skiing fades snow cling back to ~0 over ~20 seconds.
    snap.velocity = DVec3::Z * 18.;
    snap.mode = SkierMode::Skiing;
    for s in &mut snap.skis {
        s.surface = SurfaceKind::Groomed;
        s.sinkage = 0.005;
        s.spray_rate = 0.2;
    }
    // At 10 s, roughly half remaining; at 21 s, completely faded.
    for _ in 0..200 {
        snap.tick += 1;
        snap.time += dt;
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
    }
    let at_10s = anim.diagnostics().snow_cling;
    assert!(at_10s > 0.25 && at_10s < 0.75, "at 10 s cling = {at_10s}");

    for _ in 0..220 {
        snap.tick += 1;
        snap.time += dt;
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
    }
    let at_21s = anim.diagnostics().snow_cling;
    assert!(at_21s < 0.02, "expected cling faded by 21 s, got {at_21s}");
}

#[test]
fn cruising_stance_is_tall_relaxed_and_within_25_to_40_deg_knee_bend() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let ground = |_x: f64, _z: f64| 0.0;
    let dt = 1.0 / 60.0;

    // Straight relaxed cruising snapshot (matching DemoSim's pelvis height of 0.88 m).
    let mut snap = Snapshot {
        tick: 1,
        time: 0.0,
        mode: SkierMode::Skiing,
        velocity: DVec3::new(0.0, 0.0, 14.0),
        pelvis: Pose::new(DVec3::new(0.0, 0.88, -0.06), DQuat::IDENTITY),
        upper: Pose::new(DVec3::new(0.0, 1.28, 0.04), DQuat::from_rotation_x(0.30)),
        boots: [
            Pose::new(DVec3::new(0.15, 0.14, -0.03), DQuat::IDENTITY),
            Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
        ],
        ..Snapshot::default()
    };
    snap.skis[0].pose = Pose::new(DVec3::new(0.15, 0.0, 0.0), DQuat::IDENTITY);
    snap.skis[1].pose = Pose::new(DVec3::new(-0.15, 0.0, 0.0), DQuat::IDENTITY);
    snap.skis[0].attached = true;
    snap.skis[1].attached = true;

    let mut pose = anim.update(
        &snap,
        &AnimView {
            look_ahead: None,
            ground: &ground,
            dt,
        },
    );
    for _ in 0..90 {
        snap.tick += 1;
        snap.time += dt;
        pose = anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
    }

    let skel = anim.skeleton();
    for (side, (b_th, b_sh)) in [(Bone::ThighL, Bone::ShankL), (Bone::ThighR, Bone::ShankR)]
        .iter()
        .enumerate()
    {
        let q_th = skel.world_bone_rotation(*b_th, &pose.bones);
        let q_sh = skel.world_bone_rotation(*b_sh, &pose.bones);
        let knee_deg = hinge_bend_angle(q_th, q_sh).to_degrees();
        assert!(
            (25.0..=40.0).contains(&knee_deg),
            "cruising knee {side} should be tall athletic 25..40 deg, got {knee_deg:.2} deg"
        );
    }

    // Torso stays upright and athletic (not hunched into a squat).
    let chest_up = skel.world_bone_rotation(Bone::Spine3, &pose.bones) * DVec3::Y;
    let torso_lean_deg = chest_up.dot(DVec3::Y).clamp(-1.0, 1.0).acos().to_degrees();
    assert!(
        torso_lean_deg < 25.0,
        "cruising torso lean should stay upright (<25 deg), got {torso_lean_deg:.2} deg"
    );
}

#[test]
fn a_short_hop_in_a_carve_keeps_the_knees_soft_through_touchdown() {
    let tuning = CharacterTuning::default();
    for hz in [30, 60, 120, 240] {
        let dt = 1. / f64::from(hz);
        for turn in [-0.78, 0.78] {
            let mut anim = Animator::new(&tuning);
            let mut s = super::pose_tests::on_snow(turn);
            s.velocity = DVec3::Z * 30.;
            s.pelvis.p.y = 0.735;
            s.upper.p.y = 1.135;
            // Hold the physical pose fixed over a shallow dip. The skis
            // unload before the simulation calls it a flight.
            let mut before = 0.;
            for frame in 0..=2 * hz {
                let t = f64::from(frame) * dt;
                let off = t > 1. && t <= 1.25;
                s.time = t;
                s.tick = (t * 1000.).round() as u64;
                s.mode = if off && t > 1.10 {
                    SkierMode::Airborne
                } else {
                    SkierMode::Skiing
                };
                for ski in &mut s.skis {
                    ski.load = if off { 0. } else { 400. };
                }
                let pose = anim.update(
                    &s,
                    &AnimView {
                        dt,
                        ground: &|_, _| if off { -0.10 } else { 0. },
                        look_ahead: None,
                    },
                );
                let hips =
                    anim.skeleton()
                        .world_bone_position(Bone::Pelvis, pose.origin, &pose.bones);
                if frame == hz {
                    before = hips.y;
                } else if frame > hz {
                    let lift = hips.y - before;
                    let limit = if off { 0.05 } else { 0.07 };
                    assert!(
                        lift.abs() < limit,
                        "{hz} Hz, {turn} turn at {t} s: {lift} m"
                    );
                }
            }
        }
    }
}

#[test]
fn bumpy_boot_height_8cm_drives_visible_knee_hip_travel_and_upper_lag() {
    let tuning = CharacterTuning::default();
    let ground = |_x: f64, _z: f64| 0.0;
    let dt = 1.0 / 60.0;

    // --- Part A: Asymmetric +/- 8 cm bump on left boot only (independent leg & hip hike) ---
    let mut anim_a = Animator::new(&tuning);
    let mut left_knee_min = f64::INFINITY;
    let mut left_knee_max = 0.0f64;
    let mut right_knee_min = f64::INFINITY;
    let mut right_knee_max = 0.0f64;
    let mut hip_roll_min = f64::INFINITY;
    let mut hip_roll_max = f64::NEG_INFINITY;
    let mut hip_flex_min = f64::INFINITY;
    let mut hip_flex_max = 0.0f64;

    for i in 0..180 {
        let t = i as f64 * dt;
        // Settle for 0.6 s, then apply +/- 8 cm sinusoidal bump on left boot at 1.8 Hz.
        let bump_l = if t > 0.6 {
            0.08 * ((t - 0.6) * 1.8 * core::f64::consts::TAU).sin()
        } else {
            0.0
        };
        let mut snap = Snapshot {
            tick: i as u64 + 1,
            time: t,
            mode: SkierMode::Skiing,
            velocity: DVec3::new(0.0, 0.0, 14.0),
            pelvis: Pose::new(DVec3::new(0.0, 0.88, -0.06), DQuat::IDENTITY),
            upper: Pose::new(DVec3::new(0.0, 1.28, 0.04), DQuat::from_rotation_x(0.28)),
            boots: [
                Pose::new(DVec3::new(0.15, 0.14 + bump_l, -0.03), DQuat::IDENTITY),
                Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
            ],
            ..Snapshot::default()
        };
        snap.skis[0].pose = Pose::new(DVec3::new(0.15, bump_l, 0.0), DQuat::IDENTITY);
        snap.skis[1].pose = Pose::new(DVec3::new(-0.15, 0.0, 0.0), DQuat::IDENTITY);
        snap.skis[0].attached = true;
        snap.skis[1].attached = true;

        let pose = anim_a.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        let skel = anim_a.skeleton();
        // Foot lock holds within 1 mm even over steep bumps.
        for (side, bone) in [(0usize, Bone::BootL), (1usize, Bone::BootR)] {
            let bp = skel.world_bone_position(bone, pose.origin, &pose.bones);
            assert!((bp - snap.boots[side].p).length() < 0.001);
        }

        if t >= 0.7 {
            let q_pel = skel.world_bone_rotation(Bone::Pelvis, &pose.bones);
            let q_thl = skel.world_bone_rotation(Bone::ThighL, &pose.bones);
            let q_shl = skel.world_bone_rotation(Bone::ShankL, &pose.bones);
            let q_thr = skel.world_bone_rotation(Bone::ThighR, &pose.bones);
            let q_shr = skel.world_bone_rotation(Bone::ShankR, &pose.bones);

            let kl = hinge_bend_angle(q_thl, q_shl).to_degrees();
            let kr = hinge_bend_angle(q_thr, q_shr).to_degrees();
            let hl = hinge_bend_angle(q_pel, q_thl).to_degrees();
            let roll = (q_pel * DVec3::X).y.asin();

            left_knee_min = left_knee_min.min(kl);
            left_knee_max = left_knee_max.max(kl);
            right_knee_min = right_knee_min.min(kr);
            right_knee_max = right_knee_max.max(kr);
            hip_flex_min = hip_flex_min.min(hl);
            hip_flex_max = hip_flex_max.max(hl);
            hip_roll_min = hip_roll_min.min(roll);
            hip_roll_max = hip_roll_max.max(roll);
        }
    }

    let left_knee_travel = left_knee_max - left_knee_min;
    let right_knee_travel = right_knee_max - right_knee_min;
    let hip_flex_travel = hip_flex_max - hip_flex_min;
    let hip_roll_travel = hip_roll_max - hip_roll_min;

    assert!(
        left_knee_travel >= 24.0,
        "left knee must visibly travel >=24 deg over +/-8 cm bump, got {left_knee_travel:.2} deg"
    );
    assert!(
        hip_flex_travel >= 12.0,
        "left hip flexion must visibly travel >=12 deg over +/-8 cm bump, got {hip_flex_travel:.2} deg"
    );
    assert!(
        hip_roll_travel >= 0.06,
        "pelvis hip-hike roll must visibly tilt >=0.06 rad on asymmetric bumps, got {hip_roll_travel:.3} rad"
    );
    assert!(
        right_knee_travel < left_knee_travel * 0.60,
        "legs should articulate independently (left={left_knee_travel:.1} deg, right={right_knee_travel:.1} deg)"
    );

    // --- Part B: Symmetric +/- 8 cm bumps verify torso/head natural lag & hip vertical travel ---
    let mut anim_b = Animator::new(&tuning);
    let mut hip_y_min = f64::INFINITY;
    let mut hip_y_max = f64::NEG_INFINITY;
    let mut peak_bump_frame = 0usize;
    let mut peak_bump_val = f64::NEG_INFINITY;
    let mut peak_chest_lag_frame = 0usize;
    let mut peak_chest_pitch = f64::NEG_INFINITY;

    for i in 0..160 {
        let t = i as f64 * dt;
        // Single smooth +8 cm bump pulse starting at t = 0.6 s.
        let bump = if t > 0.6 && t < 1.1 {
            0.08 * ((t - 0.6) / 0.5 * core::f64::consts::PI).sin()
        } else {
            0.0
        };
        let mut snap = Snapshot {
            tick: i as u64 + 1,
            time: t,
            mode: SkierMode::Skiing,
            velocity: DVec3::new(0.0, 0.0, 14.0),
            pelvis: Pose::new(DVec3::new(0.0, 0.88, -0.06), DQuat::IDENTITY),
            upper: Pose::new(DVec3::new(0.0, 1.28, 0.04), DQuat::from_rotation_x(0.28)),
            boots: [
                Pose::new(DVec3::new(0.15, 0.14 + bump, -0.03), DQuat::IDENTITY),
                Pose::new(DVec3::new(-0.15, 0.14 + bump, -0.03), DQuat::IDENTITY),
            ],
            ..Snapshot::default()
        };
        snap.skis[0].pose = Pose::new(DVec3::new(0.15, bump, 0.0), DQuat::IDENTITY);
        snap.skis[1].pose = Pose::new(DVec3::new(-0.15, bump, 0.0), DQuat::IDENTITY);
        snap.skis[0].attached = true;
        snap.skis[1].attached = true;

        let pose = anim_b.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        if t >= 0.6 {
            let skel = anim_b.skeleton();
            let pel_y = skel
                .world_bone_position(Bone::Pelvis, pose.origin, &pose.bones)
                .y;
            let boot_y = snap.boots[0].p.y;
            let hip_above_boot = pel_y - boot_y;
            hip_y_min = hip_y_min.min(hip_above_boot);
            hip_y_max = hip_y_max.max(hip_above_boot);

            if bump > peak_bump_val {
                peak_bump_val = bump;
                peak_bump_frame = i;
            }
            let chest_fwd = skel.world_bone_rotation(Bone::Spine3, &pose.bones) * DVec3::Z;
            let chest_pitch = (-chest_fwd.y).asin();
            if chest_pitch > peak_chest_pitch {
                peak_chest_pitch = chest_pitch;
                peak_chest_lag_frame = i;
            }
        }
    }

    let hip_vert_travel = hip_y_max - hip_y_min;
    assert!(
        hip_vert_travel >= 0.055,
        "hip-to-boot vertical travel over 8 cm bump should be >=5.5 cm, got {:.3} m",
        hip_vert_travel
    );
    assert!(
        peak_chest_lag_frame > peak_bump_frame,
        "torso pitch should lag behind boot bump peak (bump={peak_bump_frame}, chest={peak_chest_lag_frame})"
    );
}

#[test]
fn ordinary_landing_compresses_deep_and_recovers_without_oscillation() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let ground = |_x: f64, _z: f64| 0.0;
    let dt = 1.0 / 60.0;

    let make_snap = |tick: u64, time: f64, mode: SkierMode| {
        let mut snap = Snapshot {
            tick,
            time,
            mode,
            velocity: DVec3::new(
                0.0,
                if mode == SkierMode::Airborne {
                    -4.0
                } else {
                    0.0
                },
                15.0,
            ),
            pelvis: Pose::new(DVec3::new(0.0, 0.88, -0.06), DQuat::IDENTITY),
            upper: Pose::new(DVec3::new(0.0, 1.28, 0.04), DQuat::from_rotation_x(0.28)),
            boots: [
                Pose::new(DVec3::new(0.15, 0.14, -0.03), DQuat::IDENTITY),
                Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
            ],
            ..Snapshot::default()
        };
        snap.skis[0].pose = Pose::new(DVec3::new(0.15, 0.0, 0.0), DQuat::IDENTITY);
        snap.skis[1].pose = Pose::new(DVec3::new(-0.15, 0.0, 0.0), DQuat::IDENTITY);
        snap.skis[0].attached = true;
        snap.skis[1].attached = true;
        snap
    };

    // Settle in cruising first to record exact baseline pelvis height.
    let mut tick = 0u64;
    let mut baseline_pelvis_y = 0.0;
    for _ in 0..80 {
        tick += 1;
        let snap = make_snap(tick, tick as f64 * dt, SkierMode::Skiing);
        let pose = anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        baseline_pelvis_y = anim
            .skeleton()
            .world_bone_position(Bone::Pelvis, pose.origin, &pose.bones)
            .y;
    }

    // Brief airborne phase, then ordinary landing at 4.0 m/s vertical speed.
    for _ in 0..10 {
        tick += 1;
        let snap = make_snap(tick, tick as f64 * dt, SkierMode::Airborne);
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
    }

    let mut pelvis_ys = Vec::with_capacity(110);
    let mut max_knee_deg = 0.0f64;
    for k in 0..110 {
        tick += 1;
        let mut snap = make_snap(tick, tick as f64 * dt, SkierMode::Skiing);
        if k == 0 {
            snap.events.push(SimEvent::Landing { speed: 4.0 });
        }
        let pose = anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        let skel = anim.skeleton();
        let py = skel
            .world_bone_position(Bone::Pelvis, pose.origin, &pose.bones)
            .y;
        pelvis_ys.push(py);
        let q_th = skel.world_bone_rotation(Bone::ThighL, &pose.bones);
        let q_sh = skel.world_bone_rotation(Bone::ShankL, &pose.bones);
        max_knee_deg = max_knee_deg.max(hinge_bend_angle(q_th, q_sh).to_degrees());
    }

    let min_pelvis_y = pelvis_ys.iter().copied().fold(f64::INFINITY, f64::min);
    let drop = baseline_pelvis_y - min_pelvis_y;
    assert!(
        drop >= 0.16,
        "ordinary landing must compress deep (>=0.16 m drop), got {drop:.3} m"
    );
    assert!(
        max_knee_deg >= 70.0,
        "ordinary landing must flex knees deeply (>=70 deg), got {max_knee_deg:.1} deg"
    );

    // Recovery back to tall cruising height without overshooting or bouncing.
    let end_y = *pelvis_ys.last().unwrap();
    assert!(
        (end_y - baseline_pelvis_y).abs() < 0.02,
        "landing did not recover smoothly to cruising height (end={end_y:.3}, base={baseline_pelvis_y:.3})"
    );
    let max_overshoot = pelvis_ys
        .iter()
        .map(|&y| y - baseline_pelvis_y)
        .fold(0.0f64, f64::max);
    assert!(
        max_overshoot < 0.01,
        "landing bounced above cruising height by {max_overshoot:.4} m"
    );

    // Count direction reversals after touchdown (ignoring micro-shake / < 0.02 m/s noise):
    // exactly 1 reversal (down into compression, then monotonically back up to cruising).
    let mut reversals = 0usize;
    let mut last_dir = 0i32;
    for w in pelvis_ys.windows(2) {
        let vel = (w[1] - w[0]) / dt;
        let dir = if vel < -0.04 {
            -1
        } else if vel > 0.04 {
            1
        } else {
            0
        };
        if dir != 0 {
            if last_dir != 0 && dir != last_dir {
                reversals += 1;
            }
            last_dir = dir;
        }
    }
    assert_eq!(
        reversals, 1,
        "expected exactly 1 direction reversal (compress -> recover, no bounce), got {reversals}"
    );
}

#[test]
fn personality_head_glances_into_next_turn_and_shakes_off_big_landing() {
    let tuning = CharacterTuning::default();
    let mut anim = Animator::new(&tuning);
    let ground = |_x: f64, _z: f64| 0.0;
    let dt = 1.0 / 60.0;

    // 1. Finishing a right turn (edge_target dropping from +0.6 toward 0):
    // head should glance LEFT (+yaw) toward the upcoming turn.
    let mut snap = Snapshot {
        tick: 1,
        time: 0.0,
        mode: SkierMode::Skiing,
        velocity: DVec3::new(0.0, 0.0, 14.0),
        pelvis: Pose::new(DVec3::new(0.0, 0.88, -0.06), DQuat::IDENTITY),
        upper: Pose::new(DVec3::new(0.0, 1.28, 0.04), DQuat::from_rotation_x(0.25)),
        boots: [
            Pose::new(DVec3::new(0.15, 0.14, -0.03), DQuat::IDENTITY),
            Pose::new(DVec3::new(-0.15, 0.14, -0.03), DQuat::IDENTITY),
        ],
        ..Snapshot::default()
    };
    snap.skis[0].attached = true;
    snap.skis[1].attached = true;

    let mut max_left_glance = 0.0f64;
    for i in 0..35 {
        snap.tick = i + 1;
        snap.time = i as f64 * dt;
        snap.control.edge_target = (0.70 - i as f64 * 0.025).max(0.05);
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        max_left_glance = max_left_glance.max(anim.diagnostics().glance_yaw);
    }
    assert!(
        max_left_glance > 0.12,
        "expected head to glance left (+yaw) into upcoming turn, got {max_left_glance:.3} rad"
    );

    // 2. Big landing (speed = 7.5 m/s) triggers post-recovery shake-off.
    snap.tick += 1;
    snap.time += dt;
    snap.events.push(SimEvent::Landing { speed: 7.5 });
    anim.update(
        &snap,
        &AnimView {
            look_ahead: None,
            ground: &ground,
            dt,
        },
    );
    snap.events.clear();

    let mut saw_shakeoff = false;
    for _ in 0..80 {
        snap.tick += 1;
        snap.time += dt;
        anim.update(
            &snap,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt,
            },
        );
        if anim.diagnostics().shakeoff_active {
            saw_shakeoff = true;
        }
    }
    assert!(
        saw_shakeoff,
        "expected big landing to trigger post-landing shake-off"
    );
}

#[test]
fn live_glide_keeps_elbows_in_hands_forward_and_baskets_clear() {
    use firn_sim::sim::{Sim, Spawn};
    let hill = TestHill::default();
    let mut sim = Sim::new(
        &hill,
        Spawn {
            x: Lane::Groomed.centre(),
            z: 45.,
            heading: DVec3::Z,
            speed: 9.,
        },
        Default::default(),
    );
    let mut anim = Animator::new(&CharacterTuning::default());
    for frame in 0..90 {
        for _ in 0..16 {
            sim.step(&hill, &Default::default());
        }
        let pose = anim.update(
            sim.snapshot(),
            &AnimView {
                look_ahead: None,
                ground: &|x, z| hill.height(x, z),
                dt: 0.016,
            },
        );
        if frame < 20 {
            continue;
        }
        let skel = anim.skeleton();
        let position = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let chest = Pose::new(
            position(Bone::Spine3),
            skel.world_bone_rotation(Bone::Spine3, &pose.bones),
        );
        for (elbow, hand, pole) in [
            (Bone::ForearmL, Bone::HandL, Bone::PoleL),
            (Bone::ForearmR, Bone::HandR, Bone::PoleR),
        ] {
            let wrist = chest.inv_point(position(hand));
            assert!(wrist.z > 0.35 && wrist.y < -0.27, "{wrist:?}");
            assert!(chest.inv_point(position(elbow)).x.abs() < 0.33);
            let tip = position(pole)
                - skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y * skel.pole_len;
            assert!(tip.y >= hill.height(tip.x, tip.z) - 0.0001);
        }
    }
}
