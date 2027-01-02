//! Make one piece at a time. A change of mind costs at most the piece in hand.

use super::{
    Body, Coat, Detail, Form, KINDS, Look, OnceLock, PARTS, Part, Skeleton, SkiPreset, SkiShape,
    Wearer,
};
use crate::character::look::Sculpt;
use crate::mesh::{SkinMesh, SkinVertex};
use std::collections::VecDeque;

/// Everything that changes the shape. Paint, including the design on a ski,
/// can change even while the pieces are being made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::character) struct Shape {
    body: Body,
    /// Which of the faces: a new skin tone may bring another one too.
    face: usize,
    sculpt: Sculpt,
    styles: [u8; PARTS],
    pub(in crate::character) skis: SkiPreset,
}

impl Shape {
    /// A look of this shape, in any colours.
    pub fn look(self) -> Look {
        let mut look = Look {
            body: self.body,
            sculpt: self.sculpt,
            ..Default::default()
        };
        look.set_features(self.face);
        for (choice, style) in look.parts.iter_mut().zip(self.styles) {
            choice.style = style;
        }
        look
    }

    pub fn new(look: &Look, skis: SkiPreset) -> Self {
        let look = look.sanitized().drawn();
        let mut styles = look.parts.map(|p| p.style);
        styles[Part::Skis as usize] = 0;
        // Brows, lines, freckles and irises are paint. The neutral step
        // leaves each landmark in place except for the facial balance.
        let mut sculpt = look.sculpt;
        for i in [5, 10, 11, 12] {
            sculpt.set_level(i, 0);
        }
        for i in (0..10).chain((0..Sculpt::LATER).map(|i| Sculpt::FIRST_LATER + i)) {
            if sculpt.place(i) == Some(0) {
                sculpt.inherit(i);
            }
        }
        Self {
            body: look.body,
            face: look.features(),
            sculpt,
            styles,
            skis,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    piece: usize,
    detail: Detail,
    body: Body,
    /// Which face, for all that looks at [`Part::Face`].
    face: usize,
    sculpt: Sculpt,
    styles: [u8; PARTS],
    skis: SkiPreset,
}

/// Least recently worn first. Count spare capacity too, and bound the number
/// of entries because some pieces, such as a hat left at home, are empty.
#[derive(Default)]
pub struct Closet {
    held: VecDeque<(Key, SkinMesh)>,
    bytes: usize,
}

const ROOM: usize = 20 * 1024 * 1024;
const PIECES: usize = 200;

fn bytes(mesh: &SkinMesh) -> usize {
    mesh.vertices.capacity() * size_of::<SkinVertex>() + mesh.indices.capacity() * size_of::<u32>()
}

impl Closet {
    fn take(&mut self, key: Key, make: impl FnOnce() -> SkinMesh, into: &mut SkinMesh) {
        let found = self.held.iter().position(|(k, _)| *k == key);
        let piece = if let Some(i) = found {
            self.held.remove(i).unwrap().1
        } else {
            let piece = make();
            self.bytes += bytes(&piece);
            piece
        };
        into.add(&piece);
        self.held.push_back((key, piece));
        while self.bytes > ROOM || self.held.len() > PIECES {
            self.bytes -= bytes(&self.held.pop_front().unwrap().1);
        }
    }
}

/// One outfit in progress. All pieces that rest on the coat share its field.
pub(in crate::character) struct Sewing {
    pub shape: Shape,
    detail: Detail,
    form: Form,
    skeleton: Skeleton,
    ski: SkiShape,
    coat: OnceLock<Coat>,
    next: usize,
    pub mesh: SkinMesh,
}

impl Sewing {
    pub fn new(shape: Shape, detail: Detail) -> Self {
        let ski = SkiShape::preset(shape.skis);
        Self {
            shape,
            detail,
            form: Form::of(shape.body, shape.face, shape.sculpt),
            skeleton: Skeleton::fitted([ski.tail(), ski.tip()], shape.body),
            ski,
            coat: OnceLock::new(),
            next: 0,
            mesh: SkinMesh::default(),
        }
    }

    /// Still pictures and tests wait for all the pieces.
    pub fn finish(mut self, closet: &mut Closet) -> SkinMesh {
        while !self.step(closet) {}
        self.mesh
    }

    /// Adds one piece. Returns true once the whole skier is ready.
    pub fn step(&mut self, closet: &mut Closet) -> bool {
        let piece = self.next;
        let Some((part, &(needs, make))) = Part::ALL
            .into_iter()
            .zip(&KINDS)
            .flat_map(|(part, kind)| kind.pieces.iter().map(move |entry| (part, entry)))
            .nth(piece)
        else {
            return true;
        };
        let key = Key {
            piece,
            detail: self.detail,
            body: self.shape.body,
            face: if needs.contains(&Part::Face) {
                self.shape.face
            } else {
                0
            },
            // A jacket or hair may depend on a face covering. Only the
            // head itself, helmet strap and glasses follow the landmarks.
            sculpt: if matches!(part, Part::Face | Part::Headwear | Part::Eyewear) {
                self.shape.sculpt
            } else {
                Sculpt::default()
            },
            styles: Part::ALL.map(|part| {
                if needs.contains(&part) {
                    self.shape.styles[part as usize]
                } else {
                    0
                }
            }),
            skis: if needs.contains(&Part::Skis) {
                self.shape.skis
            } else {
                SkiPreset::default()
            },
        };
        closet.take(
            key,
            || {
                make(&Wearer {
                    form: &self.form,
                    detail: self.detail,
                    skeleton: &self.skeleton,
                    ski: &self.ski,
                    coat: &self.coat,
                    styles: self.shape.styles,
                    needs,
                })
                .written()
            },
            &mut self.mesh,
        );
        self.next += 1;
        false
    }
}

#[cfg(test)]
impl Closet {
    /// Fit only the pieces whose edges a test compares.
    pub(super) fn parts(&mut self, look: &Look, detail: Detail, parts: &[Part]) -> SkinMesh {
        let mut work = Sewing::new(Shape::new(look, SkiPreset::AllMountain), detail);
        for (part, kind) in Part::ALL.into_iter().zip(&KINDS) {
            if parts.contains(&part) {
                for _ in kind.pieces {
                    work.step(self);
                }
            } else {
                work.next += kind.pieces.len();
            }
        }
        work.mesh
    }
}

#[cfg(any(test, not(target_arch = "wasm32")))]
pub fn build(look: &Look, skis: SkiPreset, detail: Detail, closet: &mut Closet) -> SkinMesh {
    Sewing::new(Shape::new(look, skis), detail).finish(closet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_face_is_another_shape_and_another_colour_is_not() {
        let shape = |look: &Look| Shape::new(look, SkiPreset::default());
        let first = Look::default();
        let mut other = first;
        other.set_features(first.features() + 1);
        assert_ne!(shape(&other), shape(&first));
        // The worker of a browser gets a look that is made from it.
        assert_eq!(shape(&shape(&other).look()), shape(&other));
        // The skin tone brings its own face with it.
        other = first;
        other.skin += 1;
        assert_ne!(shape(&other), shape(&first));
        other.set_features(first.features());
        assert_eq!(shape(&other), shape(&first));
    }

    #[test]
    fn the_oldest_unused_piece_goes_first() {
        let mut closet = Closet::default();
        let key = |piece| Key {
            piece,
            detail: Detail::Far,
            body: Body::default(),
            face: 0,
            sculpt: Sculpt::default(),
            styles: [0; PARTS],
            skis: SkiPreset::default(),
        };
        let mut mesh = SkinMesh::default();
        for i in 0..PIECES {
            closet.take(key(i), SkinMesh::default, &mut mesh);
        }
        closet.take(key(0), || panic!("still in use"), &mut mesh);
        closet.take(key(PIECES), SkinMesh::default, &mut mesh);
        assert_eq!(closet.held.front().unwrap().0.piece, 2);
        assert_eq!(closet.held.len(), PIECES);
        closet.take(key(0), || panic!("worn again"), &mut mesh);
        closet.take(
            key(1),
            || SkinMesh {
                vertices: Vec::with_capacity(ROOM / size_of::<SkinVertex>() + 1),
                ..Default::default()
            },
            &mut mesh,
        );
        assert_eq!(closet.bytes, 0);
        assert!(closet.held.is_empty());
    }
}
