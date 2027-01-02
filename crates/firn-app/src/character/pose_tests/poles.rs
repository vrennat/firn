//! Hands and poles through turns, plants and pushes.
use super::*;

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

#[test]
fn the_near_arm_stays_out_of_a_helmet_view_looking_back() {
    for hz in [30, 60, 120] {
        let view = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for side in [-1., 1.] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.worn = 1.;
            let mut s = on_snow(0.);
            s.velocity = DVec3::new(side * 3., 0., -20.);
            let travel = s.velocity.normalize();
            let [shoulder, elbow, hand] = if side > 0. {
                [Bone::UpperArmL, Bone::ForearmL, Bone::HandL]
            } else {
                [Bone::UpperArmR, Bone::ForearmR, Bone::HandR]
            };
            let mut last = None;
            let mut fastest = 0_f64;
            for frame in 0..3 * hz {
                s.time = f64::from(frame) * view.dt;
                s.tick = (s.time * 1000.) as u64;
                // Take off after two seconds. The arm must not jump.
                if frame == 2 * hz {
                    s.mode = SkierMode::Airborne;
                    for ski in &mut s.skis {
                        ski.load = 0.;
                    }
                }
                let pose = anim.update(&s, &view);
                let at = |b| {
                    anim.skeleton()
                        .world_bone_position(b, pose.origin, &pose.bones)
                };
                if frame == 2 * hz - 1 {
                    // The upper arm leads out of the view, not into it.
                    let ahead = (at(elbow) - at(shoulder)).dot(travel);
                    println!("{hz} {side}: elbow {ahead:.2} m ahead of the shoulder");
                    assert!(ahead < -0.05, "the sleeve is in front of the lens");
                }
                let now = at(hand) - at(Bone::Spine3);
                if let Some(before) = last.replace(now) {
                    let step: DVec3 = now - before;
                    if frame >= 2 * hz {
                        fastest = fastest.max(step.length() / view.dt);
                    }
                }
            }
            println!("{hz} {side}: hand at most {fastest:.2} m/s after takeoff");
            assert!(fastest < 3., "the hand jumps at {fastest} m/s");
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

#[test]
fn restarting_at_a_pin_leaves_the_previous_arm_swing_behind() {
    for hz in [30, 60, 240] {
        let view = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for rewind in [false, true] {
            let ski = |turn: f64| {
                let mut anim = Animator::new(&CharacterTuning::default());
                let mut before = on_snow(turn);
                before.velocity.z = 19.;
                for i in 1..=hz {
                    before.time = f64::from(i) * view.dt;
                    before.tick = (before.time * 1000.).round() as u64;
                    anim.update(&before, &view);
                }
                let mut pin = on_snow(0.);
                if !rewind {
                    pin.events.push(SimEvent::Restart);
                    pin.tick = 1010;
                }
                let pose = anim.update(&pin, &view);
                [0, 1].map(|side| held_pole(anim.skeleton(), &pose, side))
            };
            for (a, b) in ski(-0.9)
                .into_iter()
                .flatten()
                .zip(ski(0.9).into_iter().flatten())
            {
                assert!(
                    a.distance(b) < 1e-5,
                    "{hz} Hz, rewind {rewind}, {} m",
                    a.distance(b)
                );
            }
        }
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

#[test]
fn the_outside_grip_leads_on_a_fast_powder_turn() {
    let slope = DQuat::from_rotation_x(0.5);
    for direction in [-1., 1.] {
        let mut s = on_snow(0.75 * direction);
        bank_pose(&mut s, slope);
        s.velocity = slope * DVec3::Z * 38.;
        for ski in &mut s.skis {
            ski.load = 410.;
            ski.hardness = 0.18;
            ski.sinkage = 0.095;
        }
        let view = AnimView {
            ground: &|_, z| -z * 0.5f64.tan(),
            ..flat()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        assert!(anim.has_poles());
        let mut lead = 0.;
        for frame in 0..120 {
            s.tick += 1;
            s.time += view.dt;
            let pose = anim.update(&s, &view);
            if frame < 60 {
                continue;
            }
            let sk = anim.skeleton();
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            let fwd = sk.world_bone_rotation(Bone::Spine3, &pose.bones) * DVec3::Z;
            let delta = at(Bone::HandL) - at(Bone::HandR);
            lead += direction * delta.dot(fwd);
        }
        assert!(
            (0.05..0.16).contains(&(lead / 60.)),
            "{direction} {}",
            lead / 60.
        );
    }
}

#[test]
fn downhill_pole_strokes_shorten_without_losing_the_finish() {
    for hz in [30, 60, 240] {
        let stroke = |grade: f64, speed: f64| {
            let slope = DQuat::from_rotation_x(grade);
            let forward = slope * DVec3::Z;
            let view = AnimView {
                ground: &|_, z| -z * grade.tan(),
                dt: 1. / f64::from(hz),
                ..flat()
            };
            let mut s = on_snow(0.);
            bank_pose(&mut s, slope);
            s.velocity = forward * speed;
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut finish = [0.; 2];
            for i in 1..=hz + hz / 2 {
                s.time = f64::from(i) * view.dt;
                s.control.stroke = 2. * (s.time - 1.).max(0.);
                let pose = anim.update(&s, &view);
                if s.control.stroke < 0.2 {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |bone| sk.world_bone_position(bone, pose.origin, &pose.bones);
                for (side, hand) in [Bone::HandL, Bone::HandR].into_iter().enumerate() {
                    let [_, tip] = held_pole(sk, &pose, side);
                    let high = tip.dot(slope * DVec3::Y);
                    // At 100 ms the fast, steep control is just touching down.
                    let limit = if s.control.stroke <= 0.201 {
                        0.007
                    } else {
                        0.006
                    };
                    assert!(high.abs() < limit, "{grade} {speed} {hz} tip {high}");
                    finish[side] = (at(hand) - at(Bone::Pelvis)).dot(forward);
                }
            }
            finish
        };
        for grade in [0., 0.29, 0.86] {
            let start = stroke(grade, 2.);
            let glide = stroke(grade, 9.5);
            for (slow, fast) in start.into_iter().zip(glide) {
                assert!(
                    fast < 0. && slow < 0.,
                    "{grade} {hz} lost hip {slow} {fast}"
                );
                if grade == 0. {
                    assert!(
                        (fast - slow).abs() < 0.005,
                        "{hz} flat finish {slow} {fast}"
                    );
                } else {
                    assert!(
                        fast > slow + 0.025,
                        "{grade} {hz} identical finish {slow} {fast}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_downhill_basket_trails_beside_the_skis_in_a_fast_sideslip() {
    let pitch = 54_f64.to_radians();
    let slope = DQuat::from_rotation_x(pitch);
    let view = AnimView {
        ground: &|_, z| -z * pitch.tan(),
        ..flat()
    };
    for (side, pole) in [(1., Bone::PoleL), (-1., Bone::PoleR)] {
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.worn = 1.;
        let mut s = on_snow(side * 0.85);
        let yaw = slope * DQuat::from_rotation_y(-side * 1.2);
        let run = slope * DVec3::Z;
        s.velocity = run * 26.;
        for part in [&mut s.pelvis, &mut s.upper]
            .into_iter()
            .chain(&mut s.boots)
            .chain(s.skis.iter_mut().map(|ski| &mut ski.pose))
        {
            part.p = yaw * part.p;
            part.q = yaw * part.q;
        }
        for frame in 0..60 {
            s.tick += 1;
            s.time += view.dt;
            let pose = anim.update(&s, &view);
            if frame >= 50 {
                let skel = anim.skeleton();
                let way = skel.world_bone_rotation(pole, &pose.bones) * DVec3::NEG_Y;
                let back = way.dot(yaw * DVec3::NEG_Z);
                assert!(
                    back > 0.75 && way.dot(run) < 0.,
                    "{pole:?} at {frame}: {way:?} back {back}"
                );
            }
        }
    }
}
