use super::*;
use crate::character::{Bone, SKI_BONES, model::Model};
use firn_sim::ski::SkiShape;

#[test]
fn contact_snow_and_the_bones_after_it_match_the_shader() {
    use std::mem::offset_of;
    use wgpu::naga::{TypeInner, front::wgsl::parse_str};

    let source = concat!(
        include_str!("../../lens.wgsl"),
        include_str!("../../light.wgsl"),
        include_str!("../../cloth.wgsl"),
        include_str!("../../skier.wgsl")
    );
    let module = parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let (_, skier) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("Skier"))
        .unwrap();
    let TypeInner::Struct { members, span } = &skier.inner else {
        panic!("expected a skier uniform");
    };
    assert_eq!(*span as usize, size_of::<Skier>());
    for (name, offset) in [
        ("contactSnow", offset_of!(Skier, contact_snow)),
        ("wet", offset_of!(Skier, wet)),
        ("bones", offset_of!(Skier, bones)),
    ] {
        let member = members
            .iter()
            .find(|m| m.name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(member.offset as usize, offset, "{name}");
    }
}

/// The same size in pixels gets the simplest mesh, and a picture whose height goes up and
/// down a little keeps the one it has.
#[test]
fn a_lower_picture_takes_the_simplest_mesh_sooner() {
    for (i, far) in SIMPLER.into_iter().enumerate() {
        for lines in [900., 1080., 1440., 2000.] {
            let edge = if i == 2 { far * lines / LINES } else { far };
            assert_eq!(level(edge * 0.99 / KEEP, lines, 0), i, "{lines} lines");
            assert_eq!(level(edge * 0.99 / KEEP, lines, 3), i, "{lines} lines");
            assert_eq!(level(edge * 1.01, lines, 0), i + 1, "{lines} lines");
            for held in [i, i + 1] {
                for jitter in [0.97, 1., 0.98_f32] {
                    assert_eq!(level(edge * 0.96, lines * jitter, held), held);
                }
            }
        }
        // A taller one is as it always was.
        assert_eq!(level(far * 0.9, 4000., 0), i);
        assert_eq!(level(far * 1.01, 4000., 0), i + 1);
    }
}

/// Skis of another length change only when their mesh is there. Until then those on the
/// feet stay stiff: they are no measure for how others bend.
#[test]
fn skis_on_order_do_not_bend_those_on_the_feet() {
    let look = Look::default();
    let long = |p: &SkiPreset| SkiShape::preset(*p).length;
    let by_length = |a: &SkiPreset, b: &SkiPreset| long(a).total_cmp(&long(b));
    let ends = [
        SkiPreset::ALL.into_iter().min_by(by_length).unwrap(),
        SkiPreset::ALL.into_iter().max_by(by_length).unwrap(),
    ];
    for [worn, wanted] in [ends, [ends[1], ends[0]]] {
        let fitting = Fitting {
            current: Some((Shape::new(&look, worn), look)),
            ready: None,
        };
        let mut model = Model::new(wanted);
        for _ in 0..3 {
            let shown = model.show(fitting, &look, 1. / 60., DVec3::ZERO, 0.);
            assert_eq!(shown.posed.skis, worn);
            for side in 0..2 {
                let at = |i| shown.pose.bones[Bone::ski_bone(side, i).idx()];
                for i in 1..SKI_BONES {
                    let off = (at(i) - at(0)).to_cols_array();
                    let most = off.into_iter().fold(0_f32, |m, v| m.max(v.abs()));
                    assert!(most < 1e-4, "{worn:?} for {wanted:?}: {most} at {i}");
                }
            }
        }
    }
}
