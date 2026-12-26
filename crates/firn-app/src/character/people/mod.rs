//! Skiers made from fields of distance.
//!
//! A body is a handful of measures ([`body`]). What is worn is a field round
//! it: cloth that hangs from where it is held, with folds pressed in one by
//! one ([`field`], [`coat`], [`trousers`]), or a hard shape ([`boots`],
//! [`head`]). Each field becomes triangles by surface nets, is cut where cloth
//! ends and thinned where it is flat ([`net`]), and gets bones, seams, colours
//! and shade from the same fields ([`sew`]). Slots, dyes and patterns are
//! those of the wardrobe, so that a `Look` dresses this skier too.

mod body;
mod boots;
mod coat;
mod face;
mod field;
mod gear;
mod hands;
mod head;
mod net;
mod pack;
mod sew;
mod trousers;

use super::look::{Look, Part, SKIN_TONES};
use super::skeleton::Skeleton;
use super::wear::material::{Material, RUBBER, SLOTS, STEEL, Slot, Weave, shade};
use super::wear::{Detail, Table};
use crate::mesh::SkinMesh;
use body::Form;
use firn_sim::ski::SkiShape;
use sew::Piece;

/// What the prototype can wear besides its one outfit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dress {
    /// Without helmet, goggles and neck warmer.
    pub bare: bool,
    pub ponytail: bool,
}

/// Runs the parts of the work side by side where there are threads.
fn together(work: Vec<Box<dyn Fn() -> Piece + Send + Sync + '_>>) -> Vec<Piece> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = work.iter().map(|w| scope.spawn(w)).collect();
            jobs.into_iter()
                .map(|j| j.join().expect("a piece of a skier"))
                .collect()
        })
    }
    #[cfg(target_arch = "wasm32")]
    work.iter().map(|w| w()).collect()
}

/// Makes the skier: a mesh and the materials it uses.
pub fn build(
    look: &Look,
    skeleton: &Skeleton,
    ski: &SkiShape,
    detail: Detail,
    dress: Dress,
) -> (SkinMesh, Table) {
    let look = look.sanitized();
    let form = Form::new(look.body);
    let form = &form;
    let coat = coat::Coat::new(form, true, if dress.bare { 0.032 } else { 0. });
    let coat = &coat;
    let trousers = trousers::Trousers::new(form);
    let trousers = &trousers;
    let whole = |p: Piece| p.moved(|p| form.sized(p));
    let crown = |p: Piece| p.moved(|p| form.sized_head(p));
    let mut work: Vec<Box<dyn Fn() -> Piece + Send + Sync + '_>> = vec![
        Box::new(move || whole(coat.make(form, detail))),
        Box::new(move || whole(trousers.make(form, detail))),
        Box::new(move || boots::make(form, detail)),
        Box::new(move || whole(hands::make(form, detail))),
        Box::new(move || whole(pack::make(form, coat, detail))),
        Box::new(move || whole(coat.hood(form, detail))),
        Box::new(move || {
            let mut p = gear::skis(skeleton, ski, detail);
            p.add(gear::poles(skeleton, form.small, detail));
            p
        }),
    ];
    if dress.bare {
        work.push(Box::new(move || crown(face::head(form, detail))));
        work.push(Box::new(move || crown(face::ears(form, detail))));
        work.push(Box::new(move || {
            crown(face::hair(form, detail, dress.ponytail))
        }));
    } else {
        work.push(Box::new(move || {
            let mut p = head::helmet(detail);
            p.add(head::goggles(detail));
            p.add(head::warmer(form, detail));
            crown(p)
        }));
    }
    let mut mesh = SkinMesh::default();
    for piece in together(work) {
        piece.write(&mut mesh);
    }
    let table = table(&look, ski, &mesh);
    (mesh, table)
}

fn table(look: &Look, ski: &SkiShape, mesh: &SkinMesh) -> Table {
    let mut table: Table = [Material::default(); SLOTS];
    let mut paint = |slot: Slot, m: Material| table[slot as usize] = m;
    let dyes = |part: Part| look.part(part).dyes.map(|d| d.linear());
    let plastic = |colours| Material::new(colours, Weave::Smooth);

    let tone = SKIN_TONES[usize::from(look.skin)];
    let skin = super::look::linear([(tone >> 16) as u8, (tone >> 8) as u8, tone as u8]);
    let hair = dyes(Part::Hair);
    let flush = [skin[0] * 0.92, skin[1] * 0.55, skin[2] * 0.52];
    paint(
        Slot::Skin,
        Material::new([skin, flush, hair[0]], Weave::Visage),
    );
    paint(
        Slot::Hair,
        Material::new([hair[0], hair[1], hair[0]], Weave::Locks),
    );

    // White of the eye, iris, pupil.
    let eye = [
        [0.50, 0.46, 0.44],
        [0.105, 0.085, 0.055],
        [0.006, 0.006, 0.007],
    ];
    paint(Slot::Eye, Material::new(eye, Weave::Eye));
    let [main, _, trim] = dyes(Part::Headwear);
    let vents = shade(RUBBER, 0.8);
    paint(
        Slot::Head,
        plastic([main, vents, shade(main, 0.45)]).gloss(0.42),
    );
    paint(
        Slot::HeadTrim,
        Material::plain(shade(trim, 0.7), Weave::Fleece)
            .gloss(0.05)
            .folds(0.),
    );
    let [lens, frame, strap] = dyes(Part::Eyewear);
    paint(
        Slot::Lens,
        Material::new([lens, frame, strap], Weave::Mirror),
    );
    paint(Slot::Frame, plastic([frame, strap, lens]).gloss(0.3));
    paint(
        Slot::Strap,
        Material::new([strap, strap, frame], Weave::Knit).folds(0.),
    );
    paint(
        Slot::Face,
        Material::of(look.part(Part::Face), Weave::Fleece).folds(0.0015),
    );

    let jacket = look.part(Part::Jacket);
    let shell = |c| Material::of(c, Weave::Shell).folds(0.0042).gloss(0.09);
    paint(Slot::Jacket, shell(jacket).piping(0.002));
    paint(Slot::Hood, shell(jacket).piping(0.002));
    let [_, _, accent] = dyes(Part::Jacket);
    paint(
        Slot::Lining,
        Material::plain(shade(RUBBER, 1.3), Weave::Shell).folds(0.),
    );
    paint(
        Slot::Zip,
        Material::plain(shade(accent, 0.35), Weave::Smooth).gloss(0.2),
    );
    paint(
        Slot::Trousers,
        shell(look.part(Part::Trousers)).piping(0.002),
    );

    paint(
        Slot::Gloves,
        Material::of(look.part(Part::Gloves), Weave::Leather)
            .folds(0.002)
            .gloss(0.2)
            .piping(-1.),
    );
    let [shell, cuff, buckle] = dyes(Part::Boots);
    paint(Slot::BootShell, plastic([shell, RUBBER, cuff]).gloss(0.45));
    paint(Slot::BootCuff, plastic([cuff, RUBBER, shell]).gloss(0.45));
    paint(
        Slot::Buckle,
        plastic([buckle, shade(STEEL, 0.6), RUBBER])
            .gloss(0.6)
            .metal(0.55),
    );

    paint(
        Slot::Pack,
        Material::of(look.part(Part::Pack), Weave::Shell)
            .folds(0.0016)
            .gloss(0.08),
    );
    let [_, web, _] = dyes(Part::Pack);
    paint(
        Slot::PackTrim,
        Material::plain(shade(web, 0.8), Weave::Shell)
            .folds(0.)
            .gloss(0.15),
    );

    let skis = look.part(Part::Skis);
    let [main, second, trim] = dyes(Part::Skis);
    paint(
        Slot::SkiTop,
        Material::of(skis, Weave::Smooth)
            .gloss(0.42)
            .drawn(skis.style),
    );
    paint(Slot::SkiSide, plastic([trim, RUBBER, trim]).gloss(0.3));
    paint(Slot::SkiBase, plastic([RUBBER, second, main]).gloss(0.4));
    paint(
        Slot::Binding,
        plastic([RUBBER, shade(second, 0.7), trim]).gloss(0.35),
    );
    paint(
        Slot::Steel,
        Material::plain(STEEL, Weave::Smooth).gloss(0.8).metal(1.),
    );
    let [shaft, grip, basket] = dyes(Part::Poles);
    paint(
        Slot::PoleShaft,
        plastic([shaft, shade(shaft, 0.3), STEEL])
            .gloss(0.6)
            .metal(0.3),
    );
    paint(Slot::PoleGrip, plastic([grip, RUBBER, RUBBER]).gloss(0.12));
    paint(Slot::Basket, plastic([basket; 3]).gloss(0.3));

    // Patterns fit the piece that carries them.
    let mut spans = [(f32::MAX, f32::MIN); SLOTS];
    for v in &mesh.vertices {
        let (low, high) = &mut spans[usize::from(v.slot[0])];
        *low = low.min(v.position[1]);
        *high = high.max(v.position[1]);
    }
    for (slot, (material, (low, high))) in table.iter_mut().zip(spans).enumerate() {
        if slot == Slot::SkiTop as usize {
            material.fit_flat(ski.tail() as f32, ski.tip() as f32);
        } else if low < high {
            material.fit(low, high);
        }
    }
    table
}

#[cfg(test)]
mod tests {
    use super::super::look::Body;
    use super::*;
    use firn_sim::ski::SkiPreset;
    use glam::Vec3;

    const DRESSES: [Dress; 3] = [
        Dress {
            bare: false,
            ponytail: false,
        },
        Dress {
            bare: true,
            ponytail: false,
        },
        Dress {
            bare: true,
            ponytail: true,
        },
    ];

    fn made(body: Body, detail: Detail, dress: Dress) -> SkinMesh {
        let look = Look {
            body,
            ..Look::default()
        };
        let ski = SkiShape::preset(SkiPreset::AllMountain);
        let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
        build(&look, &skeleton, &ski, detail, dress).0
    }

    #[test]
    fn every_skier_keeps_to_the_budget() {
        for dress in DRESSES {
            let count = [Detail::Close, Detail::Near, Detail::Middle, Detail::Far]
                .map(|d| made(Body::default(), d, dress).indices.len() / 3);
            assert!((21_000..=31_000).contains(&count[0]), "{dress:?} {count:?}");
            assert!(
                count.windows(2).all(|w| w[1] * 10 < w[0] * 9),
                "{dress:?} {count:?}"
            );
        }
    }

    #[test]
    fn corners_are_sound() {
        for dress in DRESSES {
            let mesh = made(Body::default(), Detail::Near, dress);
            assert!(
                mesh.indices
                    .iter()
                    .all(|&i| (i as usize) < mesh.vertices.len())
            );
            for v in &mesh.vertices {
                let p = Vec3::from(v.position);
                assert!(
                    p.is_finite() && p.y > -0.2 && p.y < 2.0 && p.x.abs() < 0.95,
                    "{p}"
                );
                assert_eq!(v.weights.iter().map(|w| u32::from(*w)).sum::<u32>(), 255);
            }
        }
    }

    #[test]
    fn trousers_stay_inside_the_coat() {
        for girth in [0, 5, 10] {
            let form = Form::new(Body {
                build: girth,
                ..Body::default()
            });
            let coat = coat::Coat::new(&form, true, 0.);
            let trousers = trousers::Trousers::new(&form).make(&form, Detail::Near);
            for c in trousers.corners.iter().filter(|c| c.p.y > 0.935) {
                assert!(coat.away(c.p) < 0., "{} by {}", c.p, coat.away(c.p));
            }
        }
    }
}
