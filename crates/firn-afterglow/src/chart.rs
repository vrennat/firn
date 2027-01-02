//! A map of playable attacks, in source seconds. There is no metronome
//! running through the quiet parts, and no assumption of a fixed tempo.
mod beats;
#[cfg(test)]
mod made;
mod sections;
mod snare;
mod spectrum;
use super::{Song, energy::Energy};
pub use spectrum::Window;

pub const HZ: usize = 100;
/// Even on a fast track, leave time for the skier to set another edge.
const TURN: usize = 68;

#[derive(Clone, Copy, Debug)]
pub struct Accent {
    pub at: f64,
    pub strength: f32,
    pub bright: f32,
}

pub struct Chart {
    pub accents: Vec<Accent>,
    pub beats: Vec<f64>,
    strokes: Vec<beats::Stroke>,
    snare: Vec<snare::Hit>,
    light: Vec<Energy>,
    spectrogram: spectrum::Spectrogram,
    sections: Vec<sections::Section>,
}

impl Chart {
    /// Analyse without a cancellation source.
    pub fn read(song: &Song) -> Self {
        Self::analyse(song, &super::Cancel::default()).unwrap()
    }

    pub fn analyse(song: &Song, cancel: &super::Cancel) -> Result<Self, &'static str> {
        let levels = bands(song, cancel)?;
        let peak = levels.iter().flatten().copied().fold(0.0, f32::max);
        let floor = (peak * 0.009).max(0.0003);
        let mut bed = [0.0_f32; 3];
        let mut rise = Vec::with_capacity(levels.len());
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
        }
        let mut light = Energy::read(&levels, &rise, floor);
        let spectrogram = if peak > floor {
            spectrum::measure(song, &mut light, floor, cancel)?
        } else {
            spectrum::Spectrogram::default()
        };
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
        let mut beats = beats::read(&levels, floor);
        if beats.is_empty() {
            beats.extend(accents.iter().map(|a| a.at));
        }
        cancel.check()?;
        let sections = sections::read(&levels, &rise, floor, &beats, &accents);
        let strokes = beats::strokes(&rise, &levels);
        let snare = snare::read(song, cancel)?;
        // Integrate velocity once on the song clock. A beat carries the
        // curtains forward instead of strobing the entire sky. Seeking
        // to the same sample always returns exactly the same shapes.
        let mut gust = 0_f32;
        let mut angle = 0_f64;
        for (i, e) in light.iter_mut().enumerate() {
            let hit = beats::envelope(&beats, i as f64 / HZ as f64).max(0.42 * e.pulse);
            gust += (hit - gust) * if hit > gust { 0.13 } else { 0.054 };
            e.gust = gust;
            e.phase = angle as f32;
            let speed = (0.12 + e.section * 0.23 + gust * 1.34) * e.presence;
            angle += speed as f64 / HZ as f64;
        }
        Ok(Self {
            accents,
            light,
            spectrogram,
            sections,
            strokes,
            snare,
            beats,
        })
    }

    pub fn spectrogram(&self, seconds: f64, out: &mut Window) {
        self.spectrogram.window(seconds, out);
    }

    /// Four strokes span the last 600 ms, including the subdivisions
    /// too close to one another for a playable turn.
    pub fn strokes(&self, now: f64) -> [glam::Vec4; 4] {
        let end = self.strokes.partition_point(|s| s.at <= now);
        let mut rows = [glam::Vec4::ZERO; 4];
        for (row, hit) in rows.iter_mut().zip(self.strokes[..end].iter().rev()) {
            let age = (now - hit.at) as f32;
            if age >= 0.6 {
                break;
            }
            *row = glam::Vec4::new(age, hit.strength, hit.bass, hit.bright);
        }
        rows
    }

    /// The snare that sounds now: seconds since the hit, and its strength.
    pub fn snare(&self, now: f64) -> Option<(f32, f32)> {
        let past = self.snare.partition_point(|h| h.at <= now);
        let hit = &self.snare[past.checked_sub(1)?];
        let age = (now - hit.at) as f32;
        (age < 0.6).then_some((age, hit.strength))
    }

    /// The broad shape follows the balance of the last second of
    /// audio. Use song time so a seek and a slow frame agree, and
    /// leave the individual peaks free to respond to the latest hit.
    pub fn balance(&self, seconds: f64) -> glam::Vec4 {
        if seconds < 0. {
            return glam::Vec4::ZERO;
        }
        let end = ((seconds * HZ as f64) as usize + 1).min(self.light.len());
        let span = &self.light[end.saturating_sub(HZ)..end];
        let mut mix = glam::Vec4::ZERO;
        for energy in span {
            let [low, mid, high] = energy.spectrum;
            let bass = 0.5 * low.x + 0.125 * low.element_sum();
            mix += glam::Vec4::new(
                bass,
                0.25 * mid.element_sum(),
                0.25 * high.element_sum(),
                energy.pulse,
            );
        }
        mix / HZ as f32
    }

    pub fn palette(&self, seconds: f64) -> [glam::Vec3; 2] {
        sections::palette(&self.sections, seconds)
    }

    pub fn changes(&self) -> impl Iterator<Item = f64> + '_ {
        self.sections.iter().skip(1).map(|s| s.at)
    }

    // Sometimes a section change lands on a beat without a strong
    // transient. Only promote that beat if it got an actual takeoff.
    // Replace a nearby pickup so the two scoring windows cannot overlap.
    pub(crate) fn mark_takeoff(&mut self, at: f64) {
        let width = 2. * super::line::WINDOW;
        let i = self.accents.partition_point(|a| a.at < at - width);
        let end = self.accents.partition_point(|a| a.at <= at + width);
        // An existing launch keeps its strength, even when a
        // pickup falls just before it in the same scoring window.
        if self.accents[i..end].iter().any(|a| a.at == at) {
            return;
        }
        let e = self.light(at);
        let launch = Accent {
            at,
            strength: 0.76 + 0.24 * e.level,
            bright: e.bright,
        };
        self.accents.splice(i..end, [launch]);
    }

    pub fn silent(&self) -> bool {
        self.light.iter().all(|v| v.level == 0.)
    }

    pub fn light(&self, seconds: f64) -> Energy {
        let tick = seconds.max(0.) * HZ as f64;
        let Some((&a, rest)) = self
            .light
            .get(tick as usize..)
            .and_then(|slice| slice.split_first())
        else {
            return Energy::default();
        };
        if seconds < 0. {
            // Anticipate the section during count-in, hold the attack
            // itself for the instant it is heard.
            return Energy {
                level: 0.,
                pulse: 0.,
                gust: 0.,
                spectrum: Default::default(),
                ..a
            };
        }
        let mut e = Energy::between(a, rest.first().copied().unwrap_or(a), tick.fract() as f32);
        let beat = beats::envelope(&self.beats, seconds);
        e.pulse = (0.34 * e.pulse).max(beat);
        e
    }
}

/// Two one-pole low passes split the signal into three bands. Measure the
/// channels separately so a wide or phase-inverted hit still makes a mark.
fn bands(song: &Song, cancel: &super::Cancel) -> Result<Vec<[f32; 3]>, &'static str> {
    let rate = song.rate as usize;
    let coefficient = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate as f32).exp();
    let slow = coefficient(185.);
    let fast = coefficient(2400.);
    let mut lo = [0.; 2];
    let mut mid = [0.; 2];
    let count = (song.frames.len() * HZ).div_ceil(rate);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        cancel.check()?;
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LEAD, Slope, slope::PACE};

    #[test]
    fn a_takeoff_preserves_an_existing_accent_with_a_close_pickup() {
        let mut chart = Chart {
            strokes: vec![],
            snare: vec![],
            spectrogram: Default::default(),
            accents: [4.8, 5.0]
                .map(|at| Accent {
                    at,
                    strength: 0.9,
                    bright: 0.4,
                })
                .into(),
            beats: vec![],
            light: vec![],
            sections: vec![],
        };
        chart.mark_takeoff(5.);
        assert_eq!(chart.accents.len(), 2);
        assert_eq!(chart.accents[1].strength, 0.9);
        assert_eq!(chart.accents[1].bright, 0.4);
    }

    #[test]
    fn a_change_without_a_peak_gets_a_jump_and_just_one_scoring_window() {
        let event = |at| Accent {
            at,
            strength: 0.8,
            bright: 0.6,
        };
        // A change of timbre at constant level. The two pickups
        // straddle it, close enough that either could steal the jump.
        let mut chart = Chart {
            strokes: vec![],
            snare: vec![],
            spectrogram: Default::default(),
            accents: vec![event(5.65), event(6.35), event(11.1)],
            beats: vec![6.],
            light: vec![
                Energy {
                    level: 0.7,
                    section: 0.55,
                    presence: 1.,
                    ..Default::default()
                };
                15 * HZ
            ],
            sections: vec![
                sections::Section { at: 0., palette: 0 },
                sections::Section { at: 6., palette: 1 },
            ],
        };
        let hill = Slope::new(&mut chart, 15., 7);
        assert!(
            hill.flights
                .iter()
                .skip(1)
                .all(|f| f.lip / PACE - LEAD > 15.)
        );
        assert!((hill.flights[0].lip / PACE - LEAD - 6.).abs() < 0.1);
        let times = chart.accents.iter().map(|a| a.at).collect::<Vec<_>>();
        assert_eq!(times, [6., 11.1]);
        assert_eq!(chart.accents[1].strength, 0.8);
    }

    #[test]
    fn close_attacks_travel_across_the_snow_without_adding_scoring_windows() {
        let mut song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 32000],
        };
        for step in 0..4 {
            song.frames[8000 + 1440 * step] = [25_000; 2];
        }
        let chart = Chart::read(&song);
        let rows = chart.strokes(1.55);
        assert!(rows.iter().all(|row| row.y > 0.));
        assert!((rows[0].x - 0.01).abs() < 0.011);
        assert_eq!(chart.accents.len(), 1);
        assert_eq!(chart.strokes(0.99), [glam::Vec4::ZERO; 4]);
        assert_eq!(chart.strokes(2.3), [glam::Vec4::ZERO; 4]);
        assert_eq!(chart.strokes(1.55), rows);
        assert!(chart.balance(1.55).w > 0.);
        assert_eq!(chart.balance(0.75), glam::Vec4::ZERO);
    }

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
                assert!(chart.light(1.45).level > 0.01);
                assert!(chart.light(9.9).level < 0.001);
            }
        }
    }

    #[test]
    fn count_in_has_no_attack_and_a_long_rest_brings_back_daylight() {
        let mut song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 8 * 8000],
        };
        song.frames[0] = [30_000; 2];
        song.frames[7 * 8000] = [30_000; 2];
        let chart = Chart::read(&song);
        assert_eq!(chart.light(-0.02).pulse, 0.);
        assert_eq!(chart.light(-0.02).level, 0.);
        assert_eq!(chart.light(-0.02).spectrum, [glam::Vec4::ZERO; 3]);
        assert_eq!(chart.balance(-0.02), glam::Vec4::ZERO);
        assert!(chart.balance(0.01).max_element() > 0.);
        assert!(chart.light(0.01).pulse > 0.1);
        assert_eq!(chart.light(0.4).presence, 1.);
        assert_eq!(chart.light(3.5).presence, 0.);
        assert!(chart.light(5.4).presence > 0.3);
        assert_eq!(chart.light(6.8).presence, 1.);
        assert_eq!(chart.accents.len(), 2);
        for pair in chart.light.windows(2) {
            assert!((pair[1].presence - pair[0].presence).abs() < 0.007);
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
        assert_eq!(quiet.light(0.5).level, 0.);
        for pair in song.frames.iter_mut().step_by(12000) {
            *pair = [30000; 2];
        }
        let chart = Chart::read(&song);
        assert!(chart.accents.len() >= 2);
        assert!(chart.accents.windows(2).all(|w| w[1].at - w[0].at >= 0.679));
    }
}
