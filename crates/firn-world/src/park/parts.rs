//! What a park lane is made of. Each part takes a few numbers. Its shape is
//! worked out from the speed skiers arrive at.

pub use super::pipe::{Pipe, Wall};
use firn_sim::grind::Plan as Rail;
use serde::Deserialize;

/// A lane from the top down.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub name: String,
    pub tagline: String,
    pub level: Level,
    /// The middle, from the west edge of the place, and half the width of the
    /// floor, m.
    pub x: f64,
    pub half: f64,
    /// Height from the top of the hill to its bottom here, m.
    pub drop: f64,
    /// Ungroomed snow, rough beside the jumps.
    #[serde(default)]
    pub natural: bool,
    pub parts: Vec<Part>,
}

/// How hard a lane is, by the colours of ski maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Level {
    Green,
    Blue,
    Red,
    Black,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Part {
    /// Plain slope: degrees down, and metres.
    Slope(f64, f64),
    Jump(Jump),
    Rollers(Rollers),
    Turns(Turns),
    Sweep(Sweep),
    Hits(Hits),
    Garden(Garden),
    Pipe(Pipe),
    Wall(Wall),
}

/// Anything with a lip and a landing: tables, gaps, steps, hips, spines, wind
/// lips, cliffs and the big air. They differ only in these numbers.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jump {
    pub name: String,
    /// Direction the lip throws a skier in, degrees above level.
    pub lip: f64,
    /// Seconds in the air for a skier who just glides in. Sets the size.
    pub air: f64,
    /// The landing feels like stepping down this far onto the flat, m.
    pub soft: f64,
    /// Half width of the lip, m.
    pub width: f64,
    /// Most the snow presses back on the way up to the lip, in g on top of
    /// standing, where the usual takes too long.
    #[serde(default)]
    pub press: Option<f64>,
    /// How far the ground between lip and landing sinks under a straight line
    /// from one to the other, m. None makes a table.
    #[serde(default)]
    pub hollow: f64,
    /// Slope across the landing, degrees: a hip that falls to the skier's left,
    /// or to the right if negative.
    #[serde(default)]
    pub hip: f64,
    /// Slope away on both sides of the middle of the landing, degrees.
    #[serde(default)]
    pub spine: f64,
    /// Drops off the edge of the slope as it is, with no way up to the lip.
    #[serde(default)]
    pub cliff: bool,
}

/// Waves to pump or float over.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rollers {
    pub name: String,
    pub count: usize,
    /// Degrees down of the slope they lie on.
    pub pitch: f64,
    /// Seconds from one crest to the next.
    pub beat: f64,
    /// Share of the weight a crest takes off the skis. From 1 on they leave it.
    pub lift: f64,
    /// Progressive amplitude ramp across the waves: 0 is even, > 0 builds from
    /// mellow opening crests to bigger closing crests.
    #[serde(default)]
    pub build: f64,
}

/// A snaking trough with banked walls. Every speed finds its own height.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turns {
    pub name: String,
    pub count: usize,
    pub pitch: f64,
    /// How steep the snow is where the usual skier rides, and how far the track
    /// points off the fall line, degrees.
    pub bank: f64,
    pub sweep: f64,
    /// Half width of the banked trough, m. Defaults to 7 m.
    #[serde(default)]
    pub wide: Option<f64>,
    /// Start turning to the right instead of the left.
    #[serde(default)]
    pub mirror: bool,
}

/// A sweeping banked corner that shifts the lane's line laterally to `to`
/// metres left (+) or right (-) of its axis, letting lanes weave between
/// offset features.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    pub name: String,
    /// Degrees down of the slope it lies on.
    pub pitch: f64,
    /// Target lateral shift from the lane's axis, + left, m.
    pub to: f64,
    /// Distance down the hill over which the line curves to `to`, m.
    pub length: f64,
    /// Steepness of the banked wall at the apex, degrees.
    pub bank: f64,
    /// Half width of the banked trough, m. Defaults to 8 m.
    #[serde(default)]
    pub wide: Option<f64>,
}

/// Small kickers on the banks of a shallow gully, left and right in turn. A
/// skier weaves from one to the next and lands back in the gully.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hits {
    pub name: String,
    pub count: usize,
    pub pitch: f64,
    /// Seconds from one to the next.
    pub beat: f64,
    /// Distance from the middle, and half the width of a lip, m.
    pub side: f64,
    pub width: f64,
    /// They land as hard as stepping down this far onto the flat, m.
    pub soft: f64,
}

/// Firm, even snow with rails and boxes on it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Garden {
    pub name: String,
    pub pitch: f64,
    pub length: f64,
    #[serde(default)]
    pub rails: Vec<Spot>,
}

/// Where a rail stands in a garden: metres down it and to the skier's left, and
/// degrees it points to the left.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    pub at: f64,
    pub side: f64,
    #[serde(default)]
    pub turn: f64,
    pub rail: Rail,
}

impl Spot {
    pub(super) fn fits(&self, length: f64) -> bool {
        let start = self.at - self.rail.lip.run;
        crate::rails::sound(&self.rail) && start >= 0.0 && self.at + self.rail.length() < length
    }
}
