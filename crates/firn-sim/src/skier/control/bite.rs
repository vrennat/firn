//! What the snow holds against an edged ski. The senses learn the grip by it and
//! the later steps plan with it.

use crate::math::{atan, fabs, fmax, fmin, lerp, tan};
use crate::skier::SkierTuning;

/// How much sideways force this snow gives a ski at an edge angle.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bite {
    /// Force over load at a low edge angle, over `tan(edge)`.
    hold: f64,
    /// How far steep edges fall short of `tan`. Fitted to
    /// `examples/edge_hold.rs` on groomed snow.
    fade: f64,
}

impl Bite {
    /// A groomed ski hangs on its edge. A ski in deep snow is pushed square to
    /// its base, so its edge angle is the direction of the force.
    pub fn new(t: &SkierTuning, grip: f64, deep: f64) -> Self {
        Self {
            hold: lerp(t.hold, t.deep_hold, deep) * grip,
            fade: lerp(0.25, 0.0, deep),
        }
    }

    /// Sideways force over load.
    pub fn at(self, edge: f64) -> f64 {
        let t = tan(fmin(fabs(edge), 1.4));
        self.hold * t / (1.0 + self.fade * t)
    }

    /// The edge angle that gives a force.
    pub fn edge(self, force: f64) -> f64 {
        let b = fmin(fmax(force, 0.0) / self.hold, 3.5);
        atan(b / (1.0 - self.fade * b))
    }
}
