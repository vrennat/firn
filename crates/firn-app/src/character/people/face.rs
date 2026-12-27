//! What there is to see of a face: the bare head of [`head`] or a cover over it, its
//! colours, and the collar of a shirt round the neck.

use super::body::Form;
use super::field::{mix, step};
use super::hats::HEAD;
use super::material::{Material, Slot, Weave, shade};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer, cover, head};
use crate::character::look::{Look, Part, SKIN_TONES, linear};
use glam::{Vec2, Vec3};

const BUFF: u8 = 2;
const STUBBLE: u8 = 4;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Bare",
            like: 0,
        },
        Style {
            name: "Beard",
            like: STUBBLE,
        },
        Style {
            name: "Buff",
            like: BUFF,
        },
        Style {
            name: "Balaclava",
            like: BUFF,
        },
        Style {
            name: "Stubble",
            like: STUBBLE,
        },
    ],
    pieces: &[
        (&[Part::Headwear, Part::Eyewear, Part::Face], head::skin),
        (&[Part::Eyewear, Part::Face], head::eyes),
        (&[Part::Headwear, Part::Face], head::ears),
        (&[Part::Face, Part::Jacket, Part::Pack, Part::Gloves], shirt),
        (&[Part::Headwear, Part::Eyewear, Part::Face], cover::make),
    ],
    paint,
};

/// Whether chin and mouth are free, and the collar of the jacket folded down.
pub fn free(w: &Wearer) -> bool {
    w.style(Part::Face) != BUFF
}

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let tone = SKIN_TONES[usize::from(look.skin)];
    // Bright snow all around takes the palest to white otherwise.
    let skin = shade(
        linear([(tone >> 16) as u8, (tone >> 8) as u8, tone as u8]),
        0.86,
    );
    let cold = [skin[0] * 0.95, skin[1] * 0.52, skin[2] * 0.50];
    let hair = look.part(Part::Hair).dyes[0].linear();
    let beard = look.part(Part::Face).style == STUBBLE;
    // White of the eye, iris, pupil.
    let eye = [
        [0.44, 0.42, 0.385],
        [0.085, 0.045, 0.020],
        [0.006, 0.005, 0.005],
    ];
    vec![
        (
            Slot::Skin,
            Material::new([skin, cold, shade(hair, 0.6)], Weave::Skin)
                .gloss(0.16)
                .face(&form.face)
                .stubble(if beard { 0.5 } else { 0. }),
        ),
        (Slot::Eye, Material::new(eye, Weave::Eye).gloss(0.85)),
        (
            Slot::Face,
            Material::of(look.part(Part::Face), Weave::Fleece).folds(0.0015),
        ),
    ]
}

/// The collar of the layer under the jacket. It closes the gap between a bare
/// neck and the jacket, so that nobody looks down inside.
fn shirt(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    let cols = match w.detail {
        Detail::Close => 28,
        Detail::Near => 20,
        _ => 12,
    };
    // Height and room round the neck, m, the light, and how far it faces outward: the
    // fold inside faces the neck.
    const ROWS: [(f32, f32, f32, f32); 8] = [
        (1.535, -0.0200, 0.15, -1.),
        (1.5600, -0.0030, 0.3, -1.),
        (1.5740, 0.0015, 0.7, -0.4),
        (1.5755, 0.0040, 0.9, 0.2),
        (1.5725, 0.0062, 0.8, 1.),
        (1.556, 0.0080, 0.6, 1.),
        (1.532, 0.0320, 0.4, 1.),
        (1.500, 0.0900, 0.15, 1.),
    ];
    let form = w.form;
    // A buff covers all but the foot of it.
    let rows = if free(w) { &ROWS[..] } else { &ROWS[4..] };
    for &(y, room, open, way) in rows {
        for k in 0..=cols {
            let (s, c) = (k as f32 / cols as f32 * std::f32::consts::TAU).sin_cos();
            // It dips in front.
            let up = y - 0.010 * c.max(0.) * step(1.53, 1.56, y);
            let at = |room: f32| Vec3::new(s * (0.0525 + room), up, -0.0115 + c * (0.0575 + room));
            // The foot of it reaches out to the jacket and stays under it.
            let mut room = room;
            while room > 0.009 && w.coat().away(at(room)) > -0.010 {
                room -= 0.003;
            }
            let p = at(room);
            let n = Vec3::new(s * way, 0.6, c * way).normalize();
            let mut corner = Corner::new(p, n, Slot::Lining, HEAD);
            corner.hold = form.trunk_hold(p);
            corner.cloth = Vec2::new(k as f32 / cols as f32 * 0.35, y);
            (corner.open, corner.snow) = (open, 0.1);
            // As wide as the neck above and as the jacket below.
            corner.p = form.sized(p).lerp(form.sized_head(p), step(1.52, 1.56, y));
            out.corners.push(corner);
        }
    }
    let across = cols as u32 + 1;
    for r in 0..rows.len() as u32 - 1 {
        for k in 0..across - 1 {
            let (a, b) = (r * across + k, (r + 1) * across + k);
            out.tris.extend([[a, b, b + 1], [a, b + 1, a + 1]]);
        }
    }
    out
}
