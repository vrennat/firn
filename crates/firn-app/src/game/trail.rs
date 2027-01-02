//! Skied line recorder and colour overlay for the mountain map (SPEC 14).

use crate::settings::Units;
use firn_sim::snapshot::{SimEvent, Snapshot};
use glam::DVec3;

const MAX_TRAIL_POINTS: usize = 8192;
const MIN_SAMPLE_DIST: f64 = 0.45;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineOverlay {
    #[default]
    Speed,
    Load,
    Slip,
    Plain,
}

impl LineOverlay {
    pub fn cycle(self) -> Self {
        match self {
            Self::Plain => Self::Speed,
            Self::Speed => Self::Load,
            Self::Load => Self::Slip,
            Self::Slip => Self::Plain,
        }
    }

    pub fn label(self, units: Units) -> String {
        match self {
            Self::Plain => "Clean Line".into(),
            Self::Speed => format!("Speed ({})", units.speed(0.0).1),
            Self::Load => "Ski Load (N)".into(),
            Self::Slip => "Edge Slip (m/s)".into(),
        }
    }

    /// The ends of the colour scale. Speeds end at `top`, m/s.
    pub fn range_labels(self, units: Units, top: f32) -> (String, String) {
        let (low, high) = match self {
            Self::Plain => ("Start", "Finish"),
            Self::Speed => return (units.speed_text(0.0), units.speed_text(f64::from(top))),
            Self::Load => ("0 N", "1800 N"),
            Self::Slip => ("Carve 0", "Slash 8 m/s"),
        };
        (low.into(), high.into())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TrailPoint {
    pub pos: DVec3,
    /// Skier speed, m/s.
    pub speed: f32,
    /// Combined ski normal load, N.
    pub load: f32,
    /// Peak ski sideways slip speed, m/s.
    pub slip: f32,
    pub segment: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Trail {
    points: Vec<TrailPoint>,
    segment: u32,
    /// The fastest the line has been, m/s.
    fastest: f32,
}

impl Trail {
    pub fn clear(&mut self) {
        self.points.clear();
        self.segment = 0;
        self.fastest = 0.0;
    }

    pub fn points(&self) -> &[TrailPoint] {
        &self.points
    }

    /// Samples the skier's midpoint between skis onto the trail if moved far enough.
    pub fn record(&mut self, snap: &Snapshot) {
        if snap.events.iter().any(|e| matches!(e, SimEvent::Restart)) {
            self.segment = self.segment.wrapping_add(1);
        }
        let foot = (snap.boots[0].p + snap.boots[1].p) * 0.5;
        let pos = if foot.length_squared() > 1.0 {
            foot
        } else {
            snap.com
        };
        if let Some(last) = self.points.last()
            && last.segment == self.segment
            && last.pos.distance(pos) < MIN_SAMPLE_DIST
        {
            return;
        }
        let speed = snap.velocity.length() as f32;
        self.fastest = self.fastest.max(speed);
        let load = (snap.skis[0].load + snap.skis[1].load) as f32;
        let slip = snap.skis[0]
            .slip_speed
            .abs()
            .max(snap.skis[1].slip_speed.abs()) as f32;
        if self.points.len() >= MAX_TRAIL_POINTS {
            self.points.remove(0);
        }
        self.points.push(TrailPoint {
            pos,
            speed,
            load,
            slip,
            segment: self.segment,
        });
    }

    /// Where the speed colours end, m/s: just above the fastest of this line, so that a fast
    /// run has as many colours as a slow one.
    pub fn top_speed(&self) -> f32 {
        ((self.fastest / 5.0).ceil() * 5.0).max(15.0)
    }

    /// The colour of a point of this line for the chosen [`LineOverlay`].
    pub fn color_for(&self, pt: &TrailPoint, mode: LineOverlay) -> [u8; 4] {
        match mode {
            LineOverlay::Plain => [90, 232, 255, 235],
            LineOverlay::Speed => speed_ramp(pt.speed / self.top_speed()),
            LineOverlay::Load => ramp_blue_mint_amber((pt.load / 1800.0).clamp(0.0, 1.0)),
            LineOverlay::Slip => ramp_ice_amber_magenta((pt.slip / 8.0).clamp(0.0, 1.0)),
        }
    }
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] + (b[0] - a[0]) * t).round() as u8,
        (a[1] + (b[1] - a[1]) * t).round() as u8,
        (a[2] + (b[2] - a[2]) * t).round() as u8,
        240,
    ]
}

/// Blue, green, gold, red and violet, from standing still to the top speed.
fn speed_ramp(t: f32) -> [u8; 4] {
    const STOPS: [[f32; 3]; 5] = [
        [48.0, 190.0, 255.0],
        [72.0, 222.0, 128.0],
        [255.0, 212.0, 64.0],
        [255.0, 72.0, 64.0],
        [176.0, 64.0, 255.0],
    ];
    let at = t.clamp(0.0, 1.0) * 4.0;
    let i = (at as usize).min(3);
    lerp_rgb(STOPS[i], STOPS[i + 1], at - i as f32)
}

fn ramp_blue_mint_amber(t: f32) -> [u8; 4] {
    if t < 0.5 {
        lerp_rgb([64.0, 152.0, 255.0], [72.0, 240.0, 168.0], t * 2.0)
    } else {
        lerp_rgb([72.0, 240.0, 168.0], [255.0, 162.0, 48.0], (t - 0.5) * 2.0)
    }
}

fn ramp_ice_amber_magenta(t: f32) -> [u8; 4] {
    if t < 0.5 {
        lerp_rgb([168.0, 236.0, 255.0], [255.0, 198.0, 56.0], t * 2.0)
    } else {
        lerp_rgb([255.0, 198.0, 56.0], [255.0, 56.0, 156.0], (t - 0.5) * 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(speeds: &[f64]) -> Trail {
        let mut trail = Trail::default();
        for (i, &v) in speeds.iter().enumerate() {
            trail.record(&Snapshot {
                com: DVec3::X * i as f64,
                velocity: DVec3::X * v,
                ..Default::default()
            });
        }
        trail
    }

    #[test]
    fn a_fast_line_has_more_colours_than_one() {
        for speeds in [[30., 40., 50., 62.], [3., 6., 9., 12.]] {
            let trail = line(&speeds);
            let colours: Vec<_> = trail
                .points()
                .iter()
                .map(|p| trail.color_for(p, LineOverlay::Speed))
                .collect();
            for pair in colours.windows(2) {
                let apart: i32 = (0..3)
                    .map(|i| (i32::from(pair[0][i]) - i32::from(pair[1][i])).abs())
                    .sum();
                assert!(apart > 60, "{speeds:?} {pair:?}");
            }
        }
    }

    #[test]
    fn the_key_ends_at_the_speed_the_colours_end_at() {
        let mut trail = line(&[20., 61.]);
        assert_eq!(trail.top_speed(), 65.);
        let (_, high) = LineOverlay::Speed.range_labels(Units::Metric, trail.top_speed());
        assert_eq!(high, Units::Metric.speed_text(65.));
        trail.clear();
        assert_eq!(trail.top_speed(), 15.);
    }
}
