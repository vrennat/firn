use super::*;
use crate::character::look::{Dye, Pattern};
use crate::character::skeleton::Bone;
use crate::character::{AnimView, Animator, CharacterTuning, flight_tests};
use crate::mesh::SkinPose;
use firn_sim::{
    math::{Pcg32, Pose},
    pilot::{Pilot, Plan},
    sim::{Sim, Spawn},
    skier::SkierTuning,
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
    test_hill::{Lane, TestHill},
};
use glam::{DQuat, DVec3, Quat, Vec3, Vec4};
use std::sync::LazyLock;

mod crowns;

fn made(look: &Look, detail: Detail) -> SkinMesh {
    build(
        look,
        SkiPreset::AllMountain,
        detail,
        true,
        &mut Closet::default(),
    )
}

fn with(part: Part, style: usize) -> Look {
    let mut look = Look::default();
    look.part_mut(part).style = style as u8;
    look
}

/// Without helmet, goggles and buff.
fn bare(mut look: Look) -> Look {
    for (part, style) in [(Part::Headwear, 6), (Part::Eyewear, 4), (Part::Face, 0)] {
        look.part_mut(part).style = style;
    }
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
fn every_style_is_drawn_as_one_that_has_a_cut() {
    for part in Part::ALL {
        for style in styles(part) {
            let own = usize::from(style.like);
            assert_eq!(
                styles(part)[own].like,
                style.like,
                "{part:?} {}",
                style.name
            );
        }
    }
}

#[test]
fn every_skier_is_sound_and_keeps_to_the_budget() {
    let all = Part::ALL.into_iter().flat_map(|part| {
        (0..part.styles().len()).map(move |i| (format!("{part:?} {i}"), with(part, i)))
    });
    let bodies = BODIES.into_iter().enumerate().flat_map(|(i, body)| {
        let look = Look {
            body,
            ..Look::default()
        };
        [
            (format!("body {i}"), look),
            (format!("bare body {i}"), bare(look)),
        ]
    });
    // Hair that no hat hides.
    let hairs = (0..Part::Hair.styles().len())
        .map(|i| (format!("bare hair {i}"), bare(with(Part::Hair, i))));
    let random = (0..16).map(|seed| (format!("random {seed}"), Look::random(seed)));
    let mut closet = Closet::default();
    let mut bad = vec![];
    for (name, look) in all.chain(bodies).chain(hairs).chain(random) {
        let mut before = 45_000;
        // A face and hair take more than helmet, goggles and buff.
        let drawn = look.drawn();
        let covered = [(Part::Headwear, 0), (Part::Eyewear, 0), (Part::Face, 2)];
        let covered = covered.iter().all(|&(p, s)| drawn.part(p).style == s);
        let most = if covered {
            [36_000, 23_000, 12_800, 5_400]
        } else {
            [42_000, 28_500, 14_000, 6_600]
        };
        for (detail, most) in Detail::ALL.into_iter().zip(most) {
            let mesh = build(&look, SkiPreset::AllMountain, detail, false, &mut closet);
            let name = format!("{name} {detail:?}");
            let triangles = mesh.indices.len() / 3;
            if !(2_000..most).contains(&triangles) || triangles * 10 > before * 9 {
                bad.push(format!("{name}: {triangles} after {before}"));
            }
            before = triangles;
            assert!((mesh.indices.iter()).all(|&i| (i as usize) < mesh.vertices.len()));
            for v in &mesh.vertices {
                let p = Vec3::from_array(v.position);
                assert!(p.is_finite() && p.length() < 2.4, "{name}: {p}");
                let n = Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into());
                assert!(
                    (n.length() / 32767. - 1.).abs() < 0.01,
                    "{name}: {n} at {p}"
                );
                assert_eq!(v.weights.iter().map(|&w| u32::from(w)).sum::<u32>(), 255);
                assert!(v.joints.iter().all(|&j| usize::from(j) < plinth::BONE));
            }
        }
    }
    assert!(bad.is_empty(), "{} skiers: {bad:#?}", bad.len());
}

/// Jacket and trousers are open where somebody puts a head, a hand, a leg or a
/// waist through, and nowhere else.
#[test]
fn cloth_has_no_holes() {
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let mut bad = vec![];
    for body in BODIES.into_iter().chain([Look::default().body]) {
        let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
        let form = Form::new(body);
        for (style, detail) in (0..6).flat_map(|s| Detail::ALL.map(|d| (s, d))) {
            let coat = OnceLock::new();
            let mut look = Look::default();
            for part in [Part::Jacket, Part::Trousers] {
                look.part_mut(part).style = style.min(part.styles().len() - 1) as u8;
            }
            let w = Wearer {
                form: &form,
                detail,
                skeleton: &skeleton,
                ski: &ski,
                coat: &coat,
                styles: look.drawn().parts.map(|choice| choice.style),
                needs: &Part::ALL,
            };
            let coat = w.coat();
            let jacket = coat.parts().iter().map(|&p| (4, coat.skin(&w, p)));
            let trousers = (3, trousers::Trousers::new(&w).skin(detail));
            let bib = (3, trousers::Trousers::with_bib(&w).skin(detail));
            for (openings, skin) in jacket.chain([trousers, bib]) {
                let rings: Vec<usize> = skin.rings().iter().map(Vec::len).collect();
                if rings.len() != openings {
                    bad.push(format!(
                        "{body:?} {style} {detail:?}: {rings:?} and not {openings}"
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} pieces: {bad:#?}", bad.len());
}

#[test]
fn colours_and_patterns_need_no_new_pieces() {
    let mut look = Look::default();
    let (mesh, before) = (
        made(&look, Detail::Far),
        table(&look, SkiPreset::AllMountain),
    );
    for choice in &mut look.parts {
        choice.pattern = Pattern::Blocks;
        choice.dyes = [Dye(3), Dye(9), Dye(20)];
    }
    assert_eq!(mesh, made(&look, Detail::Far));
    let after = table(&look, SkiPreset::AllMountain);
    assert_ne!(bytemuck::bytes_of(&before), bytemuck::bytes_of(&after));
}

#[test]
fn a_closet_gives_what_would_be_made() {
    let mut closet = Closet::default();
    let looks = [
        Look::default(),
        bare(Look::default()),
        with(Part::Pack, 0),
        Look::default(),
    ];
    for look in looks {
        let kept = build(&look, SkiPreset::Powder, Detail::Middle, false, &mut closet);
        let new = build(
            &look,
            SkiPreset::Powder,
            Detail::Middle,
            false,
            &mut Closet::default(),
        );
        assert_eq!(kept, new);
    }
}

/// Corners in one place, one for each side of a seam, move as one. Otherwise the
/// cloth tears open there.
#[test]
fn seams_hold() {
    for (name, look) in [
        ("covered", Look::default()),
        ("bare", bare(Look::default())),
    ] {
        let mesh = made(&look, Detail::Near);
        let mut all: Vec<_> = mesh.vertices.iter().collect();
        let place = |v: &crate::mesh::SkinVertex| (v.slot[0], v.position.map(f32::to_bits));
        all.sort_by_key(|v| place(v));
        for pair in all.windows(2).filter(|p| place(p[0]) == place(p[1])) {
            let held = |v: &crate::mesh::SkinVertex| (v.joints, v.weights);
            assert_eq!(
                held(pair[0]),
                held(pair[1]),
                "{name}: {:?}",
                pair[0].position
            );
        }
    }
}

/// Where a line from `p` along `way` meets faces of some slots: how far away, and
/// whether it comes from in front of them.
fn hits(mesh: &SkinMesh, slots: &[Slot], p: Vec3, way: Vec3) -> Vec<(f32, bool)> {
    let at = |i: u32| Vec3::from_array(mesh.vertices[i as usize].position);
    let own = |i: u32| {
        slots
            .iter()
            .any(|&s| mesh.vertices[i as usize].slot[0] == s as u8)
    };
    let faces = mesh.indices.as_chunks::<3>().0.iter();
    faces
        .filter(|t| own(t[0]))
        .filter_map(|&[a, b, c]| {
            let (a, e, f) = (at(a), at(b) - at(a), at(c) - at(a));
            let h = way.cross(f);
            let det = e.dot(h);
            let s = p - a;
            let (u, q) = (s.dot(h) / det, s.cross(e));
            let v = way.dot(q) / det;
            let t = f.dot(q) / det;
            let met = det.abs() > 1e-12 && u >= 0. && v >= 0. && u + v <= 1. && t > 0.;
            met.then_some((t, det > 0.))
        })
        .collect()
}

fn farthest(hits: &[(f32, bool)]) -> f32 {
    hits.iter().map(|h| h.0).fold(0., f32::max)
}

/// Nobody looks into the skier between neck and collar: there is something to see,
/// and its front.
#[test]
fn there_is_no_gap_round_the_neck() {
    let mut bad = vec![];
    for body in BODIES {
        let form = Form::new(body);
        for (name, look) in [
            ("covered", Look::default()),
            ("bare", bare(Look::default())),
        ] {
            let mesh = made(&Look { body, ..look }, Detail::Near);
            let all = [
                Slot::Skin,
                Slot::Face,
                Slot::Lining,
                Slot::Jacket,
                Slot::Hood,
            ];
            let middle = form.sized(Vec3::new(0., 1.588, -0.012));
            // Beside the neck, down and away from it.
            for k in 0..24 {
                let (s, c) = (k as f32 / 24. * std::f32::consts::TAU).sin_cos();
                let out = Vec3::new(s, 0., c);
                let neck = farthest(&hits(&mesh, &[Slot::Skin, Slot::Face], middle, out));
                for steep in [45_f32, 65., 85.] {
                    let (down, along) = steep.to_radians().sin_cos();
                    let way = out * along - Vec3::Y * down;
                    let mut seen = hits(&mesh, &all, middle + out * (neck + 0.001), way);
                    // Backs are not drawn.
                    seen.retain(|h| h.1 && h.0 < 0.2);
                    if seen.is_empty() {
                        bad.push(format!("{name} {body:?} at {k}, {steep}"));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} gaps: {bad:#?}", bad.len());
}

/// Nothing of the head comes through a hat, a buff or hair.
#[test]
fn covers_lie_over_the_head() {
    let slots = [Slot::Head, Slot::Face];
    let mut bad = vec![];
    for body in BODIES {
        let form = Form::new(body);
        for styles in [[0, 0, 0], [0, 3, 0], [0, 4, 2], [6, 4, 2], [6, 0, 2]] {
            let mut look = Look {
                body,
                ..Look::default()
            };
            for (part, style) in [Part::Headwear, Part::Eyewear, Part::Face]
                .into_iter()
                .zip(styles)
            {
                look.part_mut(part).style = style;
            }
            let mesh = made(&look, Detail::Near);
            let middle = form.sized_head(Vec3::new(0., 1.735, 0.));
            for v in mesh
                .vertices
                .iter()
                .filter(|v| v.slot[0] == Slot::Skin as u8)
            {
                let p = Vec3::from_array(v.position);
                let cover = farthest(&hits(&mesh, &slots, middle, (p - middle).normalize()));
                let through = p.distance(middle) - cover;
                // Ears lie over the edge of a buff.
                if cover > 0. && through > 0.009 {
                    bad.push(format!("{body:?} {styles:?}: {through} at {p}"));
                }
            }
        }
    }
    for (body, hair) in BODIES.into_iter().flat_map(|b| [0, 1, 4].map(|h| (b, h))) {
        let look = bare(with(Part::Hair, hair));
        for detail in [Detail::Close, Detail::Near] {
            let mesh = made(&Look { body, ..look }, detail);
            let middle = Form::new(body).sized_head(Vec3::new(0., 1.735, 0.));
            for v in (mesh.vertices.iter()).filter(|v| v.slot[0] == Slot::Skin as u8) {
                let p = Vec3::from_array(v.position);
                let way = (p - middle).normalize();
                // Well behind the hairline.
                if way.y > 0.75 || way.y > 0.4 && way.z < 0.1 {
                    let over = farthest(&hits(&mesh, &[Slot::Hair], middle, way));
                    if over < p.distance(middle) {
                        bad.push(format!("hair {hair} {detail:?} {body:?}: {over} at {p}"));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} places: {bad:#?}", bad.len());
}

#[test]
fn trousers_stay_inside_the_coat() {
    for body in BODIES {
        let mesh = made(
            &Look {
                body,
                ..Look::default()
            },
            Detail::Near,
        );
        let form = Form::new(body);
        let (low, high) = (form.up(0.935), form.up(0.98));
        for v in mesh
            .vertices
            .iter()
            .filter(|v| v.slot[0] == Slot::Trousers as u8)
        {
            let p = Vec3::from_array(v.position);
            if (low..high).contains(&p.y) {
                let middle = Vec3::new(0., p.y, form.sized(Vec3::Z * -0.022).z);
                let way = (p - middle).normalize();
                let coat = farthest(&hits(&mesh, &[Slot::Jacket], middle, way));
                assert!(coat > p.distance(middle), "{body:?} {p}");
            }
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

/// What lies under something else stays there whatever the skier does.
#[test]
fn layers_keep_their_order_on_the_move() {
    let boots = [Slot::BootShell, Slot::BootCuff, Slot::Buckle];
    let coat = [Slot::Jacket, Slot::Lining];
    let mut bad = vec![];
    for body in BODIES {
        let poses = extreme(body);
        for (name, look) in [
            ("covered", Look::default()),
            ("bare", bare(with(Part::Pack, 0))),
        ] {
            let mesh = made(&Look { body, ..look }, Detail::Near);
            let mut neck = corners(&mesh, &[Slot::Skin]);
            neck.retain(|(p, ..)| p.y < Form::new(body).up(1.55));
            // Depth of the worst hole, m, and share of the places, on the skis and in
            // the air, and falling.
            for (what, under, over, most) in [
                (
                    "trousers",
                    corners(&mesh, &[Slot::Trousers]),
                    &coat[..],
                    [[0.004, 0.0005], [0.03, 0.02]],
                ),
                (
                    "boots",
                    corners(&mesh, &boots),
                    &[Slot::Trousers],
                    // Too much: the old trousers let 2 cm and 0.2 % through.
                    [[0.04, 0.01], [0.04, 0.01]],
                ),
                ("neck", neck, &coat, [[0.004, 0.0005], [0.03, 0.02]]),
            ] {
                if under.is_empty() {
                    continue;
                }
                for (kind, poses, [deep, many]) in [
                    ("skiing", &poses.skiing, most[0]),
                    ("flying", &poses.flying, most[0]),
                    ("falling", &poses.falling, most[1]),
                ] {
                    let (worst, share) = holes(&mesh, &under, over, poses);
                    let line =
                        format!("{name}, {what}, {kind}: {worst} m, share {share}, {body:?}");
                    eprintln!("{line}");
                    if worst < -deep || share > many {
                        bad.push(line);
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} layers: {bad:#?}", bad.len());
}

/// The shaft of a boot is as wide on a small skier as on a big one, and slim trousers
/// have to go over it.
#[test]
fn slim_trousers_go_over_the_boots_of_a_small_skier() {
    let boots = [Slot::BootShell, Slot::BootCuff, Slot::Buckle];
    let body = Body {
        height: 0,
        build: 0,
        shape: 0,
    };
    let look = with(Part::Trousers, 2);
    let mesh = made(&Look { body, ..look }, Detail::Near);
    // Those of the runs: at random, a foot is turned out of the leg of its trousers.
    let poses = extreme(body).skiing;
    let real = &poses[..poses.len() - 16];
    let shafts = corners(&mesh, &boots);
    let (worst, share) = holes(&mesh, &shafts, &[Slot::Trousers], real);
    assert!(worst > -0.006, "{worst} m, share {share}");
}

/// A bent back does not leave the foot of the pack in the air.
#[test]
fn the_pack_stays_on_the_back() {
    let look = with(Part::Pack, 1);
    let mesh = made(&look, Detail::Near);
    let form = Form::new(look.body);
    let mut inside = corners(&mesh, &[Slot::Pack]);
    // The side that lies on the back, near its foot.
    let foot = form.up(1.06)..form.up(1.20);
    inside.retain(|(p, ..)| p.x.abs() < 0.08 && p.z > -0.165 && foot.contains(&p.y));
    assert!(!inside.is_empty());
    let coat = corners(&mesh, &[Slot::Jacket]);
    let mut worst = 0_f32;
    for pose in &extreme(look.body).skiing {
        let rig = Rig::new(pose);
        for &(p, n, joints, weights) in &inside {
            let far = |c: &&Under| c.0.distance_squared(p);
            let under = coat
                .iter()
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .unwrap();
            // Where the cloth behind it would take the same place.
            let back = rig.moved(under.2, under.3, p, n).0;
            worst = worst.max(rig.moved(joints, weights, p, n).0.distance(back));
        }
    }
    assert!(worst < 0.025, "the foot goes {worst} m from the back");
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
        let top = [Detail::Near, Detail::Close].map(|detail| {
            let mesh = build(&look, preset, detail, true, &mut Closet::default());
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
fn hands_hold_the_poles() {
    let body = Body::default();
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
    for pose in &extreme(body).skiing[..24] {
        for (hand, pole) in [(Bone::HandL, Bone::PoleL), (Bone::HandR, Bone::PoleR)] {
            let at = |b| skeleton.world_bone_position(b, pose.origin, &pose.bones);
            let turned = |b| skeleton.world_bone_rotation(b, &pose.bones);
            let along = turned(pole) * DVec3::NEG_Y;
            // The fist is closed round the pole of the standing skier.
            let [held, pole_held] = [hand, pole].map(|b| skeleton.bind[b.idx()]);
            let grip = at(hand) + turned(hand) * (held.q.inverse() * (pole_held.p - held.p));
            let off = grip - at(pole);
            let miss = (off - along * off.dot(along)).length();
            assert!(miss < 0.02, "the pole misses the fist by {miss} m");
        }
    }
}

/// A long cuff goes over the sleeve and a short one under it, all the way round.
#[test]
fn cuffs_and_sleeves_keep_their_order() {
    let mut bad = vec![];
    let mut closet = Closet::default();
    let bodies = BODIES.into_iter().chain([Look::default().body]);
    for (i, body) in bodies.enumerate() {
        let skeleton = Skeleton::fitted([-0.88, 0.88], body);
        let arms = [[Bone::HandL, Bone::ForearmL], [Bone::HandR, Bone::ForearmR]];
        let arms = arms.map(|arm| {
            let [wrist, elbow] = arm.map(|b| skeleton.bind[b.idx()].p.as_vec3());
            (wrist, (elbow - wrist).normalize())
        });
        for (style, detail) in (0..3).flat_map(|s| Detail::ALL.map(|d| (s, d))) {
            let look = Look {
                body,
                ..with(Part::Gloves, style)
            };
            let mut mesh = build(&look, SkiPreset::AllMountain, detail, false, &mut closet);
            let at = |i: u32| Vec3::from_array(mesh.vertices[i as usize].position);
            let of = |t: &[u32; 3], slot: Slot| mesh.vertices[t[0] as usize].slot[0] == slot as u8;
            let faces = mesh.indices.as_chunks::<3>().0;
            // The outside of both cuffs. Something thin fits between two corners.
            let mut cuffs = vec![];
            for t in faces.iter().filter(|t| of(t, Slot::Gloves)) {
                let [a, b, c] = t.map(at);
                for p in [(a + b + c) / 3., (a + b) / 2., (b + c) / 2., (c + a) / 2.] {
                    let (wrist, up) = arms[usize::from(p.x < 0.)];
                    let along = (p - wrist).dot(up);
                    let out = p - wrist - up * along;
                    if (0.03..0.11).contains(&along) && (b - a).cross(c - a).dot(out) > 0. {
                        cuffs.push((p, out.normalize()));
                    }
                }
            }
            let sleeves = faces.iter().filter(|t| {
                of(t, Slot::Jacket) && arms.iter().any(|a| a.0.distance(at(t[0])) < 0.3)
            });
            mesh.indices = sleeves.flatten().copied().collect();
            let under = cuffs.iter().filter(|(p, out)| {
                let sleeve = hits(&mesh, &[Slot::Jacket], *p, *out);
                sleeve.iter().any(|h| h.0 < 0.04)
            });
            let (all, under) = (cuffs.len(), under.count());
            assert!(all > 20, "{all} places on cuffs");
            let line = format!("body {i} {detail:?} {style}: {under} of {all} under the sleeve");
            eprintln!("{line}");
            // Beyond 42 m the faces of a sleeve are as long as half a cuff.
            let most = if detail == Detail::Far { all / 2 } else { 0 };
            if style == 1 && under * 10 < all * 9 || style != 1 && under > most {
                bad.push(line);
            }
        }
    }
    assert!(bad.is_empty(), "{} cuffs: {bad:#?}", bad.len());
}

/// Faces look out of the body: most of the light a face gets would otherwise
/// be culled away.
#[test]
fn faces_agree_with_their_normals() {
    for (name, look) in [
        ("covered", Look::default()),
        ("bare", bare(Look::default())),
    ] {
        let mesh = made(&look, Detail::Near);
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
        assert!(share < 0.004, "{}: {share}", name);
    }
}
