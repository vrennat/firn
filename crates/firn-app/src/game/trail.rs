//! Skied line trail recorder and colour overlay for the Look-Back camera (SPEC 14).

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
    pub const ALL: [Self; 4] = [Self::Plain, Self::Speed, Self::Load, Self::Slip];

    pub fn cycle(self) -> Self {
        match self {
            Self::Plain => Self::Speed,
            Self::Speed => Self::Load,
            Self::Load => Self::Slip,
            Self::Slip => Self::Plain,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Clean Line",
            Self::Speed => "Speed (km/h)",
            Self::Load => "Ski Load (N)",
            Self::Slip => "Edge Slip (m/s)",
        }
    }

    pub fn range_labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Plain => ("Start", "Finish"),
            Self::Speed => ("0 km/h", "90 km/h"),
            Self::Load => ("0 N", "1800 N"),
            Self::Slip => ("Carve 0", "Slash 8 m/s"),
        }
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
}

impl Trail {
    pub fn clear(&mut self) {
        self.points.clear();
        self.segment = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn len(&self) -> usize {
        self.points.len()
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

    /// Returns `(min_corner, max_corner, first_point, last_point)` for the latest segment.
    pub fn summary(&self) -> Option<(DVec3, DVec3, DVec3, DVec3)> {
        let last = self.points.last()?;
        let seg = last.segment;
        let mut lo = last.pos;
        let mut hi = last.pos;
        let mut first = last.pos;
        let mut found_first = false;
        for pt in &self.points {
            if pt.segment != seg {
                continue;
            }
            if !found_first {
                first = pt.pos;
                found_first = true;
            }
            lo = lo.min(pt.pos);
            hi = hi.max(pt.pos);
        }
        Some((lo, hi, first, last.pos))
    }

    /// Maps a trail point to an RGBA color according to the chosen [`LineOverlay`].
    pub fn color_for(pt: &TrailPoint, mode: LineOverlay) -> [u8; 4] {
        match mode {
            LineOverlay::Plain => [90, 232, 255, 235],
            LineOverlay::Speed => ramp_cyan_gold_crimson((pt.speed / 25.0).clamp(0.0, 1.0)),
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

fn ramp_cyan_gold_crimson(t: f32) -> [u8; 4] {
    if t < 0.5 {
        lerp_rgb([48.0, 214.0, 255.0], [255.0, 212.0, 64.0], t * 2.0)
    } else {
        lerp_rgb([255.0, 212.0, 64.0], [255.0, 64.0, 76.0], (t - 0.5) * 2.0)
    }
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
