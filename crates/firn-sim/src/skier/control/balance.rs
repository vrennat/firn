//! Where the load between the feet has to be to tip the body as planned, and how tall
//! the skier stands. The edges limit the push here to what they hold now. `load` then
//! moves the weight between the feet, and gives up some push if they cannot carry it.

use super::Sense;
use super::bite::Bite;
use super::lean::Leaning;
use super::length::Length;
use super::push::Push;
use crate::math::{asin, clamp, cos, fmax, fmin, lerp, sin, sqrt};
use crate::skier::{Skier, SkierTuning};

pub(super) struct Balance {
    /// Height above the feet for the legs to hold, m, and how fast to rise to it, m/s.
    pub height: f64,
    pub climb: f64,
    /// Speed of the body over the feet to the right, m/s.
    pub sway: f64,
    /// Rate at which the body falls away from its support, 1/s.
    pub w: f64,
    /// How firmly to bring it back, 1/s.
    pub close: f64,
    /// Where the falling body should be, m, and how that moves, m/s.
    pub wanted: f64,
    pub coming: f64,
    /// Sideways push of the legs as a share of the load: what the balance wants, the
    /// range the edges allow, and what is left.
    pub wish: f64,
    pub range: [f64; 2],
    pub sideways: f64,
}

/// The body for one length of the legs. One lean fixes both how far inside the feet it
/// is and how low, because the outside leg can only get so long.
struct Figure<'a> {
    t: &'a SkierTuning,
    leg: f64,
    extension: f64,
    /// Body ahead of the feet, m.
    ahead: f64,
}

impl Figure<'_> {
    fn reach(&self, lean: f64) -> f64 {
        let t = self.t;
        let s2 = sin(lean) * sin(lean);
        // Leaned over, the outside leg is long already. Extending more
        // would run it into its stop.
        let reach = fmin(
            self.leg + t.body_height,
            t.leg_long + 0.20 + self.extension - 0.20 * s2 - 0.24 * s2 * s2,
        );
        // Standing ahead of or behind the feet uses up some of it.
        sqrt(fmax(reach * reach - self.ahead * self.ahead, 0.09))
    }

    /// Beside the feet and above them, m.
    fn place(&self, lean: f64) -> [f64; 2] {
        [self.reach(lean) * sin(lean), self.reach(lean) * cos(lean)]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Height {
    /// Height above the feet the legs hold now, m.
    height: f64,
}

impl Height {
    /// `loaded` is the edge angle of the ski that carries more, rad.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        length: &Length,
        push: &Push,
        lean: &Leaning,
        loaded: f64,
        first: bool,
        dt: f64,
    ) -> Balance {
        let t = &s.tune;
        let (y, y_rate, z) = (f.offset.x, f.offset_rate.x, f.tall());
        let now = lean.now;
        let figure = Figure {
            t,
            leg: length.leg,
            extension: length.extension,
            ahead: f.offset.y,
        };
        let per_lean = (figure.place(now + 0.02)[0] - figure.place(now - 0.02)[0]) / 0.04;
        // On bent legs the same lean takes a shorter step.
        let stood = figure.place(now);
        let folded = sqrt((y * y + z * z) / (stood[0] * stood[0] + stood[1] * stood[1]));
        let per_lean = per_lean * fmin(folded, 1.0);
        let out = [per_lean * lean.tipping[0], per_lean * lean.tipping[1]];
        if first {
            self.height = z;
        }
        let climb = self.climb(&figure, f, now, length.extend, dt);
        // The point the body is falling toward, `y + y'/w`, runs away from its
        // support at rate `w`. Support comes from two places: the load point
        // `p` between the feet, and the feet turning back under the body,
        // `(a_feet - g_right) / w^2`.
        let close = t.balance[0] * lean.gentle;
        let w = sqrt(push.weight / z);
        let falling = y + y_rate / w;
        let wanted = y + out[0] / w;
        let half = 0.5 * t.stance_width[0];
        let error = falling - wanted;
        let reach = 0.95 * half;
        let load_at = clamp((1.0 + close / w) * error, -reach, reach);
        let wish = (y - load_at) / z;
        let range = push_range(push.bite, loaded);
        Balance {
            height: self.height,
            climb,
            sway: out[0],
            w,
            close,
            wanted,
            coming: out[0] + out[1] / w,
            wish,
            range,
            sideways: clamp(wish, range[0], range[1]),
        }
    }

    /// Drop at once but rise slowly: standing up between turns would leave
    /// the skis light just when they must catch the body.
    fn climb(&mut self, figure: &Figure, f: &Sense, now: f64, extend: f64, dt: f64) -> f64 {
        let t = figure.t;
        // Go by how far the body is to the side of the feet. A body that sinks on
        // bent legs leans further without moving over, and to take that for a
        // lower stance would let it sink all the way to the snow.
        let mut level = now;
        for _ in 0..4 {
            level = asin(clamp(f.offset.x / figure.reach(level), -t.lowest, t.lowest));
        }
        let tall = figure.place(level)[1];
        let climb = if tall > self.height {
            let rise = lerp(t.rise_time, t.extend_time, extend);
            (tall - self.height) / fmax(rise, dt)
        } else {
            self.height = tall;
            // Down along the same arc.
            let (ahead, behind) = (figure.place(level + 0.02), figure.place(level - 0.02));
            let slope = (ahead[1] - behind[1]) / fmax(ahead[0] - behind[0], 0.01);
            clamp(slope * f.offset_rate.x, -2.0, 0.0)
        };
        self.height += fmax(climb, 0.0) * dt;
        climb
    }
}

/// The push that goes with a load point, no harder than the edges bite.
fn push_range(bite: Bite, edge: f64) -> [f64; 2] {
    let hold = 0.95 * bite.at(edge) + 0.07;
    if edge < 0.0 {
        [-hold, 0.12]
    } else {
        [-0.12, hold]
    }
}
