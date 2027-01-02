//! What the simulation and the renderer ask of a mountain.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::grind::Rail;
use crate::sim::Spawn;
use crate::snow::{ContactProfile, SurfaceDesc};
use crate::transition::{Shapes, Spot};

/// Undisturbed snow surface at a point. Tracks are stored separately, in
/// [`crate::snow::SnowTiles`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfacePoint {
    /// Height of the snow surface, m.
    pub height: f64,
    /// Height change per metre along world X.
    pub dhdx: f64,
    /// Height change per metre along world Z.
    pub dhdz: f64,
}

impl SurfacePoint {
    /// Upward unit normal.
    #[inline]
    pub fn normal(&self) -> DVec3 {
        DVec3::new(-self.dhdx, 1.0, -self.dhdz).normalize()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObstacleKind {
    Tree,
    Rock,
}

/// Something solid. Trunks and boulders have a vertical axis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Obstacle {
    pub kind: ObstacleKind,
    /// Base of a trunk, or centre of a rock.
    pub position: DVec3,
    /// Trunk or rock radius, m.
    pub radius: f64,
    /// Tree height, m. Unused for rocks.
    pub height: f64,
    /// Seed for the drawn shape.
    pub variant: u32,
}

impl Obstacle {
    /// `variant` of a part of something larger, such as a wall of a hut. The
    /// larger thing is drawn on its own, the part is only there to be hit.
    pub const PART: u32 = u32::MAX;

    /// A sphere for avoiding a larger rock. Only the planes returned
    /// by Terrain::rock_blocks determine contact with this rock.
    pub const BLOCK_PART: u32 = u32::MAX - 1;

    pub fn has_blocks(&self) -> bool {
        self.kind == ObstacleKind::Rock && self.variant == Self::BLOCK_PART
    }

    /// Whether it is a whole tree or rock, to be drawn where it stands.
    pub fn is_whole(&self) -> bool {
        self.variant != Self::PART && !self.has_blocks()
    }

    /// Centre line of the rounded volume. The tall boulder has a snow cap
    /// 1.35 radii above its centre. Scenery built of spheres keeps each one.
    pub(crate) fn axis(&self) -> [DVec3; 2] {
        let rise = match self.kind {
            ObstacleKind::Tree => self.height,
            ObstacleKind::Rock if self.is_whole() && self.variant % 3 == 1 => 0.35 * self.radius,
            ObstacleKind::Rock => 0.,
        };
        [self.position, self.position + DVec3::Y * rise]
    }
}

/// Response to a piece of scenery outside the static solid obstacle map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactKind {
    Foliage,
    Crust,
    Marker,
    Barrier,
}

/// Capsule between two world points. Equal endpoints make a sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub axis: [DVec3; 2],
    pub radius: f64,
    pub kind: ContactKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
}

impl Bounds {
    pub fn contains(&self, x: f64, z: f64) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z
    }
}

/// A liquid surface and the positive depth to its bed, in metres.
/// Basin numbers are local to the mountain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    pub level: f64,
    pub depth: f64,
    pub basin: u8,
}

/// One face of a convex rock block. A point lies inside the block when
/// its signed distance to every face is nonpositive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RockPlane {
    /// A point on the face, in world metres.
    pub point: DVec3,
    /// Outward unit normal.
    pub normal: DVec3,
}

/// A mountain. Implemented by the generated world and by the test hill.
///
/// `surface` must be continuous with a continuous gradient, because the ski
/// feels every crease. It is called tens of thousands of times a second.
pub trait Terrain {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint;

    fn water(&self, _x: f64, _z: f64) -> Option<Water> {
        None
    }

    /// Dry, skiable recovery points, in stable order for tied distances.
    fn shore(&self, _basin: u8) -> &[Spawn] {
        &[]
    }

    fn height(&self, x: f64, z: f64) -> f64 {
        self.surface(x, z).height
    }

    /// Mechanical properties of the undisturbed snow at a point, blended from
    /// neighbouring map nodes. Written in place so nothing is allocated.
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile);

    /// Appearance only. Cheaper than [`Terrain::profile`].
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc;

    /// Calls `visit` for each obstacle whose footprint is within `radius`.
    fn obstacles(&self, x: f64, z: f64, radius: f64, visit: &mut dyn FnMut(&Obstacle));

    /// Nearby solid walls in stable order. Vertices wind outwards.
    fn rock_faces(&self, _at: DVec3, _reach: f64, _visit: &mut dyn FnMut([DVec3; 3])) {}

    /// One visit per closed convex block within horizontal reach, in
    /// stable order. Overlapping blocks describe a single solid.
    fn rock_blocks(&self, _x: f64, _z: f64, _radius: f64, _visit: &mut dyn FnMut(&[RockPlane])) {}

    /// Yielding props, course fixtures and moving scenery at simulation time.
    /// Kept separate so foliage never blocks a restart or a camera.
    fn contacts(
        &self,
        _x: f64,
        _z: f64,
        _radius: f64,
        _time: f64,
        _visit: &mut dyn FnMut(Contact),
    ) {
    }

    /// Rails, boxes and logs to slide on, always in the same order.
    fn rails(&self) -> &[Rail] {
        &[]
    }

    /// Which of them can be within 40 m of a place on the level. A hill with
    /// hundreds answers with a few, and the order stays that of [`Self::rails`].
    fn rails_near(&self, _at: glam::DVec3) -> core::ops::Range<usize> {
        0..self.rails().len()
    }

    /// The same for whole trees and rocks only, see [`Obstacle::is_whole`]. For
    /// drawing, which looks much farther than a skier can hit.
    fn forest(&self, x: f64, z: f64, radius: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.obstacles(x, z, radius, &mut |o| {
            if o.is_whole() {
                visit(o)
            }
        });
    }

    fn bounds(&self) -> Bounds;

    /// Half pipes and other curved walls, already part of [`Terrain::surface`].
    fn shapes(&self) -> Option<&Shapes> {
        None
    }

    /// Where a point is in a pipe or on another curved wall.
    fn spot(&self, p: DVec3) -> Option<Spot> {
        self.shapes()?.spot(p)
    }

    /// The snow a point touches or would touch: a point of it and its normal.
    /// On a hill that is the snow straight below. A steep wall is nearer to the
    /// side, and under its lip the snow straight below is far away.
    fn touch(&self, p: DVec3) -> (DVec3, DVec3) {
        if let Some(spot) = self.spot(p) {
            return (spot.at, spot.normal);
        }
        let snow = self.surface(p.x, p.z);
        (p.with_y(snow.height), snow.normal())
    }

    /// Where a skier who has got to a point goes back to on ground made to be tried
    /// again. None leaves it to the skier's own last good place.
    fn again(&self, _x: f64, _z: f64) -> Option<Spawn> {
        None
    }

    /// How many times the free wind blows close to the snow: more over a ridge, less in
    /// the lee of one and among trees. `_from` is the compass bearing it comes from.
    fn openness(&self, _x: f64, _z: f64, _from: f64) -> f64 {
        1.0
    }

    /// Height of the valley floor, m, for a place with land around it. A test
    /// surface has none.
    fn valley(&self) -> Option<f64> {
        None
    }
}

/// What the weather model needs to know about a place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SiteParams {
    /// m above sea level.
    pub elevation: f64,
    /// Radians from horizontal.
    pub slope: f64,
    /// Compass bearing the slope faces, radians. 0 is north, PI/2 is east.
    pub aspect: f64,
    /// Wind exposure for the preset's main wind. -1 is a loaded lee slope,
    /// 0 is neutral, +1 is a scoured windward ridge.
    pub exposure: f64,
    /// Share of the sky covered by trees, 0 to 1.
    pub canopy: f64,
}
