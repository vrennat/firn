//! Cinematic replay recorder, highlight director, and playback controls.
//!
//! - [`config`]: `data/replay.ron` parameters with serde defaults.
//! - [`buffer`]: fixed-rate, hard-capped, steady-state allocation-free [`ReplayBuffer`]
//!   and immutable [`ReplayClip`].
//! - [`director`]: highlight analyzer and cinematic shot planner ([`Director`]) enforcing
//!   terrain clearance, obstacle clearance, line of sight, framing, and the 180-degree rule.
//! - [`player`]: [`ReplayPlayer`] and plain-function controls producing per-frame [`ReplayFrame`].

pub mod buffer;
pub mod config;
pub mod director;
pub mod player;

#[cfg(test)]
mod tests;

pub use buffer::ReplayBuffer;
pub use config::{DEFAULT_REPLAY_RON, ReplayConfig};
pub use director::ShotKind;
pub use player::{
    ReplayFrame, ReplayPlayer, enter_free_orbit, exit_free_orbit, next_shot, orbit_camera,
    prev_shot, scrub, scrub_delta, toggle_pause, toggle_slow_motion,
};
