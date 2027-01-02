//! Recorded skiing audio and output for Firn (`SPEC.md` section 13.2).
//!
//! - [`params`]: frame-rate `Copy` [`SoundState`], [`Ambience`], [`SoundEvent`], and [`UiSound`].
//! - [`config`]: `data/audio.ron` contact and mix parameters with embedded defaults.
//! - [`synth`]: pure offline-testable stereo DSP ([`Synth`]), allocation-free and panic-free.
//! - [`engine`]: `cpal` native + `wasm32` output stream ([`AudioEngine`]) with lock-free atomics.

pub mod channel;
pub mod config;
pub mod dsp;
pub mod engine;
mod impacts;
mod lift;
pub mod params;
mod playback;
mod poles;
mod scene;
mod snow;
#[cfg(target_os = "macos")]
mod spatial;
pub mod synth;
pub mod voices;
mod volumes;
mod water;

#[cfg(test)]
mod tests;

pub use config::AudioConfig;
pub use engine::AudioEngine;
pub use params::{
    Ambience, EventQueue, Listener, MixVolumes, SkiSoundState, SoundEvent, SoundState, UiSound,
};
pub use synth::{DEFAULT_SAMPLE_RATE, Synth};
pub use volumes::Volumes;
