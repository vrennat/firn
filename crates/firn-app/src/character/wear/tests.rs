use super::figure::Limb;
use super::*;
use crate::character::look::{Body, Dye, Pattern, presets};
use crate::character::skeleton::Bone;
use crate::character::{AnimView, Animator, CharacterTuning, flight_tests};
use crate::mesh::SkinPose;
use firn_sim::{
    math::{Pcg32, Pose},
    pilot::{Pilot, Plan},
    sim::{Sim, Spawn},
    ski::SkiPreset,
    skier::SkierTuning,
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
    test_hill::{Lane, TestHill},
};
use glam::{DQuat, DVec3, Quat, Vec4};
use std::sync::LazyLock;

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

const BODIES: [Body; 5] = [
    Body {
        height: 8,
        build: 7,
        shape: 8,
    },
    Body {
        height: 0,
        build: 0,
        shape: 0,
    },
    Body {
        height: 0,
        build: 15,
        shape: 15,
    },
    Body {
        height: 15,
        build: 0,
        shape: 15,
    },
    Body {
        height: 15,
        build: 15,
        shape: 0,
    },
];

#[test]
fn every_piece_is_sound() {
    let all = Part::ALL
        .into_iter()
        .flat_map(|part| (0..part.styles().len()).map(move |i| (part, i, with(part, i))));
    let random = (0..24).map(|seed| (Part::Hair, seed, Look::random(seed as u64)));
    for (part, i, look) in all.chain(random) {
        // Close and near, for the player and a few others; the rest for a crowd.
        let most = [52_000, 36_000, 17_000, 7_500];
        for (detail, most) in Detail::ALL.into_iter().zip(most) {
            let (mesh, table) = made(&look, detail);
            let name = format!("{part:?} {i} {detail:?}");
            let triangles = mesh.indices.len() / 3;
            assert!((2_500..most).contains(&triangles), "{name}: {triangles}");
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

/// Faces look out of the body: most of the light a face gets would otherwise
/// be culled away.
#[test]
fn faces_agree_with_their_normals() {
    for preset in presets() {
        let (mesh, _) = made(&preset.look, Detail::Near);
        let mut wrong = 0;
        for t in mesh.indices.as_chunks::<3>().0 {
            let v = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]);
            let p = v.map(|v| Vec3::from_array(v.position));
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            let n: Vec3 = v
                .iter()
                .map(|v| Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into()))
                .sum();
            wrong += usize::from(face.length() > 1e-7 && face.dot(n) < 0.);
        }
        let share = wrong as f32 / (mesh.indices.len() / 3) as f32;
        assert!(share < 0.004, "{}: {share}", preset.name);
    }
}

#[test]
fn colours_and_patterns_need_no_new_mesh() {
    let mut look = Look::default();
    let (mesh, table) = made(&look, Detail::Far);
    for choice in &mut look.parts {
        choice.pattern = Pattern::Camo;
        choice.dyes = [Dye(3), Dye(9), Dye(20)];
    }
    let (again, colours) = made(&look, Detail::Far);
    assert_eq!(mesh, again);
    assert_ne!(bytemuck::bytes_of(&table), bytemuck::bytes_of(&colours));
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

struct Poses {
    skiing: Vec<SkinPose>,
    flying: Vec<SkinPose>,
    falling: Vec<SkinPose>,
}

/// Runs with hard turns, a deep tuck and a stop, and tumbles that end in a
/// heap. Skiing is slow to compute, so all tests share one set.
static RUNS: LazyLock<Vec<(bool, Vec<Snapshot>)>> = LazyLock::new(|| {
    let hill = TestHill::default();
    let links = Plan::Links {
        stick: 1.,
        across: 0.9,
    };
    let runs = [
        (links, 12., 42),
        (Plan::Schuss, 14., 42),
        (Plan::Stop, 12., 42),
    ];
    let tumbles = (0..4).map(|seed| (Plan::Random, 17., 43 + seed));
    let all = runs
        .map(|r| (r, false))
        .into_iter()
        .chain(tumbles.map(|r| (r, true)));
    all.map(|((plan, speed, seed), fall)| {
        let mut pilot = Pilot::new(plan, seed);
        let start = Spawn {
            x: Lane::Groomed.centre(),
            z: if fall { 194. } else { 45. },
            speed,
            heading: DVec3::Z,
        };
        let mut tune = SkierTuning::default();
        if fall {
            // Nobody at home: the skier goes down.
            tune.balance = [0.; 2];
            tune.steady.side[1] = 0.;
            tune.steady.fore[1] = 0.;
            tune.steady.body = 0.;
            tune.steady.hold[1] = 0.;
        }
        let mut sim = Sim::with_tuning(&hill, start, Default::default(), tune);
        let (mut frames, mut fallen) = (vec![], 0);
        while frames.len() < if fall { 600 } else { 240 } && fallen <= 100 {
            for _ in 0..16 {
                let input = pilot.drive(&sim, &hill);
                sim.step(&hill, &input);
            }
            fallen += usize::from(sim.snapshot().mode == SkierMode::Crashed);
            frames.push(sim.snapshot().clone());
        }
        assert!(fall || fallen == 0);
        (fall, frames)
    })
    .collect()
});

/// Poses as far as they go: the runs above, and bodies turned at random until
/// the joints stop them.
fn extreme(body: Body) -> Poses {
    let (mut skiing, mut falling) = (vec![], vec![]);
    let hill = TestHill::default();
    for (fall, frames) in RUNS.iter() {
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.fit(body);
        let mut fallen = 0;
        for (i, snapshot) in frames.iter().enumerate() {
            let view = AnimView {
                dt: 0.016,
                look_ahead: None,
                ground: &|x, z| hill.height(x, z),
            };
            let pose = anim.update(snapshot, &view);
            let down = snapshot.mode == SkierMode::Crashed;
            fallen += usize::from(down);
            if !fall && i % 30 == 29 {
                skiing.push(pose);
            } else if down && fallen % 25 == 0 {
                falling.push(pose);
            }
        }
    }
    assert!(falling.len() >= 8, "only {} poses of falls", falling.len());
    let mut rng = Pcg32::new(42, 13);
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.fit(body);
    for i in 0..16 {
        let mut turn = |most: f64| {
            DQuat::from_rotation_x(rng.range(-most, most))
                * DQuat::from_rotation_y(rng.range(-most, most))
                * DQuat::from_rotation_z(rng.range(-most, most))
        };
        let mut snap = Snapshot {
            time: i as f64 / 60.,
            tick: i,
            velocity: DVec3::Z * 12.,
            pelvis: Pose::new(DVec3::Y * 0.8, turn(0.5)),
            ..Default::default()
        };
        snap.upper = Pose::new(DVec3::Y * 1.2, snap.pelvis.q * turn(1.2));
        for (boot, x) in snap.boots.iter_mut().zip([0.2, -0.2]) {
            *boot = Pose::new(DVec3::new(x, 0.14, 0.), turn(0.4));
        }
        let pose = anim.update(
            &snap,
            &AnimView {
                dt: 0.25,
                look_ahead: None,
                ground: &|_, _| 0.,
            },
        );
        skiing.push(pose);
    }
    let flying = flight_tests::poses(body);
    Poses {
        skiing,
        flying,
        falling,
    }
}

/// Something under the cloth: its place, the way out, its bones and weights.
type Under = (Vec3, Vec3, [u8; 4], [u8; 4]);

/// Faces of the mesh made of some slots, on the standing skier.
struct Cloth<'a> {
    mesh: &'a SkinMesh,
    faces: Vec<([u32; 3], Vec3)>,
    /// How far out cloth is looked for, m.
    reach: f32,
}

impl<'a> Cloth<'a> {
    fn new(mesh: &'a SkinMesh, slots: &[Slot], reach: f32) -> Self {
        let at = |i: u32| &mesh.vertices[i as usize];
        let place = |i: u32| Vec3::from_array(at(i).position);
        let all = mesh.indices.as_chunks::<3>().0.iter();
        let faces = all
            .filter(|t| slots.iter().any(|&s| s as u8 == at(t[0]).slot[0]))
            .map(|&t| (t, t.map(place).iter().sum::<Vec3>() / 3.))
            .collect();
        Self { mesh, faces, reach }
    }

    /// The nearest cloth straight out from a place, how far it is, and the
    /// shares of its corners.
    fn over(&self, p: Vec3, out: Vec3) -> Option<(f32, [u32; 3], Vec3)> {
        let place = |i: u32| Vec3::from_array(self.mesh.vertices[i as usize].position);
        let mut cover: Option<(f32, [u32; 3], Vec3)> = None;
        for (t, middle) in &self.faces {
            if middle.distance_squared(p) > self.reach.powi(2) {
                continue;
            }
            let [a, b, c] = t.map(place);
            let (e1, e2) = (b - a, c - a);
            let h = out.cross(e2);
            let det = e1.dot(h);
            // Only cloth that faces out.
            if det > -1e-12 {
                continue;
            }
            let s = p - a;
            let u = s.dot(h) / det;
            let q = s.cross(e1);
            let v = out.dot(q) / det;
            let far = e2.dot(q) / det;
            let near = cover.is_none_or(|c| far < c.0);
            if u >= 0. && v >= 0. && u + v <= 1. && far > 0.002 && near {
                cover = Some((far, *t, Vec3::new(1. - u - v, u, v)));
            }
        }
        cover
    }
}

/// What of `inner` lies under `outer` on the standing skier has to stay under
/// it whatever the skier does. The depth of the worst hole and the share of all
/// places and poses with a hole deeper than 4 mm.
fn holes(mesh: &SkinMesh, inner: &[Under], outer: &[Slot], poses: &[SkinPose]) -> (f32, f32) {
    let at = |i: u32| &mesh.vertices[i as usize];
    let place = |i: u32| Vec3::from_array(at(i).position);
    let cloth = Cloth::new(mesh, outer, 0.09);
    let rigs: Vec<Rig> = poses.iter().map(Rig::new).collect();
    let (mut bad, mut all, mut worst) = (0, 0, 0_f32);
    for &(p, out, joints, weights) in inner {
        let Some((_, t, share)) = cloth.over(p, out) else {
            continue;
        };
        for rig in &rigs {
            let (skin, out) = rig.moved(joints, weights, p, out);
            let [a, b, c] = t.map(|i| rig.moved(at(i).joints, at(i).weights, place(i), Vec3::Y).0);
            let gap = (a * share.x + b * share.y + c * share.z - skin).dot(out);
            all += 1;
            bad += usize::from(gap < -0.004);
            worst = worst.min(gap);
        }
    }
    assert!(all > 12 * poses.len(), "cloth over {all} places");
    (worst, bad as f32 / all as f32)
}

/// Corners of the mesh made of `slots`.
fn corners(mesh: &SkinMesh, slots: &[Slot]) -> Vec<Under> {
    let own = |v: &&crate::mesh::SkinVertex| slots.iter().any(|&s| s as u8 == v.slot[0]);
    (mesh.vertices.iter().filter(own).step_by(5))
        .map(|v| {
            let [x, y, z, _] = v.normal.map(f32::from);
            let n = Vec3::new(x, y, z).normalize();
            (Vec3::from_array(v.position), n, v.joints, v.weights)
        })
        .collect()
}

/// The sharp rise of a short carver used to pull the middle of its top
/// sheet through a groomer, leaving the tip and tail floating separately.
#[test]
fn groomed_glide_keeps_both_ends_of_the_ski_connected() {
    let hill = TestHill::default();
    let look = Look::default();
    let view = AnimView {
        dt: 1. / 60.,
        look_ahead: None,
        ground: &|x, z| hill.height(x, z),
    };
    for preset in SkiPreset::ALL {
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

#[test]
fn no_body_shows_through_its_clothes() {
    let figure = |body| {
        let ski = SkiShape::preset(SkiPreset::AllMountain);
        Figure::new(&Skeleton::fitted([ski.tail(), ski.tip()], body), body)
    };
    for body in BODIES {
        let poses = extreme(body);
        let skin = figure(body).skin();
        let bare = |limbs: &[Limb]| -> Vec<Under> {
            (skin.iter().filter(|b| limbs.contains(&b.part)))
                .map(|b| {
                    let (joints, weights) = b.hold.packed();
                    (b.p, b.out, joints, weights)
                })
                .collect()
        };
        let trunk = bare(&[Limb::Trunk, Limb::Arm]);
        let legs = bare(&[Limb::Leg]);
        let coat = [Slot::Jacket, Slot::Lining];
        // Depth of the worst hole, m, and share of holes that pass, on the skis,
        // which also holds in the air, and falling. The skin is only imagined and may come close; trousers and
        // boots are there to see.
        let check = |name: String, mesh: &SkinMesh, inner: &[Under], outer: &[Slot], most| {
            let [up, down]: [[f32; 2]; 2] = most;
            for (kind, poses, [deep, many]) in [
                ("skiing", &poses.skiing, up),
                ("flying", &poses.flying, up),
                ("falling", &poses.falling, down),
            ] {
                let (worst, share) = holes(mesh, inner, outer, poses);
                assert!(
                    worst > -deep && share < many,
                    "{name}, {kind}: {worst} m, share {share}, {body:?}"
                );
            }
        };
        for style in 0..Part::Jacket.styles().len() {
            let mut look = with(Part::Jacket, style);
            look.body = body;
            let (mesh, _) = made(&look, Detail::Near);
            check(
                format!("body under jacket {style}"),
                &mesh,
                &trunk,
                &coat,
                // This skin is never drawn. Twelve poses of falls are few, and
                // every change to the skier picks others. The deepest in the air is
                // the shoulder of the arm that holds a tail.
                [[0.18, 0.0025], [0.15, 0.01]],
            );
            let under = corners(&mesh, &[Slot::Trousers]);
            check(
                format!("trousers under jacket {style}"),
                &mesh,
                &under,
                &coat,
                // In falls some 250 places in 12 poses: five may pass, at the
                // hem. Every change to the skier picks other poses, so the depth
                // of the worst one moves by a centimetre or two.
                [[0.004, 0.0005], [0.03, 0.02]],
            );
        }
        for style in 0..Part::Trousers.styles().len() {
            let mut look = with(Part::Trousers, style);
            look.body = body;
            let (mesh, _) = made(&look, Detail::Near);
            check(
                format!("legs under trousers {style}"),
                &mesh,
                &legs,
                &[Slot::Trousers],
                // The deepest is the inside of the thigh at the crotch of the
                // broadest body, where the two legs touch, on the skis and in
                // falls. This skin is never drawn.
                [[0.050, 0.003], [0.05, 0.01]],
            );
            let boots = corners(&mesh, &[Slot::BootShell, Slot::BootCuff, Slot::Buckle]);
            check(
                format!("boots under trousers {style}"),
                &mesh,
                &boots,
                &[Slot::Trousers],
                // Falls give only a few hundred places here: one of them may pass.
                [[0.02, 0.002], [0.02, 0.006]],
            );
        }
    }
}

/// Boots keep their size on every body, because the skis do. Their tops have
/// to be inside the trousers of the smallest skier too.
#[test]
fn trousers_go_over_the_boots_of_every_body() {
    let most = Body::STEPS - 1;
    let bodies = (0..8).map(|i| Body {
        height: most * (i & 1),
        build: most * (i >> 1 & 1),
        shape: most * (i >> 2),
    });
    for body in bodies {
        for style in 0..Part::Trousers.styles().len() {
            for boots in 0..Part::Boots.styles().len() {
                let mut look = with(Part::Trousers, style);
                look.body = body;
                look.part_mut(Part::Boots).style = boots as u8;
                let (mesh, _) = made(&look, Detail::Near);
                let cloth = Cloth::new(&mesh, &[Slot::Trousers], 0.16);
                let hem = cloth.faces.iter().map(|f| f.1.y).fold(f32::MAX, f32::min);
                let slots = [Slot::BootShell, Slot::BootCuff, Slot::Buckle];
                let tops = corners(&mesh, &slots);
                let high = |b: &&Under| b.0.y > hem + 0.05 && b.1.y.abs() < 0.5;
                let left: Vec<_> = tops.iter().filter(high).filter(|b| b.0.x > 0.).collect();
                let middle = left.iter().map(|b| b.0).sum::<Vec3>() / left.len() as f32;
                let (mut out, mut all) = (0, 0);
                for (p, n, ..) in left {
                    // Not the inside of the liner.
                    if n.dot((*p - middle).with_y(0.)) < 0.02 {
                        continue;
                    }
                    all += 1;
                    out += usize::from(cloth.over(*p, *n).is_none());
                }
                assert!(all > 40, "only {all} places on the tops of boots");
                assert!(
                    out * 100 <= all,
                    "{out} of {all} places of boots {boots} stick out of trousers {style}, {body:?}"
                );
            }
        }
    }
}

#[test]
fn hands_hold_the_poles() {
    // The grip runs through the fist: the pole passes within a finger's width
    // of the middle of the hand in every relaxed pose.
    let body = Body::default();
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
    for pose in &extreme(body).skiing[..24] {
        for (hand, pole) in [(Bone::HandL, Bone::PoleL), (Bone::HandR, Bone::PoleR)] {
            let at = |b| skeleton.world_bone_position(b, pose.origin, &pose.bones);
            let turned = |b| skeleton.world_bone_rotation(b, &pose.bones);
            let along = turned(pole) * DVec3::NEG_Y;
            let grip = at(hand) + turned(hand) * gloves::GRIP.as_dvec3();
            let off = grip - at(pole);
            let miss = (off - along * off.dot(along)).length();
            assert!(miss < 0.02, "the pole misses the fist by {miss} m");
        }
    }
}

#[test]
fn tucked_fleece_stays_inside_the_bib() {
    for body in BODIES {
        let mut look = with(Part::Jacket, usize::from(jacket::UNDER_BIB));
        look.part_mut(Part::Trousers).style = 3;
        look.body = body;
        let ski = SkiShape::preset(SkiPreset::AllMountain);
        let fig = Figure::new(&Skeleton::fitted([ski.tail(), ski.tip()], body), body);
        let poses = extreme(body);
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
}

#[test]
fn the_harness_stays_on_top_of_the_jacket_and_bib() {
    for body in BODIES {
        let ski = SkiShape::preset(SkiPreset::AllMountain);
        let fig = Figure::new(&Skeleton::fitted([ski.tail(), ski.tip()], body), body);
        let size = fig.scale;
        for style in 0..Part::Jacket.styles().len() {
            let mut look = with(Part::Jacket, style);
            look.part_mut(Part::Trousers).style = 3;
            look.part_mut(Part::Pack).style = 3;
            look.body = body;
            for detail in [Detail::Close, Detail::Near] {
                let (mesh, _) = made(&look, detail);
                let harness = Cloth::new(&mesh, &[Slot::PackTrim], 0.29);
                let clothes = Cloth::new(&mesh, &[Slot::Trousers, Slot::Jacket, Slot::Zip], 0.29);
                let check = |x: f32, y: f32| {
                    let start = Vec3::new(x * size, fig.up(y), 0.);
                    let distance =
                        |cloth: &Cloth| cloth.over(start, Vec3::Z).map(|v| v.0).unwrap_or_default();
                    let (strap, fabric) = (distance(&harness), distance(&clothes));
                    assert!(
                        strap > fabric && fabric > 0.,
                        "{body:?} jacket {style} {detail:?} at ({x}, {y}): strap {strap} cloth {fabric}"
                    );
                };
                for side in [-1., 1.] {
                    for i in 0..7 {
                        check(side * 0.098, 1.345 + i as f32 * 0.027);
                        check(side * (i as f32 + 0.5) * 0.011, 1.375);
                        check(side * (i as f32 + 0.5) * 0.014, 1.105);
                    }
                    // Above the chest the straps fan out around the collar.
                    check(side * 0.115, 1.519);
                    check(side * 0.123, 1.533);
                    check(side * 0.130, 1.546);
                }
            }
        }
    }
}

fn lodge() -> Look {
    presets()
        .iter()
        .find(|p| p.name == "Lodge Classic")
        .unwrap()
        .look
}

/// Cast from behind the shoulders toward the posed jacket. Measuring in
/// the chest frame also catches a turned head pulling the nape forward.
fn tail_clearance(mesh: &SkinMesh, pose: &SkinPose) -> Option<f32> {
    let rig = Rig::new(pose);
    let mut worn = mesh.clone();
    for v in &mut worn.vertices {
        let p = Vec3::from_array(v.position);
        v.position = rig.moved(v.joints, v.weights, p, Vec3::Y).0.to_array();
    }
    let back = pose.bones[Bone::Spine3.idx()].transform_vector3(Vec3::NEG_Z);
    let mut jacket = Cloth::new(&worn, &[Slot::Jacket, Slot::Hood], 0.44);
    // Cloth::over normally casts from the inside out.
    for (tri, _) in &mut jacket.faces {
        tri.swap(0, 2);
    }
    worn.vertices
        .iter()
        .filter(|v| {
            v.slot[0] == Slot::Hair as u8
                && v.joints
                    .iter()
                    .any(|&b| b == Bone::Hair1 as u8 || b == Bone::Hair2 as u8)
        })
        .filter_map(|v| {
            let p = Vec3::from_array(v.position);
            let (distance, _, _) = jacket.over(p + back * 0.28, -back)?;
            Some(distance - 0.28)
        })
        .min_by(f32::total_cmp)
}

#[test]
fn lodge_tail_clears_the_back_of_the_jacket() {
    use crate::character::model::Model;
    let look = lodge();
    let mut model = Model::new(SkiPreset::AllMountain);
    let mut poses = Vec::new();
    for frame in 0..=96 {
        let shown = model.show(&look, 1. / 60., DVec3::ZERO, 0.);
        if frame % 16 == 0 {
            poses.push(shown.pose);
        }
    }
    let show = poses.len();
    let motion = extreme(look.body);
    poses.extend(motion.skiing);
    poses.extend(motion.flying.into_iter().take(5));
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.fit(look.body);
    let mut s = crate::character::pose_tests::on_snow(0.);
    s.velocity = DVec3::Z * -13.4;
    let flat = AnimView {
        ground: &|_, _| 0.,
        dt: 1. / 60.,
        look_ahead: None,
    };
    for i in 0..=60 {
        s.time = i as f64 * flat.dt;
        let pose = anim.update(&s, &flat);
        if i % 15 == 0 {
            poses.push(pose);
        }
    }
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
    for detail in [Detail::Close, Detail::Near] {
        let (mesh, _) = build(&look, &skeleton, &ski, detail, false);
        let mut over_back = 0;
        for (i, pose) in poses.iter().enumerate() {
            if let Some(gap) = tail_clearance(&mesh, pose) {
                over_back += 1;
                assert!(gap > 0., "{detail:?} pose {i} tail to jacket {gap}");
            } else {
                // At speed it can swing out to the side of the body.
                assert!(i >= show, "missed the back in the wardrobe");
            }
        }
        assert!(over_back > poses.len() / 2);
    }
}

#[test]
fn lodge_strap_sits_outside_the_knit_cuff() {
    for detail in [Detail::Close, Detail::Near] {
        let (mesh, _) = made(&lodge(), detail);
        let hat = Cloth::new(&mesh, &[Slot::Head], 0.08);
        let strap: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.slot[0] == Slot::Strap as u8)
            .collect();
        let mut least = f32::INFINITY;
        let mut hits = 0;
        // The first of the three strips is the outer face. Its span
        // between vertices can cut the brim even when the ends clear.
        for segment in strap[..strap.len() / 3].windows(4).step_by(2) {
            let pt = segment
                .iter()
                .map(|v| Vec3::from_array(v.position))
                .sum::<Vec3>()
                * 0.25;
            if pt.z > -0.015 {
                continue;
            }
            let out = Vec3::new(pt.x, 0., pt.z).normalize();
            if let Some((hit, _, _)) = hat.over(pt - out * 0.04, out) {
                least = least.min(0.04 - hit);
                hits += 1;
            }
        }
        assert!(hits >= 6 && least > 0., "goggle strap under beanie {least}");
    }
}

#[test]
fn ponytail_hangs_with_weight_during_a_switch_shoulder_check() {
    let look = lodge();
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.fit(look.body);
    let mut s = crate::character::pose_tests::on_snow(0.);
    s.velocity = DVec3::Z * -13.4;
    let view = AnimView {
        ground: &|_, _| 0.,
        dt: 1. / 60.,
        // Looking back downhill over the shoulder while riding switch.
        look_ahead: Some(DVec3::new(1.5, 1.4, -12.0)),
    };
    let mut pose = anim.update(&s, &view);
    for i in 1..=60 {
        s.time = f64::from(i) * view.dt;
        pose = anim.update(&s, &view);
    }
    let hair0 = skeleton.world_bone_position(Bone::Hair0, pose.origin, &pose.bones);
    let hair2 = skeleton.world_bone_position(Bone::Hair2, pose.origin, &pose.bones);
    assert!(
        hair2.y < hair0.y - 0.08 * skeleton.scale,
        "ponytail stuck out horizontally in switch: hair0={hair0}, hair2={hair2}"
    );
}

#[test]
fn only_the_ski_tops_receive_the_topsheet_graphic() {
    let look = lodge();
    for preset in SkiPreset::ALL {
        let ski = SkiShape::preset(preset);
        let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
        let (_, table) = build(&look, &skeleton, &ski, Detail::Close, true);
        for (slot, material) in table.iter().enumerate() {
            assert_eq!(
                material.uses_topsheet(),
                slot == Slot::SkiTop as usize,
                "{preset:?} slot {slot}"
            );
        }
    }
}
