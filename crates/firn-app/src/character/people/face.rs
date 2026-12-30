//! What there is to see of a face: the bare head of [`head`] or a cover over it, its
//! colours, and the collar of a shirt round the neck.

use super::body::Form;
use super::field::{mix, step};
use super::hats::HEAD;
use super::material::{Material, Slot, Weave, shade};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer, cover, eyewear, head};
use crate::character::look::{FACES, Look, Part, SKIN_TONES, linear};
use glam::{Vec2, Vec3};

pub const BEARD: u8 = 1;
const BUFF: u8 = 2;
pub const BALACLAVA: u8 = 3;
const STUBBLE: u8 = 4;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Bare",
            like: 0,
        },
        Style {
            name: "Beard",
            like: BEARD,
        },
        Style {
            name: "Buff",
            like: BUFF,
        },
        Style {
            name: "Balaclava",
            like: BALACLAVA,
        },
        Style {
            name: "Stubble",
            like: STUBBLE,
        },
    ],
    pieces: &[
        (
            &[Part::Headwear, Part::Eyewear, Part::Face, Part::Hair],
            head::skin,
        ),
        (&[Part::Eyewear, Part::Face], head::eyes),
        (&[Part::Headwear, Part::Face], head::ears),
        (&[Part::Face, Part::Jacket, Part::Pack, Part::Gloves], shirt),
        (&[Part::Headwear, Part::Eyewear, Part::Face], cover::make),
    ],
    paint,
};

/// Whether chin and mouth are free, and the collar of the jacket folded down.
pub fn free(w: &Wearer) -> bool {
    !matches!(w.style(Part::Face), BUFF | BALACLAVA)
}

/// The same skier without goggles and without cloth before the face.
pub fn bare_face(mut look: Look) -> Look {
    look.part_mut(Part::Eyewear).style = eyewear::NONE;
    let cover = look.part_mut(Part::Face);
    if matches!(cover.style, BUFF | BALACLAVA) {
        cover.style = 0;
    }
    look
}

pub fn skin_tone(look: &Look) -> [f32; 3] {
    let tone = SKIN_TONES[usize::from(look.skin)];
    let c = linear([(tone >> 16) as u8, (tone >> 8) as u8, tone as u8]);
    let light = 0.30 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    // Bright snow all around takes the palest to white otherwise, and the darkest,
    // which are mostly red, to brick.
    let (pale, dark) = (step(0.35, 0.70, light), step(0.16, 0.03, light));
    let c = c.map(|v| mix(v, light, 0.09 + 0.19 * dark) * mix(0.84, 0.54, pale));
    [c[0], c[1] * mix(1., 0.94, pale), c[2] * mix(1., 0.85, pale)]
}

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let skin = skin_tone(look);
    let cold = [skin[0] * 0.95, skin[1] * 0.52, skin[2] * 0.50];
    let light = skin[1];
    // Dark skin shines more, and dark eyes go with it.
    let shine = mix(0.21, 0.32, step(0.16, 0.03, light));
    const EYES: [[f32; 3]; FACES.len()] = [
        [0.135, 0.070, 0.028],
        [0.076, 0.036, 0.016],
        [0.085, 0.138, 0.190],
        [0.095, 0.119, 0.052],
    ];
    // Explicit iris colours are independent of the complexion.
    let iris = match look.sculpt.0[12] {
        1 => [0.040, 0.017, 0.008], // dark brown
        2 => [0.235, 0.108, 0.023], // amber
        3 => [0.140, 0.112, 0.040], // hazel
        4 => [0.049, 0.142, 0.074], // green
        5 => [0.129, 0.151, 0.159], // grey
        6 => [0.056, 0.164, 0.295], // blue
        7 => [0.016, 0.055, 0.152], // deep blue
        _ => {
            let own = EYES[look.features()];
            std::array::from_fn(|i| mix(EYES[1][i], own[i], step(0.12, 0.34, light)))
        }
    };
    let hair = look.part(Part::Hair).dyes[0].linear();
    // Skin shows between the hairs at the edge of a full beard.
    let choice = look.part(Part::Face);
    // White of the eye, iris, pupil. The white glows out of dark skin otherwise.
    let white = shade([0.49, 0.47, 0.44], mix(0.43, 1., step(0.02, 0.30, light)));
    let eye = [white, iris, [0.006, 0.005, 0.005]];
    let bare = Material::new([skin, cold, shade(hair, 0.48)], Weave::Skin)
        .gloss(shine)
        .face(&form.face);
    // Inherited faces with a beard have always hidden preset freckles.
    let keep_freckles = look.sculpt.0[11] != 0;
    vec![
        (
            Slot::Skin,
            match choice.style {
                STUBBLE => bare.stubble(0.9, keep_freckles),
                // It shows at the edge of the long hairs.
                BEARD => bare.stubble(1.65, keep_freckles),
                _ => bare,
            },
        ),
        (Slot::Eye, Material::new(eye, Weave::Eye).gloss(0.85)),
        (
            Slot::Face,
            if choice.style == BEARD {
                let own = beard(hair, skin);
                let edge = std::array::from_fn(|i| mix(skin[i], own[i], 0.45));
                Material::new([own, own, edge], Weave::Hair).gloss(0.2)
            } else {
                Material::of(choice, Weave::Knit).folds(0.0012)
            },
        ),
    ]
}

/// The colour of a full beard. It grows darker than bleached hair on dark skin, where
/// a bright one looks like a mask.
fn beard(hair: [f32; 3], skin: [f32; 3]) -> [f32; 3] {
    let light = |c: [f32; 3]| 0.30 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let bright = step(1.6, 4., light(hair) / light(skin)) * step(0.20, 0.05, light(skin));
    std::array::from_fn(|i| mix(hair[i], hair[i] * 0.16 + skin[i] * 0.40, 0.92 * bright))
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
    let mut lies: Vec<Vec3> = vec![];
    for &(y, room, open, way) in rows {
        for k in 0..=cols {
            let (s, c) = (k as f32 / cols as f32 * std::f32::consts::TAU).sin_cos();
            // It dips in front.
            let up = y - 0.010 * c.max(0.) * step(1.53, 1.56, y);
            // As thin as the neck is.
            let neck = 1. - form.face.neck.max(0.) * step(1.53, 1.555, y);
            let deep = |p: Vec3, by: f32| w.coat().away(p) < -by;
            // The foot of it reaches out to the jacket and stays under it.
            let reach = |low: f32| {
                let mut room = room;
                loop {
                    let [side, ahead] = [0.0525, 0.0575].map(|r| r * neck + room);
                    let p = Vec3::new(s * side, up - low, -0.0115 + c * ahead);
                    if room < 0.009 || deep(p, 0.012) {
                        return p;
                    }
                    room -= 0.001;
                }
            };
            // All the way from the row above, too: the jacket is hollow where the shoulders
            // begin, and there it goes down farther.
            let (mut p, mut low) = (reach(0.), 0.);
            if room > 0.009 {
                let above = lies[lies.len() - cols - 1];
                while low < 0.05 && !deep(p.midpoint(above), 0.007) {
                    low += 0.004;
                    p = reach(low);
                }
            }
            lies.push(p);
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
