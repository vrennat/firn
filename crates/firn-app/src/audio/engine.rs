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
            reader: AtomicUsize::new(1),
        });
        #[cfg(not(target_arch = "wasm32"))]
        let output = {
            let audio = shared.clone();
            let mut first = true;
            native::Output::start(move |notice| {
                if !first {
                    // Only the continuous state survives an outage. Old
                    // landings and menu cues must not play in a burst.
                    while audio.events.pop().is_some() {}
                }
                first = false;
                open_output_stream(audio.clone(), config.clone(), move |err| {
                    notice.send(err.kind())
                })
            })
        };
        Self {
            shared,
            write_idx: 0,
            volumes: MixVolumes::default(),
            last_state: initial,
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
            match open_output_stream(self.shared.clone(), config, |err| log::warn!("{err}")) {
                Ok(stream) => self.stream = Some(stream),
                Err(reason) => log::warn!("audio output unavailable ({reason})"),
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
    pub fn update(&mut self, snap: &Snapshot, mut state: SoundState) {
        state.volumes = self.volumes;
        self.last_state = state;
        self.shared
            .state
            .publish(&mut self.write_idx, &self.last_state);

        for ev in &snap.events {
            if let Some(sev) = SoundEvent::from_sim_event(ev, snap, state.head_yaw) {
                let _ = self.shared.events.push(sev);
            }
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
mod native {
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

    pub(super) struct Notice {
        owner: thread::Thread,
        pending: AtomicU32,
    }

    impl Notice {
        pub(super) fn send(&self, kind: ErrorKind) {
            let bit = KINDS
                .iter()
                .position(|&k| k == kind)
                .unwrap_or(KINDS.len() - 1);
            self.pending.fetch_or(1 << bit, Ordering::Release);
            self.owner.unpark();
        }

        fn broken(&self) -> bool {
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
                crate::logbook::error(&format!("audio_stream kind={kind:?} action={action}"));
                broken |= lost;
            }
            broken
        }
    }

    pub(super) struct Output {
        stop: Arc<AtomicBool>,
        owner: thread::Thread,
    }

    impl Drop for Output {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            self.owner.unpark();
        }
    }

    impl Output {
        pub(super) fn start<S>(
            mut open: impl FnMut(Arc<Notice>) -> Result<S, String> + Send + 'static,
        ) -> Option<Self> {
            let stop = Arc::new(AtomicBool::new(false));
            let done = stop.clone();
            let run = move || {
                // Attempts in a row that came to nothing.
                let mut failures = 0u32;
                while !done.load(Ordering::Acquire) {
                    let notice = Arc::new(Notice {
                        owner: thread::current(),
                        pending: AtomicU32::new(0),
                    });
                    let start = Instant::now();
                    match open(notice.clone()) {
                        Ok(stream) => {
                            crate::logbook::audio_open(start.elapsed(), failures);
                            let opened = Instant::now();
                            while !done.load(Ordering::Acquire) && !notice.broken() {
                                thread::park();
                            }
                            // Exactly one consumer of the mix and events at a time.
                            drop(stream);
                            // A device that opens and dies at once is no better
                            // than one that does not open.
                            if opened.elapsed() >= LIVED {
                                failures = 0;
                                continue;
                            }
                        }
                        Err(reason) => {
                            if failures == 0 {
                                crate::logbook::error("audio_open");
                                log::warn!("audio output unavailable ({reason})");
                            }
                        }
                    }
                    let until = Instant::now() + Duration::from_millis(100 << failures.min(5));
                    failures = failures.saturating_add(1);
                    // A late notice of the stream before must not cut the pause short.
                    while !done.load(Ordering::Acquire) && Instant::now() < until {
                        thread::park_timeout(until.saturating_duration_since(Instant::now()));
                    }
                }
            };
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
        let _output = Output::start(move |notice| {
            notice.send(BackendError);
            tx.send(notice).map_err(|e| e.to_string())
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
        let _output = Output::start(move |notice| {
            count += 1;
            if count < 4 {
                return Err("offline".into());
            }
            tx.send(notice).map_err(|e| e.to_string())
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
        let output = Output::start(move |notice| {
            assert_ne!(caller, thread::current().id());
            count += 1;
            tx.send((count, notice)).unwrap();
            if count == 2 {
                Err("offline".to_string())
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

fn open_output_stream(
    shared: Arc<SharedAudio>,
    config: AudioConfig,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("default output config failed: {e}"))?;

    let sample_format = supported.sample_format();
    let stream_cfg: StreamConfig = supported.into();

    let stream = match sample_format {
        SampleFormat::F32 => {
            build_typed_stream::<f32>(&device, stream_cfg, shared, config, err_fn)?
        }
        SampleFormat::I16 => {
            build_typed_stream::<i16>(&device, stream_cfg, shared, config, err_fn)?
        }
        SampleFormat::I32 => {
            build_typed_stream::<i32>(&device, stream_cfg, shared, config, err_fn)?
        }
        SampleFormat::U16 => {
            build_typed_stream::<u16>(&device, stream_cfg, shared, config, err_fn)?
        }
        other => {
            return Err(format!("unsupported sample format: {other:?}"));
        }
    };

    stream
        .play()
        .map_err(|e| format!("failed to start audio stream: {e}"))?;
    Ok(stream)
}

/// Chunk size in stereo frames for adapting arbitrary device channel layouts
/// without allocating inside the audio callback.
const CALLBACK_CHUNK_FRAMES: usize = 256;

fn build_typed_stream<T>(
    device: &cpal::Device,
    stream_cfg: StreamConfig,
    shared: Arc<SharedAudio>,
    config: AudioConfig,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(stream_cfg.channels.max(1));
    let sample_rate = stream_cfg.sample_rate;
    let mut synth = Synth::new(sample_rate as f32, config);
    let mut read_idx = shared.reader.load(Ordering::Acquire);
    let ramp = (sample_rate / 200).max(1) as usize;
    let mut remaining = ramp;
    let mut scratch = [0.0f32; CALLBACK_CHUNK_FRAMES * 2];

    device
        .build_output_stream(
            stream_cfg,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                // Pull latest state and pending one-shot events without locking.
                if let Some(state) = shared.state.fetch(&mut read_idx) {
                    shared.reader.store(read_idx, Ordering::Release);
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
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("build_output_stream failed: {e}"))
}
