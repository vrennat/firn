//! An opt-in second CPAL stream. The normal mix and its recovery path
//! stay live even if a file fails to load or the music device goes away.
//! The callback reads immutable PCM. Its clock measures queued audio, with
//! the device's reported delay, independent of frame rate or skiing speed.
use super::{Cancel, decode::Song, resample::Resampler};
use crate::audio::engine::native::{Notice, Output};
use crate::audio::engine::{OpenError, default_output};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

pub(super) use firn_afterglow::LEAD;
const NO_AUDIO: &str = "Music output unavailable. Free ski is still on.";
const PAUSE: u32 = u32::MAX;
const RECONNECT: Duration = Duration::from_secs(30);

struct Transport {
    epoch: Instant,
    volume: AtomicU32,
    level: f32,
    bail: AtomicBool,
    // Only the owner can confirm a live device. A final old callback may
    // arrive during teardown and supply a new, already invalid timestamp.
    offline: AtomicBool,
    reopening: AtomicBool,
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
            offline: AtomicBool::new(false),
            reopening: AtomicBool::new(false),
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
        // Keep the ordinary stall limit. A reported device loss gets time
        // for the system to publish a new default and the worker to retry.
        let reopening =
            self.offline.load(Ordering::Acquire) || self.reopening.load(Ordering::Acquire);
        let block = self.last_callback.load(Ordering::Acquire);
        let timeout = if reopening {
            RECONNECT.as_micros() as u64
        } else {
            2_000_000
        };
        if active && now.saturating_sub(block.max(resumed)) > timeout {
            return Err(NO_AUDIO);
        }
        // While suspended, wall time advances but music time does not. The
        // old anchor would jump ahead to the end of the queued samples and
        // then back by the device latency when the first new buffer arrives.
        let mut heard = self.heard.load(Ordering::Relaxed);
        if active && !reopening && block > resumed {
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
    _output: Output,
}

impl Player {
    pub fn start(song: Song, level: f32, cancel: &Cancel) -> Result<Self, &'static str> {
        let song = Arc::new(song);
        Self::with_output(level, cancel, RECONNECT, move |clock, notice| {
            let (device, config) = default_output()?;
            notice.rate(config.sample_rate());
            let play = match config.sample_format() {
                SampleFormat::F32 => output::<f32>,
                #[cfg(target_os = "windows")]
                SampleFormat::F64 => output::<f64>,
                #[cfg(target_os = "windows")]
                SampleFormat::U8 => output::<u8>,
                #[cfg(target_os = "windows")]
                SampleFormat::I64 => output::<i64>,
                SampleFormat::I16 => output::<i16>,
                SampleFormat::I24 => output::<cpal::I24>,
                SampleFormat::I32 => output::<i32>,
                SampleFormat::U16 => output::<u16>,
                _ => return Err(OpenError::FORMAT),
            };
            let stream = play(&device, config.into(), song.clone(), clock, notice)
                .map_err(OpenError::build)?;
            stream.play().map_err(OpenError::play)?;
            Ok(stream)
        })
    }

    fn with_output<S>(
        level: f32,
        cancel: &Cancel,
        budget: Duration,
        mut open: impl FnMut(Arc<Transport>, Arc<Notice>) -> Result<S, OpenError> + Send + 'static,
    ) -> Result<Self, &'static str> {
        let shared = Arc::new(Transport::new(level));
        let clock = shared.clone();
        // Only the loader waits. An import stays replaceable while the default
        // moves. The previous song and its history survive until a real buffer.
        cancel.check()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let signals = clock.clone();
        let mut first = Some(tx);
        let output = Output::watch(
            "afterglow",
            move |notice| {
                if clock.offline.load(Ordering::Acquire) {
                    clock.reopening.store(true, Ordering::Release);
                }
                open(clock.clone(), notice)
            },
            move |active| {
                signals.offline.store(!active, Ordering::Release);
                if active && let Some(tx) = first.take() {
                    let _ = tx.send(());
                }
            },
        )
        .ok_or(NO_AUDIO)?;
        let until = Instant::now() + budget;
        loop {
            cancel.check()?;
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                return Err(NO_AUDIO);
            };
            match rx.recv_timeout(left.min(Duration::from_millis(20))) {
                Ok(()) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(NO_AUDIO),
            }
        }
        cancel.check()?;
        Ok(Self {
            shared,
            _output: output,
        })
    }

    /// A muted device still keeps time. Menus and loss of focus stop it.
    pub fn set_volume(&self, master: Option<f32>) {
        self.shared.volume(master, self.shared.now());
    }

    /// Has played this much of its song, on no device at all.
    #[cfg(test)]
    pub(super) fn played(seconds: f64) -> Self {
        Self::with_output(0., &Cancel::default(), RECONNECT, move |clock, notice| {
            let heard = ((seconds + LEAD) * 1e6) as u64;
            clock.heard.store(heard, Ordering::Relaxed);
            notice.played();
            Ok(())
        })
        .unwrap()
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
    song: Arc<Song>,
    clock: Arc<Transport>,
    notice: Arc<Notice>,
) -> Result<cpal::Stream, cpal::Error> {
    let pulse = notice.clone();
    let mut tape = Tape::resume(song, config.sample_rate, &clock);
    let channels = usize::from(config.channels.max(1));
    device.build_output_stream(
        config,
        move |out: &mut [T], info| {
            let stamp = info.timestamp();
            let delay = stamp.playback.duration_since(stamp.callback).as_micros() as u64;
            tape.fill(out, channels, &clock, clock.now(), delay);
            pulse.played();
        },
        move |e| notice.send(e.kind()),
        None,
    )
}

struct Tape {
    song: Arc<Song>,
    resampler: Resampler,
    rate: u64,
    lead: u64,
    sent: u64,
    gain: f32,
    last: [f32; 2],
    impact: Option<u64>,
    low: [f32; 2],
}

impl Tape {
    fn resume(song: Arc<Song>, rate: u32, clock: &Transport) -> Self {
        let mut tape = Self::new(song, rate);
        // Resume from the last heard instant, not the end of a lost queue.
        // Convert elapsed time to frames at the replacement device's rate.
        tape.sent = (clock.heard.load(Ordering::Acquire) * tape.rate).div_ceil(1_000_000);
        tape
    }

    fn new(song: impl Into<Arc<Song>>, rate: u32) -> Self {
        let song = song.into();
        let resampler = Resampler::new(song.rate, rate.max(1));
        let rate = u64::from(rate.max(1));
        Self {
            song,
            resampler,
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
        if frame as usize >= self.song.frames.len() {
            return [0.; 2];
        }
        self.resampler
            .at(&self.song.frames, frame)
            .map(|x| x / 32768.)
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
            clock.reopening.store(false, Ordering::Release);
        }
    }
}

/// Offline test monitor. The native player never writes its output to disk.
#[cfg(test)]
pub(super) fn monitor(song: Song) -> Vec<i16> {
    let mut output = vec![0_i16; 2 * (song.frames.len() + (LEAD * f64::from(song.rate)) as usize)];
    let rate = song.rate;
    let level = super::soundcheck::afterglow(&song, &super::Cancel::default()).unwrap();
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
    fn a_song_at_another_rate_than_the_device_keeps_its_treble_clean() {
        use super::super::resample::{note, purity};
        for (song, device) in [(48_000, 44_100), (44_100, 48_000), (48_000, 96_000)] {
            for hz in [1_000., 10_000., 14_000.] {
                let frames = note(hz, song);
                let tape = Tape::new(Song { rate: song, frames }, device);
                let heard: Vec<f32> = (500..20_500)
                    .map(|n| tape.sample(f64::from(n) / f64::from(device))[0])
                    .collect();
                // On time to a small part of a sample.
                for (n, x) in (500_u32..).zip(&heard) {
                    let turn = std::f64::consts::TAU * hz * f64::from(n) / f64::from(device);
                    let due = 16_000. / 32_768. * turn.sin();
                    assert!(
                        (f64::from(*x) - due).abs() < 0.01,
                        "{song} on {device}, {hz} Hz"
                    );
                }
                let clean = purity(&heard, hz, device);
                assert!(clean > 60., "{song} on {device}, {hz} Hz: {clean:.0} dB");
            }
        }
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
    fn switching_afterglow_output_holds_the_heard_frame_until_reopened() {
        use std::{sync::mpsc, time::Duration};
        let (tx, rx) = mpsc::channel();
        let mut attempt = 0;
        let player = Player::with_output(1., &Cancel::default(), RECONNECT, move |_, notice| {
            attempt += 1;
            if attempt != 2 {
                notice.played();
            }
            tx.send((attempt, notice)).unwrap();
            if attempt == 2 {
                Err(OpenError::MISSING)
            } else {
                Ok(())
            }
        })
        .unwrap();
        let clock = &player.shared;
        let receive = || rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let (first, old) = receive();
        assert_eq!(first, 1);
        clock.volume(Some(1.), 10_000_000);
        clock.last_callback.store(12_000_000, Ordering::Release);
        clock.heard.store(1_750_000, Ordering::Relaxed);
        clock.written.store(1_760_000, Ordering::Release);
        old.send(cpal::ErrorKind::DeviceNotAvailable);
        assert_eq!(receive().0, 2);
        assert_eq!(clock.position(15_000_000), Ok(1.75 - LEAD));
        assert_eq!(receive().0, 3);
        // Opening publishes the notice before the owner accepts the first buffer.
        let until = Instant::now() + Duration::from_secs(2);
        while clock.offline.load(Ordering::Acquire) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(1));
        }
        let song = Arc::new(Song {
            rate: 48_000,
            frames: vec![[16384, -16384]; 48_000],
        });
        let mut tape = Tape::resume(song, 44_100, clock);
        assert_eq!(tape.sent - tape.lead, 11_025);
        let mut block = [0_f32; 882];
        tape.fill(&mut block, 2, clock, 15_000_001, 10_000);
        assert!(block[880] > 0.4);
        assert_eq!(clock.position(15_010_001), Ok(0.25));
        assert!((clock.position(15_020_001).unwrap() - 0.26).abs() < 1e-6);
        assert!(!clock.reopening.load(Ordering::Acquire));
    }

    #[test]
    fn initial_device_failure_still_returns_to_free_ski() {
        assert!(
            Player::with_output(
                1.,
                &Cancel::default(),
                Duration::from_millis(300),
                |_, _| Err::<(), _>(OpenError::MISSING)
            )
            .is_err()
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
        clock.reopening.store(true, Ordering::Release);
        // A measured disconnect took 19.187 s before the mixer opened.
        assert_eq!(clock.position(49_187_000), Ok(-LEAD));
        assert_eq!(clock.position(60_000_001), Err(NO_AUDIO));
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
            // A click loses what lies above the lower rate, never its moment.
            let (peak, heard) = (block.as_chunks::<4>().0.iter().enumerate())
                .max_by(|a, b| a.1[0].total_cmp(&b.1[0]))
                .unwrap();
            assert_eq!(peak, device as usize * 2);
            assert!(heard[0] > 0.33 && heard[1] < -0.33);
            assert_eq!(&block[4 * peak + 2..], &[0., 0.]);
            let sent = tape.sent;
            clock.volume.store(PAUSE, Ordering::Relaxed);
            tape.fill(&mut block, 4, &clock, 2_000_000, 50_000);
            assert_eq!(tape.sent, sent);
            assert!(block[0] < 0.41 && block.last() == Some(&0.));
        }
    }

    #[test]
    fn starting_afterglow_while_the_output_moves_survives_a_missed_open() {
        let mut attempts = 0;
        let player = Player::with_output(1., &Cancel::default(), RECONNECT, move |_, notice| {
            attempts += 1;
            if attempts < 3 {
                Err(OpenError::MISSING)
            } else {
                notice.played();
                Ok(())
            }
        })
        .expect("the same output is ready on the third try");
        assert_eq!(player.time(), Ok(-LEAD));
    }

    #[test]
    fn a_silent_open_cannot_launch_or_replace_the_current_track() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        let importer = std::thread::spawn(move || {
            Player::with_output(1., &Cancel::default(), RECONNECT, move |_, notice| {
                tx.send(notice).unwrap();
                Ok(())
            })
        });
        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let next = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("a callback never arrived");
        first.played();
        assert!(!importer.is_finished());
        // A paused buffer confirms the device. It consumes no source time.
        next.played();
        let player = importer.join().unwrap().unwrap();
        assert_eq!(player.time(), Ok(-LEAD));
        assert_eq!(player.shared.written.load(Ordering::Acquire), 0);
    }

    #[test]
    fn cancel_while_waiting_for_the_default_stops_retries_and_allows_a_new_song() {
        use std::sync::mpsc;
        let cancel = Cancel::default();
        let pending = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let job = std::thread::spawn(move || {
            Player::with_output(1., &pending, RECONNECT, move |_, _| {
                tx.send(()).unwrap();
                Err::<(), _>(OpenError::MISSING)
            })
        });
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        cancel.stop();
        assert!(matches!(job.join().unwrap(), Err("Music off")));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        let player = Player::with_output(1., &Cancel::default(), RECONNECT, |_, notice| {
            notice.played();
            Ok(())
        })
        .unwrap();
        assert_eq!(player.time(), Ok(-LEAD));
    }

    #[test]
    fn retiring_stream_cannot_restart_the_music_clock_during_device_teardown() {
        use std::sync::mpsc;
        struct FinalBuffer {
            clock: Arc<Transport>,
            filled: mpsc::Sender<()>,
            finish: mpsc::Receiver<()>,
        }
        impl Drop for FinalBuffer {
            fn drop(&mut self) {
                let song = Arc::new(Song {
                    rate: 48_000,
                    frames: vec![[4; 2]; 4096],
                });
                let mut stale = Tape::resume(song, 48_000, &self.clock);
                stale.fill(&mut [0_f32; 1024], 2, &self.clock, 11_000_000, 0);
                let _ = self.filled.send(());
                let _ = self.finish.recv_timeout(Duration::from_secs(2));
            }
        }
        let (opened, link) = mpsc::channel();
        let (filled, signal) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let mut gate = Some(wait);
        let player =
            Player::with_output(1., &Cancel::default(), RECONNECT, move |clock, notice| {
                let finish = gate.take().ok_or(OpenError::MISSING)?;
                notice.played();
                opened.send(notice).unwrap();
                Ok(FinalBuffer {
                    clock,
                    filled: filled.clone(),
                    finish,
                })
            })
            .unwrap();
        let clock = &player.shared;
        clock.volume(Some(1.), 10_000_000);
        clock.heard.store(500_000, Ordering::Relaxed);
        link.recv()
            .unwrap()
            .send(cpal::ErrorKind::StreamInvalidated);
        signal.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(clock.written.load(Ordering::Acquire) > 500_000);
        assert_eq!(clock.position(11_010_000), Ok(0.5 - LEAD));
        assert_eq!(clock.position(16_500_000), Ok(0.5 - LEAD));
        release.send(()).unwrap();
    }
}
