//! Real-time audio output engine backed by `cpal` (native and `wasm32` WebAudio).
//!
//! - Uses wait-free, `unsafe`-free atomic channels ([`StateTripleBuffer`] and
//!   [`EventRing`]) so the audio callback never locks or allocates.
//! - Missing or failing audio hardware degrades cleanly to a silent engine.
//! - On `wasm32`, stream creation is deferred until [`AudioEngine::unlock`] is
//!   called on the first user gesture, matching browser autoplay rules.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use firn_sim::snapshot::Snapshot;

use crate::audio::channel::{EventRing, StateTripleBuffer};
use crate::audio::config::AudioConfig;
use crate::audio::params::{MixVolumes, SoundEvent, SoundState, UiSound};
use crate::audio::synth::Synth;

struct SharedAudio {
    state: StateTripleBuffer,
    events: EventRing,
    #[cfg(target_os = "macos")]
    headphones: super::spatial::Setup,
    // The producer keeps writing during a device outage. The next stream
    // must inherit the reader's slot, which need no longer be slot one.
    reader: AtomicUsize,
}

/// Live audio engine for Firn. Safe to use even when no audio device exists.
pub struct AudioEngine {
    shared: Arc<SharedAudio>,
    write_idx: usize,
    volumes: MixVolumes,
    last_state: SoundState,
    poles: super::poles::Taps,
    #[cfg(not(target_arch = "wasm32"))]
    _output: Option<native::Output>,
    #[cfg(target_arch = "wasm32")]
    config: Option<AudioConfig>,
    #[cfg(target_arch = "wasm32")]
    stream: Option<Stream>,
}

impl AudioEngine {
    /// Native output opens on its own thread. A browser needs a user gesture.
    pub fn new(config: AudioConfig) -> Self {
        let initial = SoundState::default();
        let shared = Arc::new(SharedAudio {
            state: StateTripleBuffer::new(initial),
            events: EventRing::new(),
            #[cfg(target_os = "macos")]
            headphones: Default::default(),
            reader: AtomicUsize::new(1),
        });
        #[cfg(not(target_arch = "wasm32"))]
        let output = {
            let audio = shared.clone();
            let mut first = true;
            native::Output::start("mix", move |notice| {
                if !first {
                    // Only the continuous state survives an outage. Old
                    // landings and menu cues must not play in a burst.
                    while audio.events.pop().is_some() {}
                }
                first = false;
                #[cfg(target_os = "macos")]
                let route = audio.clone();
                let (pulse, opened) = (notice.clone(), notice.clone());
                open_output_stream(
                    audio.clone(),
                    config.clone(),
                    move |rate| opened.rate(rate),
                    move || pulse.played(),
                    move |err| {
                        #[cfg(target_os = "macos")]
                        if err.kind() == cpal::ErrorKind::DeviceChanged {
                            route.headphones.rerouted();
                        }
                        notice.send(err.kind())
                    },
                )
            })
        };
        Self {
            shared,
            write_idx: 0,
            volumes: MixVolumes::default(),
            last_state: initial,
            poles: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            _output: output,
            #[cfg(target_arch = "wasm32")]
            config: Some(config),
            #[cfg(target_arch = "wasm32")]
            stream: None,
        }
    }

    /// Only WebAudio needs resuming on input. Even an already playing
    /// CoreAudio stream takes a device lock in play().
    pub fn unlock(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(config) = self.config.take() {
            match open_output_stream(
                self.shared.clone(),
                config,
                |_| {},
                || {},
                |err| log::warn!("{err}"),
            ) {
                Ok(stream) => self.stream = Some(stream),
                Err(reason) => log::warn!(
                    "audio output unavailable ({} {:?})",
                    reason.stage,
                    reason.kind
                ),
            }
        } else if let Some(stream) = &self.stream {
            let _ = stream.play();
        }
    }

    /// Returns `true` when backed by an active output stream.
    #[cfg(target_arch = "wasm32")]
    pub fn is_active(&self) -> bool {
        self.stream.is_some()
    }

    pub fn set_volumes(&mut self, volumes: MixVolumes) {
        #[cfg(target_os = "macos")]
        self.shared
            .headphones
            .update(volumes.spatial, volumes.spatial != self.volumes.spatial);
        self.volumes = volumes.sanitized();
        // Never re-publish the previous carve when the next run unmutes.
        if self.volumes.paused {
            self.last_state = SoundState::default();
        }
        self.last_state.volumes = self.volumes;
        self.shared
            .state
            .publish(&mut self.write_idx, &self.last_state);
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.volumes.paused = paused;
        self.set_volumes(self.volumes);
    }

    /// Updates continuous parameters and queues one-shot events from a simulation [`Snapshot`].
    pub fn update(
        &mut self,
        snap: &Snapshot,
        mut state: SoundState,
        hill: &dyn firn_sim::terrain::Terrain,
    ) {
        state.volumes = self.volumes;
        self.last_state = state;
        self.shared
            .state
            .publish(&mut self.write_idx, &self.last_state);

        for ev in &snap.events {
            if let Some(sev) = SoundEvent::from_sim_event(ev, snap, state.head_yaw, hill) {
                let _ = self.shared.events.push(sev);
            }
        }
    }

    /// Pole positions belong to the drawn pose, after the simulation sounds.
    pub(crate) fn hear_poles(
        &mut self,
        shafts: Option<[[glam::DVec3; 2]; 2]>,
        s: &Snapshot,
        ride: &crate::ride::Ride,
        replay: bool,
    ) {
        if let Some(hit) = self.poles.follow(
            shafts,
            s,
            &*ride.hill,
            (ride.start().0, replay),
            self.volumes,
        ) {
            self.push_event(SoundEvent::gate(hit, s, self.last_state.head_yaw));
        }
    }

    /// Queues an explicit one-shot [`SoundEvent`].
    pub fn push_event(&mut self, event: SoundEvent) {
        let _ = self.shared.events.push(event);
    }

    /// Plays a recorded menu cue.
    pub fn play_ui(&mut self, sound: UiSound) {
        let _ = self.shared.events.push(SoundEvent::Ui(sound));
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod native {
    use super::OpenError;
    use cpal::ErrorKind::{self, *};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU32, Ordering},
        },
        thread,
        time::{Duration, Instant},
    };

    // A notification can run on the real-time thread. Only set a bit and
    // wake the owner. Repeated notices coalesce, but an overrun can never
    // crowd out a lost device. Each stream has its own mailbox.
    const KINDS: &[ErrorKind] = &[
        DeviceBusy,
        DeviceChanged,
        DeviceNotAvailable,
        HostUnavailable,
        InvalidInput,
        PermissionDenied,
        RealtimeDenied,
        ResourceExhausted,
        StreamInvalidated,
        UnsupportedConfig,
        UnsupportedOperation,
        Xrun,
        BackendError,
        Other,
    ];

    /// A stream that played for this long was a good one.
    const LIVED: Duration = Duration::from_secs(1);
    // Three consecutive quiet windows are long enough for large device buffers,
    // but shorter than the music clock's missing-output timeout.
    const POLL: Duration = Duration::from_millis(400);

    pub(crate) struct Notice {
        owner: thread::Thread,
        pending: AtomicU32,
        played: AtomicBool,
        rate: AtomicU32,
    }

    impl Notice {
        /// Samples a second of the stream that is being opened, for the log.
        pub(crate) fn rate(&self, rate: u32) {
            self.rate.store(rate, Ordering::Relaxed);
        }

        // Even a paused or muted stream should be asked to supply silence.
        // Do not wake the owner, read a clock or log inside the callback.
        pub(crate) fn played(&self) {
            self.played.store(true, Ordering::Relaxed);
        }

        pub(crate) fn send(&self, kind: ErrorKind) {
            let bit = KINDS
                .iter()
                .position(|&k| k == kind)
                .unwrap_or(KINDS.len() - 1);
            self.pending.fetch_or(1 << bit, Ordering::Release);
            self.owner.unpark();
        }

        fn broken(&self, channel: &str) -> bool {
            let pending = self.pending.swap(0, Ordering::Acquire);
            let mut broken = false;
            for (i, kind) in KINDS.iter().enumerate() {
                if pending & (1 << i) == 0 {
                    continue;
                }
                // CoreAudio follows a new route by itself, and an overrun or a
                // refused priority leaves the mix playing. Whatever else a
                // backend reports may have ended its thread for good, as WASAPI
                // does after any error, so only a new stream is sure to sound.
                let lost = !matches!(kind, DeviceChanged | Xrun | RealtimeDenied);
                let action = if lost { "reopen" } else { "keep" };
                crate::logbook::error(&format!(
                    "audio_stream kind={kind:?} action={action} channel={channel}"
                ));
                broken |= lost;
            }
            broken
        }
    }

    pub(crate) struct Output {
        stop: Arc<AtomicBool>,
        owner: thread::Thread,
    }

    impl Drop for Output {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            self.owner.unpark();
        }
    }

    // Called on the stream owner, never the device callback. A new mailbox
    // for each attempt isolates a new default device from stale notifications.
    pub(crate) fn serve<S>(
        channel: &'static str,
        done: impl Fn() -> bool,
        mut open: impl FnMut(Arc<Notice>) -> Result<S, OpenError>,
        mut status: impl FnMut(bool),
    ) {
        // Attempts in a row that came to nothing.
        let mut failures = 0u32;
        let mut told = None;
        while !done() {
            let notice = Arc::new(Notice {
                owner: thread::current(),
                pending: AtomicU32::new(0),
                played: AtomicBool::new(false),
                rate: AtomicU32::new(0),
            });
            let start = Instant::now();
            match open(notice.clone()) {
                Ok(stream) => {
                    let opened = Instant::now();
                    let mut check = opened + POLL;
                    let mut quiet = 0;
                    let mut active = false;
                    while !done() && !notice.broken(channel) {
                        let now = Instant::now();
                        if (!active || now >= check) && notice.played.swap(false, Ordering::Relaxed)
                        {
                            check = now + POLL;
                            quiet = 0;
                            if !active {
                                // play() can just enqueue a command. A completed
                                // callback is the first sign that the stream runs.
                                active = true;
                                status(true);
                                let rate = notice.rate.load(Ordering::Relaxed);
                                if channel == "mix" {
                                    crate::logbook::audio_open(
                                        opened.duration_since(start),
                                        failures,
                                        rate,
                                    );
                                } else {
                                    crate::logbook::audio_started(channel, failures, rate);
                                }
                            }
                        }
                        if now < check {
                            let wait = check - now;
                            thread::park_timeout(if active {
                                wait
                            } else {
                                wait.min(Duration::from_millis(12))
                            });
                            continue;
                        }
                        check = now + POLL;
                        quiet += 1;
                        if quiet == 3 {
                            crate::logbook::error(&format!(
                                "audio_stream kind=NoCallback action=reopen channel={channel}"
                            ));
                            break;
                        }
                    }
                    status(false);
                    // Exactly one consumer of the mix and events at a time.
                    drop(stream);
                    // A device that opens and dies at once is no better
                    // than one that does not open.
                    if active && opened.elapsed() >= LIVED {
                        failures = 0;
                        continue;
                    }
                }
                Err(reason) => {
                    // Once for each way it fails, not for every attempt.
                    let how = Some((reason.stage, reason.kind));
                    if failures == 0 || told != how {
                        told = how;
                        crate::logbook::error(&format!(
                            "audio_open channel={channel} stage={} kind={:?}",
                            reason.stage, reason.kind
                        ));
                        log::warn!("{channel} output unavailable ({reason:?})");
                    }
                }
            }
            let until = Instant::now() + Duration::from_millis(100 << failures.min(5));
            failures = failures.saturating_add(1);
            // A late notice of the stream before must not cut the pause short.
            while !done() && Instant::now() < until {
                thread::park_timeout(until.saturating_duration_since(Instant::now()));
            }
        }
    }

    impl Output {
        pub(crate) fn start<S>(
            channel: &'static str,
            open: impl FnMut(Arc<Notice>) -> Result<S, OpenError> + Send + 'static,
        ) -> Option<Self> {
            Self::watch(channel, open, |_| {})
        }

        pub(crate) fn watch<S>(
            channel: &'static str,
            open: impl FnMut(Arc<Notice>) -> Result<S, OpenError> + Send + 'static,
            status: impl FnMut(bool) + Send + 'static,
        ) -> Option<Self> {
            let stop = Arc::new(AtomicBool::new(false));
            let done = stop.clone();
            let run = move || serve(channel, || done.load(Ordering::Acquire), open, status);
            match thread::Builder::new().name("firn-output".into()).spawn(run) {
                Ok(handle) => Some(Self {
                    stop,
                    owner: handle.thread().clone(),
                }),
                Err(_) => {
                    crate::logbook::error("audio_thread");
                    None
                }
            }
        }
    }

    #[test]
    fn a_stream_that_dies_at_once_is_not_opened_again_without_a_pause() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        // Not among the kinds that say the device is gone. The stream is, all the same.
        let _output = Output::start("mix", move |notice| {
            notice.send(BackendError);
            tx.send(notice).map_err(|_| OpenError::MISSING)
        });
        let start = Instant::now();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // At once, then after 100, 200 and 400 ms.
        let [.., last] = [(); 4].map(|()| next());
        assert!(start.elapsed() >= Duration::from_millis(700));
        // A notice of an old stream does not hurry the next one.
        last.send(Xrun);
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());
    }

    #[test]
    fn a_stream_that_played_for_a_while_is_replaced_at_once() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        let mut count = 0;
        let _output = Output::start("mix", move |notice| {
            count += 1;
            if count < 4 {
                return Err(OpenError::MISSING);
            }
            notice.played();
            tx.send(notice).map_err(|_| OpenError::MISSING)
        });
        let good = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        thread::sleep(LIVED + Duration::from_millis(100));
        good.send(DeviceNotAvailable);
        // Were the three failures still counted, this would take 800 ms.
        assert!(rx.recv_timeout(Duration::from_millis(600)).is_ok());
    }

    #[test]
    fn rerouting_keeps_the_stream_but_loss_replaces_it_off_thread() {
        use std::sync::mpsc;
        let (tx, rx) = mpsc::channel();
        let caller = thread::current().id();
        let mut count = 0;
        let output = Output::start("mix", move |notice| {
            assert_ne!(caller, thread::current().id());
            count += 1;
            tx.send((count, notice)).unwrap();
            if count == 2 {
                Err(OpenError::MISSING)
            } else {
                Ok(())
            }
        })
        .unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let (n, first) = next();
        assert_eq!(n, 1);
        first.send(DeviceChanged);
        first.send(Xrun);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        first.send(StreamInvalidated);
        assert_eq!(next().0, 2);
        let (n, current) = next();
        assert_eq!(n, 3);
        first.send(DeviceNotAvailable);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
        current.send(DeviceNotAvailable);
        assert_eq!(next().0, 4);
        drop(output);
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}

// Keep diagnostics useful on machines where the default disappears between
// discovery, stream creation and play. Do not put backend strings, paths or
// device names in the session log.
#[derive(Debug)]
pub(crate) struct OpenError {
    stage: &'static str,
    kind: cpal::ErrorKind,
}

impl OpenError {
    pub(crate) const MISSING: Self = Self {
        stage: "default",
        kind: cpal::ErrorKind::DeviceNotAvailable,
    };
    pub(crate) const FORMAT: Self = Self {
        stage: "format",
        kind: cpal::ErrorKind::UnsupportedConfig,
    };
    pub(crate) fn build(error: cpal::Error) -> Self {
        Self {
            stage: "build",
            kind: error.kind(),
        }
    }
    pub(crate) fn play(error: cpal::Error) -> Self {
        Self {
            stage: "play",
            kind: error.kind(),
        }
    }
}

type Found = Result<(cpal::Device, cpal::SupportedStreamConfig), OpenError>;

/// Windows can leave this question without an answer while its default device
/// changes. Whoever asks needs to get on and ask again.
#[cfg(target_os = "windows")]
pub(crate) fn default_output() -> Found {
    static STUCK: AtomicUsize = AtomicUsize::new(0);
    within(&STUCK, std::time::Duration::from_secs(2), find_output).unwrap_or(Err(OpenError {
        stage: "wait",
        kind: cpal::ErrorKind::DeviceNotAvailable,
    }))
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn default_output() -> Found {
    find_output()
}

/// Runs `work` on a thread of its own and gives up on it after `limit`. A late
/// answer is dropped there. At most eight are left waiting at a time.
#[cfg(any(target_os = "windows", all(test, not(target_arch = "wasm32"))))]
fn within<T: Send + 'static>(
    stuck: &'static AtomicUsize,
    limit: std::time::Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    if stuck.load(Ordering::Acquire) >= 8 {
        std::thread::sleep(limit);
        return None;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    stuck.fetch_add(1, Ordering::AcqRel);
    let run = move || {
        let _ = tx.send(work());
        stuck.fetch_sub(1, Ordering::AcqRel);
    };
    if std::thread::Builder::new()
        .name("firn-find-output".into())
        .spawn(run)
        .is_err()
    {
        stuck.fetch_sub(1, Ordering::AcqRel);
        return None;
    }
    rx.recv_timeout(limit).ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_question_without_an_answer_does_not_hold_up_the_next() {
    use std::{sync::mpsc, time::Duration};
    static STUCK: AtomicUsize = AtomicUsize::new(0);
    let limit = Duration::from_millis(20);
    let (hold, wait) = mpsc::channel::<()>();
    let wait = Arc::new(std::sync::Mutex::new(wait));
    for _ in 0..12 {
        let wait = wait.clone();
        let ask = move || drop(wait.lock().map(|w| w.recv()));
        assert!(within(&STUCK, limit, ask).is_none());
        assert!(STUCK.load(Ordering::Acquire) <= 8);
    }
    // Once they are answered there is room again.
    drop(hold);
    let start = std::time::Instant::now();
    while STUCK.load(Ordering::Acquire) > 0 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::yield_now();
    }
    assert_eq!(within(&STUCK, Duration::from_secs(5), || 7), Some(7));
}

fn find_output() -> Found {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(OpenError::MISSING)?;
    let supported = device.default_output_config().map_err(|error| OpenError {
        stage: "config",
        kind: error.kind(),
    })?;
    Ok((device, supported))
}

fn open_output_stream(
    shared: Arc<SharedAudio>,
    config: AudioConfig,
    rate: impl FnOnce(u32),
    played: impl FnMut() + Send + 'static,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, OpenError> {
    let (device, supported) = default_output()?;
    rate(supported.sample_rate());
    let sample_format = supported.sample_format();
    let stream_cfg: StreamConfig = supported.into();
    let build = match sample_format {
        SampleFormat::F32 => build_typed_stream::<f32>,
        #[cfg(target_os = "windows")]
        SampleFormat::F64 => build_typed_stream::<f64>,
        #[cfg(target_os = "windows")]
        SampleFormat::U8 => build_typed_stream::<u8>,
        #[cfg(target_os = "windows")]
        SampleFormat::I64 => build_typed_stream::<i64>,
        SampleFormat::I16 => build_typed_stream::<i16>,
        SampleFormat::I24 => build_typed_stream::<cpal::I24>,
        SampleFormat::I32 => build_typed_stream::<i32>,
        SampleFormat::U16 => build_typed_stream::<u16>,
        _ => return Err(OpenError::FORMAT),
    };
    let stream = build(&device, stream_cfg, shared, config, played, err_fn)?;
    stream.play().map_err(OpenError::play)?;
    Ok(stream)
}

/// Chunk size in stereo frames for adapting arbitrary device channel layouts
/// without allocating inside the audio callback.
pub(super) const CALLBACK_CHUNK_FRAMES: usize = 256;

fn build_typed_stream<T>(
    device: &cpal::Device,
    stream_cfg: StreamConfig,
    shared: Arc<SharedAudio>,
    config: AudioConfig,
    mut played: impl FnMut() + Send + 'static,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, OpenError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(stream_cfg.channels.max(1));
    let sample_rate = stream_cfg.sample_rate;
    let mut synth = Synth::new(sample_rate as f32, config);
    #[cfg(target_os = "macos")]
    let control = shared.clone();
    #[cfg(target_os = "macos")]
    let (mut headphones, connection) = control.headphones.allocate(sample_rate, channels);
    let mut read_idx = shared.reader.load(Ordering::Acquire);
    let mut first_block = true;
    let ramp = (sample_rate / 200).max(1) as usize;
    let mut remaining = ramp;
    let mut scratch = [0.0f32; CALLBACK_CHUNK_FRAMES * 2];

    let stream = device
        .build_output_stream(
            stream_cfg,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                // Pull latest state and pending one-shot events without locking.
                let next = shared.state.fetch(&mut read_idx);
                if next.is_some() {
                    shared.reader.store(read_idx, Ordering::Release);
                }
                if first_block {
                    first_block = false;
                    synth.start_device(next.unwrap_or_else(|| shared.state.retained(read_idx)));
                } else if let Some(state) = next {
                    synth.set_state(state);
                }
                while let Some(ev) = shared.events.pop() {
                    let _ = synth.push_event(ev);
                }

                let total_frames = data.len() / channels;
                let mut offset_frames = 0;
                while offset_frames < total_frames {
                    let n = (total_frames - offset_frames).min(CALLBACK_CHUNK_FRAMES);
                    let stereo = &mut scratch[..n * 2];
                    #[cfg(target_os = "macos")]
                    headphones.render(&mut synth, stereo);
                    #[cfg(not(target_os = "macos"))]
                    synth.render(stereo);
                    // Start at zero even when the device returns mid-carve.
                    for pair in stereo.as_chunks_mut::<2>().0.iter_mut().take(remaining) {
                        let gain = (ramp - remaining) as f32 / ramp as f32;
                        pair[0] *= gain;
                        pair[1] *= gain;
                        remaining -= 1;
                    }

                    for f in 0..n {
                        let l = stereo[f * 2];
                        let r = stereo[f * 2 + 1];
                        let base = (offset_frames + f) * channels;
                        if channels == 1 {
                            data[base] = T::from_sample(0.5 * (l + r));
                        } else {
                            data[base] = T::from_sample(l);
                            data[base + 1] = T::from_sample(r);
                            for ch in 2..channels {
                                data[base + ch] = T::EQUILIBRIUM;
                            }
                        }
                    }
                    offset_frames += n;
                }
                played();
            },
            err_fn,
            None,
        )
        .map_err(OpenError::build)?;
    #[cfg(target_os = "macos")]
    connection.opened();
    Ok(stream)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_missing_callback_reopens_an_output_even_without_an_error() {
    use std::sync::mpsc;
    use std::time::Duration;
    let (tx, rx) = mpsc::channel();
    let _output = native::Output::start("mix", move |stream| {
        tx.send(stream).unwrap();
        Ok(())
    })
    .unwrap();
    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let _second = rx
        .recv_timeout(Duration::from_secs(3))
        .expect("no callbacks or loss notice after a successful open");
    first.send(cpal::ErrorKind::DeviceNotAvailable);
    assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
}

#[test]
fn a_reopened_output_obeys_mute_even_before_the_game_publishes_again() {
    let play = |master: f32, ui: f32, retained: bool| {
        let state = SoundState {
            volumes: MixVolumes {
                paused: true,
                master,
                ui,
                ..Default::default()
            },
            ..Default::default()
        };
        let channel = StateTripleBuffer::new(state);
        let mut index = 1;
        if retained {
            assert!(channel.fetch(&mut index).is_some());
        }
        let mut synth = Synth::new(48_000., AudioConfig::default());
        let fresh = channel.fetch(&mut index);
        synth.start_device(fresh.unwrap_or_else(|| channel.retained(index)));
        assert!(synth.push_event(SoundEvent::Ui(UiSound::Select)));
        let mut block = [0_f32; 4096];
        synth.render(&mut block);
        block.iter().map(|x| x.abs()).fold(0., f32::max)
    };
    for retained in [false, true] {
        let control = play(1., 1., retained);
        assert!(control > 0.001);
        for (master, ui) in [(0., 1.), (1., 0.)] {
            let peak = play(master, ui, retained);
            assert_eq!(
                peak, 0.,
                "master {master}, ui {ui}, retained {retained}, control {control}"
            );
        }
    }
}
