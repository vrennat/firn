//! Skiers: their bodies, and everything that they can wear or carry.
//!
//! A body is a handful of measures ([`body`]). Most of what is worn is a field
//! of distances round it: cloth that hangs from where it is held, with folds
//! pressed in one by one, or a hard shape. Fields become triangles by surface
//! nets, are cut where cloth ends and thinned where it is flat ([`net`]). The
//! bare head and its hair are cages of few points that are smoothed ([`cage`]).
//! Both end as a [`Piece`], which carries bones, seams, colours and shade.
//!
//! Every [`Part`] of the wardrobe has a [`Kind`] in a module of its own: the
//! list of its styles, the functions that make its pieces, and its paint. A new
//! jacket is a new cut in `coat.rs` and a fabric of the same name in
//! `data/cloth.ron`. Saved looks number the styles, so a new one goes at the end.
//!
//! All pieces are made for a skier of 1.80 m and brought to size at the end, so
//! they fit every body.

mod body;
mod boots;
mod cage;
mod closet;
mod coat;
mod cover;
mod eyewear;
mod face;
mod field;
mod gear;
mod gloves;
mod hair;
mod hands;
mod hats;
mod head;
mod material;
mod net;
mod pack;
pub mod plinth;
mod scalp;
mod scarf;
mod sew;
mod traits;
mod trousers;

use super::look::{Body, Look, PARTS, Part};
use super::skeleton::Skeleton;
use body::Form;
pub(crate) use body::face_defaults;
pub(super) use body::head_and_hand_scale;
pub use closet::Closet;
#[cfg(any(test, not(target_arch = "wasm32")))]
pub use closet::build;
pub(super) use closet::{Sewing, Shape};
use coat::Coat;
pub(super) use coat::{Held, skirt, sleeve_room};
pub use face::bare_face;
use firn_sim::ski::{SkiPreset, SkiShape};
pub(super) use gear::{NO_POLES, RACE as RACE_POLE, basket_radius, pole_length};
pub use hair::HANGING;
pub(super) use hair::locks;
#[cfg(test)]
pub(super) use material::Slot as DrawnSlot;
use material::{Material, SLOTS, Slot};
pub use pack::has_pack;
use sew::Piece;
use std::sync::OnceLock;

/// How finely a skier is made. Farther skiers need fewer triangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// For looking at clothes: the wardrobe, photographs, slow replays.
    Close,
    /// The player's own skier while skiing.
    Near,
    Middle,
    Far,
}

impl Detail {
    pub const ALL: [Self; 4] = [Self::Close, Self::Near, Self::Middle, Self::Far];

    /// Whether small things such as buckles and pockets are worth making.
    fn small(self) -> bool {
        matches!(self, Self::Close | Self::Near)
    }
}

/// One entry of the wardrobe. Saved looks name it by its text and codes by its
/// place in the list, so names stay and lists only grow at the end.
#[derive(Debug)]
pub struct Style {
    pub name: &'static str,
    /// The style that it is drawn as: its own place in the list, or that of
    /// another while it has no cut of its own. The menu shows only the former.
    pub like: u8,
}

/// One kind of thing to wear.
pub struct Kind {
    styles: &'static [Style],
    pieces: &'static [Make],
    /// What the slots of this kind are made of. Colours never need new pieces.
    /// The styles are those that are drawn.
    paint: fn(&Look, &Form) -> Vec<(Slot, Material)>,
}

/// Makes one piece, or an empty one if the skier does not wear it, and the
/// parts whose styles it looks at. The body is always known.
type Make = (&'static [Part], fn(&Wearer) -> Piece);

/// In the order of [`Part::ALL`].
static KINDS: [Kind; PARTS] = [
    hair::KIND,
    hats::KIND,
    eyewear::KIND,
    face::KIND,
    coat::KIND,
    trousers::KIND,
    gloves::KIND,
    boots::KIND,
    pack::KIND,
    scarf::KIND,
    gear::SKIS,
    gear::POLES,
];

pub fn styles(part: Part) -> &'static [Style] {
    KINDS[part as usize].styles
}

/// The skier that a piece is made for.
#[derive(Clone, Copy)]
struct Wearer<'a> {
    form: &'a Form,
    detail: Detail,
    skeleton: &'a Skeleton,
    ski: &'a SkiShape,
    coat: &'a OnceLock<Coat>,
    /// As drawn.
    styles: [u8; PARTS],
    needs: &'static [Part],
}

impl Wearer<'_> {
    /// The style of a part. Only of those that the piece says it needs, or it
    /// would not be made anew when the style changes.
    fn style(&self, part: Part) -> u8 {
        debug_assert!(self.needs.contains(&part), "needs {part:?} too");
        self.styles[part as usize]
    }

    /// The outside of the jacket, on which other things lie. Whoever uses it
    /// needs all of [`coat::NEEDS`].
    fn coat(&self) -> &Coat {
        debug_assert!(coat::NEEDS.iter().all(|p| self.needs.contains(p)));
        self.coat.get_or_init(|| Coat::new(self))
    }
}

/// Colours and stuff of every slot, as the shader reads it.
pub type Table = [Material; SLOTS];

pub fn table(look: &Look, skis: SkiPreset) -> Table {
    let look = look.sanitized().drawn();
    let form = Form::of(look.body, look.features(), look.sculpt);
    let mut table = [Material::default(); SLOTS];
    let paint = KINDS.iter().flat_map(|k| (k.paint)(&look, &form));
    for (slot, material) in paint.chain([plinth::paint()]) {
        table[slot as usize] = material;
    }
    let ski = SkiShape::preset(skis);
    table[Slot::SkiTop as usize].fit_flat(ski.tail() as f32, ski.tip() as f32);
    table
}

#[cfg(test)]
mod tests;
