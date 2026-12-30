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

pub(super) use firn_afterglow::LEAD;
const NO_AUDIO: &str = "Music output unavailable. Free ski is still on.";
const PAUSE: u32 = u32::MAX;

struct Transport {
    epoch: Instant,
    volume: AtomicU32,
    level: f32,
    bail: AtomicBool,
    failed: AtomicBool,
    /// Start time of the last callback that supplied a block of music.
    last_callback: AtomicU64,
    /// The render thread must wait for a fresh timing anchor after a pause.
    resumed: AtomicU64,
    heard: AtomicU64,
    /// Monotonic time (microseconds) at which frame zero would be heard.
    origin: AtomicU64,
    /// Never extrapolate beyond the last block delivered to the device.
    written: AtomicU64,
}

impl Transport {
    fn new(level: f32) -> Self {
        Self {
            epoch: Instant::now(),
            volume: AtomicU32::new(PAUSE),
            level,
            bail: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            last_callback: AtomicU64::new(0),
            resumed: AtomicU64::new(0),
            heard: AtomicU64::new(0),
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
            self.resumed.store(now, Ordering::Relaxed);
        }
    }

    fn position(&self, now: u64) -> Result<f64, &'static str> {
        let active = self.volume.load(Ordering::Relaxed) != PAUSE;
        let resumed = self.resumed.load(Ordering::Relaxed);
        let block = self.last_callback.load(Ordering::Acquire);
        if self.failed.load(Ordering::Relaxed)
            || active && now.saturating_sub(block.max(resumed)) > 2_000_000
        {
            return Err(NO_AUDIO);
        }
        // While suspended, wall time advances but music time does not. The
        // old anchor would jump ahead to the end of the queued samples and
        // then back by the device latency when the first new buffer arrives.
        let mut heard = self.heard.load(Ordering::Relaxed);
        if active && block > resumed {
            let cap = self.written.load(Ordering::Acquire);
            let played = now.saturating_sub(self.origin.load(Ordering::Relaxed));
            // A change of output latency must not replay a scored post.
            heard = heard.max(played.min(cap));
            self.heard.store(heard, Ordering::Relaxed);
        }
        Ok(heard as f64 / 1e6 - LEAD)
    }
}

pub(super) struct Player {
    shared: Arc<Transport>,
    _stream: cpal::Stream,
}

impl Player {
    pub fn start(song: Song, level: f32) -> Result<Self, &'static str> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or(NO_AUDIO)?;
        let config = device.default_output_config().map_err(|_| NO_AUDIO)?;
        let shared = Arc::new(Transport::new(level));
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

    pub fn bail(&self) {
        self.shared.bail.store(true, Ordering::Relaxed);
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
            tape.fill(out, channels, &clock, clock.now(), delay);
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
    impact: Option<u64>,
    low: [f32; 2],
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
            impact: None,
            low: [0.; 2],
        }
    }

    fn next(&mut self) -> [f32; 2] {
        let n = self.sent;
        self.sent += 1;
        if n < self.lead {
            return [0.; 2];
        }
        let at = (n - self.lead) as f64 / self.rate as f64;
        let dry = self.sample(at);
        let Some(start) = self.impact else {
            return dry;
        };
        let elapsed = (n - start) as f64 / self.rate as f64;
        if elapsed >= 0.28 {
            self.impact = None;
            return dry;
        }
        // A little of the treble drops out as the skis hit the snow.
        // Both paths use this exact sample, including on the next beat.
        let t = elapsed as f32;
        let wet = 0.38 * (t / 0.023).min(1.) * ((0.28 - t) / 0.20).min(1.);
        let blend = 1. - (-std::f32::consts::TAU * 1150. / self.rate as f32).exp();
        std::array::from_fn(|c| {
            self.low[c] += blend * (dry[c] - self.low[c]);
            dry[c] + wet * (0.82 * self.low[c] - dry[c])
        })
    }

    fn sample(&self, seconds: f64) -> [f32; 2] {
        let frame = seconds * f64::from(self.song.rate);
        let i = frame as usize;
        let Some(a) = self.song.frames.get(i) else {
            return [0.; 2];
        };
        let b = self.song.frames.get(i + 1).unwrap_or(a);
        let fraction = (frame - i as f64) as f32;
        std::array::from_fn(|c| {
            let x = f32::from(a[c]);
            (x + (f32::from(b[c]) - x) * fraction) / 32768.
        })
    }

    fn fill<T: SizedSample + FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
        clock: &Transport,
        now: u64,
        delay: u64,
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
            if clock.bail.swap(false, Ordering::Relaxed) {
                self.impact = Some(self.sent.max(self.lead));
                self.low = self.last;
            }
            clock.level * f32::from_bits(gain).clamp(0., 1.)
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
            let due = now.saturating_add(delay);
            clock
                .origin
                .store(due.saturating_sub(start), Ordering::Relaxed);
            clock
                .written
                .store(self.sent * 1_000_000 / self.rate, Ordering::Release);
            clock.last_callback.store(now, Ordering::Release);
        }
    }
}

/// Offline test monitor. The native player never writes its output to disk.
#[cfg(test)]
pub(super) fn monitor(song: Song) -> Vec<i16> {
    let mut output = vec![0_i16; 2 * (song.frames.len() + (LEAD * f64::from(song.rate)) as usize)];
    let rate = song.rate;
    let level = super::soundcheck::volume(&song, &super::Cancel::default()).unwrap();
    let mut tape = Tape::new(song, rate);
    let clock = Transport::new(level);
    clock.volume.store(1.0_f32.to_bits(), Ordering::Relaxed);
    for block in output.chunks_mut(512) {
        let due = tape.sent * 1_000_000 / tape.rate;
        tape.fill(block, 2, &clock, due, 0);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resuming_before_the_next_buffer_cannot_play_a_future_post_then_rewind() {
        let clock = Transport::new(super::super::soundcheck::MIX);
        let mut tape = Tape::new(
            Song {
                rate: 48_000,
                frames: vec![[0; 2]; 48_000],
            },
            48_000,
        );
        // 2 s queued, with the last 101 ms still ahead of the listener.
        clock.volume(Some(1.), 999_999);
        tape.fill(&mut vec![0_f32; 2 * 96_000], 2, &clock, 1_000_000, 81_000);
        let pause = clock.position(2_980_000).unwrap();
        clock.volume(None, 2_980_000);
        let mut buffer = [0_f32; 2 * 960];
        tape.fill(&mut buffer, 2, &clock, 3_000_000, 81_000);
        clock.volume(Some(1.), 8_000_000);
        let before = clock.position(8_000_000).unwrap();
        tape.fill(&mut buffer, 2, &clock, 8_000_001, 81_000);
        let after = clock.position(8_000_001).unwrap();
        assert_eq!(before, pause);
        assert!(after >= before && after < 0.5);
        assert_eq!(clock.position(8_081_001), Ok(0.5));
    }

    #[test]
    fn music_fader_mutes_afterglow_without_stopping_the_ridge() {
        let mut volumes = crate::settings::Volumes {
            master: 0.5,
            ..Default::default()
        };
        let clock = Transport::new(1.);
        let mut tape = Tape::new(
            Song {
                rate: 48_000,
                frames: vec![[16384, -16384]; 4096],
            },
            48_000,
        );
        tape.sent = tape.lead;
        for (level, expected) in [(1., 0.25), (0.25, 0.0625), (0., 0.), (0.5, 0.125)] {
            volumes.music = level;
            let start = tape.sent;
            let now = start * 1_000_000 / tape.rate;
            clock.volume(Some(volumes.music_gain()), now);
            let mut block = [0_f32; 1024];
            tape.fill(&mut block, 2, &clock, now, 0);
            assert_eq!(block[1022..], [expected, -expected]);
            assert_eq!(tape.sent, start + 512);
        }
    }

    #[test]
    fn a_fall_softens_the_attack_without_retiming_the_track() {
        let rate = 8000u32;
        let make = || {
            Tape::new(
                Song {
                    rate,
                    frames: (0..rate * 3)
                        .map(|i| [if i % 2 == 0 { 16000 } else { -16000 }; 2])
                        .collect(),
                },
                rate,
            )
        };
        let (mut dry, mut wet) = (make(), make());
        let a = Transport::new(0.5);
        let b = Transport::new(0.5);
        a.volume(Some(1.), 0);
        b.volume(Some(1.), 0);
        let mut reference = vec![0.0_f32; 2 * rate as usize];
        let mut actual = reference.clone();
        dry.fill(&mut reference, 1, &a, 0, 0);
        wet.fill(&mut actual, 1, &b, 0, 0);
        assert_eq!(reference, actual);
        b.bail.store(true, Ordering::Relaxed);
        dry.fill(&mut reference, 1, &a, 2_000_000, 0);
        wet.fill(&mut actual, 1, &b, 2_000_000, 0);
        assert!(reference[240..480].iter().all(|v| v.abs() > 0.20));
        for (a, b) in actual[240..480].iter().zip(&reference[240..480]) {
            assert!((0.62..0.90).contains(&(a / b)), "attenuation and phase");
        }
        assert_eq!(actual[2240..], reference[2240..]);
        assert_eq!(wet.sent, dry.sent);
        assert_eq!(
            a.position(3_250_000).unwrap(),
            b.position(3_250_000).unwrap()
        );
    }

    #[test]
    fn a_missing_output_times_out_but_a_menu_never_does() {
        let clock = Transport::new(super::super::soundcheck::MIX);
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
            let clock = Transport::new(super::super::soundcheck::MIX);
            let mut buffer = vec![1.0_f32; 2048];
            tape.fill(&mut buffer, 2, &clock, 0, 0);
            assert_eq!(clock.position(1_000_000).unwrap(), -LEAD);
            assert!(buffer.iter().all(|&v| v == 0.));
            let delay = 81_000;
            let mut origin = 1_000_000 + delay;
            let mut frames = 0_u64;
            let mut errors = Vec::new();
            for n in 0..700 {
                let count = [127, 256, 511, 1024][n % 4];
                let start = frames * 1_000_000 / u64::from(device);
                let due = origin + start;
                clock.volume(Some(if n < 50 { 0. } else { 1. }), due - delay - 1);
                tape.fill(&mut buffer[..2 * count], 2, &clock, due - delay, delay);
                frames += count as u64;
                let hear = due - delay;
                let actual = clock.position(hear).unwrap() + LEAD;
                let expected = (start as f64 - delay as f64).max(0.) / 1e6;
                errors.push((actual - expected).abs());
                if n == 230 {
                    clock.volume(None, hear + 1);
                    tape.fill(&mut buffer, 2, &clock, hear + 100_000, delay);
                    assert_eq!(tape.sent, frames);
                    assert_eq!(clock.position(hear + 500_000).unwrap() + LEAD, actual);
                    assert_eq!(clock.position(hear + 60_000_000).unwrap() + LEAD, actual);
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
            let clock = Transport::new(super::super::soundcheck::MIX);
            clock.volume.store(1.0_f32.to_bits(), Ordering::Relaxed);
            let mut block = vec![0.0_f32; 4 * device as usize * 2 + 4];
            tape.fill(&mut block, 4, &clock, 0, 50_000);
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
            tape.fill(&mut block, 4, &clock, 2_000_000, 50_000);
            assert_eq!(tape.sent, sent);
            assert!(block[0] < 0.41 && block.last() == Some(&0.));
        }
    }
}
