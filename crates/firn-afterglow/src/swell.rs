//! A beat can move a bank of snow, never the skier. Wait for a real flight
//! and the solver's own impact estimate. Once the bank sets, leave it there
//! for the landing, carve away, and every subsequent replay of that instant.
use super::{LEAD, Slope, chart::Chart};
use firn_sim::{sim::Sim, snapshot::SkierMode, terrain::SurfacePoint};
use glam::{DVec2, Vec3Swizzles, Vec4};
use std::{ops::RangeInclusive, sync::RwLock};

/// How much earlier or later than expected a landing on a strong beat may
/// come. A deeper hollow would be too steep, so a longer wait falls short.
const STRONG: RangeInclusive<f64> = -0.3..=0.2;
/// The same either way for any beat. Beyond it lies a break in the song.
const REACH: f64 = 0.28;
/// The bank needs this long to move and settle.
const NOTICE: f64 = 0.44;

#[derive(Clone, Copy, Debug)]
struct Wave {
    start: f64,
    set: f64,
    // x, z, vertical offset, inverse squared radius. Also read by snow.wgsl.
    crest: Vec4,
}

impl Wave {
    fn at(self, time: f64) -> Vec4 {
        let t = ((time - self.start) / (self.set - self.start)).clamp(0., 1.) as f32;
        let mut p = self.crest;
        p.z *= t * t * (3. - 2. * t);
        p
    }
}

#[derive(Default)]
struct Water {
    // One small event per substantial flight, never a copy of the terrain.
    waves: Vec<Wave>,
    current: Vec4,
    decided: bool,
}

impl Water {
    fn seek(&mut self, clock: f64) {
        let end = self.waves.partition_point(|w| w.start <= clock);
        self.current = self.waves[..end].last().map_or(Vec4::ZERO, |w| w.at(clock));
    }
}

pub struct Swell {
    beats: Vec<f64>,
    strong: Vec<f64>,
    water: RwLock<Water>,
}

impl Swell {
    pub fn new(chart: &Chart) -> Self {
        let strong: Vec<_> = chart.accents.iter().map(|a| a.at + LEAD).collect();
        let beats = if chart.beats.is_empty() {
            strong.clone()
        } else {
            chart.beats.iter().map(|t| t + LEAD).collect()
        };
        Self {
            beats,
            strong,
            water: RwLock::default(),
        }
    }

    pub fn seek(&self, time: f64) {
        self.water.write().unwrap().seek(time);
    }

    /// Seconds from the nearest beat and from the nearest strong one.
    /// Positive when `time` is late.
    pub fn off(&self, time: f64) -> [Option<f64>; 2] {
        [&self.beats, &self.strong].map(|list| nearest(list, time).map(|beat| time - beat))
    }

    pub fn current(&self) -> Vec4 {
        self.water.read().unwrap().current
    }

    pub fn ride(&self, hill: &Slope, sim: &Sim) {
        let snap = sim.snapshot();
        let flight = sim.skier.control.flight;
        let mut water = self.water.write().unwrap();
        if snap.mode != SkierMode::Airborne || flight.air < 0.22 {
            water.decided = false;
        } else if !water.decided && flight.left <= 1.12 {
            water.decided = true;
            if let Some(wave) = self.bank(hill, sim, water.current) {
                water.waves.push(wave);
            }
        }
        if let Some(&last) = water.waves.last()
            && water.current != last.crest
        {
            water.current = last.at(snap.time);
        }
    }

    fn bank(&self, hill: &Slope, sim: &Sim, old: Vec4) -> Option<Wave> {
        let s = sim.snapshot();
        let flight = sim.skier.control.flight;
        let left = flight.left + flight.later;
        let v = s.velocity;
        let ground_speed = v.xz().length();
        if left < 0.54 || ground_speed < 12. || v.z < 6. {
            return None;
        }
        let contact = s.time + left;
        // Snow that rises early takes away the time to finish a turn.
        let open = |beat: &f64| beat - s.time >= NOTICE && !(*beat < contact && s.trick.on);
        let strong = nearest(&self.strong, contact)
            .filter(|beat| STRONG.contains(&(beat - contact)))
            .filter(open);
        let any = || {
            nearest(&self.beats, contact)
                .filter(|beat| (beat - contact).abs() <= REACH)
                .filter(open)
        };
        let beat = strong.or_else(any)?;
        let dt = beat - contact;
        let here = s.com.xz();
        if old.w > 0.
            && (here - DVec2::new(old.x as f64, old.y as f64)).length_squared() * (old.w as f64)
                < 1.21
        {
            return None;
        }
        // Air resistance shortens the forward distance a little. A broad,
        // level crown tolerates small differences in posture after takeoff.
        let t = beat - s.time;
        let p = here + v.xz() * (t * (1. - 0.025 * t));
        let bed = hill.bed(p.x, p.y);
        let closing = bed.dhdx * v.x + bed.dhdz * v.z - v.y + 9.81 * left;
        if closing < 1.85 {
            return None;
        }
        let radius = (1.8 * ground_speed).clamp(30., 85.);
        // A steel box and its takeoff are solid. Leave their foundations alone.
        if hill.boxes().iter().any(|rail| {
            p.y + 1.54 * radius >= rail.lip().top.z - 24.
                && p.y - radius <= rail.at(rail.length()).p.z + 5.
                && crate::slope::off(p.x, hill.arc.x(p.y)).abs() < radius + 12.
        }) {
            return None;
        }
        // When delaying a touch, use the uphill flank of the depression.
        // The extra slope absorbs the speed accumulated during the delay.
        let shift: f64 = if dt > 0. {
            (0.59 - closing * 0.012).clamp(0.38, 0.54)
        } else {
            0.
        };
        let q = shift * shift;
        let scale = (1. - q).powi(3) * (1. + 3. * q);
        let limit = (radius * 0.05).min(3.4);
        let height = (-dt * (closing + 4.905 * dt) / scale).clamp(-limit, limit);
        Some(Wave {
            start: s.time,
            set: s.time + (t.min(left) - 0.45).clamp(0.22, 0.88),
            crest: Vec4::new(
                p.x as f32,
                (p.y + radius * shift) as f32,
                height as f32,
                radius.powi(-2) as f32,
            ),
        })
    }
}

fn nearest(list: &[f64], time: f64) -> Option<f64> {
    let i = list.partition_point(|t| *t < time);
    list[i.saturating_sub(1)..(i + 1).min(list.len())]
        .iter()
        .copied()
        .min_by(|a, b| (a - time).abs().total_cmp(&(b - time).abs()))
}

// Compact support, flat at the centre, with matching value, slope and
// curvature at the edge. The GPU uses the same polynomial on cached terrain.
pub fn displace(point: &mut SurfacePoint, wave: Vec4, x: f64, z: f64) {
    if wave.z == 0. {
        return;
    }
    let dx = x - f64::from(wave.x);
    let dz = z - f64::from(wave.y);
    let k = f64::from(wave.w);
    let q = (dx * dx + dz * dz) * k;
    if q < 1. {
        let u = 1. - q;
        let a = f64::from(wave.z) * u * u;
        point.height += a * u * (1. + 3. * q);
        let slope = -24. * a * q * k;
        point.dhdx += slope * dx;
        point.dhdz += slope * dz;
    }
}
