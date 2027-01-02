//! Native soundtrack. Workers own I/O, decoding and the stream lifetime.
//! Only the callback moves the playhead. No song paths
//! or credits are logged, serialized or passed to the gameplay recorder.
mod catalog;
mod installed;
pub(super) use installed::Choice;

use super::{Cancel, decode, resample::Resampler, soundcheck};
use crate::audio::engine::native::{self, Notice};
use crate::audio::engine::{OpenError, default_output};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::{
    fs::{File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
};

#[derive(Default)]
struct Shared {
    cancel: Cancel,
    available: AtomicBool,
    loading: AtomicBool,
    volume: AtomicU32,
    softened: AtomicBool,
    commands: AtomicU32,
    current: AtomicUsize,
    // The old device is dropped before the next callback is created.
    // Remember the next source sample, independent of the output rate.
    position: AtomicU64,
    applied: AtomicU32,
    // Each slot is published once. The device callback never waits for a
    // later download, allocates, or drops an old track.
    tracks: [OnceLock<Track>; 2],
}

pub(crate) struct Soundtrack {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Soundtrack {
    pub(crate) fn new(directory: PathBuf) -> Self {
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("firn-soundtrack".into())
            .spawn(move || {
                play(directory, &state);
                state.available.store(false, Ordering::Release);
            })
            .ok();
        Self { shared, worker }
    }

    /// Discovery is asynchronous, even when the folder is missing.
    pub(crate) fn available(&self) -> bool {
        self.shared.available.load(Ordering::Acquire) && !self.shared.cancel.stopped()
    }

    pub(super) fn finished(&self) -> bool {
        self.shared.cancel.stopped()
            || self
                .worker
                .as_ref()
                .is_none_or(thread::JoinHandle::is_finished)
    }

    pub(super) fn choices(&self) -> [Option<&Choice>; 2] {
        self.shared
            .tracks
            .each_ref()
            .map(|slot| slot.get().map(|track| &track.choice))
    }

    #[cfg(test)]
    pub(super) fn simulate_loaded_credits(&self) {
        self.shared.current.store(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(super) fn simulate_worker_exit(&self) {
        self.shared.cancel.stop();
    }

    pub(super) fn soften(&self, enabled: bool) {
        self.shared.softened.store(enabled, Ordering::Relaxed);
    }

    pub(crate) fn volume(&self, master: Option<f32>) {
        let gain = master
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or_default()
            .min(1.);
        if self.shared.volume.swap(gain.to_bits(), Ordering::Relaxed) == 0
            && gain > 0.
            && self.shared.current.load(Ordering::Relaxed) == 0
            && let Some(worker) = &self.worker
        {
            worker.thread().unpark();
        }
    }

    // There are at most two slots. Odd changes switch tracks, even
    // changes restart. This also retains rapid taps between callbacks.
    pub(crate) fn next(&self) {
        self.shared.commands.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn restart(&self) {
        self.shared.commands.fetch_add(2, Ordering::Relaxed);
    }

    pub(crate) fn credits(&self) -> Option<(usize, &str, &str)> {
        if !self.available() {
            return None;
        }
        let index = self.shared.current.load(Ordering::Relaxed).checked_sub(1)?;
        let (number, title, artist) = &self.shared.tracks[index].get()?.choice.credit;
        Some((*number, title, artist))
    }
}

impl Drop for Soundtrack {
    fn drop(&mut self) {
        self.shared.cancel.stop();
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
}

impl Shared {
    fn publish(&self, choice: Choice, song: decode::Song) {
        let Ok(level) = soundcheck::volume(&song, &self.cancel) else {
            return;
        };
        let index = choice.credit.0 - 1;
        let _ = self.tracks[index].set(Track {
            song,
            level,
            choice,
        });
    }

    fn wait_for_audio(&self) -> Option<usize> {
        while !self.cancel.stopped() {
            // Read completion first so the final publication is visible.
            let pending = self.loading.load(Ordering::Acquire);
            let first = self.tracks.iter().position(|slot| slot.get().is_some());
            if !pending && first.is_none() {
                break;
            }
            self.available.store(true, Ordering::Release);
            if first.is_some() && self.volume.load(Ordering::Relaxed) != 0 {
                return first;
            }
            thread::park();
        }
        None
    }
}

fn play(directory: PathBuf, state: &Arc<Shared>) -> Option<()> {
    // Validate both local files first. A bad pair cannot mask a good
    // recording or poison the other slot.
    for source in discover(&directory) {
        if let Some((choice, song)) = source.load(&directory, &state.cancel) {
            state.publish(choice, song);
        }
    }
    if !cfg!(test) {
        catalog::fill(state);
    }
    let first = state.wait_for_audio()?;
    serve(state, first, |index, notice| start(state, index, notice));
    Some(())
}

fn serve<S>(
    state: &Shared,
    first: usize,
    mut open: impl FnMut(usize, Arc<Notice>) -> Result<S, OpenError>,
) {
    native::serve(
        "soundtrack",
        || state.cancel.stopped(),
        |notice| {
            let index = state
                .current
                .load(Ordering::Acquire)
                .checked_sub(1)
                .unwrap_or(first);
            open(index, notice)
        },
        |_| {},
    );
}

fn start(
    state: &Arc<Shared>,
    index: usize,
    notice: Arc<Notice>,
) -> Result<cpal::Stream, OpenError> {
    state.cancel.check().map_err(|_| OpenError::MISSING)?;
    let (device, config) = default_output()?;
    notice.rate(config.sample_rate());
    let output = match config.sample_format() {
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
    let stream =
        output(&device, config.into(), index, state.clone(), notice).map_err(OpenError::build)?;
    state.current.store(index + 1, Ordering::Relaxed);
    stream.play().map_err(OpenError::play)?;
    Ok(stream)
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    index: usize,
    state: Arc<Shared>,
    notice: Arc<Notice>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels.max(1));
    let pulse = notice.clone();
    let mut deck = Deck::resume(index, config.sample_rate, &state);
    device.build_output_stream(
        config,
        move |out: &mut [T], _| {
            deck.fill(out, channels, &state);
            pulse.played();
        },
        move |err| notice.send(err.kind()),
        None,
    )
}

struct Source {
    number: usize,
    audio: File,
    text: File,
}

pub(super) fn plain(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}

pub(super) fn local_directory(dir: &Path) -> bool {
    if !dir.is_absolute()
        || dir.as_os_str().as_encoded_bytes().starts_with(b"//")
        || dir.components().any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    #[cfg(windows)]
    if !matches!(dir.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return false;
    }
    let mut path = PathBuf::new();
    for component in dir.components() {
        path.push(component);
        if matches!(component, Component::Normal(_))
            && !path
                .symlink_metadata()
                .is_ok_and(|m| plain(&m) && m.is_dir())
        {
            return false;
        }
    }
    true
}

fn discover(dir: &Path) -> Vec<Source> {
    if !local_directory(dir) {
        return vec![];
    }
    (1..=2)
        .filter_map(|number| {
            Some(Source {
                number,
                audio: regular(&dir.join(format!("{number:02}.wav")), AUDIO_LIMIT)?,
                text: regular(&dir.join(format!("{number:02}.txt")), TEXT_LIMIT)?,
            })
        })
        .collect()
}

// Keep the checked handle for playback. Refuse special files both before
// and after open, with nonblocking opens in case a FIFO replaces a file.
fn regular(path: &Path, cap: u64) -> Option<File> {
    let eligible = |m: &Metadata| plain(m) && m.is_file() && (1..=cap).contains(&m.len());
    if !eligible(&path.symlink_metadata().ok()?) {
        return None;
    }
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        #[cfg(target_os = "macos")]
        let nofollow = OFlags::NOFOLLOW_ANY;
        #[cfg(not(target_os = "macos"))]
        let nofollow = OFlags::NOFOLLOW;
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | nofollow | OFlags::NONBLOCK;
        File::from(open(path, flags, Mode::empty()).ok()?)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .ok()?
    };
    eligible(&file.metadata().ok()?).then_some(file)
}

const TEXT_LIMIT: u64 = 1024;
const AUDIO_LIMIT: u64 = 128 * 1024 * 1024;

fn read(file: &mut File, limit: u64, cancel: &Cancel) -> Option<Vec<u8>> {
    let len = file.metadata().ok()?.len();
    if len > limit || cancel.stopped() {
        return None;
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len as usize).ok()?;
    bytes.resize(len as usize, 0);
    for chunk in bytes.chunks_mut(65536) {
        cancel.check().ok()?;
        file.read_exact(chunk).ok()?;
    }
    (file.read(&mut [0]).ok()? == 0).then_some(bytes)
}

impl Source {
    fn load(mut self, directory: &Path, cancel: &Cancel) -> Option<(Choice, decode::Song)> {
        let choice = self.choice(directory, cancel)?;
        let song =
            decode::stereo_wave(&read(&mut self.audio, AUDIO_LIMIT, cancel)?, cancel).ok()?;
        Some((choice, song))
    }
}

struct Track {
    choice: Choice,
    song: decode::Song,
    level: f32,
}

struct Deck {
    index: usize,
    // One for each song, so a change of track does not work one out again.
    resamplers: [Resampler; 2],
    commands: u32,
    position: f64,
    interval: f64,
    gain: f32,
    last: [f32; 2],
    low: [f32; 2],
    low_pass: f32,
    blend: f32,
}

impl Deck {
    fn resume(index: usize, rate: u32, state: &Shared) -> Self {
        let mut deck = Self::new(index, rate);
        deck.position = f64::from_bits(state.position.load(Ordering::Acquire));
        deck.commands = state.applied.load(Ordering::Relaxed);
        for (resampler, slot) in deck.resamplers.iter_mut().zip(&state.tracks) {
            if let Some(track) = slot.get() {
                resampler.tune(track.song.rate);
            }
        }
        deck
    }

    fn new(index: usize, rate: u32) -> Self {
        Self {
            index,
            resamplers: [0, 1].map(|_| Resampler::new(48_000, rate.max(1))),
            commands: 0,
            position: 0.,
            interval: 1. / f64::from(rate.max(1)),
            gain: 0.,
            last: [0.; 2],
            low: [0.; 2],
            low_pass: 1. - (-std::f32::consts::TAU * 3200. / rate.max(1) as f32).exp(),
            blend: 0.,
        }
    }

    fn fill<T: SizedSample + FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
        shared: &Shared,
    ) {
        let master = f32::from_bits(shared.volume.load(Ordering::Relaxed));
        let commands = shared.commands.load(Ordering::Relaxed);
        if shared.cancel.stopped() || (master == 0. && self.gain == 0. && self.commands == commands)
        {
            out.fill(T::EQUILIBRIUM);
            return;
        }
        // 10 ms fades, independent of hardware rate. Fade to zero before
        // moving either playhead. Muting holds the exact next source frame.
        const FADE_SECONDS: f64 = 0.01;
        let ramp = (self.interval / FADE_SECONDS) as f32;
        // Fade into a quieter, low-passed mix without interrupting playback.
        let blend_step = (self.interval / 0.15) as f32;
        let background = f32::from(shared.softened.load(Ordering::Relaxed));
        let mut frames = out.chunks_exact_mut(channels);
        for frame in frames.by_ref() {
            let pending = commands != self.commands;
            let Some(track) = shared.tracks[self.index].get() else {
                frame.fill(T::EQUILIBRIUM);
                continue;
            };
            let source_rate = f64::from(track.song.rate);
            let step = source_rate * self.interval;
            let samples = &track.song.frames;
            let end = samples.len() as f64;
            let target = if pending { 0. } else { master };
            self.gain += (target - self.gain).clamp(-ramp, ramp);
            if master > 0. {
                let resampler = &mut self.resamplers[self.index];
                resampler.tune(track.song.rate);
                let heard = resampler.at(samples, self.position);
                // Reach zero on the last output frame. Otherwise opposite
                // polarities make a double step where two fades meet.
                let tail = ((end - self.position - step) / (FADE_SECONDS * source_rate))
                    .clamp(0., 1.) as f32;
                self.last = heard.map(|x| x * (track.level * tail / 32768.));
                self.position += step;
            }
            self.blend += (background - self.blend).clamp(-blend_step, blend_step);
            let [l, r] = [0, 1].map(|ch| {
                let dry = self.last[ch];
                self.low[ch] += self.low_pass * (dry - self.low[ch]);
                (dry + self.blend * (0.56 * self.low[ch] - dry)) * self.gain
            });
            if channels == 1 {
                frame[0] = T::from_sample((l + r) * 0.5);
            } else {
                frame[0] = T::from_sample(l);
                frame[1] = T::from_sample(r);
                frame[2..].fill(T::EQUILIBRIUM);
            }
            if self.position >= end || (pending && self.gain == 0.) {
                if (!pending || (commands ^ self.commands) & 1 != 0)
                    && shared.tracks[1 - self.index].get().is_some()
                {
                    self.index = 1 - self.index;
                }
                self.position = 0.;
                self.gain = 0.;
                self.low = [0.; 2];
                self.commands = commands;
                shared.current.store(self.index + 1, Ordering::Relaxed);
            }
        }
        frames.into_remainder().fill(T::EQUILIBRIUM);
        shared.applied.store(self.commands, Ordering::Relaxed);
        shared
            .position
            .store(self.position.to_bits(), Ordering::Release);
    }
}

#[cfg(test)]
pub(super) fn wav() -> Vec<u8> {
    let mut bytes = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    bytes.extend_from_slice(&48000_u32.to_le_bytes());
    bytes.extend_from_slice(&192000_u32.to_le_bytes());
    bytes.extend_from_slice(b"\x04\0\x10\0data\x08\0\0\0\x01\0\x02\0\x03\0\x04\0");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn track(number: usize, sample: i16) -> Track {
        let (title, artist) = if number == 1 { ("A", "X") } else { ("B", "Y") };
        Track {
            choice: Choice::recording((number, title.into(), artist.into()), Arc::default()),
            song: decode::Song {
                rate: 48_000,
                frames: vec![[sample; 2]; 2048],
            },
            level: 1.,
        }
    }

    fn transport() -> Soundtrack {
        let shared = Arc::new(Shared::default());
        shared.available.store(true, Ordering::Relaxed);
        shared.current.store(1, Ordering::Relaxed);
        shared.tracks[0].set(track(1, 32767)).ok().unwrap();
        shared.tracks[1].set(track(2, -32767)).ok().unwrap();
        Soundtrack {
            shared,
            worker: None,
        }
    }

    #[test]
    fn a_track_at_another_rate_than_the_device_keeps_its_treble_clean() {
        use crate::rhythm::resample::{note, purity};
        let mut music = transport();
        let shared = Arc::get_mut(&mut music.shared).unwrap();
        shared.tracks[0].get_mut().unwrap().song.frames = note(10_000., 48_000);
        music.volume(Some(1.));
        let mut deck = Deck::resume(0, 44_100, &music.shared);
        let mut out = vec![0_f32; 20_000];
        deck.fill(&mut out, 1, &music.shared);
        let clean = purity(&out[2_000..], 10_000., 44_100);
        assert!(clean > 60., "{clean:.0} dB");
    }

    #[test]
    fn the_track_is_full_on_the_title_and_soft_in_menus_over_a_ride() {
        use crate::{
            game::{GameSession, PostLoadTarget, ReturnTo, Screen},
            rhythm::Rhythm,
        };
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut music = transport();
        let shared = Arc::get_mut(&mut music.shared).unwrap();
        let track = shared.tracks[0].get_mut().unwrap();
        // A constant left channel and an alternating right channel distinguish
        // the change in level from the change in treble.
        track.song.frames = [[16384, 16384], [16384, -16384]].repeat(64_000);
        music.worker = Some(thread::spawn(thread::park));
        let shared = music.shared.clone();
        let mut rhythm = Rhythm::with_soundtrack(Some(music));
        let mut deck = Deck::new(0, 48000);
        let mut frames = vec![0f32; 16000];
        for (screen, note, scout, scale) in [
            (Screen::Skiing, false, false, 1.),
            (Screen::Pause, false, false, 0.56),
            (Screen::Pause, true, false, 0.56),
            (Screen::MountainMap, false, false, 0.56),
            (Screen::Overview, false, false, 0.56),
            (Screen::Skiing, false, true, 0.56),
            (
                Screen::Settings {
                    return_to: ReturnTo::Pause,
                },
                false,
                false,
                0.56,
            ),
            (Screen::Replay, false, false, 0.56),
            (
                Screen::Loading {
                    next: PostLoadTarget::Title,
                },
                false,
                false,
                1.,
            ),
            (
                Screen::Settings {
                    return_to: ReturnTo::Title,
                },
                false,
                false,
                1.,
            ),
            (Screen::Title, false, false, 1.),
            (Screen::Skiing, true, false, 0.56),
            (Screen::Skiing, false, false, 1.),
        ] {
            game.screen = screen;
            game.camera.mode = if scout {
                crate::camera::Mode::Scout
            } else {
                crate::camera::Mode::Chase
            };
            game.note_open = note;
            rhythm.sync_soundtrack(&mut game, true);
            let before = deck.position;
            deck.fill(&mut frames, 2, &shared);
            assert_eq!(deck.position - before, 8000.);
            let dry = 0.5 * f32::from_bits(shared.volume.load(Ordering::Relaxed));
            assert!(dry > 0.);
            assert!(
                (frames[15998] - dry * scale).abs() < 1e-5,
                "{screen:?} scout={scout}"
            );
            if scale < 1. {
                assert!(frames[15999].abs() < dry * 0.15);
            } else {
                assert_eq!(frames[15999], -dry);
            }
        }
    }

    #[test]
    fn device_loss_keeps_the_soundtrack_available() {
        use std::{sync::mpsc, time::Duration};
        let music = transport();
        let state = music.shared.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut opens = 0;
            serve(&state, 0, |index, notice| {
                opens += 1;
                if opens == 2 {
                    return Err(OpenError::MISSING);
                }
                tx.send((index, notice)).map_err(|_| OpenError::MISSING)
            });
        });
        let (index, first) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        music.volume(Some(1.));
        let mut deck = Deck::resume(index, 48000, &music.shared);
        deck.fill(&mut [0f32; 512], 2, &music.shared);
        first.send(cpal::ErrorKind::DeviceNotAvailable);
        let (index, _current) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(music.available());
        let mut resumed = Deck::resume(index, 44100, &music.shared);
        assert_eq!(resumed.position, 256.);
        let mut out = [0f32; 128];
        resumed.fill(&mut out, 2, &music.shared);
        assert!(out.iter().any(|&v| v > 0.));
        first.send(cpal::ErrorKind::StreamInvalidated);
        assert!(rx.recv_timeout(Duration::from_millis(40)).is_err());
        music.shared.cancel.stop();
        worker.thread().unpark();
        worker.join().unwrap();
    }

    #[test]
    fn replacement_does_not_repeat_a_skip_and_accepts_one_during_the_outage() {
        let music = transport();
        let state = &music.shared;
        let mut first = Deck::new(0, 48000);
        music.next();
        first.fill(&mut [0f32; 128], 2, state);
        assert_eq!(first.index, 1);
        let mut second = Deck::resume(1, 48000, state);
        second.fill(&mut [0f32; 128], 2, state);
        assert_eq!(second.index, 1);
        music.next();
        let mut third = Deck::resume(1, 48000, state);
        third.fill(&mut [0f32; 128], 2, state);
        assert_eq!(third.index, 0);
    }

    #[test]
    fn autoplay_waits_for_discovery_and_respects_pause_before_the_first_track_arrives() {
        use crate::{controls::MenuActions, game::GameSession, rhythm::Rhythm};
        assert!(Rhythm::windowed().soundtrack.is_none(), "tests are offline");
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.settings.volumes.master = 0.5;
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        state.loading.store(true, Ordering::Release);
        let (begin, discovery) = std::sync::mpsc::channel();
        let (started, result) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            discovery.recv().unwrap();
            started.send(state.wait_for_audio()).unwrap();
            while !state.cancel.stopped() {
                thread::park();
            }
        });
        let mut rhythm = Rhythm::with_soundtrack(Some(Soundtrack {
            shared: shared.clone(),
            worker: Some(worker),
        }));
        let gain = || f32::from_bits(shared.volume.load(Ordering::Relaxed));
        rhythm.sync_soundtrack(&mut game, true);
        assert!(rhythm.listening && game.status_banner.is_none());
        assert_eq!(gain(), 0.16);
        begin.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !shared.available.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline);
            thread::yield_now();
        }
        let toggle = MenuActions {
            slow_mo: true,
            ..Default::default()
        };
        rhythm.soundtrack_input(&game, toggle);
        rhythm.sync_soundtrack(&mut game, true);
        assert_eq!(gain(), 0.);
        let mut first = track(1, 32767);
        // Leave both 20 ms probes clear of the end-of-song fade.
        first.song.frames.resize(4800, [32767; 2]);
        shared.tracks[0].set(first).ok().unwrap();
        rhythm.sync_soundtrack(&mut game, true);
        assert!(!rhythm.listening);
        assert_eq!(gain(), 0.);
        rhythm.soundtrack_input(&game, toggle);
        rhythm.sync_soundtrack(&mut game, false);
        assert_eq!(gain(), 0.);
        rhythm.sync_soundtrack(&mut game, true);
        assert_eq!(gain(), 0.16);
        // Still waiting for the second slot. The first is playable now.
        assert_eq!(
            result.recv_timeout(std::time::Duration::from_secs(3)),
            Ok(Some(0))
        );
        game.settings.volumes.music = 0.;
        rhythm.sync_soundtrack(&mut game, true);
        assert!(rhythm.listening);
        assert_eq!(gain(), 0.);
        game.settings.volumes.music = 0.25;
        rhythm.sync_soundtrack(&mut game, true);
        assert_eq!(gain(), 0.04);
        let mut deck = Deck::new(0, 48_000);
        let mut frames = [0_f32; 960];
        deck.fill(&mut frames, 1, &shared);
        // The title plays the track at its full level.
        assert!((frames[959] - 0.04).abs() < 0.00001);
        game.screen = crate::game::Screen::Skiing;
        rhythm.sync_soundtrack(&mut game, true);
        deck.fill(&mut frames, 1, &shared);
        assert!((frames[959] - 0.04).abs() < 0.00001);
        game.settings.volumes.master = 0.;
        rhythm.sync_soundtrack(&mut game, true);
        assert_eq!(gain(), 0.);
        deck.fill(&mut frames, 1, &shared);
        assert_eq!(frames[959], 0.);
    }

    #[test]
    fn a_second_slot_can_arrive_during_playback_at_a_different_rate() {
        let shared = Shared::default();
        shared.volume.store(1_f32.to_bits(), Ordering::Relaxed);
        shared.tracks[1].set(track(2, 32767)).ok().unwrap();
        let mut deck = Deck::new(1, 48_000);
        deck.fill(&mut [0_f32; 2048], 1, &shared);
        assert_eq!(deck.index, 1);
        let mut first = track(1, -32767);
        first.song.rate = 44_100;
        shared.tracks[0].set(first).ok().unwrap();
        deck.fill(&mut [0_f32; 2048 + 480], 1, &shared);
        assert_eq!(deck.index, 0);
        assert!((deck.position - 441.).abs() < 1e-6);
    }

    #[test]
    fn fades_between_opposite_samples_on_wrap_skip_and_restart() {
        let ui = transport();
        let mut deck = Deck::new(0, 48_000);
        let mut samples = vec![0_f32; 4096 + 3000];
        ui.volume(Some(1.));
        deck.fill(&mut samples[..4096], 1, &ui.shared);
        assert!(samples[1200] > 0.99 && samples[3300] < -0.99);
        assert_eq!([samples[2047], samples[4095]], [0.; 2]);
        assert_eq!(ui.credits(), Some((1, "A", "X")));
        deck.fill(&mut samples[4096..5000], 1, &ui.shared);
        ui.next();
        deck.fill(&mut samples[5000..6000], 1, &ui.shared);
        assert_eq!(ui.credits(), Some((2, "B", "Y")));
        assert!(samples[5999] < -0.99);
        ui.restart();
        deck.fill(&mut samples[6000..], 1, &ui.shared);
        assert!(samples[6480].abs() < 0.01 && *samples.last().unwrap() < -0.99);
        assert_eq!(ui.credits(), Some((2, "B", "Y")));
        assert!(
            samples
                .windows(2)
                .all(|pair| (pair[1] - pair[0]).abs() < 0.003)
        );
    }

    #[test]
    fn mute_freezes_the_source_clock_and_paused_controls_still_work() {
        let ui = transport();
        let mut deck = Deck::new(0, 44_100);
        let mut frames = [0_f32; 4 * 882];
        ui.volume(Some(1.));
        deck.fill(&mut frames, 4, &ui.shared);
        assert!(
            frames
                .as_chunks::<4>()
                .0
                .iter()
                .all(|[left, right, a, b]| left == right && *a == 0. && *b == 0.)
        );
        let paused_at = deck.position;
        assert!((paused_at - 960.).abs() < 1e-6);
        for volume in [None, Some(0.), Some(-1.), Some(f32::NAN)] {
            ui.volume(volume);
            deck.fill(&mut frames, 4, &ui.shared);
            assert_eq!(deck.position, paused_at);
            assert!(frames[2400..].iter().all(|&s| s == 0.));
        }
        ui.next();
        deck.fill(&mut frames, 4, &ui.shared);
        assert_eq!(deck.position, 0.);
        assert_eq!(ui.credits(), Some((2, "B", "Y")));
        ui.volume(Some(1.));
        deck.fill(&mut frames, 4, &ui.shared);
        assert!(frames[3000] < -0.99);
        ui.shared.cancel.stop();
        deck.fill(&mut frames, 4, &ui.shared);
        assert!(frames.iter().all(|&s| s == 0.));
        assert!(!ui.available() && ui.credits().is_none());
    }

    #[test]
    fn only_local_regular_bounded_pairs_are_playable() {
        let tmp = std::env::temp_dir();
        // Resolve /var on macOS. Windows canonicalization adds a verbatim
        // prefix that is intentionally refused for local player files.
        #[cfg(unix)]
        let tmp = tmp.canonicalize().unwrap();
        let dir = tmp.join(format!("firn-deck-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("02.wav");
        let info = dir.join("02.txt");
        let cancel = Cancel::default();
        let load = || {
            discover(&dir)
                .into_iter()
                .find_map(|s| s.load(&dir, &cancel))
        };
        assert!(discover(Path::new("https://example.invalid")).is_empty());
        assert!(discover(&dir).is_empty());
        fs::write(&file, wav()).unwrap();
        assert!(discover(&dir).is_empty());
        fs::write(&info, " title \r\nartist\r\n").unwrap();
        let (choice, song) = load().unwrap();
        assert_eq!(choice.credit, (2, "title".into(), "artist".into()));
        assert_eq!(song.frames, [[1, 2], [3, 4]]);
        let mut deck = Deck::new(1, 48_000);
        let ui = Soundtrack {
            shared: Arc::default(),
            worker: None,
        };
        ui.shared.tracks[1]
            .set(Track {
                choice,
                song,
                level: 1.,
            })
            .ok()
            .unwrap();
        ui.volume(Some(1.));
        deck.fill(&mut [0_i16; 15], 2, &ui.shared);
        assert_eq!(deck.position, 1.);
        for offset in [22, 24, 34, 40] {
            let mut bytes = wav();
            bytes[offset] ^= 1;
            fs::write(&file, bytes).unwrap();
            assert!(load().is_none());
        }
        fs::write(&file, wav()).unwrap();
        for malformed in [b"title".as_slice(), b"\xff\nx", b"title\n\0", &[b'x'; 1025]] {
            fs::write(&info, malformed).unwrap();
            assert!(load().is_none());
        }
        fs::write(&info, "title\nartist").unwrap();
        let source = discover(&dir).pop().unwrap();
        fs::write(&info, [0; 1025]).unwrap();
        assert!(source.load(&dir, &cancel).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            fs::remove_file(&info).unwrap();
            symlink(&file, &info).unwrap();
            assert!(discover(&dir).is_empty());
            fs::remove_file(&info).unwrap();
            fs::write(&info, "title\nartist").unwrap();
            symlink(&dir, dir.join("link")).unwrap();
            assert!(discover(&dir.join("link")).is_empty());
            fs::remove_file(&file).unwrap();
            symlink(&info, &file).unwrap();
            assert!(discover(&dir).is_empty());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_pair_never_publishes_a_choice_or_opens_an_output() {
        use std::time::{Duration, Instant};
        let tmp = std::env::temp_dir();
        // Resolve /var on macOS. Windows canonicalization adds a verbatim
        // prefix that is intentionally refused for local player files.
        #[cfg(unix)]
        let tmp = tmp.canonicalize().unwrap();
        let dir = tmp.join(format!("firn-discovery-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        // This pair is invalid throughout. The worker must exit before
        // touching the host's audio output, even when asked to play it.
        fs::write(dir.join("01.wav"), b"broken header").unwrap();
        fs::write(dir.join("01.txt"), b"title\nartist").unwrap();
        let mut music = crate::rhythm::Soundtrack::new(dir.clone());
        let start = Instant::now();
        let wait = |condition: &dyn Fn() -> bool| {
            while !condition() {
                assert!(start.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(1));
            }
        };
        music.volume(Some(-0.));

        assert_eq!(music.credits(), None);
        assert_eq!(music.shared.volume.load(Ordering::Relaxed), 0);
        music.volume(Some(0.5));
        wait(&|| music.finished());
        assert!(!music.available() && music.choices().iter().all(Option::is_none));
        music.worker.take().unwrap().join().unwrap();
        assert_eq!(music.credits(), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
