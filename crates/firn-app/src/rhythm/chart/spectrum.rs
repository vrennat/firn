//! A stereo filter-bank spectrogram. Each column records both the
//! sustained sound and the excess above its recent level. History is
//! always taken from source time, including on the first frame of a seek.
use super::{HZ, Song};
use crate::rhythm::{Cancel, energy::Energy};
use glam::Vec4;

const BANDS: usize = 24;
const ROWS: usize = 48;
const STRIDE: usize = 4; // 40 ms between rows, 1.88 s from hem to crown.

// Two bytes per band per 10 ms tick, at most 8.64 MB on a half-hour
// track. Expand just the visible slice to WGSL's unpack2x16unorm format.
type Column = [[u8; 2]; BANDS];
pub(in crate::rhythm) type Window = [[u32; BANDS]; ROWS];

#[derive(Default)]
pub(super) struct Spectrogram(Vec<Column>);

impl Spectrogram {
    pub(super) fn window(&self, seconds: f64, out: &mut Window) {
        let tick = seconds * HZ as f64;
        for (i, row) in out.iter_mut().enumerate() {
            let at = tick - (i * STRIDE) as f64;
            if at < 0. || at >= self.0.len() as f64 {
                row.fill(0);
                continue;
            }
            let a = &self.0[at as usize];
            let b = self.0.get(at as usize + 1).unwrap_or(a);
            let t = at.fract() as f32;
            let mix = |a: u8, b: u8| ((a as f32 + (b as f32 - a as f32) * t) * 257.) as u32;
            for ((cell, a), b) in row.iter_mut().zip(a).zip(b) {
                *cell = mix(a[0], b[0]) | (mix(a[1], b[1]) << 16);
            }
        }
    }
}

// Four roughly third-octave bands per SIMD group. Filter the stereo
// channels independently so opposite-polarity details retain their power.
#[derive(Default)]
struct Bank {
    gain: Vec4,
    step: Vec4,
    state: [[Vec4; 2]; 2],
    reference: Vec4,
    mean: Vec4,
    body: Vec4,
    crest: Vec4,
}

impl Bank {
    const DAMPING: f32 = 0.235;

    fn new(group: usize, rate: usize) -> Self {
        let top = 10_000_f32.min(0.42 * rate as f32);
        let step = Vec4::from_array(std::array::from_fn(|i| {
            let hz = 48. * (top / 48.).powf((group * 4 + i) as f32 / (BANDS - 1) as f32);
            (std::f32::consts::PI * hz / rate as f32).tan()
        }));
        Self {
            step,
            gain: (Vec4::ONE + step * (step + Self::DAMPING)).recip(),
            ..Default::default()
        }
    }

    fn block(&mut self, pairs: &[[i16; 2]], floor: f32) {
        let mut power = Vec4::ZERO;
        for pair in pairs {
            for (state, &sample) in self.state.iter_mut().zip(pair) {
                // Trapezoidal state variable filter. Read the band pass
                // from the first integrator before advancing both.
                let [band, low] = *state;
                let residual = Vec4::splat(sample as f32) - low;
                let mid = (band + self.step * residual) * self.gain;
                *state = [mid + mid - band, low + (self.step + self.step) * mid];
                power += mid * mid;
            }
        }
        // Flush residuals below a fraction of a PCM step.
        for state in &mut self.state {
            let tiny = (state[0].abs() + state[1].abs()).cmplt(Vec4::splat(0.0001));
            for value in state {
                *value = Vec4::select(tiny, Vec4::ZERO, *value);
            }
        }
        let norm = Self::DAMPING / (32768. * (2. * pairs.len() as f32).sqrt());
        let above = (power.sqrt() * norm - floor).max(Vec4::ZERO);
        // Compress against each band's own rolling peak. A loud bass
        // note cannot duck a quiet high detail. Compare to a shorter bed
        // to separate a new strike from a sustained wash in the same band.
        self.reference = (self.reference * 0.997).max(above);
        self.mean += (above - self.mean) * 0.022;
        let range = self.reference + 2.5 * floor;
        let attack = (above - self.mean).max(Vec4::ZERO);
        let body = above / range - self.body;
        let crest = attack / range - self.crest;
        self.body += 0.17 * body.max(Vec4::ZERO) + 0.064 * body.min(Vec4::ZERO);
        self.crest += 0.29 * crest.max(Vec4::ZERO) + 0.125 * crest.min(Vec4::ZERO);
    }
}

pub(super) fn measure(
    song: &Song,
    light: &mut [Energy],
    floor: f32,
    cancel: &Cancel,
) -> Result<Spectrogram, &'static str> {
    let rate = song.rate as usize;
    let mut banks: [Bank; BANDS / 4] = std::array::from_fn(|i| Bank::new(i, rate));
    let mut history = Vec::with_capacity(light.len());
    for (tick, out) in light.iter_mut().enumerate() {
        cancel.check()?;
        let start = tick * rate / HZ;
        let end = ((tick + 1) * rate / HZ).min(song.frames.len());
        let mut column = Column::default();
        for (i, bank) in banks.iter_mut().enumerate() {
            bank.block(&song.frames[start..end], floor);
            for j in 0..4 {
                column[i * 4 + j] = [bank.body[j], bank.crest[j]].map(|x| (255. * x + 0.5) as u8);
            }
            // Adjacent pairs still drive the twelve wider live indicators.
            let level = 0.64 * bank.body + 0.36 * bank.crest;
            for j in 0..2 {
                out.spectrum[i / 2][i % 2 * 2 + j] = level[j * 2].max(level[j * 2 + 1]);
            }
        }
        history.push(column);
    }
    Ok(Spectrogram(history))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seek_rebuilds_the_same_spectrum_including_the_tails_of_attacks() {
        let mut song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 8000 * 4],
        };
        // A sustained noise floor with an abrupt start and stop.
        let mut noise = 731_u32;
        for pair in &mut song.frames[800..15200] {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let sample = (noise as i32 >> 17) as i16;
            *pair = [sample, -sample];
        }
        let mut light = vec![Energy::default(); HZ * 4];
        let data = measure(&song, &mut light, 0.0007, &Cancel::default()).unwrap();
        let mut rows = [[0; BANDS]; ROWS];
        data.window(0.20, &mut rows);
        let body = |row: &[u32; BANDS]| row.iter().map(|x| x & 0xffff).sum::<u32>();
        let crest = |row: &[u32; BANDS]| row.iter().map(|x| x >> 16).sum::<u32>();
        let onset = rows;
        assert!(crest(&onset[0]) > 0 && body(&onset[0]) > 0);
        assert!(onset[3..].iter().flatten().all(|&x| x == 0));
        data.window(1.68, &mut rows);
        assert_eq!(rows[37], onset[0]);
        assert!(body(&rows[0]) > crest(&rows[0]) * 2);
        assert!(crest(&rows[0]) * 2 < crest(&onset[0]));
        data.window(3.80, &mut rows);
        assert_eq!(rows[0], [0; BANDS]);
        assert!(body(&rows[47]) > 0);
        data.window(-0.01, &mut rows);
        assert!(rows.iter().flatten().all(|&x| x == 0));
        data.window(0.20, &mut rows);
        assert_eq!(rows, onset);
    }

    #[test]
    fn packed_channels_interpolate_independently_at_the_playback_clock() {
        let data = Spectrogram(vec![[[255, 0]; BANDS], [[0, 255]; BANDS]]);
        let mut rows = [[0; BANDS]; ROWS];
        data.window(0.005, &mut rows);
        assert_eq!(rows[0], [0x7fff_7fff; BANDS]);
        data.window(0.01, &mut rows);
        assert_eq!(rows[0], [0xffff_0000; BANDS]);
        Spectrogram::default().window(3., &mut rows);
        assert!(rows.iter().flatten().all(|&x| x == 0));
    }

    #[test]
    fn a_filtered_click_moves_the_expected_side_of_the_spectrum() {
        let rate = 48000;
        for high in [true, false] {
            // A short noise burst with a steep low or high pass.
            // Reverse the other channel so summing to mono loses it.
            let mut song = Song {
                rate,
                frames: vec![[0; 2]; rate as usize],
            };
            let mut noise = 951_u32;
            let mut low = [0_f32; 4];
            let mut previous = [0_f32; 4];
            for pair in &mut song.frames[4800..8640] {
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                let mut x = (noise as i32) as f32 / i32::MAX as f32;
                for i in 0..4 {
                    if high {
                        let difference = x - previous[i];
                        previous[i] = x;
                        x = 0.5 * difference;
                    } else {
                        low[i] += (x - low[i]) * 0.026;
                        x = low[i];
                    }
                }
                let v = (x * 30_000.) as i16;
                *pair = [v, -v];
            }
            let mut light = vec![Energy::default(); HZ];
            measure(&song, &mut light, 0.0007, &Cancel::default()).unwrap();
            let power = |t: usize, band: usize| light[t].spectrum[band].element_sum();
            let (a, b) = if high { (2, 0) } else { (0, 2) };
            assert_eq!(power(8, a), 0.);
            assert!(
                power(17, a) > 0.84 && power(17, a) > 3. * power(17, b),
                "{high} {:?}",
                light[17].spectrum
            );
            assert!(power(21, a) > 0.1 && power(99, a) < 0.02);
            for pair in light.windows(2) {
                for (a, b) in pair[0].spectrum.iter().zip(pair[1].spectrum) {
                    assert!((*a - b).abs().max_element() <= 0.291);
                    assert!(b.is_finite() && b.min_element() >= 0. && b.max_element() <= 1.);
                }
            }
        }
    }
}
