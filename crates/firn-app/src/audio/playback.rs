//! Borrow PCM directly from the binary. No file access or decoding on startup.
use super::dsp::{NoiseRng, Smoother};
use super::synth::DEFAULT_SAMPLE_RATE;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Clip(&'static [u8]);

impl Clip {
    // Only our canonical, header + data WAVs. A bad asset fails at compile time.
    pub(super) const fn wav(b: &'static [u8]) -> Self {
        assert!(b.len() > 44 && b.len().is_multiple_of(2));
        const fn u32_at(b: &[u8], i: usize) -> u32 {
            u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
        }
        assert!(u32_at(b, 0) == u32::from_le_bytes(*b"RIFF"));
        assert!(u32_at(b, 8) == u32::from_le_bytes(*b"WAVE"));
        assert!(u32_at(b, 12) == u32::from_le_bytes(*b"fmt "));
        assert!(u32_at(b, 16) == 16 && u32_at(b, 20) == 0x0001_0001); // PCM, mono
        assert!(u32_at(b, 24) == 48_000 && u32_at(b, 32) == 0x0010_0002); // 16 bits
        assert!(u32_at(b, 36) == u32::from_le_bytes(*b"data"));
        assert!(u32_at(b, 40) as usize == b.len() - 44);
        Self(b)
    }

    fn len(self) -> usize {
        (self.0.len() - 44) / 2
    }

    #[inline]
    fn sample(self, pos: f64) -> f32 {
        let i = pos as usize;
        let Some(&[a, b, c, d]) = self.0.get(44 + 2 * i..48 + 2 * i) else {
            return 0.0;
        };
        let x = i16::from_le_bytes([a, b]) as f32;
        let y = i16::from_le_bytes([c, d]) as f32;
        (x + (y - x) * (pos - i as f64) as f32) / 32768.0
    }
}

macro_rules! clip {
    ($name:expr) => {
        const {
            $crate::audio::playback::Clip::wav(include_bytes!(concat!(
                "../../../../assets/audio/",
                $name,
                ".wav"
            )))
        }
    };
}
pub(super) use clip;

/// Two overlapping reads, each twice as long as the hop. A read is replaced
/// only when its weight reaches zero. Position advances in source frames,
/// independent of skier velocity and of the device's callback buffer size.
pub(super) struct Bed {
    clip: Clip,
    rng: NoiseRng,
    starts: [f64; 2],
    phase: f64,
    hop: f64,
    step: f64,
    level: Smoother,
    target: f32,
}

impl Bed {
    pub fn new(clip: Clip, seed: u64, sr: f32, grain_ms: f32, smooth: f32) -> Self {
        let hop = f64::from(grain_ms.max(1.0) * DEFAULT_SAMPLE_RATE / 1000.0)
            .min((clip.len() - 2) as f64 / 3.0);
        let mut bed = Self {
            clip,
            rng: NoiseRng::new(seed, seed),
            starts: [0.; 2],
            phase: 0.,
            hop,
            step: f64::from(DEFAULT_SAMPLE_RATE / sr),
            level: Smoother::new(0., smooth, sr),
            target: 0.,
        };
        bed.rng.next_u32();
        bed.starts = [bed.start() + hop, bed.start()];
        bed
    }

    fn start(&mut self) -> f64 {
        f64::from(self.rng.unit()) * ((self.clip.len() - 2) as f64 - 2. * self.hop)
    }

    pub fn set(&mut self, gain: f32) {
        self.target = gain;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        let level = self.level.step(self.target);
        if level == 0. {
            return 0.;
        }
        let t = (self.phase / self.hop) as f32;
        let blend = t * t * (3. - 2. * t);
        let a = self.clip.sample(self.starts[0] + self.phase);
        let b = self.clip.sample(self.starts[1] + self.phase);
        self.phase += self.step;
        if self.phase >= self.hop {
            self.phase -= self.hop;
            self.starts = [self.starts[1] + self.hop, self.start()];
        }
        level * (a * (1. - blend).sqrt() + b * blend.sqrt())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub clip: Clip,
    pub pos: f64,
}

impl Cursor {
    pub fn next(&mut self, step: f64) -> Option<f32> {
        if self.pos >= self.clip.len() as f64 {
            return None;
        }
        let x = self.clip.sample(self.pos);
        self.pos += step;
        Some(x)
    }
}

#[test]
fn joins_follow_the_surviving_recording_across_the_boundary() {
    for rate in [44_100., 48_000., 96_000.] {
        let mut bed = Bed::new(clip!("carve"), 19, rate, 1340., 0.016);
        bed.set(1.);
        bed.level.reset(1.);
        for _ in 0..64 {
            // Compare both sides of every join to the same uninterrupted
            // recording. A naturally sharp grain of snow is not a click.
            bed.phase = bed.hop - 0.63 * bed.step;
            let pos = bed.starts[1] + bed.phase;
            let before = bed.clip.sample(pos);
            let after = bed.clip.sample(pos + bed.step);
            assert!((bed.next() - before).abs() < 0.0005);
            assert!((bed.next() - after).abs() < 0.0005);
        }
    }
}
