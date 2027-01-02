//! Hands and poles in a tuck, and on the way in and out of it.
use super::*;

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
        anim.fit(crate::character::look::Body {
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

#[test]
fn helmet_release_clears_both_sleeves_as_the_legs_absorb_a_landing() {
    let pitch = 0.45_f64;
    let slope = DQuat::from_rotation_x(pitch);
    for (hz, height, build, shape) in [(30, 4, 6, 4), (60, 15, 15, 15), (240, 4, 6, 4)] {
        let view = AnimView {
            ground: &|_, z| 0.04 - z * pitch.tan(),
            dt: 1. / f64::from(hz),
            ..flat()
        };
        let mut s = on_snow(0.);
        bank_pose(&mut s, slope);
        let boots = (s.boots[0].p + s.boots[1].p) * 0.5;
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.fit(crate::character::look::Body {
            height,
            build,
            shape,
            fine: [0; 3],
        });
        anim.worn = 1.;
        for frame in 0..=2 * hz {
            let t = f64::from(frame - hz) * view.dt;
            s.time += view.dt;
            s.tick += 1;
            // Let go just before touchdown. The knees bend faster than
            // the baskets can swing out from under the elbows.
            let air = (-0.6..0.10).contains(&t);
            s.mode = if air {
                SkierMode::Airborne
            } else {
                SkierMode::Skiing
            };
            s.control.tuck = (-t.max(0.) / 0.15).exp();
            let load = ((t - 0.10) / 0.12).clamp(0., 1.);
            s.velocity = slope * DVec3::Z * 32.;
            if air {
                s.velocity.y -= 9.81 * (t + 0.25);
            }
            s.pelvis.p = boots + DVec3::new(0., 0.86 - 0.34 * load, 0.24 - 0.12 * load);
            s.pelvis.q = DQuat::from_rotation_x(0.32 - 0.23 * load);
            s.upper.p = s.pelvis.p + DVec3::new(0., 0.32, 0.24 - 0.04 * load);
            s.upper.q = DQuat::from_rotation_x(0.77 - 0.07 * load);
            for ski in &mut s.skis {
                ski.hardness = 0.19;
                ski.sinkage = 0.04 * load;
                ski.load = 1100. * load;
            }
            let pose = anim.update(&s, &view);
            if t >= 0. {
                for side in 0..2 {
                    let [_, tip] = held_pole(anim.skeleton(), &pose, side);
                    assert!(tip.y > (view.ground)(tip.x, tip.z));
                }
            }
        }
    }
}

#[test]
fn helmet_grip_keeps_the_pole_seated_on_a_steep_descent() {
    let pitch = 0.70_f64;
    let slope = DQuat::from_rotation_x(pitch);
    let view = AnimView {
        ground: &|_, z| -z * pitch.tan(),
        ..flat()
    };
    for turn in [-0.27, 0.27] {
        let mut s = on_snow(turn);
        bank_pose(&mut s, slope);
        // Standing above the boots, with the skis following the fall line.
        s.pelvis = Pose::new(
            DVec3::new(0.2 * turn, 0.77, 0.35),
            DQuat::from_rotation_x(0.05) * DQuat::from_rotation_z(-0.32 * turn),
        );
        s.upper = Pose::new(
            s.pelvis.p + DVec3::new(0.1 * turn, 0.35, 0.16),
            DQuat::from_rotation_x(0.54),
        );
        s.velocity = slope * DVec3::Z * 33.;
        s.control.effort = turn.abs();
        for ski in &mut s.skis {
            ski.load = 530.;
            ski.hardness = 0.15;
        }
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.worn = 1.;
        for frame in 0..72 {
            s.time += view.dt;
            s.tick += 1;
            let pose = anim.update(&s, &view);
            if frame < 36 {
                continue;
            }
            let sk = anim.skeleton();
            for (side, [_, forearm, _, fist, _]) in ARMS.into_iter().enumerate() {
                let [_, tip] = held_pole(sk, &pose, side);
                assert!(tip.y > (view.ground)(tip.x, tip.z));
                let axis = |b| sk.world_bone_rotation(b, &pose.bones) * DVec3::Y;
                let bend = axis(forearm).angle_between(axis(fist)).to_degrees();
                assert!(bend < 45., "{turn} {frame} {fist:?} {bend}");
            }
        }
    }
}

#[test]
fn a_half_tuck_off_a_lip_keeps_the_grips_below_the_face() {
    let pitch = 0.62_f64;
    let slope = DQuat::from_rotation_x(pitch);
    for hz in [30, 60, 240] {
        let mut s = on_snow(0.);
        bank_pose(&mut s, slope);
        let boots = (s.boots[0].p + s.boots[1].p) * 0.5;
        let mut anim = Animator::new(&CharacterTuning::default());
        let dt = 1. / f64::from(hz);
        s.pelvis.p = boots + DVec3::new(0., 0.87, 0.22);
        s.pelvis.q = DQuat::from_rotation_x(0.36);
        s.upper.p = s.pelvis.p + DVec3::new(0., 0.31, 0.24);
        s.upper.q = DQuat::from_rotation_x(0.78);
        s.com = s.pelvis.p;
        for frame in 0..=hz + hz / 2 {
            let t = f64::from(frame - hz) * dt;
            s.time += dt;
            s.tick += 1;
            // The slope drops away and the skis unload before the
            // simulation switches to Airborne. Ease out of the tuck
            // over the lip, then bring the hands together again.
            let air = (t + 0.10).max(0.);
            let height = (4.8 - 4.905 * air) * air;
            let view = AnimView {
                ground: &|_, z| -height - z * pitch.tan(),
                dt,
                ..flat()
            };
            s.velocity = slope * DVec3::Z * 30.;
            if t >= 0. {
                s.mode = SkierMode::Airborne;
                s.velocity.y += 2. - 9.81 * air;
            }
            s.control.tuck = if t < 0. {
                0.35 - t.max(-0.16) * 1.3
            } else {
                (0.35 + 2.5 * t).min(0.85)
            };
            let pose = anim.update(&s, &view);
            if t < 0. {
                continue;
            }
            let sk = anim.skeleton();
            let q = |b| sk.world_bone_rotation(b, &pose.bones);
            let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
            for (side, [_, forearm, _, fist, pole]) in ARMS.into_iter().enumerate() {
                let [grip, _] = held_pole(sk, &pose, side);
                let bend = (q(forearm) * DVec3::Y).angle_between(q(fist) * DVec3::Y);
                assert!(bend.to_degrees() < 77., "{pole:?} at {hz} Hz, {t} s");
                if (0.10..0.28).contains(&t) {
                    let drop = at(Bone::Head).y - grip.y;
                    assert!(drop > 0.25, "{pole:?} only {drop} m below the head");
                }
            }
        }
    }
}

#[test]
fn helmet_tuck_keeps_the_wrist_in_line_over_a_lip() {
    let slope = DQuat::from_rotation_x(0.35);
    let mut s = on_snow(0.);
    bank_pose(&mut s, slope);
    s.control.tuck = 1.;
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.worn = 1.;
    let view = AnimView {
        ground: &|_, z| -z * 0.35_f64.tan(),
        ..flat()
    };
    for frame in 0..108 {
        s.time += view.dt;
        s.tick += 1;
        let mut velocity = DVec3::Z * 33.;
        if frame >= 60 {
            s.mode = SkierMode::Airborne;
            velocity.y = 9.81 * (0.4 - f64::from(frame - 60) * view.dt);
        }
        s.velocity = slope * velocity;
        let pose = anim.update(&s, &view);
        if frame < 54 {
            continue;
        }
        let sk = anim.skeleton();
        let q = |b| sk.world_bone_rotation(b, &pose.bones);
        for (side, [_, forearm, wrist, fist, _]) in ARMS.into_iter().enumerate() {
            held_pole(sk, &pose, side);
            // The forearms come up from below and the wrists cock over the
            // grips.
            let rise = (q(forearm) * DVec3::NEG_Y).dot(slope * DVec3::Y);
            assert!(
                frame >= 60 || rise > 0.3,
                "{forearm:?} came in flat, {rise}"
            );
            let bend = |b| {
                (q(forearm) * DVec3::Y)
                    .angle_between(q(b) * DVec3::Y)
                    .to_degrees()
            };
            assert!(
                bend(wrist) < 45. && bend(fist) < 59.,
                "{frame} {wrist:?} {} {}",
                bend(wrist),
                bend(fist)
            );
        }
    }
}

#[test]
fn a_quilted_jacket_leaves_room_to_trail_both_shafts_in_a_fast_tuck() {
    use crate::character::look::{Body, Part};

    let angle = 0.9_f64;
    let slope = DQuat::from_rotation_x(angle);
    for hz in [30, 60, 240] {
        let view = AnimView {
            ground: &|_, z| -z * angle.tan(),
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for (height, build, shape) in [(4, 6, 4), (15, 15, 15)] {
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.requested.part_mut(Part::Jacket).style = 1; // Puffer
            anim.fit(Body {
                height,
                build,
                shape,
                fine: [0; 3],
            });
            let mut s = on_snow(0.12);
            bank_pose(&mut s, slope);
            s.velocity = slope * DVec3::Z * 46.;
            for i in 0..2 * hz {
                s.tick += 1;
                s.time += view.dt;
                s.control.tuck = 1. - (-s.time / 0.12).exp();
                let pose = anim.update(&s, &view);
                if i < hz {
                    continue;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                for (side, [shoulder, forearm, ..]) in ARMS.into_iter().enumerate() {
                    let [grip, tip] = held_pole(sk, &pose, side);
                    let axis = (tip - grip).normalize();
                    let start = grip + axis * 0.12;
                    let (u, v) = firn_sim::math::closest([start, tip], [at(shoulder), at(forearm)]);
                    let gap = start
                        .lerp(tip, u)
                        .distance(at(shoulder).lerp(at(forearm), v));
                    assert!(gap > 0.10 * sk.scale, "upper sleeve gap {gap}, {hz} Hz");
                    assert!(
                        axis.dot(slope * DVec3::Z) < -0.9 && axis.x.abs() < 0.06,
                        "shaft flared to {axis:?}, {hz} Hz"
                    );
                }
            }
        }
    }
}

#[test]
fn a_racing_tuck_keeps_the_elbows_low_and_the_poles_close_to_the_skis() {
    let angle = 0.49_f64;
    let slope = DQuat::from_rotation_x(angle);
    let up = slope * DVec3::Y;
    let view = AnimView {
        ground: &|_, z| -z * angle.tan(),
        ..flat()
    };
    let mut s = on_snow(0.);
    bank_pose(&mut s, slope);
    s.velocity = slope * DVec3::Z * 30.;
    s.control.tuck = 1.;
    let mut anim = Animator::new(&CharacterTuning::default());
    for frame in 0..72 {
        s.time += view.dt;
        s.tick += 16;
        let pose = anim.update(&s, &view);
        if frame < 60 {
            continue;
        }
        let sk = anim.skeleton();
        let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
        let width = at(Bone::ForearmL).distance(at(Bone::ForearmR));
        assert!(width < 0.76, "elbows {width} m apart");
        for (side, [shoulder, elbow, ..]) in ARMS.into_iter().enumerate() {
            let drop = (at(shoulder) - at(elbow)).dot(up);
            assert!(drop > 0.25, "elbow {drop} m below shoulder");
            let [grip, tip] = held_pole(sk, &pose, side);
            assert!((tip - grip).x.abs() < 0.12);
        }
    }
}

#[test]
fn the_grips_clear_both_sleeves_coming_out_of_a_racing_tuck() {
    let pitch = 0.54_f64;
    let slope = DQuat::from_rotation_x(pitch);
    let up = slope * DVec3::Y;
    // The tips ride high in soft snow. The baskets have less room
    // below the elbows as the skier comes up out of the tuck.
    let depth = 0.18;
    for hz in [30, 60, 240] {
        let view = AnimView {
            ground: &|_, z| depth / pitch.cos() - z * pitch.tan(),
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for turn in [-0.15, 0.15] {
            let mut s = on_snow(turn);
            bank_pose(&mut s, slope);
            s.velocity = slope * DVec3::Z * 28.44;
            for ski in &mut s.skis {
                ski.sinkage = depth;
                ski.hardness = 0.03;
                ski.load = 650.;
            }
            let boots = (s.boots[0].p + s.boots[1].p) * 0.5;
            s.pelvis.q = DQuat::from_rotation_z(turn * 0.5) * DQuat::from_rotation_x(0.07);
            s.upper.q = DQuat::from_rotation_x(0.60);
            let mut anim = Animator::new(&CharacterTuning::default());
            anim.fit(crate::character::look::Body {
                height: 4,
                shape: 4,
                ..Default::default()
            });
            for frame in 0..=2 * hz {
                s.time += view.dt;
                s.tick += 1;
                let released = f64::from((frame - hz).max(0)) * view.dt;
                let tuck = (-released / 0.15).exp();
                s.control.tuck = tuck;
                s.pelvis.p = boots + DVec3::new(0., 0.63, -0.04 - 0.18 * tuck);
                s.upper.p = s.pelvis.p + DVec3::new(0., 0.34, 0.17);
                for (ski, boot) in s.skis.iter_mut().zip(&mut s.boots) {
                    let q =
                        DQuat::from_rotation_x(0.23 + 0.24 * tuck) * DQuat::from_rotation_z(turn);
                    ski.pose.q = q;
                    boot.q = q;
                }
                let pose = anim.update(&s, &view);
                if frame >= hz {
                    for side in 0..2 {
                        let [_, tip] = held_pole(anim.skeleton(), &pose, side);
                        assert!(tip.dot(up) > depth, "tip dragged at {released}");
                    }
                }
            }
        }
    }
}

#[test]
fn tucked_shafts_pass_under_the_arms_on_steep_snow() {
    let angle = 0.94_f64;
    let slope = DQuat::from_rotation_x(angle);
    let view = AnimView {
        ground: &|_, z| -z * angle.tan(),
        ..flat()
    };
    for worn in [0., 1.] {
        let mut s = on_snow(0.12);
        bank_pose(&mut s, slope);
        s.velocity = slope * DVec3::Z * 64.;
        s.control.tuck = 1.;
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.worn = worn;
        for frame in 0..72 {
            s.time += view.dt;
            s.tick += 1;
            let pose = anim.update(&s, &view);
            if frame < 60 {
                continue;
            }
            let sk = anim.skeleton();
            let chest = sk.world_bone_rotation(Bone::Spine3, &pose.bones);
            for (side, [arm, _, _, _, pole]) in ARMS.into_iter().enumerate() {
                let [grip, tip] = held_pole(sk, &pose, side);
                let shoulder = sk.world_bone_position(arm, pose.origin, &pose.bones);
                let local = |p| chest.conjugate() * (p - shoulder);
                if worn == 0. {
                    let spread = (tip - grip).x.abs();
                    assert!(spread < 0.18, "{pole:?} flared {spread} m across the skis");
                }
                // At the ribs a shaft should run just outside the jacket.
                let at = local(grip);
                let dir = local(tip) - at;
                let below = at + dir * ((-0.16 - at.y) / dir.y);
                let outside = if side == 0 { below.x } else { -below.x };
                assert!(
                    (0.02..0.16).contains(&outside) && (0.01..0.24).contains(&below.z),
                    "{pole:?} missed the armpit at {below:?}, helmet {worn}"
                );
            }
        }
    }
}
