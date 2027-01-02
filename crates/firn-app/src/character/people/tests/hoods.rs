//! A hood on the head or sharing the back of the neck with long hair.

use super::*;
use crate::character::hair;

#[test]
fn hoods_and_freckled_faces_build_the_same_after_gear_changes() {
    let mut closet = Closet::default();
    let parts = [Part::Headwear, Part::Eyewear, Part::Face, Part::Jacket];
    for detail in Detail::ALL {
        for (jacket, hat, glasses) in [
            (0, hats::NONE, eyewear::NONE),
            (0, hats::HOOD, 0),
            (3, hats::HOOD, 0),
            (3, 0, eyewear::NONE),
        ] {
            let mut look = bare(with(Part::Jacket, jacket));
            look.body = Body::default();
            look.part_mut(Part::Headwear).style = hat;
            look.part_mut(Part::Eyewear).style = glasses;
            look.part_mut(Part::Pack).style = 0;
            let mesh = closet.parts(&look, detail, &parts);
            let mut hood = mesh
                .vertices
                .iter()
                .filter(|v| v.slot[0] == Slot::Hood as u8);
            let raised = hood.clone().any(|v| v.position[1] > 1.70);
            let folded = hood.any(|v| v.position[1] < 1.50);
            assert_eq!(raised, hat == hats::HOOD);
            assert_eq!(folded, jacket == 0 && !raised);
            // Freckles change only paint. A fresh build must agree with a
            // closet that has switched between raised and folded hoods.
            look.sculpt.0[11] = 7;
            assert!(
                mesh == Closet::default().parts(&look, detail, &parts),
                "{detail:?} jacket {jacket} hat {hat}"
            );
        }
    }
}

#[test]
fn the_hood_brim_covers_the_brow_and_clears_the_goggles() {
    let mut look = with(Part::Headwear, hats::HOOD as usize);
    look.part_mut(Part::Eyewear).style = 0;
    let mut closet = Closet::default();
    for body in bodies() {
        look.body = body;
        let form = Form::of(body, look.features(), look.sculpt);
        for detail in Detail::ALL {
            let mesh = closet.parts(&look, detail, &[Part::Headwear, Part::Eyewear]);
            let layer = |slot: Slot| {
                mesh.vertices
                    .iter()
                    .filter(move |v| v.slot[0] == slot as u8)
                    .map(|v| Vec3::from_array(v.position))
            };
            let top = layer(Slot::Frame).map(|p| p.y).fold(0., f32::max);
            let brim = layer(Slot::Hood).filter(|p| p.y > top);
            let front = brim.clone().map(|p| p.z).fold(0., f32::max);
            let gap = brim
                .filter(|p| p.z > front - 0.008)
                .map(|p| p.y - top)
                .fold(f32::MAX, f32::min);
            assert!(
                front > form.sized_head(Vec3::Z * 0.11).z,
                "{body:?} {detail:?} {front}"
            );
            assert!((0.009..0.035).contains(&gap), "{body:?} {detail:?} {gap}");

            let shell = Cloth::new(&mesh, &[Slot::Hood]);
            let gear = Cloth::new(&mesh, &[Slot::Strap, Slot::Frame]);
            for side in body::SIDES {
                for mm in 40..=66 {
                    let p = form.sized_head(Vec3::new(0., 1.7285, mm as f32 * 0.001));
                    let way = Vec3::X * side;
                    assert!(
                        gear.farthest(p, way) > shell.farthest(p, way),
                        "{body:?} {detail:?} {side} {mm}"
                    );
                }
            }
        }
    }
}

/// In a tuck the head tips so far back that the root of the hair comes down into the rim
/// of the hood.
#[test]
fn hair_goes_over_a_hood_that_is_down() {
    check_hood(&[Plan::Schuss, Plan::Glide], 130);
}

// The rim can overtake the hair on the way into the tuck, before
// the ends have started streaming back over the shoulders.
#[test]
fn hair_clears_the_rim_as_the_chest_folds() {
    check_hood(&[Plan::Schuss], 25);
}

#[test]
fn the_ponytail_rests_on_the_hood_from_the_first_frame() {
    check_hood(&[Plan::Schuss, Plan::Glide], 1);
}

fn check_hood(plans: &[Plan], frames: usize) {
    let hill = TestHill::default();
    let view = AnimView {
        dt: 0.016,
        look_ahead: None,
        ground: &|x, z| hill.height(x, z),
    };
    let mut looks = vec![];
    for (jacket, body) in [(0, 0), (1, 1), (1, 3), (2, 0), (2, 4)] {
        for (hair, hat) in [(3, 6), (3, 3), (4, 6), (4, 2)] {
            let mut look = bare(with(Part::Jacket, jacket));
            look.body = bodies().nth(body).unwrap();
            look.part_mut(Part::Hair).style = hair;
            look.part_mut(Part::Headwear).style = hat;
            look.part_mut(Part::Pack).style = 0;
            looks.push(look);
        }
    }
    let (mut closet, mut bad) = (Closet::default(), vec![]);
    for &plan in plans {
        let mut pilot = Pilot::new(plan, 42);
        let start = Spawn {
            x: Lane::Groomed.centre(),
            z: 45.,
            speed: 13.,
            heading: DVec3::Z,
        };
        let mut sim = Sim::with_tuning(&hill, start, Default::default(), SkierTuning::default());
        let mut skiers: Vec<_> = (looks.iter())
            .map(|look| {
                let mut anim = Animator::new(&CharacterTuning::default());
                anim.requested = *look;
                anim.fit(look.body);
                (anim, SkinPose::default())
            })
            .collect();
        for _ in 0..frames {
            for _ in 0..16 {
                let input = pilot.drive(&sim, &hill);
                sim.step(&hill, &input);
            }
            for (anim, pose) in &mut skiers {
                *pose = anim.update(sim.snapshot(), &view);
            }
        }
        for (look, (anim, pose)) in looks.iter().zip(&skiers) {
            let [hood, hair] = heights(look, anim, pose, &mut closet);
            let both = hood.into_iter().zip(hair).filter(|(_, hair)| hair.1 > 0.);
            let count = both.clone().count();
            // How far the hair is over the hood where it is lowest, and how far off it. The
            // wind of the run lifts it a little.
            let over = (both.clone()).fold(1_f32, |d, (hood, hair)| d.min(hair.1 - hood.1));
            let off = both.fold(1_f32, |d, (hood, hair)| d.min(hair.0 - hood.1));
            if count < 4 || over < -0.005 || off > 0.05 {
                let worn = [Part::Jacket, Part::Hair, Part::Headwear].map(|p| look.part(p).style);
                let body = look.body;
                bad.push(format!(
                    "{plan:?} {worn:?} {body:?}: {count}, {over}, {off}"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{} of them: {bad:#?}", bad.len());
}

const COLUMNS: usize = 7;

/// Lowest and highest place of the hood and of the hair, in columns down the middle of the
/// back from the root of the hair on, as the shoulders see them.
fn heights(
    look: &Look,
    anim: &Animator,
    pose: &SkinPose,
    closet: &mut Closet,
) -> [[(f32, f32); COLUMNS]; 2] {
    let mesh = closet.parts(look, Detail::Near, &[Part::Hair, Part::Jacket]);
    let (rig, skel) = (Rig::new(pose), anim.skeleton());
    let chest = skel.world_bone_rotation(Bone::Spine3, &pose.bones);
    let place = |bone| skel.world_bone_position(bone, pose.origin, &pose.bones);
    let from = place(Bone::Spine3) - pose.origin;
    let at = |i: u32| {
        let v = &mesh.vertices[i as usize];
        let p = rig.moved(v.joints, v.weights, Vec3::from_array(v.position), Vec3::Y);
        chest.as_quat().conjugate() * (p.0 - from.as_vec3())
    };
    let tail = hair::FIRST as u8..hair::END as u8;
    let mut all = [[(9_f32, -9_f32); COLUMNS]; 2];
    // A tail counts from its tie on, loose hair where it hangs.
    let least = if look.part(Part::Hair).style == 4 {
        0
    } else {
        127
    };
    let hangs = |i: &u32| {
        let v = &mesh.vertices[*i as usize];
        let own = v.joints.iter().zip(v.weights);
        let own = own.filter(|(j, _)| tail.contains(j));
        own.map(|(_, w)| u32::from(w)).sum::<u32>() > least
    };
    for t in mesh.indices.as_chunks::<3>().0 {
        let slot = mesh.vertices[t[0] as usize].slot[0];
        if slot == Slot::Hair as u8 && !t.iter().any(hangs) {
            continue;
        }
        let Some(what) = [Slot::Hood, Slot::Hair]
            .iter()
            .position(|&s| s as u8 == slot)
        else {
            continue;
        };
        let [a, b, c] = t.map(at);
        let flat = |p: Vec3| Vec2::new(p.x, p.z);
        let area = (flat(b) - flat(a)).perp_dot(flat(c) - flat(a));
        for (i, (low, high)) in all[what].iter_mut().enumerate() {
            let p = Vec2::new(0.001, -0.10 - 0.01 * i as f32);
            let share = [(b, c), (c, a), (a, b)]
                .map(|(a, b)| (flat(b) - flat(a)).perp_dot(p - flat(a)) / area);
            if share.iter().all(|&s| s >= 0.) {
                let y = share[0] * a.y + share[1] * b.y + share[2] * c.y;
                (*low, *high) = (low.min(y), high.max(y));
            }
        }
    }
    all
}
