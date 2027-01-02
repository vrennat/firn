//! Face edits travel through the same fitting, materials and closet as a preset.
use super::*;
use crate::character::look::{FACES, Sculpt};

fn edit(i: usize, step: u8) -> Sculpt {
    let mut edits = Sculpt::default();
    edits.0[i] = step;
    edits
}

#[test]
fn each_quarter_step_moves_the_face_between_the_original_landmarks() {
    for i in (0..14).filter(|&i| i != 12) {
        for face in 0..FACES.len() {
            let at = |level| {
                let mut sculpt = Sculpt::default();
                sculpt.set_level(i, level);
                traits::Traits::sculpted(face, 0.5, 0., sculpt)
            };
            let mut prior = at(1);
            for level in 2..=Sculpt::LAST {
                let next = at(level);
                assert_ne!(next, prior, "face {face} field {i} level {level}");
                prior = next;
            }
            for anchor in 1..=7 {
                assert_eq!(
                    at(1 + (anchor - 1) * 4),
                    traits::Traits::sculpted(face, 0.5, 0., edit(i, anchor)),
                );
            }
        }
    }
    let mut sculpt = Sculpt::default();
    for (level, extension) in [
        (1, -1.),
        (2, -0.75),
        (4, -0.25),
        (5, 0.),
        (21, 0.),
        (22, 0.25),
        (24, 0.75),
        (25, 1.),
    ] {
        sculpt.set_level(0, level);
        assert!((sculpt.extension(0) - extension).abs() < 1e-6);
    }
}

#[test]
fn the_last_step_can_change_the_silhouette_without_losing_fine_adjustments() {
    // Distances in mm from the midline, or depths in profile, on the
    // unscaled head. The first two clicks stay in the portrait range.
    for (i, p, axis, travel) in [
        (0, [53.5, -2., 3.], 0, 15.),
        (1, [0., -27., 98.5], 2, 18.),
        (2, [65., 58., 60.], 0, 8.),
        (3, [32., 71., 87.], 0, 10.),
        (8, [24.9, 10.1, 89.4], 0, 10.),
        (9, [0., 12.2, 104.9], 2, 3.),
    ] {
        for face in 0..FACES.len() {
            let at = |step| {
                Form::of(Body::default(), face, edit(i, step))
                    .face
                    .moved(p.into())[axis]
            };
            for dir in [-1_i8, 1] {
                let [first, second, end] =
                    [1, 2, 3].map(|n| (at((4 + n * dir) as u8) - at(0)) * f32::from(dir));
                assert!(first > 0. && (second - 2. * first).abs() < 0.0001);
                assert!(
                    second < travel / 2. && end >= travel,
                    "face {face} feature {i} direction {dir}: {first} {second} {end}"
                );
            }
        }
    }
}

#[test]
fn inherited_landmarks_and_the_fit_of_the_neck_are_preserved() {
    for body in bodies() {
        let base = Form::new(body);
        for face in 0..FACES.len() {
            let original = traits::Traits::new(face, base.woman, base.girth);
            let mut edits = Sculpt::default();
            assert_eq!(Form::of(body, face, edits).face, original);
            edits.0[..10].fill(4);
            assert_eq!(Form::of(body, face, edits).face, original);
            for step in 1..Sculpt::STEPS {
                edits.0[13] = step;
                let form = Form::of(body, face, edits);
                let mut balanced =
                    traits::Traits::new(face, 0.5 + edits.offset(13) * 0.5, base.girth);
                balanced.neck = original.neck;
                assert_eq!(form.face, balanced);
                assert_eq!(form.woman, base.woman);
                assert_eq!(form.shoulder, base.shoulder);
            }
        }
    }
}

#[test]
fn the_jaw_can_change_without_widening_the_mouth() {
    let jaw = Vec3::new(53.5, -2., 3.);
    let lip = Vec3::new(24.9, 10.1, 89.4);
    for face in 0..FACES.len() {
        let mut edits = Sculpt::default();
        let mut last = 0.;
        let inherited = Form::of(Body::default(), face, edits).face;
        for step in 1..Sculpt::STEPS {
            edits.0[0] = step;
            let t = Form::of(Body::default(), face, edits).face;
            assert_eq!(t.moved(lip), inherited.moved(lip));
            let width = t.moved(jaw).x;
            assert!(width > last, "face {face} step {step}");
            last = width;
        }
        edits.0[8] = 7;
        let wide = Form::of(Body::default(), face, edits).face;
        assert!(wide.moved(lip).x > inherited.moved(lip).x + 2.);
        assert_eq!(wide.moved(jaw).x, last);
    }
}

#[test]
fn each_landmark_reaches_the_worker_and_a_reused_closet() {
    let mut closet = Closet::default();
    let fit = |look: &Look| Shape::new(look, SkiPreset::AllMountain);
    let original = bare(Look::default());
    let face = |closet: &mut Closet, look: &Look| closet.parts(look, Detail::Close, &[Part::Face]);
    let plain = face(&mut closet, &original);
    for i in [0, 1, 2, 3, 4, 6, 7, 8, 9, 13] {
        let [low, high] = [1, 7].map(|step| {
            let mut look = original;
            look.sculpt.0[i] = step;
            let shape = fit(&look);
            assert_ne!(shape, fit(&original));
            let sent = Look::from_code(&shape.look().code()).unwrap();
            assert_eq!(fit(&sent), shape);
            let mesh = face(&mut closet, &look);
            assert!(
                mesh == face(&mut Closet::default(), &sent),
                "feature {i} step {step}"
            );
            mesh
        });
        assert!(low != high, "unchanged feature {i}");
    }
    assert!(plain == face(&mut closet, &original));
}

#[test]
fn paint_changes_without_ordering_a_new_head() {
    let original = bare(Look::default());
    let skis = SkiPreset::AllMountain;
    for (i, slot) in [
        (5, Slot::Skin),
        (10, Slot::Skin),
        (11, Slot::Skin),
        (12, Slot::Eye),
    ] {
        let mut seen = Vec::new();
        for step in 1..Sculpt::STEPS {
            let mut look = original;
            look.sculpt.0[i] = step;
            assert_eq!(Shape::new(&look, skis), Shape::new(&original, skis));
            let paint = table(&look, skis);
            let mut expected = table(&original, skis);
            let changed = paint[slot as usize];
            expected[slot as usize] = changed;
            assert_eq!(paint, expected);
            assert!(!seen.contains(&changed), "feature {i} step {step}");
            seen.push(changed);
        }
    }
}

#[test]
fn freckle_rows_break_up_on_both_cheeks_and_across_the_bridge() {
    use glam::Mat2;

    // A step along either cell axis makes one turn around a unit circle.
    // In straight rows the phases all agree. Sample each grid in its own
    // coordinates so a rotation alone cannot pass for scatter.
    let coherence = |centre: f32, grid: Mat2, depth: f32| {
        let spacing = grid.inverse();
        let mut phase = [Vec2::ZERO; 2];
        let mut count = 0.;
        // Stay inside the same cheek or nose patch as each grid turns.
        for i in -5..=5 {
            for j in -5..=5 {
                let offset = spacing * Vec2::new(i as f32, j as f32);
                if offset.x.abs() > 0.0125 || offset.y.abs() > 0.0075 {
                    continue;
                }
                let p = Vec2::new(centre, 0.0475) + offset;
                assert_eq!(head::skin_uv(p, -0.09), p);
                let cell = grid * head::skin_uv(p, depth);
                for axis in 0..2 {
                    phase[axis] += Vec2::from_angle(std::f32::consts::TAU * cell[axis]);
                }
                count += 1.;
            }
        }
        phase.map(|sum| sum.length() / count)
    };

    // Keep the two bases in step with visage in the skin shader.
    let shader = include_str!("../../../skier.wgsl");
    assert!(shader.contains("uv * 278."));
    assert!(shader.contains("mat2x2f(1.08, .79, -.79, 1.08) * p"));
    assert!(shader.contains("freckle(q, full)"));
    let fine = Mat2::from_cols_array(&[1.08, 0.79, -0.79, 1.08]);
    for centre in [-0.039, 0., 0.039] {
        // The back keeps plain UVs. The old 330 cells/m grid must register
        // straight rows along both axes there.
        for score in coherence(centre, Mat2::IDENTITY * 330., -0.09) {
            assert!(score > 0.99, "missed regular rows at {centre}: {score}");
        }
        for grid in [Mat2::IDENTITY, fine] {
            for score in coherence(centre, grid * 278., 0.09) {
                assert!(score < 0.6, "centre {centre}, grid {grid:?}: {score}");
            }
        }
    }
    // Some other landmarks use the same coordinates for their paint.
    for p in [[0.0076, 0.035], [0.032, 0.071], [0.024, 0.010]] {
        assert_eq!(head::skin_uv(p.into(), 0.11), Vec2::from(p));
    }
}

#[test]
fn freckles_can_be_edited_with_a_beard_or_stubble() {
    for style in [1, 4] {
        let mut look = bare(Look::default());
        look.part_mut(Part::Face).style = style;
        look.set_features(0);
        look.body.shape = 0;
        let inherited = table(&look, SkiPreset::AllMountain);
        let mut seen = Vec::new();
        for step in 1..Sculpt::STEPS {
            look.sculpt.0[11] = step;
            let paint = table(&look, SkiPreset::AllMountain);
            let skin = paint[Slot::Skin as usize];
            if step == 1 {
                assert_eq!(skin, inherited[Slot::Skin as usize]);
            }
            assert_eq!(paint[Slot::Face as usize], inherited[Slot::Face as usize]);
            assert!(!seen.contains(&skin), "style {style} step {step}");
            seen.push(skin);
        }
    }
}

#[test]
fn the_lids_can_squint_or_open_wide_around_the_same_iris() {
    let mut closet = Closet::default();
    let mut look = bare(Look::default());
    for face in 0..FACES.len() {
        look.set_features(face);
        for detail in [Detail::Close, Detail::Near] {
            let [squint, rest, wide] = [1, 0, 7].map(|step| {
                look.sculpt = edit(4, step);
                let form = Form::of(look.body, face, look.sculpt);
                let mesh = closet.parts(&look, detail, &[Part::Face]);
                let eyes = Cloth::new(&mesh, &[Slot::Eye]);
                let skin = Cloth::new(&mesh, &[Slot::Skin]);
                let x = 32. + form.face.eyes[2];
                // Sample every half millimetre through the pupil.
                let exposed = |&dy: &i32| {
                    let p = form.sized_head(head::at(Vec3::new(x, 71. + dy as f32 * 0.5, 0.)));
                    eyes.farthest(p, Vec3::Z) > skin.farthest(p, Vec3::Z)
                };
                (-26..=26).filter(exposed).count() as f32 * 0.5
            });
            assert!(
                squint >= 2. && squint < 0.65 * rest && wide > 1.45 * rest,
                "face {face} {detail:?}: {squint} / {rest} / {wide} mm exposed"
            );
        }
    }
}

#[test]
fn both_irises_remain_visible_between_the_lids() {
    let mut closet = Closet::default();
    let mut look = bare(Look::default());
    for face in 0..FACES.len() {
        look.set_features(face);
        for (spacing, opening, balance) in [(1, 1, 1), (7, 1, 7), (1, 7, 7), (7, 7, 1)] {
            look.sculpt.0[3] = spacing;
            look.sculpt.0[4] = opening;
            look.sculpt.0[13] = balance;
            let form = Form::of(look.body, face, look.sculpt);
            for detail in [Detail::Close, Detail::Near] {
                let mesh = closet.parts(&look, detail, &[Part::Face]);
                let eyes = Cloth::new(&mesh, &[Slot::Eye]);
                let skin = Cloth::new(&mesh, &[Slot::Skin]);
                for side in body::SIDES {
                    let x = (32. + form.face.eyes[2]) * side;
                    for dx in [-2., 0., 2.] {
                        let p = form.sized_head(head::at(Vec3::new(x + dx, 71., 0.)));
                        let iris = eyes.farthest(p, Vec3::Z);
                        let lid = skin.farthest(p, Vec3::Z);
                        assert!(
                            iris > lid,
                            "face {face} {detail:?} {:?} at {p}: iris {iris}, lid {lid}",
                            look.sculpt
                        );
                    }
                }
            }
        }
    }
}

// The inner corner can be seen between the two lenses on a very narrow
// setting. An empty socket here shows the mountain through the skier.
#[test]
fn the_bridge_of_the_sunglasses_does_not_hide_an_empty_socket() {
    let mut closet = Closet::default();
    let mut look = bare(Look::default());
    look.set_features(0);
    look.part_mut(Part::Eyewear).style = 2;
    look.sculpt = Sculpt::of([7, 7, 7, 1, 7, 1, 7, 7, 7, 7, 7, 7, 7, 1]);
    for detail in [Detail::Close, Detail::Near] {
        let form = Form::of(look.body, look.features(), look.sculpt);
        let mesh = closet.parts(&look, detail, &[Part::Face, Part::Eyewear]);
        let eyes = Cloth::new(&mesh, &[Slot::Eye]);
        let rest = Cloth::new(&mesh, &[Slot::Skin, Slot::Lens, Slot::Frame]);
        for side in body::SIDES {
            let mut exposed = 0;
            for x in 4..=14 {
                for y in 66..=79 {
                    let p = form.sized_head(head::at(Vec3::new(side * x as f32, y as f32, 0.)));
                    let eye = eyes.farthest(p, Vec3::Z);
                    let layer = rest.farthest(p, Vec3::Z);
                    assert!(eye.max(layer) > 0., "open socket {detail:?} at {p}");
                    exposed += usize::from(eye > layer);
                }
            }
            assert!(exposed > 0, "missed the visible corner {detail:?} {side}");
        }
    }
}

#[test]
fn spreading_the_sockets_keeps_the_knit_above_the_nose() {
    let mut look = bare(Look::default());
    look.body = Body {
        height: 0,
        build: 0,
        shape: 0,
        fine: [0; 3],
    };
    look.set_features(0);
    look.part_mut(Part::Face).style = 3;
    look.sculpt = Sculpt::of([7, 1, 1, 7, 7, 1, 7, 7, 7, 1, 0, 0, 0, 1]);
    let form = Form::of(look.body, look.features(), look.sculpt);
    let mesh = Closet::default().parts(&look, Detail::Near, &[Part::Face]);
    let skin = Cloth::new(&mesh, &[Slot::Skin]);
    let knit = Cloth::new(&mesh, &[Slot::Face]);
    for side in body::SIDES {
        // The two edges of the knitted opening end on different triangles.
        let mut checks = 0;
        for y in 40..=50 {
            let p = form.sized_head(head::at(Vec3::new(side * 12., y as f32, 0.)));
            let face = skin.farthest(p, Vec3::Z);
            let cover = knit.farthest(p, Vec3::Z);
            if side > 0. && y == 50 {
                assert!(face > 0. && cover > 0., "missed the hem at {p}");
            }
            if face > 0. && cover > 0. {
                assert!(cover > face, "side {side} at {p}: {cover} vs {face}");
                checks += 1;
            }
        }
        assert!(checks >= 4, "missed the bridge on side {side}");
    }
}

// Pinch the sockets while widening the nose, and stretch them on a narrow face.
// The lenses and the covering must still stay in front of the skin.
#[test]
fn lenses_and_coverings_clear_edited_faces() {
    let mut closet = Closet::default();
    let high = [7, 7, 7, 1, 7, 1, 7, 7, 7, 7, 7, 7, 7, 1];
    let mixed = [1, 1, 1, 7, 7, 7, 1, 1, 1, 1, 1, 1, 1, 7];
    for (face, steps, later) in [
        (0, high, [0; 9]),
        (1, high, [0; 9]),
        (1, [7; 14], [0; 9]),
        (2, [1; 14], [0; 9]),
        (2, mixed, [0; 9]),
        (2, high, [0; 9]),
        (3, [1, 1, 1, 7, 1, 7, 1, 1, 1, 1, 1, 1, 1, 7], [0; 9]),
        (0, high, [31, 31, 0, 0, 0, 0, 0, 0, 0]),
        (1, high, [31, -31, 0, 0, 0, 0, 0, 0, 0]),
        (2, [4; 14], [-31, 31, 0, 0, 0, 0, 0, 0, 0]),
        (2, high, [31, 31, 0, 0, 0, 0, 0, 0, 0]),
        (3, mixed, [-31, -31, 0, 0, 0, 0, 0, 0, 0]),
        (0, high, [0, 0, 31, 31, 31, 0, 0, 0, 0]),
        (1, high, [31, 0, 31, -31, 31, 0, 0, 0, 0]),
        (2, mixed, [0, 0, -31, 31, -31, 0, 0, 0, 0]),
        (3, high, [0, 31, 31, 31, 31, 0, 0, 0, 0]),
        (3, mixed, [0, 0, -31, -31, 31, 0, 0, 0, 0]),
        (0, high, [0, 0, 0, 0, 0, 31, 31, 31, 31]),
        (1, mixed, [0, 0, 0, 0, 0, -31, -31, -31, -31]),
        (2, high, [31, 31, 31, 31, 31, 31, 31, 31, 31]),
        (3, mixed, [-31, 31, 31, 0, 31, 31, 31, -31, 31]),
    ] {
        let mut look = bare(Look::default());
        look.set_features(face);
        look.sculpt = Sculpt::of(steps);
        for (i, to) in later.into_iter().enumerate() {
            look.sculpt.set_place(Sculpt::FIRST_LATER + i, to);
        }
        let form = Form::of(look.body, face, look.sculpt);
        for detail in [Detail::Close, Detail::Near] {
            for (glasses, cover) in [(0, 0), (1, 0), (2, 0), (4, 2), (4, 3)] {
                look.part_mut(Part::Eyewear).style = glasses;
                look.part_mut(Part::Face).style = cover;
                let mesh = closet.parts(&look, detail, &[Part::Face, Part::Eyewear]);
                let layer = if cover == 0 { Slot::Lens } else { Slot::Face };
                let over = Cloth::new(&mesh, &[layer]);
                let under = Cloth::new(&mesh, &[Slot::Skin]);
                let mut checks = 0;
                let (low, top) = if cover == 0 { (35, 110) } else { (-38, 51) };
                for x in (-60..=60).step_by(4) {
                    // Also sample the bottom rim of the shades at 50 mm.
                    for y in (low..top).step_by(4).chain([50]) {
                        let p = form.sized_head(head::at(Vec3::new(x as f32, y as f32, 0.)));
                        let outer = over.farthest(p, Vec3::Z);
                        let skin = under.farthest(p, Vec3::Z);
                        if outer > 0. && skin > 0. {
                            let gap = outer - skin;
                            assert!(
                                gap > 0.,
                                "face {face} {detail:?} glasses {glasses} cover {cover} at {x},{y}: {gap}"
                            );
                            checks += 1;
                        }
                    }
                }
                assert!(checks > 120, "only {checks} over {layer:?}");
            }
        }
    }
}

#[test]
fn chin_length_and_cheeks_move_what_they_name_and_never_fold_the_skin() {
    for face in 0..FACES.len() {
        let of = |edits: [(usize, i8); 4]| {
            let mut sculpt = Sculpt::default();
            for (i, to) in edits {
                sculpt.set_place(i, to);
            }
            traits::Traits::sculpted(face, 0.5, 0., sculpt)
        };
        let alone = |i: usize, to: i8, p: Vec3| of([(i, to); 4]).moved(p);
        let chin = Vec3::new(14., -38., 85.);
        let cheek = Vec3::new(46., 20., 60.);
        for (i, p, way) in [
            (16, chin, Vec3::X),
            (17, chin, Vec3::NEG_Y),
            (18, cheek, Vec3::X),
        ] {
            let at = |to| alone(i, to, p).dot(way);
            assert!(
                at(31) > at(0) + 1. && at(-31) < at(0) - 1.,
                "face {face}: {i}"
            );
        }
        for ends in 0..16 {
            let end = |i: u32, most: i8| if ends >> i & 1 == 0 { -most } else { most };
            let t = of([
                (16, end(0, 31)),
                (17, end(1, 31)),
                (18, end(2, 31)),
                (0, end(3, 20)),
            ]);
            for x in (0..80).step_by(2) {
                for y in (-72..68).step_by(2) {
                    for z in [30., 60., 84., 98.] {
                        let p = Vec3::new(x as f32 + 0.5, y as f32, z);
                        let by = |d: Vec3| (t.moved(p + d) - t.moved(p - d)) / 0.2;
                        let [a, b, c] = [Vec3::X, Vec3::Y, Vec3::Z].map(|d| by(d * 0.1));
                        let room = a.cross(b).dot(c);
                        // A narrow jaw on a round face takes most of this by itself.
                        assert!(room > 0.15, "face {face} ends {ends:04b} at {p}: {room}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_sharp_jaw_and_a_strong_brow_never_fold_the_skin() {
    for face in 0..FACES.len() {
        for ends in 0..16 {
            let end = |i: u32, most: i8| if ends >> i & 1 == 0 { -most } else { most };
            let mut sculpt = Sculpt::default();
            for (i, to) in [
                (19, end(0, 31)),
                (20, end(1, 31)),
                (0, end(2, 20)),
                (18, end(3, 31)),
            ] {
                sculpt.set_place(i, to);
            }
            let t = traits::Traits::sculpted(face, 0.5, 0., sculpt);
            for x in (0..80).step_by(2) {
                for y in (-60..120).step_by(2) {
                    for z in [0., 30., 60., 84., 98.] {
                        let p = Vec3::new(x as f32 + 0.5, y as f32, z);
                        let by = |d: Vec3| (t.moved(p + d) - t.moved(p - d)) / 0.2;
                        let [a, b, c] = [Vec3::X, Vec3::Y, Vec3::Z].map(|d| by(d * 0.1));
                        let room = a.cross(b).dot(c);
                        assert!(room > 0.15, "face {face} ends {ends:04b} at {p}: {room}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_temple_and_the_top_of_the_chin_strap_stay_on_the_skull() {
    let pad = Vec3::new(75., 6., -4.);
    let temple = Vec3::new(71.5, 60., 35.);
    let cheek = Vec3::new(65., 58., 60.);
    for face in 0..FACES.len() {
        let base = Form::of(Body::default(), face, Sculpt::default());
        let mut edits = Sculpt::default();
        for step in [1, 7] {
            edits.0[0] = step;
            edits.0[2] = step;
            let form = Form::of(Body::default(), face, edits);
            let fit = form.face_point();
            assert_eq!(fit(pad), base.face.moved(pad));
            assert_eq!(fit(temple), base.face.moved(temple));
            assert!(fit(cheek).distance(base.face.moved(cheek)) > 2.);
        }
    }
}

#[test]
fn the_chin_strap_lies_on_a_jaw_of_any_shape() {
    const LINE: [[f32; 3]; 4] = [
        [64., -14., 7.],
        [50., -31., 21.],
        [30., -50., 45.],
        [0., -57., 61.],
    ];
    let mut closet = Closet::default();
    for face in 0..FACES.len() {
        for (edge, length, chin) in [
            (0, 0, 0),
            (-31, 0, 0),
            (31, 0, 0),
            (31, 31, 0),
            (31, -31, 31),
            (0, 31, 0),
            (0, 31, 31),
            (31, 31, 31),
        ] {
            let mut look = bare(Look::default());
            look.set_features(face);
            look.part_mut(Part::Headwear).style = 0;
            for (i, to) in [(19, edge), (17, length), (16, chin)] {
                look.sculpt.set_place(i, to);
            }
            let form = Form::of(look.body, face, look.sculpt);
            let fit = form.face_point();
            let mesh = closet.parts(&look, Detail::Close, &[Part::Face, Part::Headwear]);
            let strap = Cloth::new(&mesh, &[Slot::HeadTrim]);
            let skin = Cloth::new(&mesh, &[Slot::Skin]);
            let middle = form.sized_head(head::at(Vec3::new(0., 0., 20.)));
            let mut seen = 0;
            for side in [-1., 1.] {
                for (i, off) in (0..=24).flat_map(|i| [-6., 0., 6.].map(|off| (i, off))) {
                    let t = i as f32 / 8.;
                    let n = (t as usize).min(2);
                    let p = Vec3::from(LINE[n]).lerp(LINE[n + 1].into(), t - n as f32);
                    // Its borders as well as its middle.
                    let p = (fit(p) + Vec3::Y * off) * Vec3::new(side, 1., 1.);
                    let way = (form.sized_head(head::at(p)) - middle).normalize();
                    let (over, under) = (strap.farthest(middle, way), skin.farthest(middle, way));
                    if over > 0. {
                        seen += 1;
                        let gap = (over - under) * 1000.;
                        assert!(
                            gap > 3.,
                            "face {face} edge {edge} length {length} chin {chin} at {p}: {gap} mm"
                        );
                    }
                }
            }
            assert!(seen > 90, "only {seen} on face {face}, edge {edge}");
        }
    }
}

#[test]
fn fitted_gear_follows_the_face_but_the_haircut_stays_in_place() {
    let mut closet = Closet::default();
    for (hair, hat, glasses) in [(3, 6, 2), (4, 0, 0), (5, 2, 3)] {
        let mut look = bare(with(Part::Hair, hair));
        look.part_mut(Part::Headwear).style = hat;
        look.part_mut(Part::Eyewear).style = glasses;
        let haircut = |look: &Look| Closet::default().parts(look, Detail::Close, &[Part::Hair]);
        let original = haircut(&look);
        assert!(!original.vertices.is_empty(), "hair {hair}, hat {hat}");
        let fitted = |closet: &mut Closet, look: &Look| {
            closet.parts(look, Detail::Close, &[Part::Headwear, Part::Eyewear])
        };
        let before = fitted(&mut closet, &look);
        for step in [1, 7] {
            look.sculpt = Sculpt::of([step; 14]);
            assert!(original == haircut(&look), "hair {hair}, step {step}");
            let worn = fitted(&mut closet, &look);
            assert!(
                worn == fitted(&mut Closet::default(), &look),
                "stale gear, hat {hat} glasses {glasses} step {step}"
            );
            if step == 7 && glasses != 3 {
                assert!(worn != before, "unchanged glasses {glasses}");
            }
        }
    }
}

#[test]
fn a_nose_of_any_length_moves_its_tip_and_never_folds_the_skin() {
    for face in 0..FACES.len() {
        let of = |edits: [(usize, i8); 4]| {
            let mut sculpt = Sculpt::default();
            for (i, to) in edits {
                sculpt.set_place(i, to);
            }
            traits::Traits::sculpted(face, 0.5, 0., sculpt)
        };
        let tip = |long, up| {
            of([(14, long), (15, up), (6, 0), (7, 0)])
                .moved(Vec3::new(0., 42., 108.))
                .y
        };
        assert!(tip(31, 0) < tip(0, 0) - 3. && tip(-31, 0) > tip(0, 0) + 3.);
        assert!(tip(0, 31) > tip(0, 0) + 2. && tip(0, -31) < tip(0, 0) - 2.);
        for ends in 0..16 {
            let end = |i: u32, most: i8| if ends >> i & 1 == 0 { -most } else { most };
            let t = of([
                (14, end(0, 31)),
                (15, end(1, 31)),
                (6, end(2, 36)),
                (7, end(3, 36)),
            ]);
            for x in 0..18 {
                for y in 16..80 {
                    for z in [84., 94., 104.] {
                        let p = Vec3::new(x as f32 + 0.5, y as f32, z);
                        let by = |d: Vec3| (t.moved(p + d) - t.moved(p - d)) / 0.2;
                        let [a, b, c] = [Vec3::X, Vec3::Y, Vec3::Z].map(|d| by(d * 0.1));
                        let room = a.cross(b).dot(c);
                        assert!(room > 0.2, "face {face} ends {ends:04b} at {p}: {room}");
                    }
                }
            }
        }
    }
}
