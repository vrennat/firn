//! Scarves. None has a cut yet: all are drawn as no scarf.

use super::material::{Material, Slot, Weave};
use super::{Kind, Style};
use crate::character::look::Part;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "None",
            like: 0,
        },
        Style {
            name: "Long",
            like: 0,
        },
        Style {
            name: "Loop",
            like: 0,
        },
        Style {
            name: "Bandana",
            like: 0,
        },
    ],
    pieces: &[],
    paint: |look, _| {
        let knit = Material::of(look.part(Part::Scarf), Weave::Knit);
        vec![(Slot::Scarf, knit)]
    },
};
