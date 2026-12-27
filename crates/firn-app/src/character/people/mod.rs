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
//! jacket is a new cut in `coat.rs` and nothing else.
//!
//! All pieces are made for a skier of 1.80 m and brought to size at the end, so
//! they fit every body.

mod body;
mod boots;
mod cage;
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
use crate::mesh::SkinMesh;
use body::Form;
use coat::Coat;
pub use coat::{Held, skirt};
pub use face::bare_face;
use firn_sim::ski::{SkiPreset, SkiShape};
pub use hair::{draped, plaited};
use material::{Material, SLOTS, Slot};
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

/// All that the shape of a piece depends on.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    /// Its place among those of all kinds.
    piece: usize,
    detail: Detail,
    body: Body,
    /// Which face, for all that looks at [`Part::Face`].
    face: usize,
    /// 0 for what it does not look at.
    styles: [u8; PARTS],
    skis: SkiPreset,
}

/// Pieces that were made before, the last used at the end.
#[derive(Default)]
pub struct Closet(Vec<(Key, SkinMesh)>);

/// Pieces to keep: a dozen different skiers, at most 20 MB.
const ROOM: usize = 200;

/// Runs work side by side where there are threads.
fn together<T: Send>(work: Vec<impl FnOnce() -> T + Send>) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = work.into_iter().map(|w| scope.spawn(w)).collect();
            jobs.into_iter()
                .map(|j| j.join().expect("a piece of a skier"))
                .collect()
        })
    }
    #[cfg(target_arch = "wasm32")]
    work.into_iter().map(|w| w()).collect()
}

/// Makes the skier, with pieces from the closet where it has them.
pub fn build(
    look: &Look,
    skis: SkiPreset,
    detail: Detail,
    on_plinth: bool,
    closet: &mut Closet,
) -> SkinMesh {
    let look = look.sanitized().drawn();
    let ski = SkiShape::preset(skis);
    let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
    let form = Form::of(&look);
    let coat = OnceLock::new();
    let whole = Wearer {
        form: &form,
        detail,
        skeleton: &skeleton,
        ski: &ski,
        coat: &coat,
        styles: look.parts.map(|choice| choice.style),
        needs: &[],
    };
    let mut keys = vec![];
    let mut work = vec![];
    for (piece, &(needs, make)) in KINDS.iter().flat_map(|k| k.pieces).enumerate() {
        let of = |part: Part| {
            if needs.contains(&part) {
                whole.styles[part as usize]
            } else {
                0
            }
        };
        let key = Key {
            piece,
            detail,
            body: look.body,
            face: if needs.contains(&Part::Face) {
                look.features()
            } else {
                0
            },
            styles: Part::ALL.map(of),
            skis: if needs.contains(&Part::Skis) {
                skis
            } else {
                SkiPreset::default()
            },
        };
        keys.push(key);
        if !closet.0.iter().any(|(k, _)| *k == key) {
            let wearer = Wearer { needs, ..whole };
            work.push(move || (key, make(&wearer).written()));
        }
    }
    closet.0.extend(together(work));
    let mut mesh = SkinMesh::default();
    for key in keys {
        let at = closet.0.iter().position(|(k, _)| *k == key);
        let held = closet.0.remove(at.expect("made just now"));
        mesh.add(&held.1);
        closet.0.push(held);
    }
    let old = closet.0.len().saturating_sub(ROOM);
    closet.0.drain(..old);
    if on_plinth {
        mesh.add(&plinth::make(detail));
    }
    mesh
}

/// Colours and stuff of every slot, as the shader reads it.
pub type Table = [Material; SLOTS];

pub fn table(look: &Look, skis: SkiPreset) -> Table {
    let look = look.sanitized().drawn();
    let form = Form::of(&look);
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
