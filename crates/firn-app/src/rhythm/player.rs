//! An opt-in second CPAL stream. The normal mix and its recovery path
//! stay live even if a file fails to load or the music device goes away.
//! Only the callback owns the PCM. Its clock measures queued audio, with
//! the device's reported delay, independent of frame rate or skiing speed.
use super::decode::Song;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use std::time::Instant;

pub(super) const LEAD: f64 = 1.5;
const NO_AUDIO: &str = "Music output unavailable. Free ski is still on.";
const PAUSE: u32 = u32::MAX;

struct Transport {
    epoch: Instant,
    volume: AtomicU32,
    failed: AtomicBool,
    /// Some output route changes stop callbacks without reporting a failure.
    last_callback: AtomicU64,
    /// Monotonic time (microseconds) at which frame zero would be heard.
    origin: AtomicU64,
    /// Never extrapolate beyond the last block delivered to the device.
    written: AtomicU64,
}

impl Transport {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            volume: AtomicU32::new(PAUSE),
            failed: AtomicBool::new(false),
            last_callback: AtomicU64::new(0),
            origin: AtomicU64::new(0),
            written: AtomicU64::new(0),
        }
    }

    fn now(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    fn volume(&self, master: Option<f32>, now: u64) {
        let next = master.map_or(PAUSE, f32::to_bits);
        if self.volume.swap(next, Ordering::Relaxed) == PAUSE && next != PAUSE {
            self.last_callback.store(now, Ordering::Relaxed);
        }
    }

    fn position(&self, now: u64) -> Result<f64, &'static str> {
        let stalled = self.volume.load(Ordering::Relaxed) != PAUSE
            && now.saturating_sub(self.last_callback.load(Ordering::Relaxed)) > 2_000_000;
        if self.failed.load(Ordering::Relaxed) || stalled {
            return Err(NO_AUDIO);
        }
        Ok(self.head(now))
    }

    fn head(&self, now: u64) -> f64 {
        let cap = self.written.load(Ordering::Acquire);
        let played = now.saturating_sub(self.origin.load(Ordering::Relaxed));
        played.min(cap) as f64 / 1e6 - LEAD
    }
}

pub(super) struct Player {
    shared: Arc<Transport>,
    _stream: cpal::Stream,
}

impl Player {
    pub fn start(song: Song) -> Result<Self, &'static str> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or(NO_AUDIO)?;
        let config = device.default_output_config().map_err(|_| NO_AUDIO)?;
        let shared = Arc::new(Transport::new());
        let play = match config.sample_format() {
            SampleFormat::F32 => output::<f32>,
            SampleFormat::I16 => output::<i16>,
            SampleFormat::I32 => output::<i32>,
            SampleFormat::U16 => output::<u16>,
            _ => return Err(NO_AUDIO),
        };
        let stream = play(&device, config.into(), song, shared.clone()).map_err(|_| NO_AUDIO)?;
        stream.play().map_err(|_| NO_AUDIO)?;
        Ok(Self {
            shared,
            _stream: stream,
        })
    }

    /// A muted device still keeps time. Menus and loss of focus stop it.
    pub fn set_volume(&self, master: Option<f32>) {
        self.shared.volume(master, self.shared.now());
    }

    pub fn time(&self) -> Result<f64, &'static str> {
        self.shared.position(self.shared.now())
    }
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    song: Song,
    clock: Arc<Transport>,
) -> Result<cpal::Stream, cpal::Error> {
    let mut tape = Tape::new(song, config.sample_rate);
    let channels = usize::from(config.channels.max(1));
    let error = clock.clone();
    device.build_output_stream(
        config,
        move |out: &mut [T], info| {
            let stamp = info.timestamp();
            let delay = stamp.playback.duration_since(stamp.callback).as_micros() as u64;
            let now = clock.now();
            clock.last_callback.store(now, Ordering::Relaxed);
            tape.fill(out, channels, &clock, now.saturating_add(delay));
        },
        move |e| {
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                error.failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

struct Tape {
    song: Song,
    rate: u64,
    lead: u64,
    sent: u64,
    gain: f32,
    last: [f32; 2],
}

impl Tape {
    fn new(song: Song, rate: u32) -> Self {
        let rate = u64::from(rate.max(1));
        Self {
            song,
            rate,
            lead: (LEAD * rate as f64) as u64,
            sent: 0,
            gain: 0.,
            last: [0.; 2],
        }
    }

    fn next(&mut self) -> [f32; 2] {
        let n = self.sent;
        self.sent += 1;
        if n < self.lead {
            return [0.; 2];
        }
        let frame = (n - self.lead) * u64::from(self.song.rate);
        let i = (frame / self.rate) as usize;
        let Some(a) = self.song.frames.get(i) else {
            return [0.; 2];
        };
        let b = self.song.frames.get(i + 1).unwrap_or(a);
        let fraction = (frame % self.rate) as f32 / self.rate as f32;
        std::array::from_fn(|c| {
            let x = a[c] as f32;
            (x + (b[c] as f32 - x) * fraction) / 32768.
        })
    }

    fn fill<T: SizedSample + FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
        clock: &Transport,
        due: u64,
    ) {
        let gain = clock.volume.load(Ordering::Relaxed);
        let paused = gain == PAUSE;
        if paused && self.gain == 0. {
            out.fill(T::EQUILIBRIUM);
            return;
        }
        let target = if paused {
            0.
        } else {
            0.55 * f32::from_bits(gain).clamp(0., 1.)
        };
        let ramp = 1. / (0.008 * self.rate as f32);
        let start = self.sent * 1_000_000 / self.rate;
        for frame in out.chunks_exact_mut(channels) {
            // Ramp down from the last sample without eating any of the song.
            if !paused {
                self.last = self.next();
            }
            self.gain += (target - self.gain).clamp(-ramp, ramp);
            let [l, r] = self.last.map(|s| s * self.gain);
            if channels == 1 {
                frame[0] = T::from_sample((l + r) * 0.5);
            } else {
                frame[0] = T::from_sample(l);
                frame[1] = T::from_sample(r);
                frame[2..].fill(T::EQUILIBRIUM);
            }
        }
        if !paused {
            clock
                .origin
                .store(due.saturating_sub(start), Ordering::Relaxed);
            clock
                .written
                .store(self.sent * 1_000_000 / self.rate, Ordering::Release);
        }
    }
}

/// Offline test monitor. The native player never writes its output to disk.
#[cfg(test)]
pub(super) fn monitor(song: Song) -> Vec<i16> {
    let mut output = vec![0_i16; 2 * (song.frames.len() + (LEAD * f64::from(song.rate)) as usize)];
    let rate = song.rate;
    let mut tape = Tape::new(song, rate);
    let clock = Transport::new();
    clock.volume.store(1.0_f32.to_bits(), Ordering::Relaxed);
    for block in output.chunks_mut(512) {
        let due = tape.sent * 1_000_000 / tape.rate;
        tape.fill(block, 2, &clock, due);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_output_times_out_but_a_menu_never_does() {
        let clock = Transport::new();
        assert_eq!(clock.position(10_000_000), Ok(-LEAD));
        clock.volume(Some(0.), 10_000_000);
        clock.last_callback.store(11_000_000, Ordering::Relaxed);
        clock.volume(Some(0.2), 12_500_000);
        assert_eq!(clock.position(12_500_000), Ok(-LEAD));
        assert_eq!(clock.position(13_000_001), Err(NO_AUDIO));
        clock.volume(None, 13_000_005);
        assert_eq!(clock.position(25_000_000), Ok(-LEAD));
        clock.volume(Some(1.), 30_000_000);
        assert_eq!(clock.position(30_000_003), Ok(-LEAD));
        clock.failed.store(true, Ordering::Relaxed);
        assert_eq!(clock.position(30_000_004), Err(NO_AUDIO));
    }

    #[test]
    fn projection_follows_the_device_across_rate_changes_stalls_and_pauses() {
        for (source, device) in [(44_100, 48_000), (48_000, 44_100), (8_000, 96_000)] {
            let song = Song {
                rate: source,
                frames: vec![[0; 2]; source as usize * 2],
            };
            let mut tape = Tape::new(song, device);
            let clock = Transport::new();
            let mut buffer = vec![1.0_f32; 2048];
            tape.fill(&mut buffer, 2, &clock, 0);
            assert_eq!(clock.head(1_000_000), -LEAD);
            assert!(buffer.iter().all(|&v| v == 0.));
            let delay = 81_000;
            let mut origin = 1_000_000 + delay;
            let mut frames = 0_u64;
            let mut errors = Vec::new();
            for n in 0..700 {
                let count = [127, 256, 511, 1024][n % 4];
                clock.volume.store(
                    if n < 50 { 0_f32 } else { 1_f32 }.to_bits(),
                    Ordering::Relaxed,
                );
                let start = frames * 1_000_000 / u64::from(device);
                let due = origin + start;
                tape.fill(&mut buffer[..2 * count], 2, &clock, due);
                frames += count as u64;
                let hear = due - delay;
                let actual = clock.head(hear) + LEAD;
                let expected = (start as f64 - delay as f64).max(0.) / 1e6;
                errors.push((actual - expected).abs());
                if n == 230 {
                    clock.volume.store(PAUSE, Ordering::Relaxed);
                    tape.fill(&mut buffer, 2, &clock, due + 100_000);
                    assert_eq!(tape.sent, frames);
                    let stopped = clock.head(due + 500_000);
                    assert_eq!(stopped, clock.head(due + 60_000_000));
                    origin += 60_000_000;
                }
            }
            assert!(errors.iter().all(|&e| e < 0.000002));
            assert_eq!(tape.sent, frames);
        }
    }

    #[test]
    fn resampled_click_at_the_predicted_frame_and_no_pause_consumption() {
        for (source, device) in [(44_100, 48_000), (48_000, 44_100), (48_000, 48_000)] {
            let mut song = Song {
                rate: source,
                frames: vec![[0; 2]; source as usize],
            };
            song.frames[source as usize / 2] = [24000, -24000];
            let mut tape = Tape::new(song, device);
            let clock = Transport::new();
            clock.volume.store(1.0_f32.to_bits(), Ordering::Relaxed);
            let mut block = vec![0.0_f32; 4 * device as usize * 2 + 4];
            tape.fill(&mut block, 4, &clock, 50_000);
            let peak = block
                .as_chunks::<4>()
                .0
                .iter()
                .position(|s| s[0] > 0.35)
                .unwrap();
            assert_eq!(peak, device as usize * 2);
            assert!(block[4 * peak + 1] < -0.35);
            assert_eq!(&block[4 * peak + 2..], &[0., 0.]);
            let sent = tape.sent;
            clock.volume.store(PAUSE, Ordering::Relaxed);
            tape.fill(&mut block, 4, &clock, 2_050_000);
            assert_eq!(tape.sent, sent);
            assert!(block[0] < 0.41 && block.last() == Some(&0.));
        }
    }
}
