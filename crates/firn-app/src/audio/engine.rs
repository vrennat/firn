//! Real-time audio output engine backed by `cpal` (native and `wasm32` WebAudio).
//!
//! - Uses wait-free, `unsafe`-free atomic channels ([`StateTripleBuffer`] and
//!   [`EventRing`]) so the audio callback never locks or allocates.
//! - Missing or failing audio hardware degrades cleanly to a silent engine.
//! - On `wasm32`, stream creation is deferred until [`AudioEngine::unlock`] is
//!   called on the first user gesture, matching browser autoplay rules.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use firn_sim::snapshot::Snapshot;

use crate::audio::channel::{EventRing, StateTripleBuffer};
use crate::audio::config::AudioConfig;
use crate::audio::params::{Ambience, MixVolumes, SoundEvent, SoundState, UiSound};
use crate::audio::synth::{DEFAULT_SAMPLE_RATE, Synth};

struct SharedAudio {
    state: StateTripleBuffer,
    events: EventRing,
}

/// Live audio engine for Firn. Safe to use even when no audio device exists.
pub struct AudioEngine {
    shared: Arc<SharedAudio>,
    config: AudioConfig,
    write_idx: usize,
    volumes: MixVolumes,
    last_state: SoundState,
    stream: Option<Stream>,
    sample_rate: u32,
    start_attempted: bool,
}

impl AudioEngine {
    /// Creates an audio engine. On native targets it opens and starts the default
    /// output stream immediately; on `wasm32` it stays dormant until [`Self::unlock`]
    /// is called from a user input event.
    ///
    /// Never fails or panics: missing or broken audio devices produce a silent engine.
    pub fn new(config: AudioConfig) -> Self {
        let initial = SoundState::default();
        let shared = Arc::new(SharedAudio {
            state: StateTripleBuffer::new(initial),
            events: EventRing::new(),
        });

        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut engine = Self {
            shared,
            config,
            write_idx: 0,
            volumes: MixVolumes::default(),
            last_state: initial,
            stream: None,
            sample_rate: DEFAULT_SAMPLE_RATE as u32,
            start_attempted: false,
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            engine.try_start_stream();
        }

        engine
    }

    /// Creates a headless silent engine without touching any OS audio device.
    /// Useful for offline tools and tests.
    pub fn silent(config: AudioConfig) -> Self {
        let initial = SoundState::default();
        let shared = Arc::new(SharedAudio {
            state: StateTripleBuffer::new(initial),
            events: EventRing::new(),
        });
        Self {
            shared,
            config,
            write_idx: 0,
            volumes: MixVolumes::default(),
            last_state: initial,
            stream: None,
            sample_rate: DEFAULT_SAMPLE_RATE as u32,
            start_attempted: true,
        }
    }

    /// Call on the first user input (key press, pointer click, gamepad button).
    /// On `wasm32` this creates and resumes the WebAudio stream; on native it is
    /// an idempotent no-op once started.
    pub fn unlock(&mut self) {
        if self.stream.is_none() && !self.start_attempted {
            self.try_start_stream();
        } else if let Some(ref stream) = self.stream {
            let _ = stream.play();
        }
    }

    /// Returns `true` when backed by an active output stream.
    pub fn is_active(&self) -> bool {
        self.stream.is_some()
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn volumes(&self) -> MixVolumes {
        self.volumes
    }

    pub fn set_volumes(&mut self, volumes: MixVolumes) {
        self.volumes = volumes.sanitized();
        self.last_state.volumes = self.volumes;
        self.shared
            .state
            .publish(&mut self.write_idx, &self.last_state);
    }

    pub fn set_master_volume(&mut self, v: f32) {
        self.volumes.master = v;
        self.set_volumes(self.volumes);
    }

    pub fn set_snow_volume(&mut self, v: f32) {
        self.volumes.snow = v;
        self.set_volumes(self.volumes);
    }

    pub fn set_wind_volume(&mut self, v: f32) {
        self.volumes.wind = v;
        self.set_volumes(self.volumes);
    }

    pub fn set_ambience_volume(&mut self, v: f32) {
        self.volumes.ambience = v;
        self.set_volumes(self.volumes);
    }

    pub fn set_ui_volume(&mut self, v: f32) {
        self.volumes.ui = v;
        self.set_volumes(self.volumes);
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.volumes.paused = paused;
        self.set_volumes(self.volumes);
    }

    pub fn is_paused(&self) -> bool {
        self.volumes.paused
    }

    /// Updates continuous parameters and queues one-shot events from a simulation [`Snapshot`].
    pub fn update(&mut self, snap: &Snapshot, ambience: Ambience, head_yaw: f32) {
        let mut state = SoundState::from_snapshot(snap, ambience, head_yaw);
        state.volumes = self.volumes;
        self.last_state = state;
        self.shared
            .state
            .publish(&mut self.write_idx, &self.last_state);

        for ev in &snap.events {
            if let Some(sev) = SoundEvent::from_sim_event(ev, snap, head_yaw) {
                let _ = self.shared.events.push(sev);
            }
        }
    }

    /// Publishes an explicit [`SoundState`] (applying the engine's current volumes and pause flag).
    pub fn set_state(&mut self, mut state: SoundState) {
        state.volumes = self.volumes;
        self.last_state = state.sanitized();
        self.shared
            .state
            .publish(&mut self.write_idx, &self.last_state);
    }

    /// Queues an explicit one-shot [`SoundEvent`].
    pub fn push_event(&mut self, event: SoundEvent) {
        let _ = self.shared.events.push(event);
    }

    /// Plays an original early-2000s console menu cue.
    pub fn play_ui(&mut self, sound: UiSound) {
        let _ = self.shared.events.push(SoundEvent::Ui(sound));
    }

    fn try_start_stream(&mut self) {
        self.start_attempted = true;
        match open_output_stream(Arc::clone(&self.shared), self.config.clone()) {
            Ok((stream, sr)) => {
                self.sample_rate = sr;
                self.stream = Some(stream);
            }
            Err(reason) => {
                log::warn!("audio output unavailable ({reason}); running silent engine");
                self.stream = None;
            }
        }
    }
}

fn open_output_stream(
    shared: Arc<SharedAudio>,
    config: AudioConfig,
) -> Result<(Stream, u32), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("default output config failed: {e}"))?;

    let sample_format = supported.sample_format();
    let sample_rate = supported.sample_rate();
    let channels = usize::from(supported.channels().max(1));
    let stream_cfg: StreamConfig = supported.into();

    let stream = match sample_format {
        SampleFormat::F32 => {
            build_typed_stream::<f32>(&device, stream_cfg, channels, sample_rate, shared, config)?
        }
        SampleFormat::I16 => {
            build_typed_stream::<i16>(&device, stream_cfg, channels, sample_rate, shared, config)?
        }
        SampleFormat::U16 => {
            build_typed_stream::<u16>(&device, stream_cfg, channels, sample_rate, shared, config)?
        }
        other => {
            return Err(format!("unsupported sample format: {other:?}"));
        }
    };

    stream
        .play()
        .map_err(|e| format!("failed to start audio stream: {e}"))?;
    Ok((stream, sample_rate))
}

/// Chunk size in stereo frames for adapting arbitrary device channel layouts
/// without allocating inside the audio callback.
const CALLBACK_CHUNK_FRAMES: usize = 256;

fn build_typed_stream<T>(
    device: &cpal::Device,
    stream_cfg: StreamConfig,
    channels: usize,
    sample_rate: u32,
    shared: Arc<SharedAudio>,
    config: AudioConfig,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let mut synth = Synth::new(sample_rate as f32, config);
    let mut read_idx: usize = 1;
    let mut scratch = [0.0f32; CALLBACK_CHUNK_FRAMES * 2];

    let err_fn = |err: cpal::Error| {
        log::warn!("audio stream error: {err}");
    };

    device
        .build_output_stream(
            stream_cfg,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                // Pull latest state and pending one-shot events without locking.
                if let Some(state) = shared.state.fetch(&mut read_idx) {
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
