//! Hands that keep hold of their poles in a fall.
use super::*;

/// Angle between each fist and its pole, rad, and how fast each hand turns, rad/s,
/// through a fall.
fn grips(lane: Lane, start: f64, speed: f64) -> (Vec<f64>, Vec<f64>) {
    let ski = SkiPreset::AllMountain;
    let (mut ride, _) = trees_on_slope(lane, ski, start, speed, &[(0., 0., 0.2)]);
    let mut anim = Animator::new(&Default::default());
    let dt = 1. / 60.;
    let (mut down, mut last) = (0, [None; 2]);
    let (mut off, mut turns) = (vec![], vec![]);
    for _ in 0..480 {
        let s = ride.advance_driven(dt, |_| InputFrame::default(), |_| {});
        let fallen = s.mode == SkierMode::Crashed;
        if fallen && down == 0 {
            // The tree has done its part. An arm beside one keeps clear of it.
            ride.hill = crate::ride::Hill::Fixture(firn_sim::test_hill::TestHill::default().into());
        }
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        down = if fallen && s.rise <= 0. { down + 1 } else { 0 };
        // The drawn body takes a moment to go over into the fall.
        if down < 18 {
            continue;
        }
        let q = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
        let sides = [
            (Bone::HandL, Bone::FistL, Bone::PoleL),
            (Bone::HandR, Bone::FistR, Bone::PoleR),
        ];
        for ((hand, fist, pole), last) in sides.into_iter().zip(&mut last) {
            off.push((q(fist) * DVec3::NEG_Z).angle_between(q(pole) * DVec3::NEG_Y));
            let now = q(hand) * DVec3::X;
            if let Some(old) = last.replace(now) {
                turns.push(now.angle_between(old) / dt);
            }
        }
    }
    (off, turns)
}

#[test]
fn a_fallen_skier_keeps_both_poles_in_the_fists_with_quiet_hands() {
    for lane in [Lane::Ice, Lane::Groomed, Lane::Powder] {
        for (start, speed) in [(210., 14.), (330., 24.)] {
            let (mut off, mut turns) = grips(lane, start, speed);
            assert!(
                off.len() > 600,
                "{lane:?} {start}: only {} hands",
                off.len()
            );
            off.sort_by(f64::total_cmp);
            turns.sort_by(f64::total_cmp);
            let (middle, most) = (off[off.len() / 2], off[off.len() * 9 / 10]);
            let fast = turns[turns.len() * 9 / 10];
            println!("{lane:?} {start}: off {middle:.2} {most:.2} rad, turn {fast:.1} rad/s");
            assert!(
                middle < 0.2,
                "{lane:?} {start}: {middle} rad off in the middle"
            );
            assert!(most < 0.8, "{lane:?} {start}: {most} rad off");
            assert!(
                fast < 12.,
                "{lane:?} {start}: a hand shakes at {fast} rad/s"
            );
        }
    }
}
