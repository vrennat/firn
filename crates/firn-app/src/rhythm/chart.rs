//! A map of playable attacks, in source seconds. There is no metronome
//! running through the quiet parts, and no assumption of a fixed tempo.
use super::decode::Song;

const HZ: usize = 100;
/// Even on a fast track, leave time for the skier to set another edge.
const TURN: usize = 68;

#[derive(Clone, Copy, Debug)]
pub(super) struct Accent {
    pub at: f64,
    pub strength: f32,
    pub bright: f32,
}

pub(super) struct Chart {
    pub accents: Vec<Accent>,
    light: Vec<f32>,
}

impl Chart {
    pub fn read(song: &Song) -> Self {
        let levels = bands(song);
        let peak = levels.iter().flatten().copied().fold(0.0, f32::max);
        let floor = (peak * 0.009).max(0.0003);
        let mut bed = [0.0_f32; 3];
        let mut rise = Vec::with_capacity(levels.len());
        let mut light = Vec::with_capacity(levels.len());
        let mut glow = 0.0;
        for level in &levels {
            let mut attack = 0.0;
            for i in 0..3 {
                // A level held across several windows quickly disappears
                // from the attack detector, but carries on lighting the hill.
                let extra = (level[i] - bed[i] * 1.24 - floor).max(0.);
                attack += (extra / (bed[i] + floor)).ln_1p();
                let alpha = if level[i] > bed[i] { 0.55 } else { 0.09 };
                bed[i] += alpha * (level[i] - bed[i]);
            }
            rise.push(attack);
            let power = level.iter().sum::<f32>();
            let target = ((power - floor) / peak.max(floor)).clamp(0., 1.).sqrt();
            glow += (target - glow) * if target > glow { 0.085 } else { 0.025 };
            light.push(glow);
        }
        let mut accents = Vec::new();
        let mut first = 0;
        for (i, &amount) in rise.iter().enumerate() {
            if i < first || amount < 0.72 {
                continue;
            }
            // Compare with nearby attacks in both directions. Keep the first
            // of equal strikes, favouring a strong accent over its pickup.
            let neighbourhood = &rise[i.saturating_sub(30)..(i + 31).min(rise.len())];
            let mean = neighbourhood.iter().sum::<f32>() / neighbourhood.len() as f32;
            if amount < mean * 2.4 || neighbourhood.iter().any(|&x| x > amount + 0.001) {
                continue;
            }
            let [bass, middle, treble] = levels[i];
            accents.push(Accent {
                at: i as f64 / HZ as f64,
                strength: (amount / 6.).clamp(0.25, 1.),
                bright: (treble + 0.32 * middle) / (bass + middle + treble + floor),
            });
            first = i + TURN;
        }
        Self { accents, light }
    }

    pub fn silent(&self) -> bool {
        self.light.iter().all(|v| *v == 0.)
    }

    pub fn light(&self, seconds: f64) -> f32 {
        if seconds < 0. {
            return 0.;
        }
        self.light
            .get((seconds * HZ as f64) as usize)
            .copied()
            .unwrap_or_default()
    }
}

/// Two one-pole low passes split the signal into three bands. Measure the
/// channels separately so a wide or phase-inverted hit still makes a mark.
fn bands(song: &Song) -> Vec<[f32; 3]> {
    let rate = song.rate as usize;
    let coefficient = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate as f32).exp();
    let slow = coefficient(185.);
    let fast = coefficient(2400.);
    let mut lo = [0.; 2];
    let mut mid = [0.; 2];
    let count = (song.frames.len() * HZ).div_ceil(rate);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let block = &song.frames[i * rate / HZ..((i + 1) * rate / HZ).min(song.frames.len())];
        let mut power = [0.; 3];
        for pair in block {
            for ch in 0..2 {
                let x = pair[ch] as f32 / 32768.;
                lo[ch] += slow * (x - lo[ch]);
                mid[ch] += fast * (x - mid[ch]);
                let parts = [lo[ch], mid[ch] - lo[ch], x - mid[ch]];
                for j in 0..3 {
                    power[j] += parts[j] * parts[j];
                }
            }
        }
        out.push(power.map(|p| (0.5 * p / block.len() as f32).sqrt()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_survive_gain_stereo_and_a_change_of_pace_then_go_quiet() {
        let times = [0.437, 1.437, 2.437, 3.209, 3.986, 5.678];
        for rate in [8000, 22050, 44100, 48000] {
            for gain in [1800, 24000] {
                let mut song = Song {
                    rate,
                    frames: vec![[0; 2]; 10 * rate as usize],
                };
                for t in times {
                    let i = (t * f64::from(rate)) as usize;
                    song.frames[i] = [gain, -gain];
                }
                let chart = Chart::read(&song);
                assert_eq!(chart.accents.len(), times.len(), "{rate} {gain}");
                for (a, t) in chart.accents.iter().zip(times) {
                    assert!((a.at - t).abs() <= 0.011);
                    assert!((0.25..=1.0).contains(&a.strength));
                    assert!((0.0..=1.0).contains(&a.bright));
                }
                assert!(chart.light(1.45) > 0.01);
                assert!(chart.light(9.9) < 0.001);
            }
        }
    }

    #[test]
    fn silence_has_no_chart_and_close_clicks_cannot_demand_impossible_turns() {
        let mut song = Song {
            rate: 48000,
            frames: vec![[0; 2]; 96000],
        };
        let quiet = Chart::read(&song);
        assert!(quiet.accents.is_empty());
        assert_eq!(quiet.light(0.5), 0.);
        for pair in song.frames.iter_mut().step_by(12000) {
            *pair = [30000; 2];
        }
        let chart = Chart::read(&song);
        assert!(chart.accents.len() >= 2);
        assert!(chart.accents.windows(2).all(|w| w[1].at - w[0].at >= 0.679));
    }
}
