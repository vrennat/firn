use super::*;
use crate::character::{Bone, SKI_BONES, model::Model};
use firn_sim::ski::SkiShape;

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
