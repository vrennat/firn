//! What a park lane is made of. Each part takes a few numbers. Its shape is
//! worked out from the speed skiers arrive at.

use serde::{Deserialize, Serialize};

/// A lane from the top down.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lane {
    pub name: String,
    pub tagline: String,
    pub level: Level,
    /// Half width of the floor, m.
    pub half: f64,
    /// Ground between this floor and the one before it, m.
    pub gap: f64,
    /// Ungroomed snow, rough beside the jumps.
    #[serde(default)]
    pub natural: bool,
    pub parts: Vec<Part>,
}

/// How hard a lane is, by the colours of ski maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Green,
    Blue,
    Red,
    Black,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Part {
    /// Plain slope: degrees down, and metres.
    Slope(f64, f64),
    Jump(Jump),
    Rollers(Rollers),
    Turns(Turns),
    Pipe(Pipe),
    Wall(Wall),
}

/// Anything with a lip and a landing: tables, gaps, steps, hips, spines, wind
/// lips, cliffs and the big air. They differ only in these numbers.
#[derive(Clone, Debug, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rollers {
    pub name: String,
    pub count: usize,
    /// Degrees down of the slope they lie on.
    pub pitch: f64,
    /// Seconds from one crest to the next.
    pub beat: f64,
    /// Share of the weight a crest takes off the skis. From 1 on they leave it.
    pub lift: f64,
}

/// A snaking trough with banked walls. Every speed finds its own height.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Turns {
    pub name: String,
    pub count: usize,
    pub pitch: f64,
    /// Tightest radius, m, and farthest the track points off the fall line,
    /// degrees.
    pub radius: f64,
    pub sweep: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pipe {
    pub name: String,
    pub pitch: f64,
    pub length: f64,
    /// Width of the flat floor, height of the walls and radius of the bend
    /// between them, m, and the steepest the walls get, degrees.
    pub floor: f64,
    pub height: f64,
    pub bend: f64,
    pub steep: f64,
}

/// A quarterpipe across the lane.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Wall {
    pub name: String,
    /// Half width and radius of the bend, m, and the steepest it gets, degrees.
    pub width: f64,
    pub bend: f64,
    pub steep: f64,
    /// Height as a share of what the arriving skier can climb.
    pub reach: f64,
}
