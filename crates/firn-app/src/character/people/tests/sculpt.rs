//! Face edits travel through the same fitting, materials and closet as a preset.
use super::*;
use crate::character::look::{FACES, Sculpt};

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
