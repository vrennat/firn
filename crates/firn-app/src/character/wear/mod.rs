//! Turns a [`Look`] into a skinned mesh and its table of materials.
//!
//! Every part of the skier has a module here with a list of [`Style`]s: a name
//! and the function that makes it. A new helmet is a new function and a new
//! line at the end of the list in `headwear.rs`; nothing else changes.
//!
//! All pieces are cut from the [`Figure`], so they fit every body, and hang
//! from its field of weights, so that layers move together.

pub mod cloth;
pub mod figure;
pub mod material;

mod boots;
mod eyewear;
mod face;
mod gloves;
mod hair;
mod head;
mod headwear;
mod jacket;
mod pack;
pub mod plinth;
mod poles;
mod scarf;
mod skis;
mod trousers;

use super::look::{Choice, Look, Part, SKIN_TONES};
use super::skeleton::Skeleton;
use crate::mesh::SkinMesh;
use cloth::{Node, Surface};
use figure::{Figure, Trunk};
use firn_sim::ski::SkiShape;
use glam::Vec3;
use material::{Material, SLOTS, Slot, Weave};

/// The common description of everything that can be worn.
pub struct Style {
    pub name: &'static str,
    make: fn(&mut Maker<'_>),
}

pub fn styles(part: Part) -> &'static [Style] {
    match part {
        Part::Hair => hair::STYLES,
        Part::Headwear => headwear::STYLES,
        Part::Eyewear => eyewear::STYLES,
        Part::Face => face::STYLES,
        Part::Jacket => jacket::STYLES,
        Part::Trousers => trousers::STYLES,
        Part::Gloves => gloves::STYLES,
        Part::Boots => boots::STYLES,
        Part::Pack => pack::STYLES,
        Part::Scarf => scarf::STYLES,
        Part::Skis => skis::STYLES,
        Part::Poles => poles::STYLES,
    }
}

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
}

/// Colours and stuff of every slot, as the shader reads it.
pub type Table = [Material; SLOTS];

/// Works on one skier. The parts add their pieces and paint their slots.
pub(super) struct Maker<'a> {
    pub fig: Figure,
    pub skeleton: &'a Skeleton,
    pub look: Look,
    pub ski: &'a SkiShape,
    /// Outside of the jacket. What is worn over it lies on this.
    pub coat: Trunk,
    /// The same with the bulges of its quilting.
    pub outer: Trunk,
    pub detail: Detail,
    pub mesh: SkinMesh,
    pub table: Table,
}

impl Maker<'_> {
    pub fn choice(&self, part: Part) -> Choice {
        self.look.part(part)
    }

    /// Columns or rows at this level of detail.
    pub fn n(&self, near: usize) -> usize {
        match self.detail {
            Detail::Close => near,
            Detail::Near => (near * 3 / 4).max(4),
            Detail::Middle => (near * 5 / 9).max(4),
            Detail::Far => (near * 3 / 10).max(3),
        }
    }

    /// Whether small things such as buckles and laces are worth making.
    pub fn small(&self) -> bool {
        matches!(self.detail, Detail::Close | Detail::Near)
    }

    pub fn paint(&mut self, slot: Slot, material: Material) {
        self.table[slot as usize] = material;
    }

    pub fn add(&mut self, piece: &Surface) {
        piece.sew(&mut self.mesh);
    }

    /// A raised patch on the coat, such as a pocket. `at(u, v)` gives height
    /// and angle, both 0 to 1 over the patch.
    pub fn patch(
        &self,
        surface: &mut Surface,
        [rows, cols]: [usize; 2],
        lift: f32,
        at: impl Fn(f32, f32) -> (f32, f32),
        node: impl Fn(f32, f32, Vec3) -> Node,
    ) {
        let edge = |i: usize, n: usize| match i {
            0 => (0., 0.),
            _ if i == n - 1 => (1., 0.),
            _ => ((i as f32 - 0.8) / (n as f32 - 2.6), 1.),
        };
        let (y, a) = at(0.5, 0.5);
        let facing = self.coat.at(y).out(a);
        surface.sheet(rows, cols, facing, |r, c| {
            let ((v, up), (u, over)) = (edge(r, rows), edge(c, cols));
            let (y, angle) = at(u, v);
            let high = if up * over > 0. { lift } else { -0.004 };
            let p = self.coat.point(y, angle, high);
            let mut n = node(u, v, p);
            n.p = p;
            n.hold = self.fig.trunk_hold(p);
            if up * over == 0. {
                n.open *= 0.45;
            }
            n
        });
    }

    /// A line over the shoulder at a distance `x` from the middle, from height
    /// `ends[0]` in front to `ends[1]` behind: points on the coat and the
    /// directions out of it.
    pub fn over_shoulder(&self, x: f32, ends: [f32; 2], n: usize, lift: f32) -> Vec<(Vec3, Vec3)> {
        let f = &self.fig;
        let x = x * f.scale;
        let middle = Vec3::new(x, f.up(1.42), -0.015 * f.scale);
        let inside = |p: Vec3| {
            // Beside the collar, not up along it.
            if f.down(p.y) > jacket::NECKLINE {
                return false;
            }
            let slice = self.outer.at(p.y);
            let z = p.z - slice.z;
            let deep = if z > 0. { slice.front } else { slice.back };
            let power = 2. / slice.square;
            (p.x / slice.side).abs().powf(power) + (z / deep).abs().powf(power) < 1.
        };
        let toward = |y: f32, front: bool| {
            let y = f.up(y);
            let p = self.outer.at(y).at(self.outer.angle(y, x, front));
            (p.y - middle.y).atan2(if front {
                p.z - middle.z
            } else {
                middle.z - p.z
            })
        };
        let (from, to) = (
            toward(ends[0], true),
            std::f32::consts::PI - toward(ends[1], false),
        );
        (0..n)
            .map(|i| {
                let a = cloth::mix(from, to, i as f32 / (n - 1) as f32);
                let way = Vec3::new(0., a.sin(), a.cos());
                // Fan out around the base of the collar, then return to the
                // chest. A straight line here runs right through the neck.
                let bend = cloth::step(0.32, 0.98, way.y);
                let origin = middle + Vec3::X * (0.031 * f.scale * x.signum() * bend);
                let (mut near, mut far) = (0.01, 0.4);
                for _ in 0..12 {
                    let at = (near + far) * 0.5;
                    if inside(origin + way * at) {
                        near = at;
                    } else {
                        far = at;
                    }
                }
                let out = (way + Vec3::X * x.signum() * 0.6 * way.y.max(0.)).normalize();
                (origin + way * near + out * lift, out)
            })
            .collect()
    }

    /// Tells every material how high its pieces reach.
    fn fit_patterns(&mut self) {
        let mut spans = [(f32::MAX, f32::MIN); SLOTS];
        for v in &self.mesh.vertices {
            let (low, high) = &mut spans[usize::from(v.slot[0])];
            *low = low.min(v.position[1]);
            *high = high.max(v.position[1]);
        }
        let [tail, tip] = [self.ski.tail() as f32, self.ski.tip() as f32];
        for (slot, (material, (low, high))) in self.table.iter_mut().zip(spans).enumerate() {
            if slot == Slot::SkiTop as usize {
                material.fit_flat(tail, tip);
            } else if low < high {
                material.fit(low, high);
            }
        }
    }

    /// Darkens what other parts of the body shade: chin, armpits, crotch and
    /// the insides of the legs. Balls stand in for the body.
    fn shade(&mut self) {
        let f = &self.fig;
        let s = f.scale;
        let mut balls = vec![
            (f.head + Vec3::new(0., 0.08, 0.) * f.small, 0.125 * f.small),
            (f.chest + Vec3::new(0., -0.05, 0.01) * s, 0.15 * s),
            (f.waist + Vec3::new(0., 0.04, 0.) * s, 0.14 * s),
            (f.waist + Vec3::new(0., -0.12, 0.) * s, 0.15 * s),
        ];
        for side in 0..2 {
            for (t, r) in [(0.35, 0.095), (0.7, 0.09), (1.05, 0.085), (1.5, 0.08)] {
                balls.push((f.along_leg(side, t), r * f.limb));
            }
            for (t, r) in [(0.3, 0.07), (0.8, 0.06), (1.4, 0.055)] {
                balls.push((f.along_arm(side, t), r * f.limb));
            }
        }
        if self.choice(Part::Pack).style > 0 {
            balls.push((f.chest + Vec3::new(0., -0.1, -0.21) * s, 0.13 * s));
        }
        for v in &mut self.mesh.vertices {
            let p = Vec3::from_array(v.position);
            if p.y < 0.2 {
                continue;
            }
            let n = Vec3::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into()) / 32767.;
            let mut lit = 1.;
            for &(c, r) in &balls {
                let to = c - p;
                let d2 = to.length_squared();
                // Not the ball that the spot itself belongs to.
                if d2 > r * r * 1.5 && d2 < r * r * 16. {
                    let facing = n.dot(to) / d2.sqrt();
                    lit *= 1. - (facing + 0.25).clamp(0., 1.) * r * r / d2 * 0.8;
                }
            }
            v.normal[3] = (f32::from(v.normal[3]) * lit) as i16;
        }
    }
}

/// A place on the jacket: where it is on the standing skier, the way out of the
/// body, and what holds it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Held {
    pub p: Vec3,
    pub out: Vec3,
    pub hold: cloth::Hold,
}

/// The jacket below the belt: rings of places from the top to the hem, each from
/// the front to the left and around, and the heights of both on the 1.80 m skier.
/// There is none when the jacket is tucked into a bib.
pub(super) fn skirt<const COLUMNS: usize, const ROWS: usize>(
    look: &Look,
    skeleton: &Skeleton,
) -> Option<([[Held; COLUMNS]; ROWS], [f32; 2])> {
    const TOP: f32 = 1.10;
    let style = look.part(Part::Jacket).style;
    if trousers::bib(look.part(Part::Trousers).style) && style == jacket::UNDER_BIB {
        return None;
    }
    let fig = Figure::new(skeleton, look.body);
    let coat = jacket::coat(&fig, style);
    let hem = jacket::hem(style);
    let rings = std::array::from_fn(|r| {
        let y = cloth::mix(TOP, hem, r as f32 / (ROWS - 1) as f32);
        let slice = coat.at(fig.up(y));
        std::array::from_fn(|c| {
            // The shader goes by the direction, which on a flat body is another
            // angle than that of the slice.
            let to = c as f32 / COLUMNS as f32 * std::f32::consts::TAU;
            let way = glam::Vec2::from_angle(to);
            let mut a = to;
            for _ in 0..24 {
                let p = slice.at(a);
                let now = glam::Vec2::new(p.z + 0.03 * fig.scale, p.x);
                a += 0.5 * now.angle_to(way);
            }
            let p = slice.at(a);
            Held {
                p,
                out: slice.out(a),
                hold: fig.coat_hold(p),
            }
        })
    });
    Some((rings, [TOP, hem]))
}

/// Only the materials, for a skier who changes colours and not clothes.
pub fn table(look: &Look, skeleton: &Skeleton, ski: &SkiShape, on_plinth: bool) -> Table {
    build(look, skeleton, ski, Detail::Far, on_plinth).1
}

/// Makes the skier: a mesh and the materials it uses.
pub fn build(
    look: &Look,
    skeleton: &Skeleton,
    ski: &SkiShape,
    detail: Detail,
    on_plinth: bool,
) -> (SkinMesh, Table) {
    let look = look.sanitized();
    let fig = Figure::new(skeleton, look.body);
    let coat = jacket::coat(&fig, look.part(Part::Jacket).style);
    let puff = jacket::puff(look.part(Part::Jacket).style) * fig.scale;
    let mut maker = Maker {
        fig,
        skeleton,
        look,
        ski,
        outer: Trunk(coat.0.iter().map(|s| s.grown(puff)).collect()),
        coat,
        detail,
        mesh: SkinMesh::default(),
        table: [Material::default(); SLOTS],
    };
    let tone = SKIN_TONES[usize::from(look.skin)];
    let skin = super::look::linear([(tone >> 16) as u8, (tone >> 8) as u8, tone as u8]);
    // Muted lips and cold alpine cheeks.
    let flush = [skin[0] * 0.85, skin[1] * 0.63, skin[2] * 0.59];
    let hair = look.part(Part::Hair).dyes[0].linear();
    maker.paint(Slot::Skin, Material::new([skin, flush, hair], Weave::Skin));
    for part in Part::ALL {
        (styles(part)[usize::from(look.part(part).style)].make)(&mut maker);
    }
    maker.shade();
    if on_plinth {
        plinth::make(&mut maker);
    }
    maker.fit_patterns();
    (maker.mesh, maker.table)
}

/// A style that is not there: no hat, no scarf.
fn nothing(_: &mut Maker<'_>) {}

#[cfg(test)]
mod tests;
