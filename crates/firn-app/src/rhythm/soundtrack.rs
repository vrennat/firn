//! Optional local soundtrack. The worker owns file I/O, decoding, and the
//! stream's lifetime. Only the callback moves the playhead. No song paths
//! or credits are logged, serialized or passed to the gameplay recorder.
mod installed;
pub(super) use installed::Choice;

use super::{Cancel, decode, soundcheck};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::{
    fs::{File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    thread,
};

#[derive(Default)]
struct Shared {
    cancel: Cancel,
    available: AtomicBool,
    volume: AtomicU32,
    commands: AtomicU32,
    current: AtomicUsize,
    choices: OnceLock<Vec<Choice>>,
    credits: OnceLock<Vec<(usize, String, String)>>,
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

    pub(super) fn choices(&self) -> &[Choice] {
        self.shared.choices.get().map_or(&[], Vec::as_slice)
    }

    #[cfg(test)]
    pub(super) fn simulate_loaded_credits(&self) {
        let credits = self.choices().iter().map(|c| c.credit.clone()).collect();
        self.shared.credits.set(credits).unwrap();
    }

    pub(crate) fn volume(&self, master: Option<f32>) {
        let gain = master
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or_default()
            .min(1.);
        if self.shared.volume.swap(gain.to_bits(), Ordering::Relaxed) == 0
            && gain > 0.
            && self.shared.credits.get().is_none()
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
        let index = self.shared.current.load(Ordering::Relaxed);
        let (number, title, artist) = self.shared.credits.get()?.get(index)?;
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

fn play(directory: PathBuf, state: &Arc<Shared>) -> Option<()> {
    let mut sources = discover(&directory);
    if sources.is_empty() {
        return None;
    }
    let choices = sources
        .iter_mut()
        .filter_map(|s| s.choice(&directory, &state.cancel))
        .collect();
    state.choices.set(choices).ok()?;
    state.available.store(true, Ordering::Release);
    while state.volume.load(Ordering::Relaxed) == 0 && !state.cancel.stopped() {
        thread::park();
    }
    let (credits, tracks): (Vec<_>, Vec<_>) = sources
        .into_iter()
        .filter_map(|source| source.load(&state.cancel))
        .unzip();
    if tracks.is_empty() || state.cancel.stopped() {
        return None;
    }
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    let output = match config.sample_format() {
        SampleFormat::F32 => output::<f32>,
        SampleFormat::I16 => output::<i16>,
        SampleFormat::I32 => output::<i32>,
        SampleFormat::U16 => output::<u16>,
        _ => return None,
    };
    let stream = output(&device, config.into(), tracks, state.clone()).ok()?;
    stream.play().ok()?;
    state.credits.set(credits).ok()?;
    while !state.cancel.stopped() {
        thread::park();
    }
    Some(())
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    tracks: Vec<Track>,
    state: Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels.max(1));
    let mut deck = Deck::new(tracks, config.sample_rate);
    let stop = state.cancel.clone();
    let worker = thread::current();
    device.build_output_stream(
        config,
        move |out: &mut [T], _| deck.fill(out, channels, &state),
        move |err| {
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            if !matches!(err.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                stop.stop();
                worker.unpark();
            }
        },
        None,
    )
}

struct Source {
    number: usize,
    audio: File,
    text: File,
}

fn plain(meta: &Metadata) -> bool {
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

fn discover(dir: &Path) -> Vec<Source> {
    if !dir.is_absolute()
        || dir.as_os_str().as_encoded_bytes().starts_with(b"//")
        || dir.components().any(|c| matches!(c, Component::ParentDir))
    {
        return vec![];
    }
    #[cfg(windows)]
    if !matches!(dir.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return vec![];
    }
    let mut path = PathBuf::new();
    for component in dir.components() {
        path.push(component);
        if matches!(component, Component::Normal(_))
            && !path
                .symlink_metadata()
                .is_ok_and(|m| plain(&m) && m.is_dir())
        {
            return vec![];
        }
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
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(target_os = "macos")]
        let nofollow = libc::O_NOFOLLOW_ANY;
        #[cfg(not(target_os = "macos"))]
        let nofollow = libc::O_NOFOLLOW;
        options.custom_flags(nofollow | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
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
    fn load(mut self, cancel: &Cancel) -> Option<((usize, String, String), Track)> {
        let credit = self.credit(cancel)?;
        let song =
            decode::stereo_wave(&read(&mut self.audio, AUDIO_LIMIT, cancel)?, cancel).ok()?;
        let level = soundcheck::volume(&song, cancel).ok()?;
        Some((credit, Track { song, level }))
    }
}

struct Track {
    song: decode::Song,
    level: f32,
}

struct Deck {
    tracks: Vec<Track>,
    index: usize,
    commands: u32,
    position: f64,
    step: f64,
    gain: f32,
    last: [f32; 2],
}

impl Deck {
    fn new(tracks: Vec<Track>, rate: u32) -> Self {
        Self {
            tracks,
            index: 0,
            commands: 0,
            position: 0.,
            step: 48_000. / f64::from(rate.max(1)),
            gain: 0.,
            last: [0.; 2],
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
        const FADE: f64 = 480.;
        let ramp = (self.step / FADE) as f32;
        let mut frames = out.chunks_exact_mut(channels);
        for frame in frames.by_ref() {
            let pending = commands != self.commands;
            let track = &self.tracks[self.index];
            let samples = &track.song.frames;
            let end = samples.len() as f64;
            let target = if pending { 0. } else { master };
            self.gain += (target - self.gain).clamp(-ramp, ramp);
            if master > 0. {
                let i = self.position as usize;
                let frac = (self.position - i as f64) as f32;
                let a = samples[i];
                let b = samples.get(i + 1).unwrap_or(&a);
                // Reach zero on the last output frame. Otherwise opposite
                // polarities make a double step where two fades meet.
                let tail = ((end - self.position - self.step) / FADE).clamp(0., 1.) as f32;
                self.last = std::array::from_fn(|ch| {
                    let x = f32::from(a[ch]);
                    let y = f32::from(b[ch]);
                    (x + frac * (y - x)) * (track.level * tail / 32768.)
                });
                self.position += self.step;
            }
            let [l, r] = self.last.map(|x| x * self.gain);
            if channels == 1 {
                frame[0] = T::from_sample((l + r) * 0.5);
            } else {
                frame[0] = T::from_sample(l);
                frame[1] = T::from_sample(r);
                frame[2..].fill(T::EQUILIBRIUM);
            }
            if self.position >= end || (pending && self.gain == 0.) {
                if !pending || (commands ^ self.commands) & 1 != 0 {
                    self.index = (self.index + 1) % self.tracks.len();
                }
                self.position = 0.;
                self.gain = 0.;
                self.commands = commands;
                shared.current.store(self.index, Ordering::Relaxed);
            }
        }
        frames.into_remainder().fill(T::EQUILIBRIUM);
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

    fn track(sample: i16) -> Track {
        Track {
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
        shared
            .credits
            .set(vec![
                (1, "A".into(), "X".into()),
                (2, "B".into(), "Y".into()),
            ])
            .unwrap();
        Soundtrack {
            shared,
            worker: None,
        }
    }

    #[test]
    fn fades_between_opposite_samples_on_wrap_skip_and_restart() {
        let ui = transport();
        let mut deck = Deck::new(vec![track(32767), track(-32767)], 48_000);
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
        let mut deck = Deck::new(vec![track(32767), track(-32767)], 44_100);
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
        let load = || discover(&dir).into_iter().find_map(|s| s.load(&cancel));
        assert!(discover(Path::new("https://example.invalid")).is_empty());
        assert!(discover(&dir).is_empty());
        fs::write(&file, wav()).unwrap();
        assert!(discover(&dir).is_empty());
        fs::write(&info, " title \r\nartist\r\n").unwrap();
        let (credit, track) = load().unwrap();
        assert_eq!(credit, (2, "title".into(), "artist".into()));
        assert_eq!(track.song.frames, [[1, 2], [3, 4]]);
        let mut deck = Deck::new(vec![track], 48_000);
        let ui = transport();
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
        assert!(source.load(&cancel).is_none());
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
    fn discovery_only_reads_credits_until_play_and_a_bad_pair_stays_silent() {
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
        wait(&|| music.available());
        assert_eq!(music.credits(), None);
        assert_eq!(music.shared.volume.load(Ordering::Relaxed), 0);
        music.volume(Some(0.5));
        wait(&|| !music.available());
        music.worker.take().unwrap().join().unwrap();
        assert_eq!(music.credits(), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
