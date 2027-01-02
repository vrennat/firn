//! The whole game against `data/feel.ron`: whether it got slower, floatier or harder.
//! `docs/feel.md` explains what to do when this fails.

use firn_world::feel::{EXPECTED, Hills, compare, score};

#[test]
fn the_reference_rides_feel_as_they_should() {
    let scores = score(&Hills::new(Default::default()));
    let report = compare(&scores, EXPECTED).unwrap();
    println!("{}", report.table);
    assert!(
        report.wrong.is_empty(),
        "the feel of the game moved:\n{}\nIf that is what the change is for, run \
         `cargo xtask feel --write` and commit data/feel.ron with it.",
        report.wrong.join("\n")
    );
}
