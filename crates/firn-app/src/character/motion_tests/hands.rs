//! Hands that lie on hard snow in a fall, drawn on it.
use super::*;
use crate::character::{
    draw::Rig,
    look::{Look, Part},
    people::{self, Closet, Detail},
};
use firn_sim::snapshot::RagdollBone;
use glam::Vec3;

/// Size of the hand in the fall, m.
const HAND: f64 = 0.055;
const HZ: u32 = 30;

/// How far over the snow the drawn hands end, m, whenever the fall has them on it.
fn resting_hands(look: &Look, start: f64, speed: f64) -> Vec<f64> {
    let ski = SkiPreset::AllMountain;
    let mesh = people::build(look, ski, Detail::Near, &mut Closet::default());
    let hands = [
        ([Bone::HandL, Bone::FistL], RagdollBone::HandL),
        ([Bone::HandR, Bone::FistR], RagdollBone::HandR),
    ];
    let of = |bones: [Bone; 2]| {
        mesh.vertices.iter().filter(move |v| {
            let most = (0..4).max_by_key(|&k| v.weights[k]).unwrap();
            bones.iter().any(|b| b.idx() == usize::from(v.joints[most]))
        })
    };
    let (mut ride, _) = trees_on_slope(Lane::Ice, ski, start, speed, &[(0., 0., 0.2)]);
    let mut anim = Animator::new(&Default::default());
    anim.requested = *look;
    let dt = 1. / f64::from(HZ);
    let (mut down, mut found) = (0, vec![]);
    for _ in 0..8 * HZ {
        let s = ride.advance_driven(dt, |_| InputFrame::default(), |_| {});
        let fallen = s.mode == SkierMode::Crashed;
        if fallen && down == 0 {
            // The tree has done its part. An arm beside one keeps clear of it.
            ride.hill = crate::ride::Hill::Fixture(firn_sim::test_hill::TestHill::default().into());
        }
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        down = if fallen && s.rise <= 0. { down + 1 } else { 0 };
        // The drawn body takes a moment to go over into the fall.
        if down < HZ * 3 / 10 {
            continue;
        }
        let above = |p: DVec3| {
            let surface = ride.hill.surface(p.x, p.z);
            (p.y - surface.height) * surface.normal().y
        };
        let rig = Rig::new(&pose);
        for (bones, body) in hands {
            if above(s.ragdoll[body as usize].p) - HAND > 0.01 {
                continue;
            }
            let lowest = of(bones)
                .map(|v| {
                    let at = Vec3::from_array(v.position);
                    let (p, _) = rig.moved(v.joints, v.weights, at, Vec3::ZERO);
                    above(pose.origin + p.as_dvec3())
                })
                .fold(f64::INFINITY, f64::min);
            found.push(lowest);
        }
    }
    found
}

#[test]
fn a_hand_resting_on_ice_is_drawn_on_it() {
    for poles in [true, false] {
        for jacket in [0, 1] {
            let mut look = Look::default();
            look.part_mut(Part::Jacket).style = jacket;
            if !poles {
                look.part_mut(Part::Poles).style = people::NO_POLES;
            }
            let mut over: Vec<_> = [(60., 6.), (210., 14.), (330., 24.)]
                .into_iter()
                .flat_map(|(start, speed)| resting_hands(&look, start, speed))
                .collect();
            over.sort_by(f64::total_cmp);
            let wearing = format!("poles {poles}, jacket {jacket}");
            assert!(over.len() > 60, "{wearing}: only {} hands", over.len());
            let (lowest, middle) = (over[0], over[over.len() / 2]);
            println!(
                "{wearing}: {} hands, lowest {lowest:.3}, middle {middle:.3}",
                over.len()
            );
            assert!(lowest > -0.02, "{wearing}: {lowest} m in the ice");
            assert!(middle < 0.03, "{wearing}: {middle} m over the ice");
        }
    }
}
