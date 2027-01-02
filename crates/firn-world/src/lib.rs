//! The mountain of Firn. Positions are metres from the NW corner,
//! heights ASL.
#![forbid(unsafe_code)]
// See `clippy.toml`.
#![deny(clippy::disallowed_methods)]
pub use firn_sim;
pub mod course;
pub mod feel;
pub mod finishes;
mod generate;
#[cfg(not(target_arch = "wasm32"))]
mod horseshoe;
pub mod leaps;
mod markers;
mod miniature;
mod mountain;
pub mod rails;
pub mod rehearsal;
mod sample;
pub mod scenery;
mod shapes;
mod share;
pub mod stunt;
pub use finishes::{FinishGoal, GoalKind};
pub use generate::{Jump, Lip, Stamp};
pub use markers::Marker;
pub use miniature::{Cover, Miniature};
pub use mountain::{Descent, HOME, Mountain, Station, VALLEY, home};
pub use share::share;
use std::sync::Arc;

/// Native mountains offered alongside the public playtest. The builder
/// hashes mountain.rs into every saved world's identity.
pub fn other_mountains() -> &'static [Arc<Mountain>] {
    #[cfg(not(target_arch = "wasm32"))]
    return horseshoe::places();
    #[cfg(target_arch = "wasm32")]
    &[]
}

/// Only shipped places can be requested by settings, replays or a peer.
pub fn mountain(id: &str) -> Option<&'static Arc<Mountain>> {
    mountain::mountain(id).or_else(|| other_mountains().iter().find(|m| m.id == id))
}

/// Bare ground at posts 2 m apart, `n` to a side, and what was done to it at
/// posts 4 m apart, `m` to a side. Row-major, north to south.
pub struct Mountainside {
    mountain: Arc<Mountain>,
    ground: Vec<f32>,
    mask: Vec<u8>,
}
impl Mountainside {
    fn n(&self) -> usize {
        self.mountain.size / 2 + 1
    }
    fn m(&self) -> usize {
        self.mountain.size / 4 + 1
    }
}

mod cache;
mod maps;
mod snow;
mod water;
mod widths;
pub use cache::{WorldDecode, is_current};
use firn_sim::{
    grind::Rail,
    sim::Spawn,
    snow::{ContactProfile, SurfaceDesc},
    terrain::{Bounds, Contact, Obstacle, ObstacleKind, SurfacePoint, Terrain},
    transition::Shapes,
};
use glam::DVec3;
pub use maps::Land;
use sample::Sample;
pub use snow::WeatherBake;

#[derive(Clone, Debug)]
pub struct DropPoint {
    pub name: String,
    pub position: DVec3,
    /// Unit tangent pointing down the fall line.
    pub facing: DVec3,
}
pub struct World {
    side: Mountainside,
    land: Vec<Land>,
    lakes: water::Lakes,
    placement: maps::Placement,
    props: scenery::Props,
    grid: Vec<Sample>,
    snow: snow::Snow,
    drops: Vec<DropPoint>,
    rails: rails::Rails,
    finishes: Vec<FinishGoal>,
}
fn weights(x: f64, z: f64, step: f64, n: usize) -> [(usize, f64); 4] {
    let axis = |p: f64| {
        let t = (p / step).clamp(0., (n - 1) as f64);
        let i = (t as usize).min(n - 2);
        (i, t - i as f64)
    };
    let ((i, u), (j, v)) = (axis(x), axis(z));
    let k = j * n + i;
    [
        (k, (1. - u) * (1. - v)),
        (k + 1, u * (1. - v)),
        (k + n, (1. - u) * v),
        (k + n + 1, u * v),
    ]
}
impl World {
    /// Builds bare ground. Apply the chosen conditions before starting a run.
    pub fn build(mountain: &Arc<Mountain>) -> Result<Self, String> {
        Self::build_telling(mountain, &|_| {})
    }
    /// The same, and tells how far it is, up to 1.
    pub fn build_telling(mountain: &Arc<Mountain>, tell: &dyn Fn(f32)) -> Result<Self, String> {
        /// Share of the time that shaping the ground takes.
        const GROUND: f32 = 0.8;
        mountain.check_stored()?;
        let side = mountain.shape(&|done| tell(GROUND * done));
        #[cfg(not(target_arch = "wasm32"))]
        let side = if mountain.id == horseshoe::ID {
            let mut side = side;
            horseshoe::finish(&mut side);
            side
        } else {
            side
        };
        tell(GROUND);
        let world = Self::assemble(side);
        tell(1.);
        Ok(world)
    }
    fn assemble(side: Mountainside) -> Self {
        let mut world = Self::bare(side);
        world.furnish();
        world
    }
    /// Puts down rails, trees, rocks, scenery, drop points and finish portals.
    fn furnish(&mut self) {
        self.rails = rails::Rails::build(self);
        self.props = scenery::Props::build(self);
        self.placement = maps::Placement::build(self);
        self.update_drops();
        self.update_finishes();
        self.grade_landing();
    }
    /// Lifts the rails, scenery, drop points and finish portals onto new snow.
    fn settle(&mut self) {
        self.rails = rails::Rails::default();
        self.rails = rails::Rails::build(self);
        let mut props = std::mem::take(&mut self.props);
        props.settle(self);
        self.props = props;
        self.update_drops();
        self.update_finishes();
    }
    fn update_finishes(&mut self) {
        self.finishes = finishes::build(self);
        self.props.add_finish_contacts(&self.finishes);
    }
    fn update_drops(&mut self) {
        self.drops = (self.side.mountain.drops.iter())
            .map(|drop| {
                let (x, z) = drop.at;
                let s = self.surface(x, z);
                let fall = -DVec3::Y + s.normal() * s.normal().y;
                let facing = match drop.facing {
                    Some(bearing) => {
                        let bearing = bearing.to_radians();
                        let (east, north) =
                            (firn_sim::math::sin(bearing), firn_sim::math::cos(bearing));
                        DVec3::new(east, 0., -north).reject_from(s.normal())
                    }
                    None => fall,
                };
                let facing = facing.normalize_or(DVec3::Z);
                DropPoint {
                    name: drop.name.clone(),
                    position: DVec3::new(x, s.height, z),
                    facing,
                }
            })
            .collect()
    }
    /// What this was built from.
    pub fn mountain(&self) -> &Arc<Mountain> {
        &self.side.mountain
    }
    /// Length of each side, m.
    pub fn size(&self) -> f64 {
        self.side.mountain.size as f64
    }
    fn nearest(&self, x: f64, z: f64) -> usize {
        let m = self.side.m();
        let index = |v: f64| ((v * 0.25).round() as usize).min(m - 1);
        index(z) * m + index(x)
    }
    /// Heights every 2 m, `posts()` to a row, west to east and north to south.
    pub fn ground(&self) -> &[f32] {
        &self.side.ground
    }
    pub fn posts(&self) -> usize {
        self.side.n()
    }
    pub fn land(&self, x: f64, z: f64) -> &Land {
        &self.land[self.nearest(x, z)]
    }
    pub fn groomed(&self, x: f64, z: f64) -> bool {
        self.side.mask[self.nearest(x, z)] & generate::GROOM != 0
    }
    pub fn piste(&self, x: f64, z: f64) -> bool {
        self.side.mask[self.nearest(x, z)] & generate::TRAIL != 0
    }
    pub fn drop_points(&self) -> &[DropPoint] {
        &self.drops
    }
    pub fn finishes(&self) -> &[FinishGoal] {
        &self.finishes
    }
    pub fn trees(&self) -> &[Obstacle] {
        &self.placement.trees
    }
    pub fn rocks(&self) -> &[Obstacle] {
        &self.placement.rocks
    }
    /// Calls `visit` with the foot and the height of everything that stands within
    /// `r`: trees, rocks and scenery.
    pub fn sights(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(DVec3, f64)) {
        self.placement.visit(x, z, r, &mut |o| {
            let height = match o.kind {
                ObstacleKind::Tree => o.height,
                ObstacleKind::Rock => o.radius,
            };
            visit(o.position, height)
        });
        self.props
            .things(x, z, r, &mut |t| visit(t.position, t.size));
    }
    /// Calls `visit` for every piece of scenery that stands within `r`.
    pub fn things(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&scenery::Thing)) {
        self.props.things(x, z, r, visit)
    }
    /// The settled slab beneath the snow on The Perch.
    pub fn perch_rock(&self) -> Option<&scenery::Thing> {
        self.props.perch_rock()
    }
    /// Where the thing stands that a skier touched at `p`, the middle of one of its
    /// contacts. None for what is no scenery, such as a tree.
    pub fn foot(&self, p: DVec3) -> Option<DVec3> {
        let mut foot = None;
        self.things(p.x, p.z, 6., &mut |t| {
            t.contacts(|c| {
                if c.axis[0].midpoint(c.axis[1]).distance_squared(p) < 1e-6 {
                    foot = Some(t.position);
                }
            });
        });
        foot
    }
    pub fn ropes(&self) -> &[scenery::Rope] {
        &self.props.ropes
    }
    /// Birds, with the snow below the middle of their circles.
    pub fn flocks(&self) -> &[(scenery::Flock, DVec3)] {
        &self.props.flocks
    }
    /// Chimneys with a fire under them, and the size of the smoke.
    pub fn smoke(&self) -> &[(DVec3, f64)] {
        &self.props.smoke
    }
    /// The snow mesh follows snow-covered terraces. A thin boarding deck
    /// has its own mesh. Sampling its step on the snow grid makes teeth.
    pub fn snow_bed(&self, x: f64, z: f64) -> SurfacePoint {
        self.ground_at(x, z, false)
    }
    #[inline]
    fn ground_at(&self, x: f64, z: f64, platforms: bool) -> SurfacePoint {
        let hill = sample::sample(&self.grid, self.side.n(), x, z);
        let mut point = self.side.mountain.curved.over(hill, x, z);
        self.rails.heap(x, z, &mut point);
        if platforms
            && let Some(cap) = self.props.perch(x, z)
            && cap.height > point.height
        {
            return cap;
        }
        if let Some(height) = self.props.deck_at(x, z, platforms)
            && height > point.height
        {
            point = SurfacePoint {
                height,
                dhdx: 0.,
                dhdz: 0.,
            };
        }
        point
    }
}
impl Terrain for World {
    fn water(&self, x: f64, z: f64) -> Option<firn_sim::terrain::Water> {
        self.lakes.sample(self, x, z)
    }
    fn shore(&self, basin: u8) -> &[Spawn] {
        self.lakes.shore(basin)
    }

    #[inline]
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.ground_at(x, z, true)
    }
    fn rock_blocks(
        &self,
        x: f64,
        z: f64,
        radius: f64,
        visit: &mut dyn FnMut(&[firn_sim::terrain::RockPlane]),
    ) {
        self.props.rock_blocks(x, z, radius, visit);
    }
    fn rock_faces(&self, at: DVec3, reach: f64, visit: &mut dyn FnMut([DVec3; 3])) {
        let Some(slab) = self.perch_rock() else {
            return;
        };
        if (at - slab.position).with_y(0.).length_squared() > (1.6 * slab.size + reach).powi(2) {
            return;
        }
        for &[a, b, c] in &self.props.faces {
            let near = at.clamp(a.min(b).min(c), a.max(b).max(c));
            if near.distance_squared(at) <= reach * reach {
                visit([a, b, c]);
            }
        }
    }

    fn touch(&self, p: DVec3) -> (DVec3, DVec3) {
        if let Some(spot) = self.spot(p) {
            return (spot.at, spot.normal);
        }
        let mut snow = self.surface(p.x, p.z);
        // A ski under a cornice meets its side, not the snow overhead.
        if p.y < snow.height - 0.45 && self.props.perch(p.x, p.z).is_some() {
            snow = self.snow_bed(p.x, p.z);
        }
        (p.with_y(snow.height), snow.normal())
    }

    fn openness(&self, x: f64, z: f64, from: f64) -> f64 {
        let m = self.side.m();
        let bearing = (from * 8. / std::f64::consts::TAU).round().rem_euclid(8.) as usize;
        let cell = |v: f64| {
            let v = (v * 0.25).clamp(0., (m - 1) as f64);
            let i = (v as usize).min(m - 2);
            (i, v - i as f64)
        };
        let ((i, u), (j, v)) = (cell(x), cell(z));
        let at = |i: usize, j: usize| {
            let land = &self.land[j * m + i];
            let open = f64::from(land.exposure[bearing]) / 127.;
            let relief = if open > 0. { 0.35 * open } else { 0.55 * open };
            (1. + relief) * (1. - 0.6 * f64::from(land.tree_density).min(1.))
        };
        let row = |j| at(i, j) * (1. - u) + at(i + 1, j) * u;
        row(j) * (1. - v) + row(j + 1) * v
    }
    fn rails(&self) -> &[Rail] {
        &self.rails.all
    }
    fn shapes(&self) -> Option<&Shapes> {
        let shapes = &self.side.mountain.curved;
        (!shapes.list.is_empty()).then_some(shapes)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        if self.props.deck(x, z).is_some() {
            out.clone_from(&self.snow.deck);
            return;
        }
        let p = self.snow.parts(x, z);
        if p.iter().all(|q| std::ptr::eq(q.0, p[0].0)) {
            out.clone_from(p[0].0)
        } else {
            out.blend_from(&p)
        }
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        if self.props.deck(x, z).is_some() {
            return self.snow.deck.surface;
        }
        let parts = self.snow.parts(x, z);
        if parts.iter().all(|q| std::ptr::eq(q.0, parts[0].0)) {
            parts[0].0.surface
        } else {
            SurfaceDesc::blend(&parts.map(|(p, w)| (&p.surface, w as f32)))
        }
    }
    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: 0.,
            min_z: 0.,
            max_x: self.size(),
            max_z: self.size(),
        }
    }
    fn again(&self, x: f64, z: f64) -> Option<Spawn> {
        let mut courses = self.mountain().courses.iter();
        courses.find(|c| c.holds(x, z)).map(|c| c.spawn())
    }
    fn valley(&self) -> Option<f64> {
        Some(self.mountain().heights.0)
    }
    fn obstacles(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.placement.visit(x, z, r, visit);
        self.props.solids(x, z, r, visit)
    }
    fn contacts(&self, x: f64, z: f64, r: f64, time: f64, visit: &mut dyn FnMut(Contact)) {
        self.groomer_contacts(x, z, r, time, visit);
        self.props.contacts(x, z, r, time, visit)
    }
    fn forest(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.placement.visit(x, z, r, visit);
        self.props.trees(x, z, r, visit)
    }
}

#[cfg(test)]
mod tests;
