use super::*;
use crate::character::{AnimView, Animator, CharacterTuning};
use crate::mesh::SkinPose;
use firn_sim::{
    sim::{Sim, Spawn},
    ski::SkiPreset,
    terrain::Terrain,
    test_hill::{Lane, TestHill},
};
use glam::{DVec3, Quat, Vec4};
fn made(look: &Look, detail: Detail) -> (SkinMesh, Table) {
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
    build(look, &skeleton, &ski, detail, true)
}

/// The default look with one style changed.
fn with(part: Part, style: usize) -> Look {
    let mut look = Look::default();
    look.parts[part as usize].style = style as u8;
    look
}

#[test]
fn every_piece_is_sound() {
    // A bad skinning blend can turn a valid vertex into a NaN during a grab.
    let look = Look::default();
    let (mesh, _) = made(&look, Detail::Near);
    for pose in crate::character::flight_tests::poses(look.body) {
        let rig = Rig::new(&pose);
        for v in mesh.vertices.iter().step_by(101) {
            if usize::from(v.joints[0]) == plinth::BONE {
                continue;
            }
            let p = rig
                .moved(v.joints, v.weights, Vec3::from_array(v.position), Vec3::Y)
                .0;
            assert!(
                p.is_finite(),
                "invalid vertex in flight at slot {:?}",
                v.slot
            );
        }
    }
    let all = Part::ALL
        .into_iter()
        .flat_map(|part| (0..part.styles().len()).map(move |i| (part, i, with(part, i))));
    let random = (0..4).map(|seed| (Part::Hair, seed, Look::random(seed as u64)));
    for (part, i, look) in all.chain(random) {
        // Close and near, for the player and a few others; the rest for a crowd.
        for detail in Detail::ALL {
            let (mesh, table) = made(&look, detail);
            let name = format!("{part:?} {i} {detail:?}");
            assert!(!mesh.indices.is_empty(), "{name}");
            for v in &mesh.vertices {
                let p = Vec3::from_array(v.position);
                assert!(p.is_finite() && p.length() < 2.4, "{name}: {p}");
                let n = Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into());
                assert!(
                    (n.length() / 32767. - 1.).abs() < 0.01,
                    "{name}: {n} at {p}"
                );
                assert!(v.normal[3] >= 0, "{name}: dark at {p}");
                assert_eq!(v.weights.iter().map(|&w| u32::from(w)).sum::<u32>(), 255);
                // The block of snow has the place after the last bone.
                assert!(v.joints.iter().all(|&j| usize::from(j) <= plinth::BONE));
                assert!(usize::from(v.slot[0]) < SLOTS);
            }
            assert!(
                mesh.indices
                    .iter()
                    .all(|&i| (i as usize) < mesh.vertices.len())
            );
            assert!(table.iter().all(|m| {
                let c = bytemuck::cast::<Material, [f32; 20]>(*m);
                c.iter().all(|v| v.is_finite())
            }));
        }
    }
}

/// A pose as the graphics card gets it.
struct Rig(Vec<(Quat, Quat)>);

impl Rig {
    fn new(pose: &SkinPose) -> Self {
        let dual = |m: &glam::Mat4| {
            let q = Quat::from_mat4(m).normalize();
            let t = m.w_axis.truncate();
            (q, Quat::from_xyzw(t.x, t.y, t.z, 0.) * q * 0.5)
        };
        Self(pose.bones.iter().map(dual).collect())
    }

    /// The same blend of dual quaternions as in `skier.wgsl`.
    fn moved(&self, joints: [u8; 4], weights: [u8; 4], p: Vec3, n: Vec3) -> (Vec3, Vec3) {
        let first = self.0[usize::from(joints[0])].0;
        let (mut real, mut dual) = (Vec4::ZERO, Vec4::ZERO);
        for (j, w) in joints.into_iter().zip(weights) {
            if w == 0 {
                continue;
            }
            let (q, d) = self.0[usize::from(j)];
            let w = f32::from(w) / 255. * if q.dot(first) < 0. { -1. } else { 1. };
            real += Vec4::from(q) * w;
            dual += Vec4::from(d) * w;
        }
        let size = real.length();
        let (real, dual) = (real / size, dual / size);
        let dual = dual - real * real.dot(dual);
        let q = Quat::from_vec4(real);
        let shift = (Quat::from_vec4(dual) * q.conjugate()).xyz() * 2.;
        (q * p + shift, q * n)
    }
}

#[test]
fn groomed_glide_keeps_both_ends_of_the_ski_connected() {
    let hill = TestHill::default();
    let look = Look::default();
    let view = AnimView {
        dt: 1. / 60.,
        look_ahead: None,
        ground: &|x, z| hill.height(x, z),
    };
    for preset in [SkiPreset::Carver, SkiPreset::Powder] {
        let ski = SkiShape::preset(preset);
        let skel = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
        let top = [Detail::Near, Detail::Close].map(|detail| {
            let (mesh, _) = build(&look, &skel, &ski, detail, true);
            mesh.vertices
                .into_iter()
                .filter(|v| v.slot[0] == Slot::SkiTop as u8)
                .collect::<Vec<_>>()
        });
        let start = Spawn {
            x: Lane::Groomed.centre(),
            z: 52.,
            heading: DVec3::Z,
            speed: 12.,
        };
        let mut sim = Sim::new(
            &hill,
            start,
            firn_sim::sim::Setup {
                ski: preset,
                ..Default::default()
            },
        );
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut least = (f64::INFINITY, 0., 0);
        for frame in 0..=155 {
            let pose = anim.update(sim.snapshot(), &view);
            if frame % 5 == 0 {
                let rig = Rig::new(&pose);
                for vertices in &top {
                    assert!(!vertices.is_empty());
                    for v in vertices {
                        let p = Vec3::from_array(v.position);
                        let point =
                            rig.moved(v.joints, v.weights, p, Vec3::Y).0.as_dvec3() + pose.origin;
                        let height = point.y - hill.height(point.x, point.z);
                        if height < least.0 {
                            least = (height, p.z, frame);
                        }
                    }
                }
            }
            for _ in 0..(frame + 1) * 1000 / 60 - frame * 1000 / 60 {
                sim.step(&hill, &Default::default());
            }
        }
        eprintln!("{preset:?} top at {least:?}");
        assert!(
            least.0 > 0.,
            "{preset:?} top below groomer (height, z, frame) {least:?}"
        );
    }
}

fn check_bib(body: Body, fig: &Figure, poses: &Poses) {
    let mut look = with(Part::Jacket, usize::from(jacket::UNDER_BIB));
    look.part_mut(Part::Trousers).style = 3;
    look.body = body;
    for detail in [Detail::Near, Detail::Far] {
        let (mesh, _) = made(&look, detail);
        let bib = Cloth::new(&mesh, &[Slot::Trousers], 0.17);
        // Start inside both layers. Starting at the fleece would skip
        // exactly the places where it already shows through at rest.
        let mut inside = Vec::new();
        let mut exposed = 0;
        for v in mesh
            .vertices
            .iter()
            .filter(|v| v.slot[0] == Slot::Jacket as u8)
        {
            let p = Vec3::from_array(v.position);
            let y = fig.down(p.y);
            if !(0.92..1.23).contains(&y) {
                continue;
            }
            let radial = Vec3::new(p.x, 0., p.z - fig.trunk.at(p.y).z);
            if radial.length() > 0.25 * fig.scale {
                continue;
            }
            let out = radial.normalize();
            let offset = 0.060 * fig.scale;
            if !matches!(bib.over(p - offset * out, out), Some((d, ..)) if d > offset) {
                exposed += 1;
            }
            inside.push((p, out, v.joints, v.weights));
        }
        assert!(inside.len() > 12);
        assert_eq!(
            exposed,
            0,
            "{body:?} {detail:?} of {} samples",
            inside.len()
        );
        for poses in [&poses.skiing, &poses.flying, &poses.falling] {
            let (worst, share) = holes(&mesh, &inside, &[Slot::Trousers], poses);
            assert!(worst >= -0.003, "{body:?} {detail:?} {worst} ({share})");
        }
    }
}
