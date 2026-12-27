//! Halfpipes and quarterpipes.

use super::flight::STEP;
use super::line::{Across, Feature, Form, Sort, Walk};
use firn_sim::math::{G, asin, cos, fmax, lerp, sin, smoothstep, sqrt, tan};
use serde::Deserialize;

/// A halfpipe down the lane.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    pub name: String,
    /// Half width and radius of the bend, m, and the steepest it gets, degrees.
    pub width: f64,
    pub bend: f64,
    pub steep: f64,
    /// Height as a share of what the arriving skier can climb.
    pub reach: f64,
}

impl Pipe {
    /// Height of the wall `u` metres from the middle.
    pub(super) fn across(&self, u: f64) -> f64 {
        let steep = self.steep.to_radians();
        let out = fmax(u - 0.5 * self.floor, 0.0);
        let (reach, rise) = (self.bend * sin(steep), self.bend * (1.0 - cos(steep)));
        if out <= reach {
            self.bend - sqrt(self.bend * self.bend - out * out)
        } else {
            fmin_smooth(rise + (out - reach) * tan(steep), self.height, 0.25)
        }
    }
    /// Distance from the middle to the top of the wall, m.
    pub fn half(&self) -> f64 {
        let steep = self.steep.to_radians();
        let rise = self.bend * (1.0 - cos(steep));
        0.5 * self.floor + self.bend * sin(steep) + (self.height - rise) / tan(steep)
    }
}

/// The smaller of two numbers, with the corner rounded over `round`.
fn fmin_smooth(a: f64, b: f64, round: f64) -> f64 {
    let d = a - b;
    0.5 * (a + b - sqrt(d * d + round * round))
}

impl Walk<'_> {
    pub(super) fn pipe(&mut self, pipe: &Pipe) {
        self.slope(-pipe.pitch.to_radians(), 6.0);
        let (start, speed) = (self.z(), self.speed);
        self.straight(pipe.length);
        self.line.across.push(Across {
            from: start,
            to: self.z(),
            ease: [22.0, 26.0],
            form: Form::Pipe(pipe.clone()),
        });
        self.line.features.push(Feature {
            name: pipe.name.clone(),
            start,
            at: start + 22.0,
            end: self.z(),
            speed,
            half: pipe.half(),
            side: 0.0,
            sort: Sort::Pipe {
                height: pipe.height,
                half: pipe.half(),
            },
        });
    }

    pub(super) fn wall(&mut self, wall: &Wall) {
        let first = self.line.sections.len() - 1;
        let (start, speed, slope) = (self.z(), self.speed, self.angle);
        let foot = self.height();
        let height = wall.reach * speed * speed / (2.0 * G);
        // Along the bend, then straight up to the edge.
        let steep = wall.steep.to_radians();
        let mut x = 0.0;
        let mut top = foot;
        while self.height() - foot < height {
            x += STEP;
            let over = wall.bend * (sin(steep) - sin(slope));
            let angle = if x < over {
                asin(sin(slope) + x / wall.bend)
            } else {
                steep
            };
            self.go(angle);
            top = self.height();
        }
        let lip = self.line.sections.len() - 1;
        // A deck to stop on, then down the back.
        for i in 1..=(14.0 / STEP) as usize {
            let x = i as f64 * STEP;
            (self.speed, self.fast) = (1.0, 1.0);
            self.push(top - (height + 1.0) * smoothstep(5.0, 14.0, x));
        }
        self.angle = 0.0;
        self.settle(lip + 2, 2);
        let end = self.line.sections.len() - 1;
        // Beside the wall the floor goes straight on.
        let last = self.line.sections[end].mid;
        for i in first..end {
            let t = (i - first) as f64 / (end - first) as f64;
            let s = &mut self.line.sections[i];
            s.side = lerp(foot, last, t);
            s.half = wall.width;
        }
        self.line.features.push(Feature {
            name: wall.name.clone(),
            start,
            at: lip as f64 * STEP,
            end: end as f64 * STEP,
            speed,
            half: wall.width,
            side: 0.0,
            sort: Sort::Wall { height },
        });
    }
}
