//! Gloves. The shape is that of [`Hands`]; here are the cuts and what they are made of.

use super::material::{Material, Slot, Weave};
use super::{Maker, Style, jacket};
use crate::character::hands::{Cut, Hands};
use crate::character::look::Part;

const GAUNTLET: Cut = Cut {
    cuff: 0.098,
    over: true,
    mitten: false,
    guard: false,
};
const SHORT: Cut = Cut {
    cuff: 0.046,
    over: false,
    mitten: false,
    guard: true,
};
const MITTEN: Cut = Cut {
    cuff: 0.090,
    over: true,
    mitten: true,
    guard: false,
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Gauntlet",
        make: |m| sew(m, &GAUNTLET, Weave::Shell),
    },
    Style {
        name: "Short",
        make: |m| sew(m, &SHORT, Weave::Leather),
    },
    Style {
        name: "Mitten",
        make: |m| sew(m, &MITTEN, Weave::Leather),
    },
];

/// Whether the cuff goes over the sleeve, which is then drawn in under it.
pub(super) fn over(style: u8) -> bool {
    [GAUNTLET, SHORT, MITTEN]
        .get(usize::from(style))
        .is_none_or(|cut| cut.over)
}

fn sew(m: &mut Maker<'_>, cut: &Cut, back: Weave) {
    let choice = m.choice(Part::Gloves);
    m.paint(Slot::Gloves, Material::of(choice, back).folds(0.003));
    let [main, leather, trim] = choice.dyes.map(|d| d.linear());
    m.paint(
        Slot::Palm,
        Material::new([leather, main, trim], Weave::Leather)
            .folds(0.0025)
            .gloss(0.30),
    );
    let (style, fig) = (m.choice(Part::Jacket).style, m.fig.clone());
    let length = m.skeleton.forearm_len as f32;
    let hands = Hands {
        skeleton: m.skeleton,
        size: fig.small,
        detail: m.detail,
    };
    hands.gloves(&mut m.mesh, cut, |up| {
        jacket::sleeve_girth(&fig, style, cut.over, 2. - up * fig.small / length)
    });
}
