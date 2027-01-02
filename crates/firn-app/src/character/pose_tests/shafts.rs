//! The drawn poles and the drawn clothes, as meshes.
use super::*;
use crate::{
    character::{
        draw::Rig,
        look::Part,
        people::{self, Detail, DrawnSlot as Slot},
    },
    mesh::{SkinMesh, SkinPose},
};
use glam::Vec3;

/// The middle of each drawn shaft from the glove to the basket.
fn shafts(mesh: &SkinMesh, rig: &Rig) -> [Vec<Vec3>; 2] {
    let mut rings: [Vec<(f32, Vec3, f32)>; 2] = Default::default();
    for v in &mesh.vertices {
        if v.slot[0] != Slot::PoleShaft as u8 {
            continue;
        }
        let p = Vec3::from_array(v.position);
        let at = rig.moved(v.joints, v.weights, p, Vec3::Y).0;
        let side = &mut rings[usize::from(p.x < 0.)];
        match side.iter_mut().find(|r| (r.0 - p.y).abs() < 1e-4) {
            Some(r) => (r.1, r.2) = (r.1 + at, r.2 + 1.),
            None => side.push((p.y, at, 1.)),
        }
    }
    rings.map(|mut side| {
        side.sort_by(|a, b| b.0.total_cmp(&a.0));
        side.into_iter().map(|(_, sum, n)| sum / n).collect()
    })
}

/// Where a line goes through a triangle, as a share of the line.
fn crosses([a, b]: [Vec3; 2], [p, q, r]: [Vec3; 3]) -> Option<f32> {
    let (along, e, f) = (b - a, q - p, r - p);
    let h = along.cross(f);
    let det = e.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = a - p;
    let u = s.dot(h) / det;
    let c = s.cross(e);
    let v = along.dot(c) / det;
    let t = f.dot(c) / det;
    (u >= 0. && v >= 0. && u + v <= 1. && (0. ..=1.).contains(&t)).then_some(t)
}

/// How far from the glove each shaft first goes through the jacket, m.
fn through(mesh: &SkinMesh, pose: &SkinPose, slots: &[Slot]) -> [Option<f32>; 2] {
    let rig = Rig::new(pose);
    let at: Vec<Vec3> = (mesh.vertices.iter())
        .map(|v| {
            rig.moved(v.joints, v.weights, Vec3::from_array(v.position), Vec3::Y)
                .0
        })
        .collect();
    let cloth: Vec<[Vec3; 3]> = (mesh.indices.as_chunks::<3>().0.iter())
        .filter(|t| {
            let slot = mesh.vertices[t[0] as usize].slot[0];
            slots.iter().any(|s| *s as u8 == slot)
        })
        .map(|t| [0, 1, 2].map(|i| at[t[i] as usize]))
        .collect();
    shafts(mesh, &rig).map(|line| {
        let mut from = 0.;
        for w in line.windows(2) {
            let long = w[0].distance(w[1]);
            let hit = cloth
                .iter()
                .filter_map(|t| crosses([w[0], w[1]], *t))
                .map(|t| from + t * long)
                .filter(|d| *d > 0.08)
                .min_by(f32::total_cmp);
            if hit.is_some() {
                return hit;
            }
            from += long;
        }
        None
    })
}

#[test]
fn no_pole_goes_through_a_jacket_from_standing_to_a_tuck() {
    let mut closet = people::Closet::default();
    let mut wrong = vec![];
    for jacket in 0..people::styles(Part::Jacket).len() as u8 {
        for poles in 0..people::NO_POLES {
            let mut look = Look::default();
            look.part_mut(Part::Jacket).style = jacket;
            look.part_mut(Part::Poles).style = poles;
            let skis = SkiPreset::AllMountain;
            let mesh = people::build(&look, skis, Detail::Middle, &mut closet);
            for (angle, speed) in [(0.1_f64, 12.), (0.3, 31.), (0.6, 40.)] {
                let slope = DQuat::from_rotation_x(angle);
                let view = AnimView {
                    ground: &|_, z| -z * angle.tan(),
                    ..flat()
                };
                for (tuck, worn) in [0., 0.25, 0.5, 0.75, 1.]
                    .into_iter()
                    .flat_map(|t| [(t, false), (t, true)])
                {
                    let mut anim = Animator::new(&CharacterTuning::default());
                    anim.requested = look;
                    anim.worn = f64::from(u8::from(worn));
                    anim.fit(look.body);
                    let mut s = on_snow(0.);
                    bank_pose(&mut s, slope);
                    s.velocity = slope * DVec3::Z * speed;
                    s.control.tuck = tuck;
                    let mut pose = anim.update(&s, &view);
                    for _ in 0..90 {
                        s.tick += 16;
                        s.time += view.dt;
                        pose = anim.update(&s, &view);
                    }
                    let hit = through(&mesh, &pose, &[Slot::Jacket, Slot::Lining]);
                    if hit.iter().any(Option::is_some) {
                        let name = |part: Part, i: u8| people::styles(part)[usize::from(i)].name;
                        wrong.push(format!(
                            "{} {} poles, slope {angle}, {speed} m/s, tuck {tuck}, helmet {worn}: {hit:.2?}",
                            name(Part::Jacket, jacket),
                            name(Part::Poles, poles),
                        ));
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of 720:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_race_pole_rolls_over_smoothly_into_a_tuck_and_out_of_it() {
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.requested.part_mut(Part::Poles).style = people::RACE_POLE;
    let view = AnimView {
        dt: 1. / 240.,
        ..flat()
    };
    let mut s = on_snow(0.);
    s.velocity = DVec3::Z * 25.;
    let mut last: Option<[DQuat; 2]> = None;
    let mut most = 0_f64;
    for i in 0..1200 {
        s.tick += 4;
        s.time += view.dt;
        let goal = if (240..720).contains(&i) { 1. } else { 0. };
        s.control.tuck += (goal - s.control.tuck) * 0.03;
        let pose = anim.update(&s, &view);
        let now =
            [Bone::PoleL, Bone::PoleR].map(|b| anim.skeleton().world_bone_rotation(b, &pose.bones));
        if let Some(last) = last.filter(|_| i > 120) {
            for (a, b) in last.into_iter().zip(now) {
                // Turn about its own length only: the swing of the arm is another matter.
                let swing = DQuat::from_rotation_arc(a * DVec3::Y, b * DVec3::Y);
                let roll = (swing * a).angle_between(b) / view.dt;
                most = most.max(roll);
            }
        }
        last = Some(now);
    }
    assert!(most < 12., "a pole whips round at {most:.1} rad/s");
}
