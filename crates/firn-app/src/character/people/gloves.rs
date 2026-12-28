//! Gloves. Their shape is that of [`Hands`]; here are the cuts and what they are made of.

use super::body::Form;
use super::hands::{Cut, Hands};
use super::material::{Material, Slot, Weave};
use super::sew::Piece;
use super::{Kind, Style, Wearer};
use crate::character::look::{Look, Part};

const GAUNTLET: u8 = 0;
const SHORT: u8 = 1;
const MITTEN: u8 = 2;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Gauntlet",
            like: GAUNTLET,
        },
        Style {
            name: "Short",
            like: SHORT,
        },
        Style {
            name: "Mitten",
            like: MITTEN,
        },
    ],
    // Sleeves shape the cuffs. Without a pole the fingers uncurl.
    pieces: &[(&[Part::Jacket, Part::Pack, Part::Gloves, Part::Poles], make)],
    paint,
};

fn cut(style: u8) -> Cut {
    match style {
        SHORT => Cut {
            cuff: 0.046,
            over: false,
            mitten: false,
            guard: true,
        },
        MITTEN => Cut {
            cuff: 0.090,
            over: true,
            mitten: true,
            guard: false,
        },
        _ => Cut {
            cuff: 0.098,
            over: true,
            mitten: false,
            guard: false,
        },
    }
}

/// Whether the cuffs go over the sleeves, which are then drawn in under them.
pub fn over(w: &Wearer) -> bool {
    cut(w.style(Part::Gloves)).over
}

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Gloves);
    let back = match choice.style {
        GAUNTLET => Weave::Shell,
        _ => Weave::Leather,
    };
    let [main, leather, trim] = choice.dyes.map(|d| d.linear());
    vec![
        (Slot::Gloves, Material::of(choice, back).folds(0.003)),
        (
            Slot::Palm,
            Material::new([leather, main, trim], Weave::Leather)
                .folds(0.0025)
                .gloss(0.30),
        ),
    ]
}

fn make(w: &Wearer) -> Piece {
    let (form, coat) = (w.form, w.coat());
    // The hands grow less than the arms with the height of a skier.
    let sleeve = |up: f32| coat.wrist(up * form.small / form.scale) * form.scale;
    Hands::of(w).gloves(
        &cut(w.style(Part::Gloves)),
        sleeve,
        w.style(Part::Poles) == super::NO_POLES,
    )
}
