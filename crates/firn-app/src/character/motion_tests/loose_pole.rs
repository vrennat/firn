//! Poles that swing from their straps stay out of the falling body.
use super::*;
use firn_sim::crash::trial::cases;

/// Draws a choice of falls at `hz` frames per second. However many there are, a pole
/// must neither stay in the trunk or a thigh nor snap round.
fn check(hz: usize) {
    let step = 1000 / hz;
    let dt = step as f64 / 1000.;
    let (mut frames, mut trunk, mut thigh, mut fast) = (0, 0, 0, 0_f64);
    for case in cases().iter().step_by(13) {
        let ground = case.ground();
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&case.start);
        let mut anim = Animator::new(&Default::default());
        let mut last = [None; 2];
        for tick in 1..=3000 {
            sim.step(&ground, &InputFrame::default());
            if tick % step != 0 {
                continue;
            }
            let s = sim.snapshot();
            if s.mode != SkierMode::Crashed {
                break;
            }
            let pose = anim.on_hill(s, &ground, dt);
            // The drawn body takes a moment to go over into the fall.
            if tick < 300 {
                continue;
            }
            let skel = anim.skeleton();
            let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            for (pole, last) in [Bone::PoleL, Bone::PoleR].into_iter().zip(&mut last) {
                let way = skel.world_bone_rotation(pole, &pose.bones) * DVec3::NEG_Y;
                if let Some(old) = last.replace(way) {
                    fast = fast.max(way.angle_between(old) / dt);
                }
                let shaft = [0.15, skel.pole_len].map(|l| at(pole) + way * l);
                let gap = |a, b| between(shaft, [at(a), at(b)]);
                frames += 1;
                trunk += usize::from(gap(Bone::Pelvis, Bone::Spine3) < 0.11);
                let legs = [(Bone::ThighL, Bone::ShankL), (Bone::ThighR, Bone::ShankR)];
                thigh += usize::from(legs.into_iter().any(|(a, b)| gap(a, b) < 0.065));
            }
        }
    }
    let share = |n: usize| 100. * n as f64 / frames as f64;
    let [trunk, thigh] = [trunk, thigh].map(share);
    println!("{hz} Hz, {frames} poles: trunk {trunk:.2} %, thigh {thigh:.2} %, {fast:.1} rad/s");
    assert!(frames > hz * 30, "only {frames}");
    assert!(trunk < 0.2, "{hz} Hz: in the trunk {trunk:.2} %");
    assert!(thigh < 0.5, "{hz} Hz: in a thigh {thigh:.2} %");
    assert!(fast < 24.5, "{hz} Hz: {fast:.1} rad/s");
}

#[test]
fn a_loose_pole_stays_out_of_the_body_at_60_frames() {
    check(62);
}

#[test]
fn a_loose_pole_stays_out_of_the_body_at_250_frames() {
    check(250);
}

/// A pole that lies in powder is drawn out of it as the skier starts to get up, not
/// pulled out in one frame.
#[test]
fn a_loose_pole_does_not_snap_as_the_skier_starts_to_get_up() {
    for hz in [62, 250] {
        let step = 1000 / hz;
        let dt = step as f64 / 1000.;
        let (mut rises, mut worst) = (0, (0_f64, String::new()));
        let powder =
            |c: &&firn_sim::crash::trial::Case| c.snow == firn_sim::snow::SnowPreset::ColdPowder;
        for case in cases().iter().filter(powder).step_by(4) {
            let ground = case.ground();
            let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
            sim.falls.get_up = true;
            sim.topple(&case.start);
            let mut anim = Animator::new(&Default::default());
            let mut last = [None; 2];
            let mut risen = 0.;
            for tick in 1..=12_000 {
                sim.step(&ground, &InputFrame::default());
                if tick % step != 0 {
                    continue;
                }
                let s = sim.snapshot();
                if s.mode != SkierMode::Crashed || risen > 0.3 {
                    break;
                }
                let pose = anim.on_hill(s, &ground, dt);
                let skel = anim.skeleton();
                if s.rise > 0. {
                    rises += usize::from(risen == 0.);
                    risen += dt;
                }
                for (pole, last) in [Bone::PoleL, Bone::PoleR].into_iter().zip(&mut last) {
                    let way = skel.world_bone_rotation(pole, &pose.bones) * DVec3::NEG_Y;
                    let old = last.replace(way);
                    if let Some(old) = old.filter(|_| risen > 0.) {
                        let turn = way.angle_between(old) / dt;
                        if turn > worst.0 {
                            let tip = skel.world_bone_position(pole, pose.origin, &pose.bones)
                                + way * skel.pole_len;
                            let under = 100. * (ground.height(tip.x, tip.z) - tip.y);
                            worst = (
                                turn,
                                format!(
                                    "{} {risen:.3} s into the rise, tip {under:.0} cm under",
                                    case.name
                                ),
                            );
                        }
                    }
                }
            }
        }
        println!("{hz} Hz, {rises} rises: {:.1} rad/s, {}", worst.0, worst.1);
        assert!(rises > 10, "only {rises}");
        assert!(worst.0 < 24.5, "{hz} Hz: {:.1} rad/s, {}", worst.0, worst.1);
    }
}
