//! Where a skier looks, and the shoulder they look over.
use super::*;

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
fn a_fast_switch_glance_follows_the_turn_without_locking_the_neck() {
    for hz in [30, 60, 240] {
        let view = AnimView {
            dt: 1. / f64::from(hz),
            ..flat()
        };
        for side in [-1., 1.] {
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut s = on_snow(0.);
            s.velocity = DVec3::new(side, 0., -18.);
            for ski in &mut s.skis {
                ski.pose.q = DQuat::from_rotation_z(-side * 0.48);
                ski.edge_angle = -side * 0.48;
            }
            // Start releasing the turn before the skis have rolled flat.
            let mut holding = 0.;
            let mut releasing = f64::INFINITY;
            for frame in 0..=2 * hz {
                s.time = f64::from(frame) * view.dt;
                s.tick = frame as u64;
                s.control.edge_target = -side * 0.7 * (1. - (s.time - 1.).max(0.) * 2.).max(0.);
                let pose = anim.update(&s, &view);
                let rot = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
                let aim = rot(Bone::Head) * DVec3::Z;
                let local = rot(Bone::Spine3).conjugate() * aim;
                let yaw = side * local.x.atan2(local.z);
                if frame == hz {
                    holding = yaw;
                } else if frame > hz {
                    assert!(side * aim.x > 0.6 && aim.dot(s.velocity) > 0.);
                    releasing = releasing.min(yaw);
                }
            }
            assert!(
                holding - releasing > 0.04 && releasing > 0.85,
                "side {side}, {hz} Hz, holding {holding}, releasing {releasing}"
            );
        }
    }
}

#[test]
fn the_head_goes_round_with_the_body_in_a_long_ground_spin() {
    // Turn of the head from the chest each frame, degrees to the left.
    let spin = |rate: f64, stop: f64, secs: f64, hz: f64| {
        let view = AnimView {
            dt: 1. / hz,
            ..flat()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut looks = vec![];
        for frame in 0..(secs * hz) as u64 {
            let time = frame as f64 * view.dt;
            let mut s = on_snow(0.);
            s.time = time;
            s.tick = (time * 1000.) as u64;
            bank_pose(
                &mut s,
                DQuat::from_rotation_y((rate * time).clamp(-stop, stop)),
            );
            s.velocity = DVec3::Z * 22.;
            let pose = anim.update(&s, &view);
            let rot = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
            let eyes = rot(Bone::Spine3).conjugate() * rot(Bone::Head) * DVec3::Z;
            looks.push(eyes.x.atan2(eyes.z).to_degrees());
        }
        looks
    };
    for hz in [30., 60., 120.] {
        for rate in [-7.2, 7.2_f64] {
            let looks = spin(rate, 100., 4., hz);
            let ahead: Vec<_> = (looks[(1.3 * hz) as usize..].iter())
                .map(|v| v * rate.signum())
                .collect();
            let low = ahead.iter().copied().fold(f64::MAX, f64::min);
            let high = ahead.iter().copied().fold(f64::MIN, f64::max);
            println!("{hz} {rate}: {low:.1} to {high:.1} degrees into the spin");
            assert!(high - low < 8., "swings from {low} to {high}");
            assert!(low > 0., "looks where the spin goes");

            // The first half turn still holds the way ahead.
            let half = spin(rate, core::f64::consts::PI, 2., hz);
            let most = half.iter().map(|v| v.abs()).fold(0., f64::max);
            assert!(most > 55., "{most}");
            assert!(half[half.len() - 1].abs() > 45., "back over a shoulder");
            // Stopping backwards after more turns ends up looking there too.
            let more = spin(rate, 5. * core::f64::consts::PI, 4.5, hz);
            assert!(more[more.len() - 1].abs() > 45., "{:?}", more.last());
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

/// The body leans the same way over the snow all the while, so against the chest
/// the head has to tip another way at every moment.
#[test]
fn the_head_stays_level_while_spinning_round_and_round_on_the_snow() {
    for sign in [-1., 1.] {
        for hz in [60, 240] {
            let view = AnimView {
                dt: 1. / f64::from(hz),
                ..flat()
            };
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut tipped = 0_f64;
            let mut turns = [f64::MAX, f64::MIN];
            for frame in 0..4 * hz {
                let mut s = on_snow(0.);
                s.time = f64::from(frame) * view.dt;
                s.tick = frame as u64;
                s.velocity = DVec3::Z * 30.;
                let round = DQuat::from_rotation_y(sign * 6.8 * s.time);
                let lean = DQuat::from_rotation_z(0.35);
                for pose in [&mut s.pelvis, &mut s.upper] {
                    *pose = Pose::new(lean * (round * pose.p), lean * round * pose.q);
                }
                for i in 0..2 {
                    for pose in [&mut s.boots[i], &mut s.skis[i].pose] {
                        *pose = Pose::new(round * pose.p, round * pose.q);
                    }
                }
                let pose = anim.update(&s, &view);
                let rot = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
                let head = rot(Bone::Head);
                if s.time > 2. {
                    tipped = tipped.max((head * DVec3::Y).angle_between(DVec3::Y));
                    let ahead = rot(Bone::Spine3).conjugate() * (head * DVec3::Z);
                    let turn = ahead.x.atan2(ahead.z);
                    turns = [turns[0].min(turn), turns[1].max(turn)];
                }
            }
            let (tipped, swing) = (tipped.to_degrees(), (turns[1] - turns[0]).to_degrees());
            assert!(
                tipped < 3. && swing < 9.,
                "spin {sign}, {hz} Hz: tips {tipped:.1} and swings {swing:.1} degrees"
            );
        }
    }
}
