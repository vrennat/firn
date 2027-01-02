//! Measure once, before playback. Use a constant stereo gain so quiet
//! sections stay quiet and the beat detector sees the original dynamics.
use super::{Cancel, decode::Song};

// Leave room in the game mix for snow and impacts. The peak limit is
// applied to the whole track, never a per-block limiter or a hard clip.
pub(super) const MIX: f32 = 0.55;
// About -14 LUFS for stereo before Firn's master and music faders.
const TARGET: f64 = 0.153;
const FLOOR: f64 = 1e-6;

// Approximate the K-weighting curve at the source rate. Both channels
// share coefficients but have independent delay lines.
struct Weight {
    b: [f64; 3],
    a: [f64; 2],
    z: [glam::DVec2; 2],
}

impl Weight {
    fn new(rate: u32, hz: f64, q: f64, shelf: Option<f64>) -> Self {
        let k = (std::f64::consts::PI * hz / f64::from(rate)).tan();
        let square = k * k;
        let damping = k / q;
        let n = 1. + damping + square;
        let b = match shelf {
            Some(high) => {
                let mid = high.sqrt() * damping;
                [
                    (high + mid + square) / n,
                    2. * (square - high) / n,
                    (high - mid + square) / n,
                ]
            }
            None => [1., -2., 1.],
        };
        Self {
            b,
            a: [2. * (square - 1.) / n, (1. - damping + square) / n],
            z: [glam::DVec2::ZERO; 2],
        }
    }

    fn step(&mut self, x: glam::DVec2) -> glam::DVec2 {
        let y = x * self.b[0] + self.z[0];
        self.z[0] = x * self.b[1] - y * self.a[0] + self.z[1];
        self.z[1] = x * self.b[2] - y * self.a[1];
        y
    }
}

pub(super) fn volume(song: &Song, cancel: &Cancel) -> Result<f32, &'static str> {
    measure(song, cancel, MIX)
}

/// In Afterglow the song leads the ride. Apply the same peak ceiling
/// after setting the target so even a sparse track keeps its headroom.
pub(super) fn afterglow(song: &Song, cancel: &Cancel) -> Result<f32, &'static str> {
    measure(song, cancel, 1.)
}

fn measure(song: &Song, cancel: &Cancel, mix: f32) -> Result<f32, &'static str> {
    // 400 ms windows with a 100 ms stride. Measure the two sides before
    // summing, so wide stereo audio cannot disappear by cancellation.
    let stride = (song.rate as usize / 10).max(1);
    let mut blocks = Vec::new();
    let mut peak = 0_u16;
    let mut shelf = Weight::new(song.rate, 1682., 0.7072, Some(1.5849));
    let mut low_cut = Weight::new(song.rate, 38., 0.5, None);
    for chunk in song.frames.chunks(stride) {
        cancel.check()?;
        let mut sum = 0.;
        for &[l, r] in chunk {
            peak = peak.max(l.unsigned_abs()).max(r.unsigned_abs());
            let x = glam::DVec2::new(f64::from(l), f64::from(r)) / 32768.;
            sum += low_cut.step(shelf.step(x)).length_squared();
        }
        blocks.push(0.5 * sum / chunk.len() as f64);
    }
    if peak == 0 {
        return Ok(mix);
    }
    let count = blocks.len().min(4);
    let mean_above = |gate: f64| {
        let (sum, n) = blocks
            .windows(count)
            .map(|w| w.iter().sum::<f64>() / count as f64)
            .filter(|power| *power >= gate)
            .fold((0., 0_u32), |(sum, n), power| (sum + power, n + 1));
        sum / n.max(1) as f64
    };
    // Discard silence, then passages over 10 dB below the active mean.
    // A fade or a long quiet intro should not boost the body of the song.
    let power = mean_above((0.1 * mean_above(FLOOR)).max(FLOOR));
    let trim = if power < FLOOR {
        1.
    } else {
        (TARGET / power.sqrt()).clamp(0.25, 2.82) as f32
    };
    Ok((mix * trim).min(0.91 * 32768. / f32::from(peak)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(frames: Vec<[i16; 2]>) -> f32 {
        volume(
            &Song {
                rate: 8_000,
                frames,
            },
            &Cancel::default(),
        )
        .unwrap()
    }

    #[test]
    fn quiet_and_loud_versions_match_and_keep_their_stereo_balance() {
        let signal = |x: i16| [[x, -x], [-x, x]].repeat(16000);
        let level = |x| check(signal(x)) * f32::from(x);
        assert!((level(2800) - level(11000)).abs() < 0.01);
        let mut with_rest = vec![[0; 2]; 64000];
        with_rest.extend(signal(4200));
        assert!((check(with_rest) / check(signal(4200)) - 1.).abs() < 0.03);
    }

    #[test]
    fn afterglow_lifts_music_above_the_mountain_mix_without_lifting_the_peak_ceiling() {
        let cancel = Cancel::default();
        let mut song = Song {
            rate: 8000,
            frames: [[5000, -5000], [-5000, 5000]].repeat(8000),
        };
        let mountain = volume(&song, &cancel).unwrap();
        let ridge = afterglow(&song, &cancel).unwrap();
        assert!((ridge / mountain - 1. / 0.55).abs() < 1e-5);
        song.frames.fill([0; 2]);
        song.frames[800] = [i16::MIN, 0];
        assert_eq!(afterglow(&song, &cancel), Ok(0.91));
    }

    #[test]
    fn silence_extreme_peaks_and_cancellation_are_bounded() {
        assert_eq!(check(vec![]), MIX);
        assert_eq!(check(vec![[0; 2]; 4800]), MIX);
        let mut audio = vec![[0; 2]; 16000];
        audio[800] = [i16::MIN, 0];
        assert_eq!(check(audio), 0.91);
        let cancel = Cancel::default();
        cancel.stop();
        let song = Song {
            rate: 48000,
            frames: vec![[1, 2]; 1000],
        };
        assert!(volume(&song, &cancel).is_err());
    }
}
