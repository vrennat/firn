//! Procedural audio synthesis and output for Firn (`SPEC.md` section 13.2).
//!
//! - [`params`]: frame-rate `Copy` [`SoundState`], [`Ambience`], [`SoundEvent`], and [`UiSound`].
//! - [`config`]: `data/audio.ron` synthesis and mix parameters with serde defaults.
//! - [`synth`]: pure offline-testable stereo DSP ([`Synth`]), allocation-free and panic-free.
//! - [`engine`]: `cpal` native + `wasm32` output stream ([`AudioEngine`]) with lock-free atomics.

pub mod channel;
pub mod config;
pub mod dsp;
pub mod engine;
pub mod params;
pub mod synth;
pub mod voices;

#[cfg(test)]
mod tests;

pub use config::{AudioConfig, CORDUROY_SPACING};
pub use engine::AudioEngine;
pub use params::{
    Ambience, EventQueue, MixVolumes, SkiSoundState, SoundEvent, SoundState, UiSound,
};
pub use synth::{DEFAULT_SAMPLE_RATE, Synth};
