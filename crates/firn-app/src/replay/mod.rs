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

pub use buffer::{
    BufferMemory, ReplayBuffer, ReplayClip, SampledFrame, SnapshotSlot, TimedEvent, TimedMark,
    TimedThrown,
};
pub use config::{DEFAULT_REPLAY_RON, DirectorConfig, FreeOrbitConfig, ReplayConfig};
pub use director::{
    CameraSide, Director, Highlight, HighlightKind, PlannedShot, ShotKind, ShotParams, ShotPlan,
    TimeRamp,
};
pub use player::{
    ReplayFrame, ReplayPlayer, back_to_skiing, enter_free_orbit, exit_free_orbit, next_shot,
    orbit_camera, pause, play, prev_shot, scrub, scrub_delta, set_slow_motion, toggle_pause,
    toggle_slow_motion,
};
