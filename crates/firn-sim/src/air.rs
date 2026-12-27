//! The moving air over a mountain: a steady wind with gusts that travel across the
//! slope. Everything the wind touches asks here, so that the gust which bends the
//! trees and lifts the snow is the one that pushes the skier.
//!
//! Gusts are a few long waves carried along by the wind itself. That is cheap, the
//! same on every machine, and a shader can add up the same waves: see [`Air::waves`]
//! and `gust` in `light.wgsl`.

use glam::DVec3;

use crate::math::{Pcg32, TAU, atan2, clamp, cos, floor, fmax, lerp, sin, smoothstep};
use crate::terrain::Terrain;
use crate::weather::{WeatherPreset, outlook::swell};

/// Waves in the gusts.
pub const WAVES: usize = 4;

/// Of each wave: its length, m, its bearing off the wind, rad, and its share.
/// The shares add up to 1. No length divides another, or the gusts would repeat.
const SHAPE: [[f64; 3]; WAVES] = [
    [210.0, -0.20, 0.42],
    [97.0, 0.36, 0.29],
    [43.0, -0.58, 0.18],
    [19.0, 0.72, 0.11],
];
/// Gusts cross a slope at least this fast, m/s, also in a light wind.
const SLOWEST: f64 = 2.5;
/// How far the wind turns in the strongest gusts, rad.
const VEER: f64 = 0.5;

/// Wind that blows in gusts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    /// Mean velocity, m/s, world axes.
    pub mean: DVec3,
    /// 0 is steady. At 1 a gust is up to 2.5 times the mean and a lull half of it.
    pub gusts: f64,
    /// How far it picks up and dies down with the squalls: see [`Outlook::change`].
    ///
    /// [`Outlook::change`]: crate::weather::Outlook::change
    pub change: f64,
    pub seed: u64,
}

impl Air {
    /// The wind at the end of a weather history. `wind_from` is the compass bearing
    /// it blows from: 0 is north, a quarter turn is east. Stronger wind gusts more,
    /// and so does a storm.
    pub fn of(weather: &WeatherPreset) -> Self {
        let Some(last) = weather.hours.last() else {
            return Self::default();
        };
        let speed = fmax(last.wind, 0.0);
        let from = last.wind_from;
        Self {
            mean: DVec3::new(-sin(from) * speed, 0.0, cos(from) * speed),
            gusts: clamp(0.15 + 0.025 * speed + 0.2 * weather.sky.snow, 0.0, 0.7),
            change: weather.sky.change,
            seed: weather.seed,
        }
    }

    /// The waves at a moment, for points measured from `from`: along x and z,
    /// rad/m, the phase there, 0 to 2π, and the share.
    pub fn waves(&self, from: DVec3, time: f64) -> [[f64; 4]; WAVES] {
        let bearing = atan2(self.mean.z, self.mean.x);
        let speed = fmax(self.mean.length(), SLOWEST);
        let mut rng = Pcg32::new(self.seed, 0x4149_5253);
        SHAPE.map(|[length, off, share]| {
            let k = TAU / length;
            let (x, z) = (k * cos(bearing + off), k * sin(bearing + off));
            // Carried by the wind, so a crest moves along it at its speed.
            let carried = k * cos(off) * speed * time;
            let phase = x * from.x + z * from.z - carried + rng.range(0.0, TAU);
            [x, z, phase - floor(phase / TAU) * TAU, share]
        })
    }

    /// How many times the mean wind blows, gusts aside. Over a minute or so it picks up
    /// and dies down.
    pub fn swell(&self, time: f64) -> f64 {
        swell(self.change, self.seed, time)
    }

    /// The wind at a place and time, m/s.
    pub fn at(&self, p: DVec3, time: f64) -> DVec3 {
        let steady = self.mean * self.swell(time);
        if self.gusts == 0.0 {
            return steady;
        }
        let waves = self.waves(p, time);
        let turn =
            VEER * self.gusts * (waves[1][3] * cos(waves[1][2]) + waves[2][3] * cos(waves[2][2]));
        let (s, c) = (sin(turn), cos(turn));
        let v = steady * strength(self.gusts, waves.iter().map(|w| w[3] * sin(w[2])).sum());
        DVec3::new(c * v.x - s * v.z, v.y, s * v.x + c * v.z)
    }

    /// The wind on a skier at a place and time, m/s: what the land leaves of it.
    pub fn over(&self, terrain: &dyn Terrain, p: DVec3, time: f64) -> DVec3 {
        if self.mean == DVec3::ZERO {
            return DVec3::ZERO;
        }
        let near = terrain.openness(p.x, p.z, atan2(-self.mean.x, self.mean.z));
        // High above the snow nothing is in the way.
        let height = p.y - terrain.height(p.x, p.z);
        self.at(p, time) * lerp(near, 1.0, smoothstep(4.0, 20.0, height))
    }
}

/// How many times the mean wind blows where the waves add up to `sum`, -1 to 1.
/// Gusts rise further above the mean than lulls fall below it.
fn strength(gusts: f64, sum: f64) -> f64 {
    1.0 + gusts * (sum + 0.5 * sum * sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIR: Air = Air {
        mean: DVec3::new(6.0, 0.0, -8.0),
        gusts: 0.6,
        change: 0.0,
        seed: 7,
    };

    #[test]
    fn without_gusts_the_wind_is_exactly_the_mean() {
        let still = Air { gusts: 0.0, ..AIR };
        for i in 0..50 {
            let p = DVec3::new(i as f64 * 31.0, 0.0, i as f64 * -17.0);
            assert_eq!(still.at(p, i as f64 * 0.7), AIR.mean);
        }
    }

    #[test]
    fn gusts_rise_and_fall_around_the_mean() {
        let speeds: std::vec::Vec<f64> = (0..20_000)
            .map(|i| {
                AIR.at(DVec3::new(400.0, 0.0, 900.0), i as f64 * 0.1)
                    .length()
            })
            .collect();
        let mean = speeds.iter().sum::<f64>() / speeds.len() as f64;
        let most = speeds.iter().fold(0.0, |a: f64, b| a.max(*b));
        let least = speeds.iter().fold(99.0, |a: f64, b| a.min(*b));
        assert!((9.5..11.5).contains(&mean), "mean {mean}");
        assert!(most > 14.0 && most < 19.1, "strongest {most}");
        assert!(least > 6.9 && least < 8.2, "weakest {least}");
    }

    #[test]
    fn the_wind_blows_from_its_bearing() {
        let mut weather = crate::weather::presets().remove(0);
        let last = weather.hours.last_mut().unwrap();
        (last.wind, last.wind_from) = (8.0, 0.25 * TAU);
        let wind = Air::of(&weather).mean;
        assert!(
            (wind - DVec3::new(-8.0, 0.0, 0.0)).length() < 1e-9,
            "{wind}"
        );
    }

    #[test]
    fn a_gust_travels_downwind() {
        // What blows here now is felt further along the wind a little later. The
        // waves run a few degrees off the wind, so that holds over a short way.
        let here = DVec3::new(100.0, 0.0, 50.0);
        let step = 1.0;
        let on = here + AIR.mean * step;
        for i in 0..200 {
            let t = i as f64 * 0.9;
            let (a, b) = (AIR.at(here, t).length(), AIR.at(on, t + step).length());
            assert!((a - b).abs() < 1.6, "{a} here, {b} further on");
        }
    }

    #[test]
    fn the_waves_for_the_shader_add_up_to_the_same_wind() {
        let (eye, t) = (DVec3::new(1234.5, 800.0, -321.0), 77.7);
        let waves = AIR.waves(eye, t);
        for i in 0..40 {
            let off = DVec3::new(i as f64 * 7.0 - 140.0, 0.0, 90.0 - i as f64 * 5.0);
            let sum = (waves.iter())
                .map(|[x, z, phase, share]| share * sin(x * off.x + z * off.z + phase))
                .sum();
            let speed = AIR.mean.length() * strength(AIR.gusts, sum);
            assert!((speed - AIR.at(eye + off, t).length()).abs() < 1e-6);
        }
    }
}
