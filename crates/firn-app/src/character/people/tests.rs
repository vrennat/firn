use super::*;
use crate::character::draw::Rig;
use crate::character::look::{Dye, Pattern};
use crate::character::skeleton::{BONE_COUNT, Bone};
use crate::character::{AnimView, Animator, CharacterTuning, flight_tests};
use crate::mesh::{SkinMesh, SkinPose};
use firn_sim::{
    pilot::{Pilot, Plan},
    sim::{Sim, Spawn},
    skier::SkierTuning,
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
    test_hill::{Lane, TestHill},
};
use glam::{DVec3, Mat4, Vec2, Vec3};

mod crowns;
mod hoods;
mod sculpt;

fn made(look: &Look, detail: Detail) -> SkinMesh {
    build(look, SkiPreset::AllMountain, detail, &mut Closet::default())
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

fn bodies() -> impl Iterator<Item = Body> {
    [[8, 7, 8], [0, 0, 0], [0, 15, 15], [15, 0, 15], [15, 15, 0]]
        .into_iter()
        .map(|[height, build, shape]| Body {
            height,
            build,
            shape,
            fine: [0; 3],
        })
}

fn cuts() -> impl Iterator<Item = (String, Look)> {
    Part::ALL.into_iter().flat_map(|part| {
        styles(part)
            .iter()
            .enumerate()
            .filter_map(move |(i, style)| {
                let own = usize::from(style.like);
                assert_eq!(
                    styles(part)[own].like,
                    style.like,
                    "{part:?} {}",
                    style.name
                );
                (own == i).then(|| (format!("{part:?} {}", style.name), with(part, i)))
            })
    })
}

#[test]
fn the_heel_clamps_fade_with_their_own_ski() {
    for detail in [Detail::Close, Detail::Near, Detail::Middle, Detail::Far] {
        let mesh = made(&Look::default(), detail);
        for (bone, ski) in [(Bone::HeelL, 1), (Bone::HeelR, 2)] {
            let mut jaw = mesh.vertices.iter().filter(|v| v.joints[0] == bone as u8);
            assert!(jaw.clone().next().is_some(), "{detail:?} {bone:?}");
            assert!(jaw.all(|v| v.slot[3] == ski), "{detail:?} {bone:?}");
        }
    }
}

#[test]
fn each_ski_drops_both_brake_arms_only_while_released() {
    let hill = TestHill::default();
    let spawn = Spawn {
        x: Lane::Groomed.centre(),
        z: 52.,
        heading: DVec3::Z,
        speed: 12.,
    };
    let mut s = Sim::new(&hill, spawn, Default::default())
        .snapshot()
        .clone();
    let mut anim = Animator::new(&CharacterTuning::default());
    for detail in [Detail::Near, Detail::Middle] {
        let mesh = made(&Look::default(), detail);
        for attached in [
            [true, true],
            [false, true],
            [false, false],
            [true, false],
            [true, true],
        ] {
            for (ski, latched) in s.skis.iter_mut().zip(attached) {
                ski.attached = latched;
            }
            let pose = anim.on_hill(&s, &hill, 1. / 30.);
            let rig = Rig::new(&pose);
            for (i, latched) in attached.into_iter().enumerate() {
                let ski = Bone::ski_bone(i, 3);
                let centre = anim.skeleton().bind[ski.idx()].p.x as f32;
                let local = pose.bones[ski.idx()].inverse();
                // Measure the hardware on each edge in the ski's own frame.
                let mut low = [f32::INFINITY; 2];
                for v in &mesh.vertices {
                    if v.slot[0] != Slot::Binding as u8 || v.slot[3] != (i + 1) as u8 {
                        continue;
                    }
                    let p = Vec3::from_array(v.position);
                    let shown = rig.moved(v.joints, v.weights, p, Vec3::Y).0;
                    let q = local.transform_point3(shown);
                    let side = usize::from(q.x > centre);
                    low[side] = low[side].min(q.y);
                }
                let range = if latched { 0. ..0.03 } else { -0.11..-0.08 };
                assert!(
                    low.iter().all(|y| range.contains(y)),
                    "{detail:?} {attached:?} {ski:?} {low:?}"
                );
            }
        }
    }
}

#[test]
fn the_binding_keeps_its_outline_as_the_action_view_widens() {
    let outline = |detail| {
        let mesh = made(&Look::default(), detail);
        [1, 2].map(|ski| {
            let mut points = mesh
                .vertices
                .iter()
                .filter(|v| v.slot[0] == Slot::Binding as u8 && v.slot[3] == ski)
                .map(|v| Vec3::from_array(v.position));
            let p = points.next().expect("binding");
            points.fold((p, p), |(lo, hi), q| (lo.min(q), hi.max(q)))
        })
    };
    // The lever sets the height and the two brake arms set the width.
    assert_eq!(outline(Detail::Near), outline(Detail::Middle));
}

#[test]
fn soles_and_jaws_stay_on_the_plate_through_linked_turns() {
    use crate::ride::Ride;
    use firn_sim::{input::InputFrame, sim::Setup, snapshot::SimEvent};

    // Follow the vertices that actually reach the screen. A closed binding
    // in the simulation would not catch a jaw skinned to the wrong joint.
    let mesh = made(&Look::default(), Detail::Near);
    let hardware: Vec<_> = mesh
        .vertices
        .iter()
        .filter(|v| {
            let sole = v.slot[0] == Slot::BootShell as u8 && v.position[1] <= 0.061;
            sole || v.slot[0] == Slot::Binding as u8
        })
        .collect();
    for joint in [
        Bone::BootL,
        Bone::BootR,
        Bone::HeelL,
        Bone::HeelR,
        Bone::SkiL3,
        Bone::SkiR3,
    ] {
        assert!(
            hardware.iter().any(|v| v.joints[0] == joint as u8),
            "{joint:?}"
        );
    }
    let mut ride = Ride::real_test_hill(
        Lane::Groomed,
        Setup {
            ski: SkiPreset::AllMountain,
            ..Default::default()
        },
        Default::default(),
        Default::default(),
    );
    ride.restart(Some(Spawn {
        x: Lane::Groomed.centre(),
        z: 60.,
        heading: DVec3::Z,
        speed: 22.,
    }));
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut changes = 0;
    let dt = 1. / 120.;
    for frame in 0..360 {
        let steer = 0.38 * (f64::from(frame) * dt * 4.).sin();
        let input = InputFrame::from_axes(steer, 0., 0., 0., Default::default());
        let s = ride.advance(dt, input);
        changes += s
            .events
            .iter()
            .filter(|e| matches!(e, SimEvent::EdgeChange { .. }))
            .count();
        assert!(s.skis.iter().all(|ski| ski.attached));
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        assert_eq!(pose.retrieving, [0.; 2]);
        let rig = Rig::new(&pose);
        for v in &hardware {
            let p = Vec3::from_array(v.position);
            let mid = if p.x > 0. { Bone::SkiL3 } else { Bone::SkiR3 };
            let on_plate = pose.bones[mid.idx()].transform_point3(p);
            let shown = rig.moved(v.joints, v.weights, p, Vec3::Y).0;
            assert!(shown.distance(on_plate) < 0.00001, "{frame} {mid:?} {p:?}");
        }
    }
    assert!(changes >= 2, "only {changes} edge changes");
}

#[test]
fn tour_pack_keeps_the_axe_when_the_camera_pulls_back() {
    let mut closet = Closet::default();
    let look = with(Part::Pack, 3);
    for detail in [Detail::Near, Detail::Middle] {
        let mesh = closet.parts(&look, detail, &[Part::Pack]);
        let mut axe = mesh
            .vertices
            .iter()
            .filter(|v| v.slot[0] == Slot::Buckle as u8);
        assert!(axe.clone().any(|v| v.position[1] < 1.13), "{detail:?} head");
        assert!(axe.any(|v| v.position[1] > 1.39), "{detail:?} shaft");
    }
}

#[test]
fn every_skier_is_sound_and_keeps_to_the_budget() {
    // Vary the combinations on one body. The size table checks the extremes.
    let mixes = (0..16).map(|i| {
        (
            format!("mix {i}"),
            Look {
                body: Look::default().body,
                ..Look::random(i)
            },
        )
    });
    // Hair that no hat hides.
    let hairs = (0..Part::Hair.styles().len())
        .map(|i| (format!("bare hair {i}"), bare(with(Part::Hair, i))));
    let mut closet = Closet::default();
    for (name, look) in cuts().chain(hairs).chain(mixes) {
        sound(&name, look, &mut closet);
    }
    groomed_glide_keeps_both_ends_of_the_ski_connected(&mut closet);
}

/// Keep the near mesh for the checks of one layer against another.
fn sound(name: &str, look: Look, closet: &mut Closet) -> SkinMesh {
    let mut near = None;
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
        let mesh = build(&look, SkiPreset::AllMountain, detail, closet);
        let name = format!("{name} {detail:?}");
        let triangles = mesh.indices.len() / 3;
        assert!(
            (2_000..most).contains(&triangles) && triangles * 10 <= before * 9,
            "{name}: {triangles} after {before}"
        );
        before = triangles;
        assert!((mesh.indices.iter()).all(|&i| (i as usize) < mesh.vertices.len()));
        let mut wrong = 0;
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
            let face = (b - a).cross(c - a);
            let n: Vec3 = t
                .iter()
                .map(|&i| {
                    let [x, y, z, _] = mesh.vertices[i as usize].normal;
                    Vec3::new(x.into(), y.into(), z.into())
                })
                .sum();
            wrong += usize::from(face.length_squared() > 1e-14 && face.dot(n) < 0.);
            assert!(
                face.length_squared() > 0.,
                "{name}: flat triangle in slot {} at {a} {b} {c}",
                mesh.vertices[t[0] as usize].slot[0]
            );
        }
        assert!(wrong * 250 < triangles, "{name}: {wrong} inward faces");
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
        if detail == Detail::Near {
            near = Some(mesh);
        }
    }
    near.unwrap()
}

#[test]
fn clothes_fit_each_size() {
    let mut closet = Closet::default();
    for (i, body) in bodies().enumerate() {
        let look = Look {
            body,
            ..Look::default()
        };
        for (name, look) in [("covered", look), ("bare", bare(look))] {
            let mesh = sound(&format!("{name} body {i}"), look, &mut closet);
            trousers_stay_inside_the_coat(body, &mesh);
            there_is_no_gap_round_the_neck(name, body, &mesh);
        }
        covers_lie_over_the_head(body, &mut closet);
        cloth_has_no_holes(body);
        nothing_comes_out_under_a_collar(body, &mut closet);
    }
    // The hollow over the shoulders is deepest on one who is broad but not the broadest.
    let broad = Body {
        build: 12,
        ..Look::default().body
    };
    nothing_comes_out_under_a_collar(broad, &mut closet);
}

/// Jacket and trousers are open where somebody puts a head, a hand, a leg or a
/// waist through, and nowhere else.
fn cloth_has_no_holes(body: Body) {
    let ski = SkiShape::preset(SkiPreset::AllMountain);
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
            assert_eq!(
                rings.len(),
                openings,
                "{body:?} {style} {detail:?}: {rings:?}"
            );
        }
    }
}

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
    look.part_mut(Part::Skis).style = 3;
    let shape = |l: &Look| Shape::new(l, SkiPreset::AllMountain);
    assert_eq!(shape(&Look::default()), shape(&look));
    assert_ne!(shape(&with(Part::Gloves, 1)), shape(&look));
    assert_eq!(mesh, made(&look, Detail::Far));
    let after = table(&look, SkiPreset::AllMountain);
    assert_ne!(bytemuck::bytes_of(&before), bytemuck::bytes_of(&after));
}

fn a_closet_gives_what_would_be_made() {
    let mut closet = Closet::default();
    let looks = [
        Look::default(),
        bare(Look::default()),
        with(Part::Pack, 0),
        Look::default(),
    ];
    for look in looks {
        let kept = build(&look, SkiPreset::Powder, Detail::Middle, &mut closet);
        let new = build(
            &look,
            SkiPreset::Powder,
            Detail::Middle,
            &mut Closet::default(),
        );
        assert_eq!(kept, new);
    }
}

#[test]
fn the_front_of_a_knee_keeps_rows_through_the_bend() {
    let look = Look::default();
    let scale = Form::of(look.body, look.features(), look.sculpt).scale;
    for detail in [Detail::Near, Detail::Close] {
        let mesh = Closet::default().parts(&look, detail, &[Part::Trousers]);
        let knee = Cloth::new(&mesh, &[Slot::Trousers]);
        // The thigh hands the cloth to the shin over 15 cm. A face
        // spanning half of that arc draws a straight chord across it.
        let mut spans = Vec::new();
        for f in &knee.0 {
            let y = 0.14 + (f.middle.y - 0.14) / scale;
            if f.middle.z > 0.025 && (0.525..0.655).contains(&y) {
                spans.push((f.e.y.max(f.f.y).max(0.) - f.e.y.min(f.f.y).min(0.)) / scale);
            }
        }
        assert!(!spans.is_empty());
        spans.sort_by(f32::total_cmp);
        let p95 = spans[spans.len() * 95 / 100];
        assert!(p95 < 0.065, "{detail:?} knee triangles span {p95} m");
    }
}

/// Corners in one place, one for each side of a seam, move as one. Otherwise the
/// cloth tears open there.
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

/// The same faces are probed from many points. Keep the two edges
/// of each triangle and the indices needed to move it with the skier.
struct Face {
    corners: [u32; 3],
    a: Vec3,
    e: Vec3,
    f: Vec3,
    middle: Vec3,
}

struct Cloth(Vec<Face>);

impl Cloth {
    fn new(mesh: &SkinMesh, slots: &[Slot]) -> Self {
        let faces = mesh.indices.as_chunks::<3>().0.iter();
        Self(
            faces
                .filter(|t| {
                    slots
                        .iter()
                        .any(|&s| s as u8 == mesh.vertices[t[0] as usize].slot[0])
                })
                .map(|&corners| {
                    let [a, b, c] =
                        corners.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
                    Face {
                        corners,
                        a,
                        e: b - a,
                        f: c - a,
                        middle: (a + b + c) / 3.,
                    }
                })
                .collect(),
        )
    }

    /// Distance along the ray, side of the cloth and shares of the three corners.
    fn hits(
        &self,
        p: Vec3,
        way: Vec3,
        reach: f32,
    ) -> impl Iterator<Item = (f32, bool, [u32; 3], Vec3)> + '_ {
        self.0.iter().filter_map(move |face| {
            if face.middle.distance_squared(p) > reach * reach {
                return None;
            }
            let h = way.cross(face.f);
            let det = face.e.dot(h);
            if det.abs() <= 1e-12 {
                return None;
            }
            let s = p - face.a;
            let u = s.dot(h) / det;
            if !(0. ..=1.).contains(&u) {
                return None;
            }
            let q = s.cross(face.e);
            let v = way.dot(q) / det;
            let t = face.f.dot(q) / det;
            (v >= 0. && u + v <= 1. && t > 0.).then_some((
                t,
                det > 0.,
                face.corners,
                Vec3::new(1. - u - v, u, v),
            ))
        })
    }

    fn farthest(&self, p: Vec3, way: Vec3) -> f32 {
        self.hits(p, way, f32::INFINITY)
            .map(|h| h.0)
            .fold(0., f32::max)
    }
}

/// Nobody looks into the skier between neck and collar: there is something to see,
/// and its front.
fn there_is_no_gap_round_the_neck(name: &str, body: Body, mesh: &SkinMesh) {
    let form = Form::new(body);
    let skin = Cloth::new(mesh, &[Slot::Skin, Slot::Face]);
    let all = Cloth::new(
        mesh,
        &[
            Slot::Skin,
            Slot::Face,
            Slot::Lining,
            Slot::Jacket,
            Slot::Hood,
        ],
    );
    let middle = form.sized(Vec3::new(0., 1.588, -0.012));
    // Beside the neck, down and away from it.
    for k in 0..24 {
        let (s, c) = (k as f32 / 24. * std::f32::consts::TAU).sin_cos();
        let out = Vec3::new(s, 0., c);
        let neck = skin.farthest(middle, out);
        for steep in [45_f32, 65., 85.] {
            let (down, along) = steep.to_radians().sin_cos();
            let way = out * along - Vec3::Y * down;
            // Backs are not drawn.
            let mut seen = all.hits(middle + out * (neck + 0.001), way, f32::INFINITY);
            assert!(
                seen.any(|h| h.1 && h.0 < 0.2),
                "{name} {body:?} at {k}, {steep}"
            );
        }
    }
}

/// The lining of a collar and the foot of the shirt lie under the jacket. No hood
/// covers the back when it is on the head.
fn nothing_comes_out_under_a_collar(body: Body, closet: &mut Closet) {
    let form = Form::new(body);
    let (low, high) = (form.up(1.40), form.up(1.56));
    for (jacket, (detail, cover)) in
        (0..6).flat_map(|j| [(j, (Detail::Close, 2)), (j, (Detail::Middle, 0))])
    {
        let mut look = with(Part::Jacket, jacket);
        look.part_mut(Part::Face).style = cover;
        look.part_mut(Part::Pack).style = 0;
        look.body = body;
        let mesh = closet.parts(&look, detail, &[Part::Jacket, Part::Face]);
        let coat = Cloth::new(&mesh, &[Slot::Jacket]);
        for face in Cloth::new(&mesh, &[Slot::Lining]).0 {
            let corners = [Vec3::ZERO, face.e, face.f].map(|e| face.a + e);
            for p in corners.into_iter().chain([face.middle]) {
                if !(low..high).contains(&p.y) || p.x.abs() > 0.11 {
                    continue;
                }
                // From well inside, level and away from the neck.
                let out = (p + Vec3::Z * 0.02).with_y(0.).normalize();
                let hits = coat.hits(p - out * 0.06, out, 0.4).map(|h| h.0 - 0.06);
                let over = hits.max_by(f32::total_cmp).unwrap_or(0.);
                assert!(
                    over > -0.0003,
                    "jacket {jacket} {detail:?} {body:?}: {over} m at {p}"
                );
            }
        }
    }
}

// A single triangle spanning the front of the chin leaves a sharp point in
// profile, even if the normals look smooth from straight ahead.
#[test]
fn the_close_face_keeps_the_curve_of_the_chin() {
    let mut closet = Closet::default();
    let mut look = bare(Look::default());
    look.body = Body::default();
    let form = Form::new(look.body);
    let low = form.sized_head(Vec3::new(0., 1.590, 0.065));
    let high = form.sized_head(Vec3::new(0.032, 1.640, 0.));
    for face in 0..crate::character::look::FACES.len() {
        look.set_features(face);
        let mesh = closet.parts(&look, Detail::Close, &[Part::Face]);
        let mut longest = 0_f32;
        for tri in mesh.indices.as_chunks::<3>().0 {
            if mesh.vertices[tri[0] as usize].slot[0] != Slot::Skin as u8 {
                continue;
            }
            let [a, b, c] = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
            let p = (a + b + c) / 3.;
            if (low.y..high.y).contains(&p.y) && p.x.abs() < high.x && p.z > low.z {
                longest = longest
                    .max(a.distance(b))
                    .max(b.distance(c))
                    .max(c.distance(a));
            }
        }
        assert!(longest > 0. && longest < 0.025, "face {face}: {longest}");
    }
}

// A sharp fold at the top of a buff can turn the cheek away from the
// camera, leaving the dark lining visible through the skin.
#[test]
fn cheeks_face_out_over_the_edge_of_a_buff() {
    use crate::character::look::FACES;

    let mut closet = Closet::default();
    let mut look = with(Part::Face, 2);
    look.body = Body {
        build: 8,
        ..Body::default()
    };
    look.part_mut(Part::Headwear).style = 2;
    look.part_mut(Part::Eyewear).style = 3;
    let form = Form::new(look.body);
    let low = form.sized_head(Vec3::new(0.024, 1.706, 0.045));
    let high = form.sized_head(Vec3::new(0.064, 1.714, 0.));
    for face in 0..FACES.len() {
        look.set_features(face);
        for detail in [Detail::Close, Detail::Near] {
            let mesh = closet.parts(&look, detail, &[Part::Face]);
            let mut seen = [false; 2];
            for tri in mesh.indices.as_chunks::<3>().0 {
                let corners = tri.map(|i| &mesh.vertices[i as usize]);
                if corners[0].slot[0] != Slot::Skin as u8 {
                    continue;
                }
                let [a, b, c] = corners.map(|v| Vec3::from_array(v.position));
                let p = (a + b + c) / 3.;
                if !(low.y..high.y).contains(&p.y)
                    || !(low.x..high.x).contains(&p.x.abs())
                    || p.z < low.z
                {
                    continue;
                }
                seen[usize::from(p.x > 0.)] = true;
                let n: Vec3 = corners
                    .into_iter()
                    .map(|v| {
                        let [x, y, z, _] = v.normal;
                        Vec3::new(x.into(), y.into(), z.into())
                    })
                    .sum();
                let along = (b - a).cross(c - a).normalize().dot(n.normalize());
                assert!(along > 0.20, "face {face} {detail:?} at {p:?}: {along}");
            }
            assert_eq!(seen, [true; 2]);
        }
    }
}

/// Nothing of the head comes through a hat, a buff or hair.
fn covers_lie_over_the_head(body: Body, closet: &mut Closet) {
    let mut covered = |look: &Look, detail, slots: &[Slot]| {
        let parts = [Part::Hair, Part::Headwear, Part::Face, Part::Eyewear];
        let mesh = closet.parts(look, detail, &parts);
        let cover = Cloth::new(&mesh, slots);
        (mesh, cover)
    };
    let slots = [Slot::Head, Slot::Face];
    let mut bad = vec![];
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
        let (mesh, layer) = covered(&look, Detail::Near, &slots);
        let middle = form.sized_head(Vec3::new(0., 1.735, 0.));
        for v in mesh
            .vertices
            .iter()
            .filter(|v| v.slot[0] == Slot::Skin as u8)
        {
            let p = Vec3::from_array(v.position);
            let cover = layer.farthest(middle, (p - middle).normalize());
            let through = p.distance(middle) - cover;
            // Ears lie over the edge of a buff.
            if cover > 0. && through > 0.009 {
                bad.push(format!("{body:?} {styles:?}: {through} at {p}"));
            }
        }
    }
    for hair in [0, 1, 4] {
        let look = bare(with(Part::Hair, hair));
        for detail in [Detail::Close, Detail::Near] {
            let (mesh, layer) = covered(&Look { body, ..look }, detail, &[Slot::Hair]);
            let middle = Form::new(body).sized_head(Vec3::new(0., 1.735, 0.));
            for v in (mesh.vertices.iter()).filter(|v| v.slot[0] == Slot::Skin as u8) {
                let p = Vec3::from_array(v.position);
                let way = (p - middle).normalize();
                // Well behind the hairline.
                if way.y > 0.75 || way.y > 0.4 && way.z < 0.1 {
                    let over = layer.farthest(middle, way);
                    if over < p.distance(middle) {
                        bad.push(format!("hair {hair} {detail:?} {body:?}: {over} at {p}"));
                    }
                }
            }
        }
    }
    // The strap of goggles is whole and goes over the ears, and over whatever hair there is
    // but for a lock here and there.
    for hair in 0..styles(Part::Hair).len() {
        let mut look = bare(with(Part::Hair, hair));
        (look.part_mut(Part::Eyewear).style, look.body) = (0, body);
        let (mesh, strap) = covered(&look, Detail::Near, &[Slot::Strap]);
        let middle = form.sized_head(Vec3::new(0., 1.735, 0.));
        let through = mesh.vertices.iter().filter(|v| {
            let p = Vec3::from_array(v.position);
            let over = [0., 0.008, -0.008]
                .map(|up| strap.farthest(middle, (p + Vec3::Y * up - middle).normalize()));
            let over = p.distance(middle) - over.into_iter().fold(f32::MAX, f32::min);
            [Slot::Skin as u8, Slot::Hair as u8].contains(&v.slot[0])
                && p.x.abs() > 0.05
                && (0.0015..0.04).contains(&over)
        });
        let through = through.count();
        if through > 30 {
            bad.push(format!("strap over hair {hair}, {body:?}: {through}"));
        }
    }
    assert!(bad.is_empty(), "{} places: {bad:#?}", bad.len());
}

fn trousers_stay_inside_the_coat(body: Body, mesh: &SkinMesh) {
    let form = Form::new(body);
    let jacket = Cloth::new(mesh, &[Slot::Jacket]);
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
            let coat = jacket.farthest(middle, way);
            assert!(coat > p.distance(middle), "{body:?} {p}");
        }
    }
}

#[derive(Default)]
struct Poses {
    skiing: Vec<SkinPose>,
    flying: Vec<SkinPose>,
    falling: Vec<SkinPose>,
}

/// Two turns, two tucks, two stages of a stop, two in flight and two of a fall.
fn ten_poses() -> Vec<(Body, Poses)> {
    // The simulation is the same for every size. Each animator follows the
    // whole run, including the frames between the poses we keep.
    let mut all: Vec<_> = bodies()
        .chain([Look::default().body])
        .map(|body| (body, Poses::default()))
        .collect();
    let hill = TestHill::default();
    let links = Plan::Links {
        stick: 1.,
        across: 0.9,
    };
    for (plan, speed, seed, fall) in [
        (links, 12., 42, false),
        (Plan::Schuss, 14., 42, false),
        (Plan::Stop, 12., 42, false),
        (Plan::Random, 17., 43, true),
    ] {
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
        let mut skiers: Vec<_> = all
            .iter()
            .map(|&(body, _)| {
                let mut anim = Animator::new(&CharacterTuning::default());
                anim.fit(body);
                anim
            })
            .collect();
        let view = AnimView {
            dt: 0.016,
            look_ahead: None,
            ground: &|x, z| hill.height(x, z),
        };
        let mut fallen = 0;
        for i in 1..=if fall { 600 } else { 180 } {
            for _ in 0..16 {
                let input = pilot.drive(&sim, &hill);
                sim.step(&hill, &input);
            }
            let crashed = sim.snapshot().mode == SkierMode::Crashed;
            assert!(fall || !crashed);
            fallen += usize::from(crashed);
            for (anim, (_, poses)) in skiers.iter_mut().zip(&mut all) {
                let pose = anim.update(sim.snapshot(), &view);
                if crashed && matches!(fallen, 25 | 75) {
                    poses.falling.push(pose);
                } else if !fall && matches!(i, 60 | 180) {
                    poses.skiing.push(pose);
                }
            }
            if fallen == 75 {
                break;
            }
        }
    }
    for (body, poses) in &mut all {
        let air = flight_tests::poses(*body);
        poses.flying = vec![air[air.len() / 3].clone(), air[air.len() * 3 / 4].clone()];
        assert_eq!((poses.skiing.len(), poses.falling.len()), (6, 2));
    }
    all
}

/// Flex each ankle to the limits of the boot.
fn boot_flex(body: Body) {
    use firn_sim::math::{Pcg32, Pose};
    use glam::DQuat;
    let mut poses = Vec::new();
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
        poses.push(pose);
    }
    let mesh = Closet::default().parts(
        &Look {
            body,
            ..Look::default()
        },
        Detail::Near,
        &[Part::Boots, Part::Trousers],
    );
    let under = corners(&mesh, &[Slot::BootShell, Slot::BootCuff, Slot::Buckle]);
    let [(depth, share)] = holes(&mesh, &under, &[Slot::Trousers], [&poses]);
    assert!(
        depth >= -0.02 && share <= 0.002,
        "{body:?} boots {depth}, {share}"
    );
}

/// Something under the cloth: its place, the way out, its bones and weights.
type Under = (Vec3, Vec3, [u8; 4], [u8; 4]);

/// What of `inner` lies under `outer` on the standing skier has to stay under
/// it whatever the skier does. The depth of the worst hole and the share of all
/// places and poses with a hole deeper than 4 mm.
fn holes<const N: usize>(
    mesh: &SkinMesh,
    inner: &[Under],
    outer: &[Slot],
    groups: [&[SkinPose]; N],
) -> [(f32, f32); N] {
    let at = |i: u32| &mesh.vertices[i as usize];
    let place = |i: u32| Vec3::from_array(at(i).position);
    let cloth = Cloth::new(mesh, outer);
    // A point stays under the same triangle in all ten poses.
    let pairs: Vec<_> = inner
        .iter()
        .filter_map(|&point| {
            let (_, _, t, share) = cloth
                .hits(point.0, point.1, 0.09)
                .filter(|h| !h.1 && h.0 > 0.002)
                .min_by(|a, b| a.0.total_cmp(&b.0))?;
            Some((point, t, share))
        })
        .collect();
    assert!(pairs.len() > 12, "cloth over {} places", pairs.len());
    groups.map(|poses| {
        let (mut bad, mut worst) = (0, 0_f32);
        for pose in poses {
            let rig = Rig::new(pose);
            for &((p, out, joints, weights), t, share) in &pairs {
                let (skin, out) = rig.moved(joints, weights, p, out);
                let [a, b, c] =
                    t.map(|i| rig.moved(at(i).joints, at(i).weights, place(i), Vec3::Y).0);
                let gap = (a * share.x + b * share.y + c * share.z - skin).dot(out);
                bad += usize::from(gap < -0.004);
                worst = worst.min(gap);
            }
        }
        (worst, bad as f32 / (poses.len() * pairs.len()) as f32)
    })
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
    for (body, poses) in ten_poses() {
        hands_hold_the_poles(body, &poses.skiing);
        let mut closet = Closet::default();
        slim_trousers_go_over_the_boots(body, &poses.skiing, &mut closet);
        the_pack_stays_on_the_back(body, &poses.skiing, &mut closet);
        let mut checked = Vec::new();
        for (name, look) in cuts().chain([("bare".to_owned(), bare(with(Part::Pack, 0)))]) {
            let mesh = closet.parts(
                &Look { body, ..look },
                Detail::Near,
                &[Part::Face, Part::Jacket, Part::Trousers, Part::Boots],
            );
            if checked.contains(&mesh) {
                continue;
            }
            let mut neck = corners(&mesh, &[Slot::Skin]);
            let collar = Form::new(body).up(1.55);
            neck.retain(|(p, ..)| p.y < collar);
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
                    [[0.02, 0.002]; 2],
                ),
                ("neck", neck, &coat, [[0.004, 0.0005], [0.03, 0.02]]),
            ] {
                if under.is_empty() {
                    continue;
                }
                let results = holes(
                    &mesh,
                    &under,
                    over,
                    [&poses.skiing, &poses.flying, &poses.falling],
                );
                let limits = [
                    ("skiing", most[0]),
                    ("flying", most[0]),
                    ("falling", most[1]),
                ];
                for ((kind, [deep, many]), (worst, share)) in limits.into_iter().zip(results) {
                    let line =
                        format!("{name}, {what}, {kind}: {worst} m, share {share}, {body:?}");
                    if worst < -deep || share > many {
                        bad.push(line);
                    }
                }
            }
            checked.push(mesh);
        }
    }
    assert!(bad.is_empty(), "{} layers: {bad:#?}", bad.len());
}

/// The shaft of a boot is as wide on a small skier as on a big one, and slim trousers
/// have to go over it.
fn slim_trousers_go_over_the_boots(body: Body, poses: &[SkinPose], closet: &mut Closet) {
    let look = with(Part::Trousers, 2);
    let mesh = closet.parts(
        &Look { body, ..look },
        Detail::Near,
        &[Part::Trousers, Part::Boots],
    );
    let shafts = corners(&mesh, &[Slot::BootShell, Slot::BootCuff, Slot::Buckle]);
    let [(worst, share)] = holes(&mesh, &shafts, &[Slot::Trousers], [poses]);
    assert!(worst > -0.006, "{body:?} {worst} m, share {share}");
}

/// A bent back does not leave the foot of the pack in the air.
fn the_pack_stays_on_the_back(body: Body, poses: &[SkinPose], closet: &mut Closet) {
    let look = with(Part::Pack, 1);
    let mesh = closet.parts(
        &Look { body, ..look },
        Detail::Near,
        &[Part::Jacket, Part::Pack],
    );
    let form = Form::new(body);
    let mut inside = corners(&mesh, &[Slot::Pack]);
    // The side that lies on the back, near its foot.
    let foot = form.up(1.06)..form.up(1.20);
    inside.retain(|(p, ..)| p.x.abs() < 0.08 && p.z > -0.165 && foot.contains(&p.y));
    assert!(!inside.is_empty());
    let coat = corners(&mesh, &[Slot::Jacket]);
    let mut worst = 0_f32;
    for pose in poses {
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
    assert!(
        worst < 0.025,
        "{body:?} the foot goes {worst} m from the back"
    );
}

#[test]
fn the_puffer_zip_has_two_edges_and_runs_the_length_of_the_coat() {
    let jacket = with(Part::Jacket, 1);
    let mesh = made(&jacket, Detail::Close);
    let mut run = [0_f32; 2];
    for v in mesh
        .vertices
        .iter()
        .filter(|v| v.slot[0] == Slot::Zip as u8)
    {
        let [across, along] = v.cloth;
        let seam = f32::from(v.edge[2]) / 32767. * crate::mesh::EDGE_RANGE;
        assert!((across - seam).abs() < 1e-5);
        assert!((0.004..0.012).contains(&across.abs()));
        let half = usize::from(across > 0.);
        run[half] = run[half].max(along);
    }
    assert!(run[0] > 0.5 && run[0] == run[1], "zip lengths {run:?}");
}

#[test]
fn cuffs_and_paint() {
    colours_and_patterns_need_no_new_pieces();
    a_closet_gives_what_would_be_made();
    seams_hold();
    for body in bodies() {
        boot_flex(body);
    }
    cuffs_and_sleeves_keep_their_order();
}

/// Check the skis and both shells of the boots. Every edge,
/// including the ones across the tips, belongs to two triangles.
fn closed_skis_and_shells(mesh: &SkinMesh) {
    let slots = [
        Slot::SkiTop,
        Slot::SkiSide,
        Slot::SkiBase,
        Slot::Steel,
        Slot::BootShell,
        Slot::BootCuff,
    ];
    let mut edges = std::collections::HashMap::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let v = t.map(|i| mesh.vertices[i as usize]);
        if slots.iter().any(|&slot| slot as u8 == v[0].slot[0]) {
            let [a, b, c] = v.map(|v| v.position.map(f32::to_bits));
            for (p, q) in [(a, b), (b, c), (c, a)] {
                *edges.entry((p.min(q), p.max(q))).or_insert(0) += 1;
            }
        }
    }
    assert!(!edges.is_empty());
    assert!(edges.values().all(|&count| count == 2));
}

/// The sharp rise of a short carver used to pull the middle of its top
/// sheet through a groomer, leaving the tip and tail floating separately.
fn groomed_glide_keeps_both_ends_of_the_ski_connected(closet: &mut Closet) {
    let hill = TestHill::default();
    let look = Look::default();
    let view = AnimView {
        dt: 1. / 60.,
        look_ahead: None,
        ground: &|x, z| hill.height(x, z),
    };
    for preset in SkiPreset::ALL {
        let top = [Detail::Near, Detail::Close].map(|detail| {
            let mesh = build(&look, preset, detail, closet);
            closed_skis_and_shells(&mesh);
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
        assert!(
            least.0 > 0.,
            "{preset:?} top below groomer (height, z, frame) {least:?}"
        );
    }
}

fn hands_hold_the_poles(body: Body, poses: &[SkinPose]) {
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
    for pose in poses {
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
fn cuffs_and_sleeves_keep_their_order() {
    let mut bad = vec![];
    let mut closet = Closet::default();
    let bodies = bodies().chain([Look::default().body]);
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
            let mesh = closet.parts(&look, detail, &[Part::Gloves, Part::Jacket]);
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
            let mut sleeves = Cloth::new(&mesh, &[Slot::Jacket]);
            sleeves
                .0
                .retain(|face| arms.iter().any(|a| a.0.distance(face.a) < 0.3));
            let under = cuffs
                .iter()
                .filter(|(p, out)| sleeves.hits(*p, *out, f32::INFINITY).any(|h| h.0 < 0.04));
            let (all, under) = (cuffs.len(), under.count());
            assert!(all > 20, "{all} places on cuffs");
            let line = format!("body {i} {detail:?} {style}: {under} of {all} under the sleeve");
            // Beyond 42 m the faces of a sleeve are as long as half a cuff.
            let most = if detail == Detail::Far { all / 2 } else { 0 };
            if style == 1 && under * 10 < all * 9 || style != 1 && under > most {
                bad.push(line);
            }
        }
    }
    assert!(bad.is_empty(), "{} cuffs: {bad:#?}", bad.len());
}

#[test]
fn the_scuff_guard_runs_all_the_way_round_the_leg() {
    let mut closet = Closet::default();
    let mut look = crate::character::look::presets()[7].look;
    for style in [0, 1, 3] {
        look.part_mut(Part::Trousers).style = style;
        for detail in Detail::ALL {
            let mesh = closet.parts(&look, detail, &[Part::Trousers]);
            // One centimetre below the lowest top edge, even the longest
            // triangle must still have the second colour. Check both legs.
            let mut seen = [false; 2];
            for face in mesh.indices.as_chunks::<3>().0 {
                let v = face.map(|i| &mesh.vertices[i as usize]);
                for (a, b) in [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])] {
                    let (y, z) = (a.cloth[1], b.cloth[1]);
                    if y <= 0.245 && z > 0.245 {
                        let t = (0.245 - y) / (z - y);
                        let colour = (1. - t) * f32::from(a.edge[0]) + t * f32::from(b.edge[0]);
                        assert!(colour > 0., "{style} {detail:?} at {:?}", a.position);
                        seen[usize::from(a.position[0] < 0.)] = true;
                    }
                }
            }
            assert_eq!(seen, [true; 2]);
        }
    }
}

/// Measure the skinned ends relative to the hat. A gust blowing the whole
/// skier sideways cannot count as wind in the hair.
#[test]
fn locs_follow_the_crosswind_then_settle_under_the_hat() {
    let mut look = crate::character::look::presets()[3].look;
    look.part_mut(Part::Hair).style = 7;
    let mesh = Closet::default().parts(&look, Detail::Near, &[Part::Hair]);
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.requested = look;
    anim.fit(look.body);
    let head = Bone::Head.idx();
    let y = anim.skeleton().bind[head].p.y as f32;
    let hill = TestHill::default();
    let spawn = Spawn {
        x: Lane::Groomed.centre(),
        z: 45.,
        heading: DVec3::Z,
        speed: 0.,
    };
    let mut s = Sim::new(&hill, spawn, Default::default())
        .snapshot()
        .clone();
    s.events.clear();
    let tips = |pose: &SkinPose| {
        let rig = Rig::new(pose);
        let local = pose.bones[head].inverse();
        let mut sum = Vec3::ZERO;
        let mut n = 0;
        for v in &mesh.vertices {
            let p = Vec3::from(v.position);
            let shown = rig.moved(v.joints, v.weights, p, Vec3::Y).0;
            let delta = local.transform_point3(shown) - p;
            if p.y > y + 0.08 {
                assert!(delta.length() < 0.001, "root moved by {delta:?}");
            }
            if p.y < y - 0.018 {
                sum += delta;
                n += 1;
            }
        }
        assert!(n > 0);
        sum / n as f32
    };
    // They hang straight down from a head that tilts.
    let mut last = tips(&anim.on_hill(&s, &hill, 0.016));
    let mut deflection = |wind: DVec3| {
        anim.air.mean = wind;
        for _ in 0..72 {
            s.tick += 16;
            s.time += 0.016;
            let current = tips(&anim.on_hill(&s, &hill, 0.016));
            assert!(
                current.distance(last) < 0.03,
                "tips jumped from {last:?} to {current:?}"
            );
            last = current;
        }
        last
    };
    let calm = deflection(DVec3::ZERO);
    let left = deflection(DVec3::X * 12.);
    let right = deflection(DVec3::NEG_X * 12.);
    let fast = deflection(DVec3::NEG_Z * 31.);
    let still = deflection(DVec3::ZERO);
    println!("calm {calm:?}, left {left:?}, right {right:?}, fast {fast:?}, still {still:?}");
    let [left, right] = [left - calm, right - calm];
    assert!(left.x > 0.015 && right.x < -0.015, "{left:?} {right:?}");
    let fast = fast - calm;
    assert!(fast.z < -0.05 && fast.y > 0.01, "{fast:?}");
    assert!(
        calm.length() < 0.04 && still.distance(calm) < 0.006,
        "{calm:?} {still:?}"
    );
}

#[test]
fn putting_the_poles_away_keeps_both_gloves_and_reaches_the_code() {
    let styles = Part::Poles.styles();
    let mut closet = Closet::default();
    let find = |name: &str| {
        with(
            Part::Poles,
            styles
                .iter()
                .position(|s| s.name == name)
                .expect("pole style"),
        )
    };
    let none = find("None");
    let park = find("Park");
    assert_eq!(Look::from_code(&none.code()).unwrap(), none);
    let mut animator = Animator::new(&Default::default());
    let hill = TestHill::default();
    let sample = Sim::new(&hill, Spawn::default(), Default::default());
    for detail in [Detail::Close, Detail::Near, Detail::Middle, Detail::Far] {
        let mut length = 0.;
        for look in [find("Freeride"), none, park, find("Freeride")] {
            animator.requested = look;
            animator.on_hill(sample.snapshot(), &hill, 1. / 60.);
            let mesh = build(&look, SkiPreset::AllMountain, detail, &mut closet);
            let has = |slot: Slot| mesh.vertices.iter().any(|v| v.slot[0] == slot as u8);
            for side in [-1., 1.] {
                let glove = |v: &&crate::mesh::SkinVertex| v.slot[0] == Slot::Gloves as u8;
                let mut gloves = mesh.vertices.iter().filter(glove);
                assert!(
                    gloves.any(|v| v.position[0] * side > 0.1),
                    "{detail:?}, {side}"
                );
            }
            assert_eq!(has(Slot::PoleShaft), look != none);
            assert_eq!(has(Slot::PoleGrip), look != none);
            // From every distance: a pole without one is missed on the snow.
            assert_eq!(has(Slot::Basket), look != none, "{detail:?}");
            if look == none {
                continue;
            }
            let skel = animator.skeleton();
            let long = skel.bind[Bone::PoleL.idx()].p.y
                - f64::from(
                    mesh.vertices
                        .iter()
                        .filter(|v| v.slot[0] == Slot::PoleShaft as u8)
                        .map(|v| v.position[1])
                        .fold(f32::INFINITY, f32::min),
                );
            assert!((long - skel.pole_len).abs() < 0.004);
            if look == park {
                assert!(long + 0.12 < length);
            } else {
                length = long;
            }
        }
    }
}

/// Both thighs lifted and one spread, as on a rail: the fork has to stay back with the
/// cloth above it, and not poke out between the legs.
#[test]
fn the_crotch_does_not_poke_out_of_a_deep_squat() {
    let mut closet = Closet::default();
    for style in 0..styles(Part::Trousers).len() {
        for body in bodies() {
            let mut look = with(Part::Trousers, style);
            look.body = body;
            let skeleton = Skeleton::fitted([-0.8, 0.9], look.body);
            let mut pose = SkinPose {
                bones: vec![Mat4::IDENTITY; BONE_COUNT],
                ..Default::default()
            };
            for (thigh, bones, spread) in [
                (
                    Bone::ThighL,
                    [Bone::ThighL, Bone::ShankL, Bone::BootL],
                    0.45,
                ),
                (
                    Bone::ThighR,
                    [Bone::ThighR, Bone::ShankR, Bone::BootR],
                    0.10,
                ),
            ] {
                let hip = skeleton.bind[thigh.idx()].p.as_vec3();
                let turn = Mat4::from_translation(hip)
                    * Mat4::from_rotation_y(spread)
                    * Mat4::from_rotation_x(-1.4)
                    * Mat4::from_translation(-hip);
                for bone in bones {
                    pose.bones[bone.idx()] = turn;
                }
            }
            let rig = Rig::new(&pose);
            let mesh = closet.parts(&look, Detail::Near, &[Part::Trousers]);
            // How far ahead the middle of the cloth is at a height of the 1.80 m skier.
            let ahead = |from: f32, to: f32| {
                (mesh.vertices.iter())
                    .filter(|v| v.slot[0] == Slot::Trousers as u8)
                    .filter(|v| v.position[0].abs() < 0.02 && (from..to).contains(&v.cloth[1]))
                    .map(|v| {
                        rig.moved(v.joints, v.weights, v.position.into(), Vec3::Y)
                            .0
                            .z
                    })
                    .fold(f32::NEG_INFINITY, f32::max)
            };
            let out = (ahead(0.78, 0.80) - ahead(0.82, 0.84)) / skeleton.scale as f32;
            assert!(out < 0.03, "trousers {style} on {body:?}: {out} m");
        }
    }
}

/// Cloth that spans the gap in places leaves a row of small holes between the thighs.
#[test]
fn no_cloth_goes_between_the_thighs_of_a_heavy_build() {
    let mut joined = vec![];
    let mut closet = Closet::default();
    for place in [68, 72, Body::ENDS[1]] {
        let mut look = Look::default();
        look.body.set_place(1, place);
        for (shape, style) in [-16, 0, 60, 75]
            .into_iter()
            .flat_map(|s| (0..4).map(move |t| (s, t)))
        {
            look.body.set_place(2, shape);
            look.part_mut(Part::Trousers).style = style;
            for detail in [Detail::Close, Detail::Near, Detail::Middle] {
                let mesh = build(&look, SkiPreset::AllMountain, detail, &mut closet);
                let across = (mesh.indices.as_chunks::<3>().0.iter())
                    .map(|t| t.map(|i| mesh.vertices[i as usize].position))
                    .filter(|t| t.iter().all(|p| (0.50..0.70).contains(&p[1])))
                    .filter(|t| t.iter().any(|p| p[0] > 0.) && t.iter().any(|p| p[0] < 0.))
                    .count();
                if across > 0 {
                    joined.push((place, shape, style, detail, across));
                }
            }
        }
    }
    assert!(joined.is_empty(), "build, shape, trousers: {joined:?}");
}
