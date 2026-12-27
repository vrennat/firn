//! The camera views as data: how each camera is held, its lens, how its body
//! moves, and how it takes the picture. The numbers are in `data/camera.ron`.

use super::lens::Lens;
use serde::{Deserialize, Serialize};

/// One camera view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rig {
    /// On the head or the chest: sees what he skis into. Otherwise it follows
    /// him along the way he travels.
    pub worn: bool,
    /// Behind, above and to the right of the skier, m. For a camera on the body:
    /// in front of, above and to the right of the middle of the chest.
    pub back: f64,
    pub up: f64,
    pub side: f64,
    /// Looks at a point this far in front of the skier, m.
    pub ahead: f64,
    /// Then this far above that (below, when negative), degrees.
    pub tilt: f64,
    /// Share of the slope's steepness that the view leaves out, so that the
    /// horizon stays in the picture. 0 looks straight down the slope.
    pub level: f64,
    pub lens: Lens,
    /// At full speed it comes this much closer and lower, m, and looks this much
    /// further down, degrees. The lens is wider then, see [`Lens::widen`].
    pub closer: f64,
    pub lower: f64,
    pub dip: f64,
    /// How fast it swings round to a new direction, per second.
    pub spring: f64,
    /// How fast it catches up when the skier lands or turns hard, per second. 0 holds
    /// it to him rigidly.
    pub carry: f64,
    /// How fast it catches up along the way, per second, when he speeds up or brakes.
    /// 0 holds it at one distance.
    pub trail: f64,
    /// How far it gives way when the snow throws him up or a turn presses him aside,
    /// radians for each m/s2.
    pub flex: f64,
    /// Lean into a turn in radians (fraction of body bank for a worn camera).
    pub roll: f64,
    /// In a hard turn it moves this far to the inside, m, and looks this far into it,
    /// radians. On the straight it keeps `beside`, m, of that at full speed, or the
    /// skier would hide his own way.
    pub inside: f64,
    pub glance: f64,
    pub beside: f64,
    /// Share of what the camera does in a long flight, see `air` in the data.
    pub aloft: f64,
    /// Shaking after an impact, m; slow sway of the arm or the drone, m; and how
    /// far a landing presses the camera down, m.
    pub shake: f64,
    pub sway: f64,
    pub press: f64,
    /// Never closer to the snow than this, m.
    pub floor: f64,
    /// How long the shutter is open, s.
    pub shutter: f64,
    /// Brighter or darker than the light meter says, in stops.
    pub stops: f64,
}

impl Rig {
    /// The view when `fast` of all that speed does to it shows, 0 to 1.
    pub fn at(self, fast: f64) -> Self {
        Self {
            back: self.back - self.closer * fast,
            up: self.up - self.lower * fast,
            tilt: self.tilt - self.dip * fast,
            ..self
        }
    }
}
