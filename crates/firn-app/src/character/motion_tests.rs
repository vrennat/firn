//! Interactions between the physics and the rig, sampled at display rate.
use super::{AnimView, Animator, Bone, CharacterTuning, SKI_BONES};
use crate::ride::Ride;
use firn_sim::{
    crash::trial::between,
    input::{Buttons, InputFrame},
    sim::Spawn,
    skier::{ANKLE, Grab},
    snapshot::{SimEvent, SkierMode},
    terrain::Terrain,
    test_hill::Lane,
};
use firn_world::{
    World,
    park::stunt::{Stunt, attempt},
};
use glam::DVec3;

const DT: f64 = 1. / 60.;

#[test]
fn held_grabs_keep_knees_in_order_and_bindings_closed_through_touchdown() {
    let mut park = World::build(firn_world::mountain("park").unwrap()).unwrap();
    park.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
    let view = AnimView {
        dt: DT,
        look_ahead: None,
        ground: &|x, z| park.height(x, z),
    };
    for (feature, grab, hold, spin) in [
        ("Large table", Grab::TruckDriver, 99., 0.),
        ("Extra large table", Grab::TruckDriver, 1.35, 0.),
        ("Extra large table", Grab::Mute, 1.20, -1.),
    ] {
        let (track, index) = park
            .park()
            .unwrap()
            .tracks()
            .iter()
            .find_map(|track| {
                let i = track.features().iter().position(|f| f.name == feature)?;
                Some((track, i))
            })
            .unwrap();
        let trick = Stunt {
            pop: true,
            pace: 1.,
            push: 0.05,
            until: 0.75,
            spin,
            grab: Some((grab, hold)),
            ..Default::default()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut frames = 0;
        let mut held = 0;
        let mut landed = 0;
        let told = attempt(&park, track, index, &trick, |s| {
            if s.time < frames as f64 * DT {
                return;
            }
            frames += 1;
            let pose = anim.update(s, &view);
            let skel = anim.skeleton();
            let p = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let q = |b| skel.world_bone_rotation(b, &pose.bones);
            let left = q(Bone::Pelvis) * DVec3::X;
            let knees = (p(Bone::ShankL) - p(Bone::ShankR)).dot(left);
            assert!(knees > 0.06, "{grab:?} frame {frames}, knees {knees}");
            let skiing = held > 0 && s.mode == SkierMode::Skiing;
            for (i, boot) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
                let binding = Bone::ski_bone(i, SKI_BONES / 2);
                let gap = p(boot).distance(p(binding) + q(binding) * ANKLE);
                assert!(
                    s.skis[i].attached && gap < 0.003,
                    "{grab:?} frame {frames}, boot {i} missed by {gap}"
                );
                if skiing {
                    // Legs caught out by the snow are still on their way, for 0.1 s.
                    let late = (1. - landed as f64 * DT / 0.1).max(0.);
                    let drift = p(boot).distance(s.boots[i].p);
                    assert!(
                        drift < 0.01 + 0.05 * late,
                        "{grab:?} frame {frames}, boot {i} moved by {drift} on snow"
                    );
                }
            }
            landed += usize::from(skiing);
            if s.trick.grab == Some(grab) {
                held += 1;
                if grab == Grab::Mute {
                    // The right hand takes the inside edge of the left ski.
                    let arm = [
                        p(Bone::ForearmR),
                        p(Bone::HandR).lerp(p(Bone::ForearmR), 0.3),
                    ];
                    for seg in 1..SKI_BONES {
                        let ski = [seg - 1, seg].map(|j| p(Bone::ski_bone(0, j)));
                        assert!(between(arm, ski) > 0.11, "sleeve through ski at {frames}");
                    }
                }
            }
        });
        assert!(
            !told.fell && held > 30 && landed > 25,
            "{grab:?} {told:?}, {held} held, {landed} landed"
        );
    }
}

#[test]
fn getting_up_while_sliding_keeps_the_skis_with_the_feet() {
    let mut ride = Ride::real_test_hill(
        Lane::Groomed,
        Default::default(),
        Default::default(),
        Default::default(),
    );
    ride.restart(Some(Spawn {
        x: -8. + 5. * (4. * 2.4_f64).sin(),
        z: 72.,
        speed: 12.,
        heading: DVec3::Z,
    }));
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut hit = None;
    let mut last: Option<[glam::DQuat; 2]> = None;
    let mut back = None;
    for frame in 0..265 {
        let s = ride.advance_driven(
            DT,
            |r| {
                let s = r.snapshot();
                let mut input = InputFrame::default();
                if s.mode == SkierMode::Crashed
                    && (0.6..0.75).contains(&(s.time - *hit.get_or_insert(s.time)))
                {
                    input.buttons = Buttons::POLE_PUSH;
                }
                input
            },
            |_| {},
        );
        let pose = anim.update(
            &s,
            &AnimView {
                dt: DT,
                look_ahead: None,
                ground: &|x, z| ride.hill.height(x, z),
            },
        );
        let skel = anim.skeleton();
        let skis = [Bone::SkiL3, Bone::SkiR3].map(|b| skel.world_bone_rotation(b, &pose.bones));
        if s.events.contains(&SimEvent::BackUp) {
            assert!(s.velocity.length() > 1.);
            back = Some(frame);
        }
        if (s.rise > 0. || back.is_some())
            && let Some(previous) = last
        {
            for (i, (old, now)) in skis.into_iter().zip(previous).enumerate() {
                let turn = old.angle_between(now);
                assert!(
                    turn < 0.45,
                    "ski {i} jumped {:.1} degrees on frame {frame}",
                    turn.to_degrees()
                );
                if back.is_some() {
                    let foot = [Bone::BootL, Bone::BootR][i];
                    let ankle = skel.world_bone_position(foot, pose.origin, &pose.bones);
                    assert!(ankle.distance(s.boots[i].p) < 0.015, "foot {i} at {frame}");
                }
            }
        }
        last = Some(skis);
        if back.is_some_and(|f| frame - f > 20) {
            return;
        }
    }
    panic!("did not get back up");
}
