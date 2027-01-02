//! What stands on a mountain besides the forest and the loose rocks: groves,
//! crags, huts, lifts, birds. A place lists it under `scenery`, by rule or one
//! by one. `docs/scenery.md` explains how.
mod contact;
pub mod dock;
mod groomer;
pub mod head;
pub mod hut;
mod night;
mod outcrop;
pub mod perch;
mod towers;
pub mod trunk;
pub use night::tiller_path;
pub mod granite;
pub mod rocks;
pub use contact::{FallenLog, SIGN_BOARDS, fallen_log, lumps, scree};

use crate::{
    Mountain, World,
    generate::{BUILT, GROOM, Run, noise},
    mountain::metres,
};
use firn_sim::{
    math::{Pcg32, cos, hypot, lerp, sin, smoothstep},
    snow::SnowPreset,
    terrain::{Contact, Obstacle, ObstacleKind, SurfacePoint, Terrain},
};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// Height and pitch of the snow on The Perch, in model coordinates.
/// A curved toe joins the straight takeoff without a step.
pub fn perch_cap(x: f64) -> (f64, f64) {
    let run = (1.5 - x).max(0.);
    let t = run.min(0.6);
    // Bury the toe in the approach. The bed at this end sits just
    // below the foot at the centre of the stone.
    let u = (run / 0.4).min(1.);
    let rise = 0.016 + 0.024 * smoothstep(0., 1., u);
    (
        rise + 0.4 * (run - t + t * t / 1.2),
        -0.4 * t / 0.6 - 0.36 * u * (1. - u),
    )
}

/// Plants, rocks and ice are one metre high at size 1. Things people made have
/// their real size at size 1.
///
/// The number of a model seeds its shape, and its solids are fitted to that
/// shape. Keep the numbers as they are. A gap does no harm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Model {
    // Plants.
    Fir,
    Sapling,
    Dwarf,
    Bush,
    Straw,
    Snag,
    OldPine,
    Birch,
    Log,
    // Rock and ice.
    Crag = 10,
    Fin,
    Needle,
    Chalk,
    PerchRock,
    Icefall = 15,
    Serac,
    // Shelter.
    Hut,
    RimeHut,
    Refuge,
    Barn,
    Chalet,
    Church,
    // Signs of people.
    Mast = 24,
    Cairn,
    Cross,
    Sign,
    Pole,
    Lantern,
    PaperLantern,
    // Lifts.
    Station = 34,
    Chair = 36,
    GondolaTower = 38,
    Cabin,
    /// A few lumps that the wind broke out of the crust.
    Lumps,
    Floodlight,
    Groomer,
    WestDock,
    EastDock,
    Icehouse,
    Sugarhouse,
    Crowbar,
    CrowbarHut,
}

/// A part of a model that stops a skier, in units of the model.
#[derive(Clone, Copy, Debug)]
pub enum Solid {
    /// Upright and round: x, z, radius, height.
    Post(f64, f64, f64, f64),
    /// x, y, z, radius.
    Ball(f64, f64, f64, f64),
}

impl Model {
    /// Two boarding decks flanking a through lane on snow.
    pub fn has_platforms(self) -> bool {
        matches!(
            self,
            Self::WestDock | Self::EastDock | Self::Icehouse | Self::Sugarhouse | Self::Crowbar
        )
    }

    pub const ALL: [Self; 42] = {
        use Model::*;
        [
            Fir,
            Sapling,
            Dwarf,
            Bush,
            Straw,
            Snag,
            OldPine,
            Birch,
            Log,
            Crag,
            Fin,
            Needle,
            Chalk,
            PerchRock,
            Icefall,
            Serac,
            Hut,
            RimeHut,
            Refuge,
            Barn,
            Chalet,
            Church,
            Mast,
            Cairn,
            Cross,
            Sign,
            Pole,
            Lantern,
            PaperLantern,
            Station,
            Chair,
            GondolaTower,
            Cabin,
            Lumps,
            Floodlight,
            Groomer,
            WestDock,
            EastDock,
            Icehouse,
            Sugarhouse,
            Crowbar,
            CrowbarHut,
        ]
    };
    /// The leaning block on the second serac turns a square corner
    /// out past the round centre, most visibly where it meets a
    /// steep slope. The other mesh turns that corner inwards.
    pub fn serac_toe(self, variant: u32) -> Option<Solid> {
        (self == Self::Serac && variant % 2 == 1).then_some(Solid::Ball(0.517, 0., 0.173, 0.118))
    }

    /// Static solids. The forest, yielding props and lift carriers have their own shapes.
    /// For the jagged rocks this is only the room they need. What is hit is [`rocks::balls`].
    pub fn solids(self) -> &'static [Solid] {
        use Solid::{Ball, Post};
        match self {
            // A fir is an ordinary tree. The rest of this row bends or crumbles.
            Self::Fir | Self::Sapling | Self::Bush | Self::Straw | Self::Pole | Self::Lumps => &[],
            Self::Chair | Self::Cabin | Self::Groomer => &[],
            Self::Dwarf => &[Post(0., 0., 0.08, 0.75)],
            Self::Snag => &[Post(0., 0., 0.045, 0.9)],
            Self::OldPine => &[Post(0., 0., 0.035, trunk::ELBOW)],
            Self::Birch => &[Post(0., 0., 0.016, trunk::FORK.y)],
            Self::Log => &[
                Ball(-3.2, 0.25, 0., 0.33),
                Ball(-2.4, 0.25, 0., 0.33),
                Ball(-1.6, 0.25, 0., 0.33),
                Ball(-0.8, 0.25, 0., 0.33),
                Ball(0., 0.25, 0., 0.33),
                Ball(0.8, 0.25, 0., 0.33),
                Ball(1.6, 0.25, 0., 0.33),
                Ball(2.4, 0.25, 0., 0.33),
                Ball(3.2, 0.25, 0., 0.33),
            ],
            Self::Crag => &[
                Ball(-0.42, 0.22, 0., 0.46),
                Ball(0.42, 0.22, 0., 0.46),
                Ball(0., 0.3, 0., 0.56),
                Ball(0., 0.6, 0., 0.38),
                // Two loose stones in front of the main blocks.
                Ball(0.18, 0.17, 0.4, 0.22),
                Ball(-0.3, 0.12, 0.42, 0.16),
            ],
            Self::Fin => &[
                Ball(-0.62, 0.1, 0., 0.2),
                Ball(-0.31, 0.14, 0., 0.23),
                Ball(0., 0.14, 0., 0.24),
                Ball(0.31, 0.14, 0., 0.23),
                Ball(0.62, 0.1, 0., 0.2),
                Ball(0.54, 0.28, -0.09, 0.15),
                Ball(-0.3, 0.45, 0., 0.2),
                Ball(0., 0.5, 0., 0.2),
                Ball(0.3, 0.45, 0., 0.2),
                Ball(0., 0.75, 0., 0.18),
                Ball(0., 0.9, 0., 0.12),
            ],
            Self::Needle | Self::Chalk => &[
                Ball(0., 0., 0., 0.21),
                Ball(0., 0.2, 0., 0.18),
                Ball(0., 0.4, 0., 0.15),
                Ball(0., 0.6, 0., 0.13),
                Ball(0., 0.78, 0., 0.105),
                Ball(0., 0.93, 0., 0.08),
            ],
            // The slab has the same triangular walls as the mesh.
            Self::PerchRock => &[],
            // Each spring sits on a wider pedestal with the same centre
            // in plan. The pedestals overlap across both notches.
            Self::Icefall => &[
                Ball(-0.54, 0.48, 0.025, 0.32),
                Ball(-0.06, 0.58, 0.025, 0.39),
                Ball(0.46, 0.455, 0.025, 0.31),
                Ball(-0.54, 0.15, 0.025, 0.355),
                Ball(-0.06, 0.16, 0.025, 0.4),
                Ball(0.46, 0.15, 0.025, 0.36),
                Ball(-0.96, 0.11, -0.11, 0.285),
                Ball(0.94, 0.145, -0.085, 0.309),
                Ball(0.095, 0.115, -0.396, 0.4),
                Ball(0.766, 0.165, -0.37, 0.35),
            ],
            // The tower, the block that leans on it, and the two low ones.
            Self::Serac => &[
                Ball(-0.1, 0.12, 0., 0.34),
                Ball(-0.1, 0.42, 0., 0.33),
                Ball(-0.1, 0.68, 0., 0.29),
                Ball(0.32, 0.12, 0.04, 0.3),
                Ball(0.26, 0.36, 0.04, 0.27),
                Ball(-0.42, 0.14, 0.08, 0.25),
                Ball(0.12, 0.06, 0.36, 0.19),
            ],
            Self::Hut | Self::RimeHut => &[
                Post(-2.4, -1.1, 1.55, 4.5),
                Post(0., -1.1, 1.55, 5.),
                Post(2.4, -1.1, 1.55, 4.5),
                Post(-2.4, 1.1, 1.55, 4.5),
                Post(0., 1.1, 1.55, 5.),
                Post(2.4, 1.1, 1.55, 4.5),
            ],
            Self::Refuge => &[
                Post(-5.6, -1.9, 2.4, 9.),
                Post(-1.9, -1.9, 2.4, 9.),
                Post(1.9, -1.9, 2.4, 9.),
                Post(5.6, -1.9, 2.4, 9.),
                Post(-5.6, 1.9, 2.4, 9.),
                Post(-1.9, 1.9, 2.4, 9.),
                Post(1.9, 1.9, 2.4, 9.),
                Post(5.6, 1.9, 2.4, 9.),
            ],
            Self::Barn => &[
                Post(-1.5, -0.9, 1.3, 4.),
                Post(1.5, -0.9, 1.3, 4.),
                Post(-1.5, 0.9, 1.3, 4.),
                Post(1.5, 0.9, 1.3, 4.),
            ],
            Self::Chalet => &[
                Post(-2.6, -1.8, 2.2, 7.),
                Post(2.6, -1.8, 2.2, 7.),
                Post(0., 0., 2.6, 8.),
                Post(-2.6, 1.8, 2.2, 7.),
                Post(2.6, 1.8, 2.2, 7.),
            ],
            Self::Church => &[
                Post(-6.4, 0., 2.6, 19.),
                Post(-3., 0., 3.1, 8.),
                Post(0., 0., 3.1, 8.),
                Post(3., 0., 3.1, 8.),
                Post(5.6, 0., 3., 8.),
            ],
            // Lattice tower and the equipment shed next to it.
            Self::Mast => &[Post(0., 0., 0.95, 30.), Post(2.2, -1.8, 1.12, 2.45)],
            Self::Cairn => &[Ball(0., 0.2, 0., 0.7), Ball(0., 0.9, 0., 0.45)],
            Self::Cross => &[Post(0., 0., 0.14, 4.6), Ball(0., 0., 0., 0.7)],
            Self::Sign => &[Post(0., 0., 0.075, 2.8)],
            Self::Lantern => &[Post(0., 0., 0.085, 2.9)],
            Self::PaperLantern => &[Post(0., 0., 0.05, 1.9)],
            Self::WestDock => &dock::POSTS,
            Self::EastDock | Self::Icehouse | Self::Sugarhouse | Self::Crowbar => &head::POSTS,
            Self::CrowbarHut => &[],
            Self::Station => &[
                Post(-STATION_POST, -2.6, 0.35, 6.),
                Post(STATION_POST, -2.6, 0.35, 6.),
                Post(-STATION_POST, 2.6, 0.35, 6.),
                Post(STATION_POST, 2.6, 0.35, 6.),
                Post(3.6, -3.8, 1.7, 3.4),
            ],
            Self::Floodlight => &[Post(0., 0., 0.26, 10.)],
            Self::GondolaTower => &[Post(0., 0., 0.75, 20.)],
        }
    }
    /// Clear ground around it, in units of the model, where no tree grows.
    fn room(self) -> f64 {
        match self {
            Self::WestDock => dock::PAD,
            Self::EastDock => head::EAST_DOCK.pad(),
            Self::Icehouse => head::ICEHOUSE.pad(),
            Self::Sugarhouse => head::SUGARHOUSE.pad(),
            Self::Crowbar => head::CROWBAR.pad(),
            Self::CrowbarHut => 4.5,
            Self::Refuge | Self::Church => 13.,
            Self::Hut | Self::RimeHut | Self::Chalet | Self::Station => 8.5,
            Self::Barn | Self::Mast | Self::Groomer => 5.,
            Self::Icefall | Self::PerchRock => 1.6,
            Self::Crag | Self::Fin => 1.1,
            Self::Needle | Self::Chalk | Self::OldPine => 0.55,
            _ => {
                if self.solids().is_empty() {
                    0.
                } else {
                    2.5
                }
            }
        }
    }
    /// Half of the length and width of what touches the ground, in units of the
    /// model. Nothing for what hangs and for a tower, which is one deep post.
    pub(crate) fn foot(self) -> DVec2 {
        let (x, z) = match self {
            Self::Fir | Self::Sapling | Self::Chair | Self::Cabin => (0., 0.),
            Self::GondolaTower => (0., 0.),
            Self::Snag | Self::OldPine | Self::Birch => (0.07, 0.07),
            Self::Sign | Self::Pole | Self::Lantern | Self::PaperLantern => (0.1, 0.1),
            Self::Floodlight => (0.26, 0.26),
            Self::Groomer => (2.5, 4.2),
            Self::Dwarf => (0.6, 0.3),
            Self::Bush | Self::Straw => (0.28, 0.28),
            Self::Log => (4., 0.85),
            Self::Crag => (0.97, 0.67),
            Self::Fin => (0.9, 0.4),
            Self::Needle | Self::Chalk => (0.28, 0.25),
            Self::PerchRock => (1.5, 0.36),
            Self::Icefall => (1.3, 1.27),
            Self::Serac => (0.76, 0.5),
            Self::Lumps => (5.2, 2.45),
            Self::Hut | Self::RimeHut => (4., 2.4),
            Self::Refuge => (7.5, 10.4),
            Self::Barn => (2.7, 2.),
            Self::Chalet => (4.8, 4.),
            Self::Church => (9.1, 3.2),
            Self::Mast => (12., 12.),
            Self::Cairn => (1., 0.9),
            Self::Cross => (1., 1.),
            Self::Station => (4.8, 5.),
            Self::WestDock => (6.2, 16.),
            Self::EastDock => head::EAST_DOCK.foot(),
            Self::Icehouse => head::ICEHOUSE.foot(),
            Self::Sugarhouse => head::SUGARHOUSE.foot(),
            Self::Crowbar => head::CROWBAR.foot(),
            Self::CrowbarHut => (2.85, 2.10),
        };
        DVec2::new(x, z)
    }
    /// Whether it lies on the slope. Everything else stands upright on it.
    pub fn lies(self) -> bool {
        matches!(self, Self::Log | Self::Lumps | Self::Dwarf | Self::Groomer)
    }
    /// The mouth of its chimney, if somebody keeps a fire there.
    fn chimney(self) -> Option<DVec3> {
        match self {
            Self::Refuge => Some(DVec3::new(3.8, 11.4, -1.2)),
            Self::Hut => Some(DVec3::new(1.9, 5.4, -0.9)),
            Self::Chalet => Some(DVec3::new(2.6, 9., -1.)),
            _ => None,
        }
    }
    /// Half of the level ground that is dug out for it, in units of the model.
    pub(crate) fn pad(self) -> Option<f64> {
        Some(match self {
            Self::WestDock => dock::PAD,
            Self::EastDock => head::EAST_DOCK.pad(),
            Self::Icehouse => head::ICEHOUSE.pad(),
            Self::Sugarhouse => head::SUGARHOUSE.pad(),
            Self::Crowbar => head::CROWBAR.pad(),
            Self::CrowbarHut => 4.5,
            Self::Refuge => 10.,
            Self::Church => 9.,
            Self::Chalet => 5.5,
            Self::Hut | Self::RimeHut | Self::Station => 4.5,
            Self::Barn => 3.5,
            _ => return None,
        })
    }
    /// Farthest any solid part reaches from the middle, in units of the model.
    fn reach(self) -> f64 {
        if self == Self::Log {
            // The roots reach up to 4 m along the trunk and 0.9 m across it.
            return 4.2;
        }
        let far = |s: &Solid| match *s {
            Solid::Post(x, z, r, _) | Solid::Ball(x, _, z, r) => hypot(x, z) + r,
        };
        self.solids().iter().map(far).fold(0., f64::max)
    }
}

/// Where something stands.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Spot {
    /// Metres east and south, like everything else.
    At(f64, f64),
    /// Number of the drop from 0, metres down its line, and metres to the left
    /// (+) or right of it, as for jumps.
    By(usize, usize, f64),
}

/// One thing put down by hand.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub what: Model,
    /// A second entrance in the uphill gable of the lodge.
    #[serde(default)]
    pub lift_entrance: bool,
    pub at: Spot,
    /// Which way its front looks, degrees to the right of straight down the line,
    /// or of south for a spot that is not beside a line.
    #[serde(default)]
    pub turn: f64,
    #[serde(default = "one")]
    pub size: f64,
    /// Metres it is set into the snow (or lifted, below zero).
    #[serde(default)]
    pub sink: f64,
}
/// The same thing again and again beside a line, on both sides if `side` is
/// given for both.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub what: Model,
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub every: usize,
    /// Metres left (+) or right of the line. More than one is taken in turn.
    pub sides: Vec<f64>,
    #[serde(default)]
    pub turn: f64,
    #[serde(default = "one")]
    pub size: f64,
}

/// Things strewn about by rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scatter {
    /// What, and how often each compared to the others.
    pub what: Vec<(Model, f64)>,
    /// How many to a hectare where they stand thickest.
    pub per_hectare: f64,
    pub size: (f64, f64),
    /// Height above the sea, m.
    #[serde(default = "anywhere")]
    pub height: (f64, f64),
    /// Steepness of the ground, degrees.
    #[serde(default = "any_slope")]
    pub slope: (f64, f64),
    /// From -1 on a crest swept by the wind to 1 in a hollow.
    #[serde(default = "any_shelter")]
    pub shelter: (f64, f64),
    /// Width of the groups they stand in, m, and the share of the ground that
    /// the groups cover.
    #[serde(default = "even")]
    pub groups: (f64, f64),
    /// Nearest to and farthest from the middle of a marked line, m.
    #[serde(default = "beyond")]
    pub off_line: (f64, f64),
}

/// Shapes of the snow beside a line, for light and shadow to fall on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// Round the lips between crossing runs, centre and radius in metres.
    Junction(Spot, f64),
    /// A crest: where its middle is, length, half width and height, m. It runs
    /// along the line, turned by some degrees, and is steep on the near side.
    Rib(Spot, f64, f64, f64, f64),
    /// A round, flat-topped rise: where, radius and height, m.
    Knoll(Spot, f64, f64),
    /// Staggered bumps on a run, centred at the spot. Length, half
    /// width and height from the trough to the crown in metres.
    Moguls(Spot, f64, f64, f64),
    /// Broad rollers to absorb or pump. Centre, count, spacing,
    /// half width and height in metres.
    Rollers(Spot, usize, f64, f64, f64),
    /// A winding bed beside a line: number of the drop, from and to along it,
    /// metres to the side, half width and depth. The far bank is undercut, the
    /// one toward the line a ramp.
    Creek(usize, usize, usize, f64, f64, f64),
}

/// The terminal at either end is independent of the mountain and cable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Terminal {
    #[default]
    Station,
    WestDock,
    EastDock,
    Icehouse,
    Sugarhouse,
    Crowbar,
}

impl Terminal {
    pub(crate) fn model(self) -> Model {
        match self {
            Self::Station => Model::Station,
            Self::WestDock => Model::WestDock,
            Self::EastDock => Model::EastDock,
            Self::Icehouse => Model::Icehouse,
            Self::Sugarhouse => Model::Sugarhouse,
            Self::Crowbar => Model::Crowbar,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lift {
    #[serde(default)]
    pub from_station: Terminal,
    #[serde(default)]
    pub to_station: Terminal,
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub towers: usize,
    /// Spacing along the cable and the first cabin's distance from its
    /// station at time zero, in metres. Offset neighbouring departures.
    #[serde(default = "usual_cabins")]
    pub cabins: (f64, f64),
    /// Height of the rope at a tower, m.
    pub height: f64,
    /// First and last mast (one-based), and extra metres above a hollow.
    #[serde(default)]
    pub raised: Option<(usize, usize, f64)>,
    /// Minimum distance from marked lines to the centre of a tower, m.
    /// By default follow the clearing requested by each piste.
    #[serde(default)]
    pub setback: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flock {
    pub at: Spot,
    /// Metres above the snow.
    pub height: f64,
    /// Of the circles they fly, m.
    pub radius: f64,
    pub birds: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scenery {
    pub scatter: Vec<Scatter>,
    pub places: Vec<Place>,
    /// Vacant slots in the original shape sequence. Keep the rest of the
    /// mountain and its collision geometry stable when removing a prop.
    pub variant_gaps: Vec<usize>,
    pub rows: Vec<Row>,
    pub shapes: Vec<Shape>,
    /// Ellipses of worked snow, in laying order. Centre, radii along
    /// and across the line in metres, and the pack under the skis.
    pub patches: Vec<(Spot, f64, f64, SnowPreset)>,
    pub lifts: Vec<Lift>,
    pub flocks: Vec<Flock>,
    /// Height of the drifts that the wind lays beside the marked lines, m.
    pub drifts: f64,
}

impl Scenery {
    /// `lengths` are those of the drops' lines, in steps of a metre.
    pub(crate) fn check(&self, lengths: &[usize], span: f64) -> Result<(), String> {
        let on = |line: usize, at: usize| lengths.get(line).is_some_and(|n| at + 2 < *n);
        let found = |s: &Spot| match *s {
            Spot::At(x, z) => x.is_finite() && z.is_finite(),
            Spot::By(line, at, side) => on(line, at) && side.is_finite(),
        };
        let bad = |what: &dyn std::fmt::Debug| Err(format!("scenery: {what:?} does not fit"));
        for s in &self.scatter {
            let spans = [s.size, s.height, s.slope, s.shelter, s.off_line];
            let shares = s.what.iter().all(|w| w.1 > 0.);
            if s.what.is_empty()
                || !shares
                || !(0.01..=2500.).contains(&s.per_hectare)
                || s.size.0 <= 0.
                || spans.iter().any(|(a, b)| a > b)
            {
                return bad(s);
            }
        }
        for p in &self.places {
            if !found(&p.at) || p.size <= 0. {
                return bad(p);
            }
        }
        for r in &self.rows {
            if r.from >= r.to || !on(r.line, r.to) || r.sides.is_empty() || r.size <= 0. {
                return bad(r);
            }
        }
        for s in &self.shapes {
            let fits = match s {
                Shape::Rib(at, length, width, _, _) => found(at) && *length > 0. && *width > 0.,
                Shape::Knoll(at, radius, _) | Shape::Junction(at, radius) => {
                    found(at) && *radius > 0. && radius.is_finite()
                }
                Shape::Moguls(at, length, width, height) => {
                    found(at)
                        && (12. ..=span).contains(length)
                        && (3. ..=span).contains(width)
                        && (0. ..=1.5).contains(height)
                }
                Shape::Rollers(at, count, spacing, width, height) => {
                    found(at)
                        && *count > 0
                        && *spacing >= 8.
                        && *spacing * *count as f64 <= span
                        && (3. ..=span).contains(width)
                        && (0. ..=3.).contains(height)
                }
                Shape::Creek(line, from, to, _, width, _) => {
                    from < to && on(*line, *to) && *width > 0.
                }
            };
            if !fits {
                return bad(s);
            }
        }
        let radius = |r: f64| r > 0. && r <= span;
        for patch @ (at, along, across, _) in &self.patches {
            if !found(at) || !radius(*along) || !radius(*across) {
                return bad(patch);
            }
        }
        for l in &self.lifts {
            let (spacing, lead) = l.cabins;
            if !spacing.is_finite()
                || spacing < 10.
                || !(0. ..spacing).contains(&lead)
                || l.from == l.to
                || l.height <= 5.
                || !l.setback.is_finite()
                || l.setback < 0.
            {
                return bad(l);
            }
        }
        for f in &self.flocks {
            if !found(&f.at) || f.radius <= 0. {
                return bad(f);
            }
        }
        Ok(())
    }
}

fn usual_cabins() -> (f64, f64) {
    (74., 9.)
}

fn one() -> f64 {
    1.
}
fn anywhere() -> (f64, f64) {
    (-1e4, 1e4)
}
fn any_slope() -> (f64, f64) {
    (0., 40.)
}
fn any_shelter() -> (f64, f64) {
    (-1., 1.)
}
fn even() -> (f64, f64) {
    (0., 1.)
}
fn beyond() -> (f64, f64) {
    (40., 1e4)
}

/// Something that stands on the mountain, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thing {
    pub model: Model,
    /// Its foot, on the snow.
    pub position: DVec3,
    /// Level direction in which its front looks.
    pub front: DVec2,
    pub size: f64,
    pub sink: f64,
    /// How far the snow falls away under it, m. What stands goes on down by as
    /// much below its foot. What lies is laid lower.
    pub root: f64,
    /// Rise per metre east and south of what lies on a slope.
    pub tilt: DVec2,
    /// Seed for the drawn shape.
    pub variant: u32,
}
impl Thing {
    /// Something upright on level snow. [`Self::settle`] fits it to a slope.
    pub fn new(model: Model, position: DVec3, front: DVec2, size: f64, variant: u32) -> Self {
        Self {
            model,
            position,
            front,
            size,
            sink: 0.,
            root: 0.,
            tilt: DVec2::ZERO,
            variant,
        }
    }
    /// A wind-bent fir that hardly reaches the chest gives way like the bushes.
    fn brushed(&self) -> bool {
        self.model == Model::Dwarf && self.size < 2.
    }
    fn turned(&self, x: f64, z: f64) -> DVec2 {
        let (s, c) = (-self.front.x, self.front.y);
        DVec2::new(x * c - z * s, x * s + z * c)
    }
    /// From the space of the model to where it is drawn on the mountain.
    pub fn point(&self, p: DVec3) -> DVec3 {
        let at = self.turned(p.x, p.z) * self.size;
        let mut y = p.y * self.size + at.dot(self.tilt) - self.sink;
        if self.model.lies() || p.y < 0. {
            y -= self.root;
        }
        self.position + DVec3::new(at.x, y, at.y)
    }
    /// Puts it on the snow, so that nothing of it hangs over the slope.
    pub fn settle(&mut self, height: &dyn Fn(f64, f64) -> f64) {
        let (x, z) = (self.position.x, self.position.z);
        self.position.y = height(x, z);
        (self.root, self.tilt) = (0., DVec2::ZERO);
        let half = self.model.foot();
        if half == DVec2::ZERO {
            return;
        }
        let snow = |a: f64, b: f64| {
            let at = self.turned(a * half.x, b * half.y) * self.size;
            (at, height(x + at.x, z + at.y))
        };
        let mut tilt = DVec2::ZERO;
        if self.model.lies() {
            for (a, b) in [(1., 0.), (0., 1.)] {
                let ((p, up), (q, down)) = (snow(a, b), snow(-a, -b));
                tilt += (p - q) * (up - down) / (p - q).length_squared();
            }
        }
        // Every metre, and of small things the corners and the middle.
        let steps = (half * self.size * 2.)
            .ceil()
            .clamp(DVec2::splat(2.), DVec2::splat(60.));
        let (n, m) = (steps.x as i32, steps.y as i32);
        let mut root = 0f64;
        for i in 0..=n {
            for j in 0..=m {
                let part = |k: i32, n: i32| 2. * f64::from(k) / f64::from(n) - 1.;
                let (at, snow) = snow(part(i, n), part(j, m));
                root = root.max(self.position.y - self.sink + at.dot(tilt) - snow);
            }
        }
        (self.root, self.tilt) = (root, tilt);
    }
}

/// Distance from the station centreline to the uprights inside the two cabin lanes.
pub const STATION_POST: f64 = 1.7;

/// Platform rails, centre and full dimensions in station space. The
/// opening between the two uprights faces the cabin door.
pub fn station_rails() -> impl Iterator<Item = (DVec3, DVec3)> {
    [-1.51, 1.51].into_iter().flat_map(|x| {
        [-1., 1.].into_iter().flat_map(move |end| {
            [
                (DVec3::new(x, 0.74, end * 0.84), DVec3::new(0.08, 1., 0.08)),
                (
                    DVec3::new(x, 1.23, end * 1.72),
                    DVec3::new(0.08, 0.08, 1.84),
                ),
            ]
        })
    })
}

/// Cable length behind the end of travel, to the drive housing in the station.
pub const STATION_LEAD: f64 = 1.9;

/// Metres from a station of a lift to its nearest tower.
pub const RAMP: f64 = 26.;
/// Most that a tower grows to carry its ropes over a rise, for one of 1 m.
const HIGHER: f64 = 0.6;
/// Height of a full-size gondola tower model up to its cable.
const TOWER: f64 = 18.;

/// Distance over which a grip turns from one cable segment to the next.
pub const GRIP_TURN: f64 = 0.9;

/// The evenly spaced cable samples can skip the sharp crest of a tower.
/// Keep every support on the line used by contacts, both meshes and moving grips.
pub fn gondola_line(posts: &[DVec3], samples: impl Iterator<Item = DVec3>) -> Vec<DVec3> {
    let along = (posts[posts.len() - 1] - posts[0]).with_y(0.);
    let mut line = Vec::with_capacity(posts.len() + samples.size_hint().0);
    let mut samples = samples.peekable();
    line.push(posts[0]);
    for &[a, b] in posts.array_windows() {
        while let Some(p) = samples.next_if(|p| (*p - b).dot(along) < 0.) {
            // A sample almost on a support would make two turns overlap.
            if p.distance_squared(a).min(p.distance_squared(b)) >= GRIP_TURN * GRIP_TURN {
                line.push(p);
            }
        }
        line.push(b);
    }
    line
}

/// How far a cabin reaches down from the ropes, m.
const HANG: f64 = 4.6;

/// A lift with its rope in place.
#[derive(Clone, Debug)]
pub struct Rope {
    /// The middle between both ropes at the stations and towers, from the bottom.
    pub posts: Vec<DVec3>,
    /// How far each of those is above the snow, m.
    tops: Vec<f64>,
    cabins: (f64, f64),
    /// Adjustment from the specified tower height, negative at a low ramp, m.
    raised: Vec<f64>,
    /// The buildings and towers for these posts in the scenery.
    supports: std::ops::Range<usize>,
}
impl Rope {
    /// Metres from the middle to either rope.
    pub const GAUGE: f64 = 3.4;
    /// A short lead-out can need a support before the main climb.
    fn at_loading_bay(&self, post: DVec3) -> bool {
        (post - self.posts[0]).with_y(0.).length_squared() < RAMP * RAMP * 0.25
    }
    fn adjust(&mut self, k: usize, metres: f64) {
        self.posts[k].y += metres;
        self.raised[k] += metres;
        self.tops[k] += metres;
    }
    /// Refit the drive to the snow on both lanes. Always start at the
    /// original heights, including when changing weather on the same lift.
    fn settle(&mut self, height: &dyn Fn(f64, f64) -> f64, things: &mut [Thing]) {
        for (post, top) in self.posts.iter_mut().zip(&self.tops) {
            post.y = height(post.x, post.z) + top;
        }
        let last = self.posts.len() - 1;
        for (end, next) in [(0, 1), (last, last - 1)] {
            let (a, b) = (self.posts[end], self.posts[next]);
            let run = (b - a).with_y(0.).length().max(0.01);
            let up = self.along() * if end == 0 { 1. } else { -1. };
            let side = DVec2::new(-up.y, up.x);
            // On a bank beyond the platform share the rise with the
            // adjacent mast. Never add pitch beyond a 1:1 ramp.
            let base = self.tops[next] - self.raised[next];
            let limit = if last > 1 {
                let tallest = height(b.x, b.z) + base * (1. + HIGHER);
                ((a.y + run).min(tallest) - b.y).max(0.)
            } else {
                0.
            };
            // Bound the sag even at the steepest new pitch. The cabin
            // can touch a bank with its bevel before its centre arrives.
            let span = hypot(run, (b.y - a.y).abs().max(run));
            let sag = self.sag(self.posts[end.min(next)], span);
            let (mut drive, mut mast) = (0_f64, 0_f64);
            for i in 0..=32 {
                let d = f64::from(i) * 0.5;
                if d > 0.8 * run {
                    break;
                }
                let t = d / run;
                let p = DVec2::new(a.x, a.z) + up * d;
                // The lower rim and sill, including yaw. Leave 7 cm
                // under the 4.45 m floor even at the edge of the box.
                let mut ground = f64::NEG_INFINITY;
                for lane in [-Self::GAUGE, Self::GAUGE] {
                    for x in [-1.05, 0., 1.05] {
                        for z in [-1.15, 0., 1.15] {
                            let q = p + side * (lane + x) + up * z;
                            ground = ground.max(height(q.x, q.y));
                        }
                    }
                }
                let need = ground + 4.52 + 4. * sag * t * (1. - t) - lerp(a.y, b.y, t);
                // At this point the drive contributes 1-t of its rise
                // and the tower t. The drive alone sets boarding height.
                drive = drive.max((need - t * limit) / (1. - t));
                if t > 0. {
                    mast = mast.max((need - (1. - t) * drive) / t);
                }
            }
            self.posts[end].y += drive;
            self.posts[next].y += mast.min(limit);
        }
        // Keep each drive housing and its approach rollers on the cable.
        // A support outside the playable square has no placed model.
        for k in [0, 1, last - 1, last] {
            let p = self.posts[k];
            if let Some(t) = things
                .iter_mut()
                .find(|t| t.position.x == p.x && t.position.z == p.z)
            {
                let seat = if t.model == Model::Station || t.model.has_platforms() {
                    4.6
                } else {
                    TOWER * t.size
                };
                t.sink = seat - (p.y - height(p.x, p.z));
            }
        }
    }
    /// Raises the towers where the ground between them comes too near to what
    /// hangs on the ropes. A skier passes under it, higher where a line crosses.
    fn lift_over(&mut self, lines: &Lines, height: &dyn Fn(f64, f64) -> f64, most: f64) {
        let aside = DVec2::new(-self.along().y, self.along().x) * Self::GAUGE;
        let last = self.posts.len() - 1;
        // Ease out of the loading bay before climbing to full tower height.
        // Keep the crossarms at their full width, shortening only the masts.
        let first = self.posts[1] - self.posts[0];
        if first.y > 0.6 * first.with_y(0.).length() {
            for k in 1..last.min(3) {
                let d = self.posts[k] - self.posts[0];
                let run = d.with_y(0.).length();
                // Gain half a metre above ground per metre out of the
                // station, enough to pass over the village finish arch.
                let top = self.tops[0] + 0.5 * run;
                let lower = (self.tops[k] - top.max(9.)).max(0.);
                self.adjust(k, -lower);
            }
        }
        // Where the summit rolls away behind the last tower, a full mast
        // can send the rope through the shoulder of a cabin. Leave room
        // for sag below the roof limit (1.90), then check the runs below.
        if last > 1 {
            let span = self.posts[last - 1] - self.posts[last];
            let excess = (span.y - 1.7 * span.with_y(0.).length()).max(0.);
            let room = (self.tops[last - 1] - 9.).max(0.);
            self.adjust(last - 1, -excess.min(room));
        }
        for _ in 0..24 {
            let mut start = 0.;
            for k in 0..last {
                let loading =
                    self.at_loading_bay(self.posts[k]) && (k == 0 || self.raised[k + 1] < most);
                let span = self.posts[k].distance(self.posts[k + 1]);
                let (mut worst, mut at) = (0., 0.);
                for i in 1..(span / 3.) as usize {
                    let distance = start + i as f64 * 3.;
                    if loading && distance < 5. {
                        continue; // Inside the station.
                    }
                    let p = self.point(distance);
                    for q in [DVec2::new(p.x, p.z) + aside, DVec2::new(p.x, p.z) - aside] {
                        let room = if lines.off(q.x, q.y) < OPEN + 4. {
                            6.
                        } else {
                            4.
                        };
                        // Cabins leave at platform height. Reach the full
                        // clearance by 30 m, with a little extra room for
                        // the leading edge of a cabin climbing a steep bank.
                        let room = lerp(0.65, room, (distance / 30.).min(1.));
                        let lack = height(q.x, q.y) + room + HANG - p.y;
                        if lack > worst {
                            (worst, at) = (lack, i as f64 * 3. / span);
                        }
                    }
                }
                if worst > 0. && (k > 0 || loading) && k + 1 < last {
                    for (post, share) in [(k, 1. - at), (k + 1, at)] {
                        if loading && post == k {
                            continue;
                        }
                        // Leave the station fixed. Beyond a short lead-out
                        // raise the far end first so the ramp stays gentle.
                        let lift = if loading { worst / at } else { worst * share };
                        let more = (lift + 0.05).min(most - self.raised[post]).max(0.);
                        self.adjust(post, more);
                    }
                }
                start += self.posts[k].distance(self.posts[k + 1]);
            }
        }
    }
    /// Level direction uphill.
    pub fn along(&self) -> DVec2 {
        let d = self.posts[self.posts.len() - 1] - self.posts[0];
        DVec2::new(d.x, d.z).normalize_or(DVec2::Y)
    }
    pub fn length(&self) -> f64 {
        self.posts.windows(2).map(|w| w[0].distance(w[1])).sum()
    }
    fn sag(&self, start: DVec3, span: f64) -> f64 {
        let sag = span * span * 0.0002;
        // Keep tension coming off the station, even where a piste
        // pushes the first usable support a long way uphill.
        if self.at_loading_bay(start) {
            sag.min(0.75)
        } else {
            sag
        }
    }
    /// The middle between the ropes `at` metres from the bottom.
    pub fn point(&self, mut at: f64) -> DVec3 {
        for w in self.posts.windows(2) {
            let span = w[0].distance(w[1]);
            if at <= span {
                let t = (at / span).clamp(0., 1.);
                let sag = self.sag(w[0], span);
                return w[0].lerp(w[1], t) - DVec3::Y * (4. * sag * t * (1. - t));
            }
            at -= span;
        }
        self.posts[self.posts.len() - 1]
    }
}

/// Every place on the marked lines and how far it is to the nearest.
pub(crate) struct Lines {
    m: usize,
    /// Metres to the nearest line, capped at `FAR`.
    off: Vec<f32>,
    /// 0 on the way in to a jump and where it lands, 1 a little away from there.
    free: Vec<f32>,
    /// Within the `clear` that a run asks for: nothing solid is strewn here.
    clear: Vec<bool>,
}
const FAR: f64 = 96.;
/// Room for a skier on either side of a line, m.
pub const OPEN: f64 = 12.5;
/// The same around the start of a drop, where also only `SPARSE` of all solid
/// things are strewn.
const WIDE: f64 = 60.;
const SPARSE: f64 = 0.3;
impl Lines {
    pub fn new(mountain: &Mountain, m: usize) -> Self {
        let mut lines = Self {
            m,
            off: vec![FAR as f32; m * m],
            free: vec![1.; m * m],
            clear: vec![false; m * m],
        };
        let posts = |c: f64, r: f64| {
            (((c - r) / 4.).ceil().max(0.) as usize)..=(((c + r) / 4.) as usize).min(m - 1)
        };
        let ways = mountain.ways.iter().map(|w| metres(w.path[0], &w.path));
        // An itinerary is ink on the map. A new route between existing
        // banks must not move a drift, a tree or the snow.
        let drops = (0..mountain.drops.len())
            .filter(|&i| !mountain.drops[i].itinerary)
            .map(|i| mountain.route(i));
        let all: Vec<_> = drops
            .flat_map(|r| r.step_by(4))
            .chain(ways.flat_map(|w| w.step_by(4)))
            .collect();
        for (x, z) in all {
            for b in posts(z, FAR) {
                for a in posts(x, FAR) {
                    let d = hypot(a as f64 * 4. - x, b as f64 * 4. - z) as f32;
                    let best = &mut lines.off[b * m + a];
                    *best = best.min(d);
                }
            }
        }
        let drops = (0..mountain.drops.len()).filter_map(|i| {
            let run = mountain.drops[i].run?;
            Some((mountain.route(i).collect(), run))
        });
        let ways = mountain
            .ways
            .iter()
            .map(|w| (metres(w.path[0], &w.path).collect(), w.run));
        for (route, run) in drops.chain(ways).collect::<Vec<(Vec<_>, Run)>>() {
            for (at, &(x, z)) in route.iter().enumerate().step_by(4) {
                let Some(open) = run.open(at as f64) else {
                    break;
                };
                for b in posts(z, open) {
                    for a in posts(x, open) {
                        lines.clear[b * m + a] |=
                            hypot(a as f64 * 4. - x, b as f64 * 4. - z) <= open;
                    }
                }
            }
        }
        for jump in mountain.jumps() {
            let ((x, z), (dx, dz)) = mountain.lip(jump);
            for b in posts(z, 96.) {
                for a in posts(x, 96.) {
                    let (p, q) = (a as f64 * 4. - x, b as f64 * 4. - z);
                    let run = p * dx + q * dz;
                    let side = (p * dz - q * dx).abs() - 1.6 * jump.width - 3.;
                    let past = (-44. - run).max(run - 74.).max(0.);
                    let free = &mut lines.free[b * m + a];
                    let away = smoothstep(0., 16., hypot(past, side.max(0.)));
                    *free = free.min(away as f32);
                }
            }
        }
        lines
    }
    fn read(&self, map: &[f32], x: f64, z: f64) -> f64 {
        let near = crate::weights(x, z, 4., self.m);
        near.iter().map(|&(k, w)| w * f64::from(map[k])).sum()
    }
    /// Metres to the nearest line.
    pub fn off(&self, x: f64, z: f64) -> f64 {
        self.read(&self.off, x, z)
    }
    fn clear(&self, x: f64, z: f64) -> bool {
        let near = crate::weights(x, z, 4., self.m);
        near.iter().any(|&(k, w)| w > 0. && self.clear[k])
    }
    /// 0 on the way in to a jump or where it lands, 1 a little away from there.
    pub fn free(&self, x: f64, z: f64) -> f64 {
        self.read(&self.free, x, z)
    }
}

/// Direction of a line at a point along it, and the point.
pub(crate) fn beside(mountain: &Mountain, line: usize, at: usize, side: f64) -> (DVec2, DVec2) {
    let from = at.saturating_sub(12);
    let part: Vec<_> = mountain.route(line).skip(from).take(25).collect();
    let (Some(a), Some(b)) = (part.first(), part.last()) else {
        return (DVec2::ZERO, DVec2::Y);
    };
    let down = DVec2::new(b.0 - a.0, b.1 - a.1).normalize_or(DVec2::Y);
    let (x, z) = part[(at - from).min(part.len() - 1)];
    (DVec2::new(x + down.y * side, z - down.x * side), down)
}
impl Spot {
    /// The spot, and which way is down the line there.
    pub fn find(self, mountain: &Mountain) -> (DVec2, DVec2) {
        match self {
            Self::At(x, z) => (DVec2::new(x, z), DVec2::Y),
            Self::By(line, at, side) => beside(mountain, line, at, side),
        }
    }
}
/// `down` turned to the right by some degrees, for someone looking down.
pub(crate) fn turned(down: DVec2, degrees: f64) -> DVec2 {
    let a = degrees.to_radians();
    let right = DVec2::new(-down.y, down.x);
    down * cos(a) + right * sin(a)
}

const BIN: f64 = 32.;

/// Everything from a [`Scenery`], put down on one mountain.
#[derive(Default)]
pub(crate) struct Props {
    night_shift: bool,
    pub things: Vec<Thing>,
    /// Indices of the few buildings with a walkable snow deck.
    decks: Vec<usize>,
    slab: Option<usize>,
    pub(crate) faces: Vec<[DVec3; 3]>,
    /// What a skier can hit.
    pub solids: Vec<Obstacle>,
    pub ropes: Vec<Rope>,
    /// Feet of flocks on the snow.
    pub flocks: Vec<(Flock, DVec3)>,
    /// Chimneys with a fire under them, and the size of the smoke.
    pub smoke: Vec<(DVec3, f64)>,
    /// Circles that the forest keeps out of, and strips under lifts.
    rooms: Vec<(DVec2, f64)>,
    side: usize,
    bins: Vec<Vec<u32>>,
    solid_bins: Vec<Vec<u32>>,
    contact_bins: Vec<Vec<Contact>>,
    reach: f64,
    /// Those of the solids that are whole trees, drawn with the forest.
    tree_bins: Vec<Vec<u32>>,
    widest: f64,
    granite_radius: f64,
}

impl Props {
    /// Puts everything on the bare ground of `world`.
    pub fn build(world: &World) -> Self {
        let mountain = world.mountain();
        let (size, seed) = (world.size(), mountain.seed);
        let height = &|x, z| world.height(x, z);
        let scenery = &mountain.scenery;
        let side = (size / BIN) as usize;
        let mut p = Self {
            side,
            bins: vec![vec![]; side * side],
            contact_bins: vec![vec![]; side * side],
            solid_bins: vec![vec![]; side * side],
            tree_bins: vec![vec![]; side * side],
            ..Self::default()
        };
        let mut rng = Pcg32::new(seed, 91);
        let mut variants = (0..).filter_map(|slot| {
            let shape = rng.next_u32() >> 1;
            (!scenery.variant_gaps.contains(&slot)).then_some(shape)
        });
        let inside = |p: DVec2| p.min_element() > 2. && p.max_element() < size - 2.;
        let mut put = |p: &mut Self, model: Model, at: DVec2, front, size, sink| {
            if !inside(at) {
                return;
            }
            p.rooms.push((at, model.room() * size));
            let position = DVec3::new(at.x, 0., at.y);
            // Equipment has one shape. Parking it must not reroll the
            // scenery and its matching collision shapes further down.
            let variant = if model == Model::Groomer {
                0
            } else {
                variants.next().unwrap()
            };
            p.things.push(Thing {
                sink,
                ..Thing::new(model, position, front, size, variant)
            });
        };
        let lines = Lines::new(mountain, world.side.m());
        for place in &scenery.places {
            let (at, down) = place.at.find(mountain);
            let index = p.things.len();
            put(
                &mut p,
                place.what,
                at,
                turned(down, place.turn),
                place.size,
                place.sink,
            );
            if place.what == Model::Refuge
                && let Some(thing) = p.things.get_mut(index)
            {
                thing.variant = u32::from(place.lift_entrance);
            }
        }
        for row in &scenery.rows {
            for (k, at) in (row.from..row.to).step_by(row.every.max(1)).enumerate() {
                let side = row.sides[k % row.sides.len()];
                let (at, down) = beside(mountain, row.line, at, side);
                // A row leaves a gap where a jump starts and lands.
                if !row.what.solids().is_empty() && lines.free(at.x, at.y) < 0.6 {
                    continue;
                }
                put(&mut p, row.what, at, turned(down, row.turn), row.size, 0.);
            }
        }
        for lift in &scenery.lifts {
            p.string(lift, &lines, &mut put, height);
        }
        // The four-metre grid can miss the last three metres of a run.
        // Keep its actual end clear, including where the piste curves.
        let finishes: Vec<_> = (0..mountain.drops.len())
            .filter(|&i| !mountain.drops[i].itinerary)
            .filter_map(|i| mountain.route(i).last())
            .chain(mountain.ways.iter().filter_map(|w| w.path.last().copied()))
            .map(DVec2::from)
            .collect();
        for (i, rule) in scenery.scatter.iter().enumerate() {
            p.strew(
                rule,
                seed ^ (0x51 * (i as u64 + 1)),
                world,
                &lines,
                &finishes,
            );
        }
        for f in &scenery.flocks {
            let (at, _) = f.at.find(mountain);
            p.flocks
                .push((*f, DVec3::new(at.x, height(at.x, at.y), at.y)));
        }
        for (k, t) in p.things.iter_mut().enumerate() {
            if granite::shapes(t.model) != 0 {
                outcrop::fit(t, mountain);
                p.granite_radius = p.granite_radius.max(t.size);
            }
            p.bins[bin(side, t.position)].push(k as u32);
        }
        p.stand(world);
        p
    }
    /// Towers, stations and ropes of a lift.
    fn string(
        &mut self,
        lift: &Lift,
        lines: &Lines,
        put: &mut impl FnMut(&mut Self, Model, DVec2, DVec2, f64, f64),
        height: &dyn Fn(f64, f64) -> f64,
    ) {
        let (a, b) = (DVec2::from(lift.from), DVec2::from(lift.to));
        let up = (b - a).normalize_or(DVec2::NEG_Y);
        let (mut posts, mut tops) = (vec![], vec![]);
        let long = a.distance(b);
        let sites = towers::sites(long, lift.towers, |along| {
            let p = a + up * along;
            lines.off(p.x, p.y) > (OPEN + 2.).max(lift.setback)
                && (lift.setback > 0. || !lines.clear(p.x, p.y))
                && lines.free(p.x, p.y) > 0.9
        });
        if sites.len() != lift.towers {
            eprintln!(
                "lift {:?} to {:?} has room for {} of {} towers",
                lift.from,
                lift.to,
                sites.len(),
                lift.towers
            );
        }
        let last = sites.len() + 1;
        for (k, along) in std::iter::once(0.).chain(sites).chain([long]).enumerate() {
            let ends = k == 0 || k == last;
            let at = a + up * along;
            let top = if ends {
                4.6
            } else if let Some((first, last, extra)) = lift.raised
                && (first..=last).contains(&k)
            {
                lift.height + extra
            } else {
                lift.height
            };
            tops.push(top);
            posts.push(DVec3::new(at.x, height(at.x, at.y) + top, at.y));
        }
        let mut rope = Rope {
            cabins: lift.cabins,
            raised: vec![0.; tops.len()],
            posts,
            tops,
            supports: self.things.len()..self.things.len(),
        };
        rope.lift_over(lines, height, HIGHER * lift.height);
        let last = rope.posts.len() - 1;
        for (k, (post, raised)) in rope.posts.iter().zip(&rope.raised).enumerate() {
            let at = DVec2::new(post.x, post.z);
            if k == 0 || k == last {
                let front = if k == 0 { up } else { -up };
                let terminal = if k == 0 {
                    lift.from_station
                } else {
                    lift.to_station
                };
                put(self, terminal.model(), at, front, 1., 0.);
            } else {
                // Taller ones stand on longer legs, so that the arms fit the ropes.
                let size = (lift.height / TOWER).min(1.);
                let legs = lift.height - size * TOWER + raised;
                put(self, Model::GondolaTower, at, up, size, -legs);
            }
        }
        rope.supports.end = self.things.len();
        self.ropes.push(rope);
        // The forest is cut back under the ropes.
        let steps = (a.distance(b) / 6.) as usize;
        for k in 0..=steps {
            self.rooms.push((a.lerp(b, k as f64 / steps as f64), 6.5));
        }
    }
    fn strew(
        &mut self,
        rule: &Scatter,
        seed: u64,
        world: &World,
        lines: &Lines,
        finishes: &[DVec2],
    ) {
        let size = world.size();
        let starts: Vec<_> = world
            .mountain()
            .drops
            .iter()
            .filter(|d| !d.itinerary)
            .map(|d| d.at)
            .collect();
        let total: f64 = rule.what.iter().map(|w| w.1).sum();
        let pitch = (10000. / rule.per_hectare).sqrt();
        let (width, share) = rule.groups;
        let group = |x: f64, z: f64| {
            noise(seed, x / width, z / width)
                + 0.35 * noise(seed ^ 9, x / width * 2.7, z / width * 2.7)
        };
        // The noise above this covers `share` of the ground.
        let edge = if width > 0. && share < 1. {
            let mut rng = Pcg32::new(seed, 5);
            let mut all: Vec<f64> = (0..4000)
                .map(|_| group(rng.range(0., size), rng.range(0., size)))
                .collect();
            all.sort_by(f64::total_cmp);
            all[((1. - share.max(0.)) * 3999.) as usize]
        } else {
            f64::MIN
        };
        let standing = self.rooms.clone();
        let mut near = vec![vec![]; self.side * self.side];
        for (at, r) in standing {
            let cells = |v: f64| {
                let c = |v: f64| ((v / BIN) as usize).min(self.side - 1);
                c(v - r)..=c(v + r)
            };
            for j in cells(at.y) {
                for i in cells(at.x) {
                    near[j * self.side + i].push((at, r));
                }
            }
        }
        let count = (size / pitch) as usize;
        let mut rng = Pcg32::new(seed, 13);
        for k in 0..count * count {
            let x = ((k % count) as f64 + rng.range(0.2, 0.8)) * pitch;
            let z = ((k / count) as f64 + rng.range(0.2, 0.8)) * pitch;
            let (chance, pick, grow, angle) = (rng.unit(), rng.unit(), rng.unit(), rng.unit());
            let variant = rng.next_u32() >> 1;
            let off = lines.off(x, z);
            if off < rule.off_line.0 || off > rule.off_line.1 || lines.free(x, z) < 0.3 {
                continue;
            }
            if edge > f64::MIN && chance >= smoothstep(edge - 0.02, edge + 0.22, group(x, z)) {
                continue;
            }
            let mut pick = pick * total;
            let mut model = rule.what[0].0;
            for &(m, w) in &rule.what {
                model = m;
                pick -= w;
                if pick < 0. {
                    break;
                }
            }
            let scale = rule.size.0 + (rule.size.1 - rule.size.0) * grow * grow;
            let solid = model == Model::Fir || !model.solids().is_empty();
            let start = starts.iter().map(|s| hypot(x - s.0, z - s.1));
            let start = start.fold(f64::MAX, f64::min);
            let at = DVec2::new(x, z);
            if solid {
                // Who has just dropped in still looks for a line: around the starts
                // there is more room, and only some of what stands further down.
                let opening = smoothstep(340., 200., start);
                let room = lerp(OPEN, WIDE, opening) + model.reach() * scale;
                let left = lerp(1., SPARSE, opening);
                if off < room
                    || lines.clear(x, z)
                    || f64::from(variant % 1000) >= 1000. * left
                    || finishes
                        .iter()
                        .any(|end| at.distance_squared(*end) < room * room)
                {
                    continue;
                }
            }
            if world.rails.need(x, z, model.reach() * scale) {
                continue;
            }
            let mask = world.side.mask[world.nearest(x, z)];
            if start < if solid { 48. } else { 9. } || mask & (GROOM | BUILT) != 0 {
                continue;
            }
            let here = world.land(x, z);
            let slope = f64::from(here.slope).to_degrees();
            let y = world.height(x, z);
            let blurred = y + 34. * noise(seed ^ 3, x / 60., z / 60.);
            let shelter = here.exposure.iter().map(|&e| -f64::from(e)).sum::<f64>() / 8. / 127.;
            let within = |v: f64, (a, b): (f64, f64)| (a..=b).contains(&v);
            if !within(slope, rule.slope)
                || !within(blurred, rule.height)
                || !within(shelter, rule.shelter)
            {
                continue;
            }
            let cell = bin(self.side, DVec3::new(x, 0., z));
            if near[cell]
                .iter()
                .any(|&(p, r)| at.distance(p) < r + model.reach() * scale)
            {
                continue;
            }
            let angle = angle * core::f64::consts::TAU;
            let front = DVec2::new(sin(angle), cos(angle));
            let position = DVec3::new(x, y, z);
            self.things
                .push(Thing::new(model, position, front, scale, variant));
        }
    }
    pub(crate) fn perch_rock(&self) -> Option<&Thing> {
        self.slab.map(|i| &self.things[i])
    }
    /// The thin cap is drawn on the slab itself, above the snow mesh.
    pub(crate) fn perch(&self, x: f64, z: f64) -> Option<SurfacePoint> {
        let t = self.perch_rock()?;
        let d = DVec2::new(x - t.position.x, z - t.position.z);
        let side = d.perp_dot(t.front) / t.size;
        if side.abs() > 1.500001 || d.dot(t.front).abs() > 0.42 * t.size {
            return None;
        }
        perch::surface(t, side, d.dot(t.front) / t.size)
    }
    /// Walkable tops, in the same local frame as the mesh.
    pub(crate) fn deck(&self, x: f64, z: f64) -> Option<f64> {
        self.deck_at(x, z, true)
    }
    pub(crate) fn deck_at(&self, x: f64, z: f64, platforms: bool) -> Option<f64> {
        for &i in &self.decks {
            let t = &self.things[i];
            let d = DVec2::new(x - t.position.x, z - t.position.z);
            if d.length_squared() > 150. * t.size * t.size {
                continue;
            }
            let forward = d.dot(t.front) / t.size;
            let side = d.perp_dot(t.front) / t.size;
            if t.model.has_platforms() {
                if platforms
                    && (dock::LANE_HALF..=dock::DECK_EDGE).contains(&side.abs())
                    && forward.abs() <= 3.35
                {
                    return Some(t.position.y - t.sink + 0.30 * t.size);
                }
                continue;
            }
            if (4.4..=10.4).contains(&forward) && side.abs() <= 6.2 {
                return Some(t.position.y - t.sink + 0.23 * t.size);
            }
        }
        None
    }
    /// Puts everything on the snow and works out what can be hit there.
    fn stand(&mut self, world: &World) {
        let height = &|x, z| world.height(x, z);
        for rope in &mut self.ropes {
            rope.settle(height, &mut self.things[rope.supports.clone()]);
        }
        let (posts, ground) = (world.posts(), world.ground());
        self.solids.clear();
        self.faces.clear();
        self.decks.clear();
        for (index, t) in self.things.iter_mut().enumerate() {
            t.settle(height);
            if t.model == Model::Fir {
                // On the ground below the snow, as in the forest: `maps.rs`.
                let near = crate::weights(t.position.x, t.position.z, 2., posts);
                let foot: f64 = near.iter().map(|&(k, w)| f64::from(ground[k]) * w).sum();
                self.solids.push(Obstacle {
                    kind: ObstacleKind::Tree,
                    position: t.position.with_y(foot.min(t.position.y - 0.3)),
                    radius: (0.026 * t.size).clamp(0.09, 0.45),
                    height: t.size,
                    variant: t.variant,
                });
            }
            if t.model == Model::Refuge || t.model.has_platforms() {
                self.decks.push(index);
            }
            if t.model == Model::Refuge {
                // The front rail and furniture in models/built.rs. Keep both
                // ends open and the centre lane between the tables skiable.
                let mut post = |x, z, radius, top| {
                    let position = t.point(DVec3::new(x, 0., z));
                    self.solids.push(Obstacle {
                        kind: ObstacleKind::Tree,
                        position,
                        radius: radius * t.size,
                        height: top * t.size,
                        variant: Obstacle::PART,
                    });
                };
                for i in -24..=24 {
                    post(f64::from(i) * 0.25, 10.2, 0.13, 1.15);
                }
                for x in [-3.6, 3.6] {
                    for i in -2..=2 {
                        post(x + f64::from(i) * 0.4, 7.8, 0.43, 0.9);
                    }
                }
            }
            if t.model == Model::PerchRock {
                self.slab = Some(index);
                perch::facets(t, height, &mut self.faces);
            }
            if t.brushed() {
                continue;
            }
            // Cameras, route choices and starts query the round obstacles.
            // Only skis and bodies use the matching convex faces instead.
            let rock = rocks::balls(t.model, t.variant as usize);
            let plain = if rock.is_some() {
                &[]
            } else {
                t.model.solids()
            };
            let stones = rock
                .into_iter()
                .flatten()
                .map(|b| b.map(f64::from))
                .map(|[x, y, z, r]| Solid::Ball(x, y, z, r));
            let toe = t.model.serac_toe(t.variant);
            for solid in plain.iter().copied().chain(stones).chain(toe) {
                let part = |kind, x, y, z, radius: f64, height: f64| Obstacle {
                    kind,
                    position: t.point(DVec3::new(x, y, z)),
                    radius: radius * t.size,
                    height: height * t.size,
                    variant: if rock.is_some() {
                        Obstacle::BLOCK_PART
                    } else {
                        Obstacle::PART
                    },
                };
                // Whatever ends over the snow goes on down to it.
                match solid {
                    Solid::Post(x, z, r, h) => {
                        let mut post = part(ObstacleKind::Tree, x, 0., z, r, h);
                        let foot = post.position;
                        let gap = (foot.y - height(foot.x, foot.z)).max(0.);
                        post.position.y -= gap;
                        post.height += gap;
                        self.solids.push(post);
                    }
                    Solid::Ball(x, y, z, r) => {
                        let mut ball = part(ObstacleKind::Rock, x, y, z, r, 0.);
                        self.solids.push(ball);
                        // Upper rocks and spring crowns stand on the blocks below.
                        if t.model.lies() || (t.model == Model::Icefall && y > r) {
                            continue;
                        }
                        let snow = height(ball.position.x, ball.position.z);
                        // On level snow it is deep enough as it is.
                        while ball.position.y - 0.85 * ball.radius > snow {
                            ball.position.y -= ball.radius;
                            self.solids.push(ball);
                        }
                    }
                }
            }
        }
        let bins = self.solid_bins.iter_mut().chain(&mut self.tree_bins);
        bins.for_each(Vec::clear);
        for (k, o) in self.solids.iter().enumerate() {
            let cell = bin(self.side, o.position);
            self.widest = self.widest.max(o.radius);
            self.solid_bins[cell].push(k as u32);
            if o.is_whole() {
                self.tree_bins[cell].push(k as u32);
            }
        }
        self.place_contacts(world);
        self.kindle();
    }
    /// Lifts everything onto new snow.
    pub fn settle(&mut self, world: &World) {
        let height = |x, z| world.height(x, z);
        for (_, foot) in &mut self.flocks {
            foot.y = height(foot.x, foot.z);
        }
        self.stand(world);
    }
    /// Smoke over every house with a fire. It stands on its chimney, not on the snow.
    fn kindle(&mut self) {
        self.smoke.clear();
        for t in &self.things {
            let Some(mouth) = t.model.chimney() else {
                continue;
            };
            // Not everybody in the village is at home.
            if t.model == Model::Chalet && t.variant % 5 < 2 {
                continue;
            }
            let size = if t.model == Model::Refuge { 1.3 } else { 1. };
            self.smoke.push((t.point(mouth), size));
        }
    }
    /// Whether the forest has to leave this spot free.
    pub fn taken(&self, x: f64, z: f64) -> bool {
        let at = DVec2::new(x, z);
        self.rooms
            .iter()
            .any(|&(p, r)| at.distance_squared(p) < r * r)
    }
    fn cells(&self, x: f64, z: f64, r: f64) -> impl Iterator<Item = usize> + use<> {
        let side = self.side;
        let c = move |v: f64| ((v / BIN) as usize).min(side - 1);
        let (i, j) = (c(x - r)..=c(x + r), c(z - r)..=c(z + r));
        j.flat_map(move |j| i.clone().map(move |i| j * side + i))
    }
    pub fn things(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Thing)) {
        for cell in self.cells(x, z, r) {
            for &k in &self.bins[cell] {
                let t = &self.things[k as usize];
                if hypot(t.position.x - x, t.position.z - z) <= r {
                    visit(t);
                }
            }
        }
    }
    pub fn rock_blocks(
        &self,
        x: f64,
        z: f64,
        radius: f64,
        visit: &mut dyn FnMut(&[firn_sim::terrain::RockPlane]),
    ) {
        if self.granite_radius == 0. {
            return;
        }
        self.things(x, z, radius + self.granite_radius, &mut |t| {
            if granite::shapes(t.model) != 0
                && (t.position.x - x).powi(2) + (t.position.z - z).powi(2)
                    <= (t.size + radius).powi(2)
            {
                outcrop::placed(t, visit);
            }
        });
    }
    pub fn solids(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.near(&self.solid_bins, x, z, r, visit)
    }
    /// Only the whole trees among the solids.
    pub fn trees(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.near(&self.tree_bins, x, z, r, visit)
    }
    fn near(&self, bins: &[Vec<u32>], x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        if self.solids.is_empty() {
            return;
        }
        for cell in self.cells(x, z, r + self.widest) {
            for &k in &bins[cell] {
                let o = &self.solids[k as usize];
                let (a, b) = (o.position.x - x, o.position.z - z);
                if a * a + b * b <= (r + o.radius).powi(2) {
                    visit(o);
                }
            }
        }
    }
}
fn bin(side: usize, p: DVec3) -> usize {
    let c = |v: f64| ((v / BIN) as usize).min(side - 1);
    c(p.z) * side + c(p.x)
}
