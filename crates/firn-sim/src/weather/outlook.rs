//! What the weather does while someone skis in it. The picture, the sound and the wind
//! all read this one state, so a squall that closes in is seen, heard and felt at once.
//! It depends on nothing but the seed and the time of the run, and a replay sees the
//! same sky as the run did.

use serde::{Deserialize, Serialize};

use crate::math::{Pcg32, TAU, clamp, sin};

/// The weather of a run: what it is like on the whole, and how far it strays from that.
/// All from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outlook {
    /// Cloud lying on the mountain. At 1 there is no sun and no sky.
    pub murk: f64,
    /// Falling snow.
    pub snow: f64,
    /// Share of the sky behind the broken clouds above the peaks, which throw shadows.
    pub cloud: f64,
    /// How far up the mountain a sea of cloud reaches that fills the valley, with the sun
    /// above it. 0 is none.
    pub sea: f64,
    /// 0 stays as it is. At 1 the snow all but stops in a lull and doubles in a squall.
    pub change: f64,
}

/// The weather at one moment of a run. As in [`Outlook`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    pub murk: f64,
    pub snow: f64,
    pub cloud: f64,
    pub sea: f64,
}

/// Light lost in that sea, per metre.
pub const SEA: f64 = 0.0105;

/// Seconds from one squall to the next, and of a slower and a faster wave on top that
/// keep them from coming like clockwork. The first makes sure that a run of two
/// minutes has seen both sides of the weather.
const PERIODS: [f64; 3] = [68.0, 157.0, 29.0];
const SHARES: [f64; 3] = [0.68, 0.18, 0.14];
/// The wind gets up this long before the snow does, s.
const HERALD: f64 = 7.0;

/// Where between a lull, -1, and the middle of a squall, 1, the weather is.
fn squall(seed: u64, time: f64) -> f64 {
    let mut rng = Pcg32::new(seed, 0x5351_5541);
    let mut sum = 0.0;
    for (period, share) in PERIODS.into_iter().zip(SHARES) {
        sum += share * sin(TAU * time / period + rng.range(0.0, TAU));
    }
    sum
}

/// How many times its mean the wind blows at a moment, gusts aside.
pub(crate) fn swell(change: f64, seed: u64, time: f64) -> f64 {
    if change == 0.0 {
        return 1.0;
    }
    1.0 + 0.4 * change * squall(seed, time + HERALD)
}

impl Outlook {
    pub fn at(&self, seed: u64, time: f64) -> Now {
        let s = self.change * squall(seed, time);
        Now {
            murk: clamp(self.murk * (1.0 + 0.55 * s), 0.0, 1.0),
            snow: clamp(self.snow * (1.0 + s), 0.0, 1.0),
            cloud: clamp(self.cloud * (1.0 + 0.6 * s), 0.0, 1.0),
            sea: clamp(self.sea * (1.0 + 0.3 * s), 0.0, 1.0),
        }
    }
}

impl Now {
    /// How fast light is lost on its way through the falling snow and the cloud, per
    /// metre. `curtain` in `light.wgsl` makes up to 1.4 times that of it where a
    /// gust is. In the worst squall a skier at 30 m/s still sees half the contrast of
    /// what comes in two seconds.
    pub fn thickness(&self) -> f64 {
        // Fine suspended snow fills in the gaps between visible flakes
        // well before the peak of the storm.
        let veil = crate::math::smoothstep(0.32, 0.80, self.snow);
        let density = self.snow + veil * (1. - self.snow);
        0.0002 * self.murk + (0.0012 + 0.0064 * density) * self.snow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::exp;
    use crate::weather::presets;

    fn seconds(o: Outlook, seed: u64, n: usize) -> impl Iterator<Item = Now> {
        (0..n).map(move |t| o.at(seed, t as f64))
    }

    #[test]
    fn a_storm_closes_in_and_lifts_within_two_minutes() {
        let storm = presets().into_iter().find(|p| p.name == "Storm day");
        let storm = storm.unwrap().sky;
        for seed in 0..200 {
            let snow = || seconds(storm, seed, 120).map(|n| n.snow);
            let (most, least) = (snow().fold(0.0, f64::max), snow().fold(1.0, f64::min));
            assert!(most > 1.8 * least + 0.2, "seed {seed}: {least} to {most}");
        }
    }

    #[test]
    fn it_never_jumps_and_never_blinds() {
        for preset in presets() {
            for seed in 0..50 {
                let all: std::vec::Vec<Now> = seconds(preset.sky, seed, 600).collect();
                for pair in all.windows(2) {
                    let step = (pair[1].snow - pair[0].snow).abs();
                    assert!(step < 0.1, "{}: {step} in a second", preset.name);
                }
                for now in &all {
                    let sea = if now.sea > 0.0 { SEA } else { 0.0 };
                    let left = exp(-(1.4 * now.thickness() + sea) * 60.0);
                    assert!(left > 0.5, "{}: {left} of the contrast", preset.name);
                }
            }
        }
    }

    #[test]
    fn settled_weather_stands_still() {
        let still = Outlook {
            murk: 0.4,
            snow: 0.3,
            cloud: 0.2,
            sea: 0.0,
            change: 0.0,
        };
        let first = still.at(5, 0.0);
        assert!(seconds(still, 5, 200).all(|n| n == first));
        assert_eq!((first.murk, first.snow, first.cloud), (0.4, 0.3, 0.2));
        assert_eq!(swell(0.0, 5, 77.0), 1.0);
    }
}
