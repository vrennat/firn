//! Replay buffer, director and camera configuration loaded from `data/replay.ron`.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Embedded default configuration matching `data/replay.ron`.
pub const DEFAULT_REPLAY_RON: &str = include_str!("../../../../data/replay.ron");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplayConfig {
    /// Rolling window duration kept in the ring buffer, seconds.
    pub duration_s: f64,
    /// Fixed snapshot recording rate, Hz (60 or 120).
    pub sample_hz: u32,
    /// Hard upper bound on total heap bytes allocated by [`crate::replay::ReplayBuffer`].
    pub hard_memory_cap_bytes: usize,
    /// Maximum buffered discrete simulation events.
    pub max_events: usize,
    /// Maximum buffered thrown spray records.
    pub max_spray: usize,
    /// Maximum buffered ski marks.
    pub max_marks: usize,
    /// Position jump beyond `dt * max_plausible_speed_ms + teleport_margin_m` starts a new cut segment.
    pub teleport_margin_m: f64,
    /// Upper bound on continuous skier speed before a jump counts as a teleport, m/s.
    pub max_plausible_speed_ms: f64,
    pub director: DirectorConfig,
    pub free_orbit: FreeOrbitConfig,
}

impl Default for ReplayConfig {
    fn default() -> Self {
        Self {
            duration_s: 20.0,
            sample_hz: 120,
            hard_memory_cap_bytes: 24 * 1024 * 1024,
            max_events: 2048,
            max_spray: 16_384,
            max_marks: 65_536,
            teleport_margin_m: 2.5,
            max_plausible_speed_ms: 110.0,
            director: DirectorConfig::default(),
            free_orbit: FreeOrbitConfig::default(),
        }
    }
}

impl ReplayConfig {
    pub fn from_ron(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src)
    }

    pub fn load_or_default(path: impl AsRef<Path>) -> Self {
        match std::fs::read_to_string(path.as_ref()) {
            Ok(text) => match Self::from_ron(&text) {
                Ok(cfg) => cfg,
                Err(err) => {
                    log::warn!(
                        "replay config parse failed for {}: {err}; using defaults",
                        path.as_ref().display()
                    );
                    Self::default()
                }
            },
            Err(_) => Self::from_ron(DEFAULT_REPLAY_RON).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectorConfig {
    /// Minimum allowed shot length, s. Must stay `>= 1.2`.
    pub min_shot_duration_s: f64,
    /// Typical hero shot length, s.
    pub target_shot_duration_s: f64,
    /// Maximum shot length before looking for a fresh angle, s.
    pub max_shot_duration_s: f64,
    /// Minimum playback speed at the peak slow-motion moment.
    pub slow_mo_scale: f64,
    /// Duration of the slow-motion core hold around the peak moment (replay time, s).
    pub slow_mo_hold_s: f64,
    /// Ramp-in duration into slow-motion (replay time, s).
    pub slow_mo_ramp_in_s: f64,
    /// Ramp-out duration out of slow-motion (replay time, s).
    pub slow_mo_ramp_out_s: f64,
    /// Default minimum height of camera above snow surface, m.
    pub min_ground_clearance_m: f64,
    /// Clearance for low trackside / landing / spray shots, m.
    pub low_shot_clearance_m: f64,
    /// Clearance for ski-tip mounted shots, m.
    pub ski_tip_clearance_m: f64,
    /// Extra safety margin outside tree trunks and rock spheres, m.
    pub obstacle_clearance_m: f64,
    /// Minimum vertical clearance above terrain along the camera-to-skier line of sight, m.
    pub los_terrain_margin_m: f64,
    /// Raymarch step size for terrain and obstacle line-of-sight checks, m.
    pub los_step_m: f64,
    /// Search radius for detecting exciting close passes near trees and rocks, m.
    pub close_pass_radius_m: f64,
    /// Lead-room look-ahead time along skier velocity, s.
    pub lead_time_s: f64,
    /// Maximum spatial lead-room offset, m.
    pub max_lead_m: f64,
    /// Maximum camera translational speed inside a shot, m/s.
    pub max_camera_speed_ms: f64,
    /// Maximum camera translational acceleration inside a shot, m/s^2.
    pub max_camera_accel_ms2: f64,
    /// Maximum camera angular velocity inside a shot, rad/s.
    pub max_turn_rate_rad_s: f64,
    /// Subtle handheld position sway amplitude, m (zero when reduced motion is enabled).
    pub handheld_pos_m: f64,
    /// Subtle handheld angular sway amplitude, rad (zero when reduced motion is enabled).
    pub handheld_rot_rad: f64,
    /// Base handheld sway frequency, Hz.
    pub handheld_freq_hz: f64,
    /// Nominal viewport aspect ratio (width / height) used for framing checks.
    pub default_aspect: f64,
    /// Safe-frame half-extent in NDC X (`0..1`) for keeping skier framed with margin.
    pub safe_frame_x: f64,
    /// Safe-frame half-extent in NDC Y (`0..1`) for keeping skier framed with margin.
    pub safe_frame_y: f64,
}

impl Default for DirectorConfig {
    fn default() -> Self {
        Self {
            min_shot_duration_s: 1.2,
            target_shot_duration_s: 2.6,
            max_shot_duration_s: 3.6,
            slow_mo_scale: 0.30,
            slow_mo_hold_s: 0.85,
            slow_mo_ramp_in_s: 0.35,
            slow_mo_ramp_out_s: 0.45,
            min_ground_clearance_m: 0.42,
            low_shot_clearance_m: 0.35,
            ski_tip_clearance_m: 0.22,
            obstacle_clearance_m: 0.65,
            los_terrain_margin_m: 0.18,
            los_step_m: 0.60,
            close_pass_radius_m: 5.0,
            lead_time_s: 0.26,
            max_lead_m: 3.2,
            max_camera_speed_ms: 42.0,
            max_camera_accel_ms2: 65.0,
            max_turn_rate_rad_s: 3.2,
            handheld_pos_m: 0.014,
            handheld_rot_rad: 0.0042,
            handheld_freq_hz: 1.35,
            default_aspect: 16.0 / 9.0,
            safe_frame_x: 0.68,
            safe_frame_y: 0.68,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FreeOrbitConfig {
    pub default_distance_m: f64,
    pub min_distance_m: f64,
    pub max_distance_m: f64,
    pub min_pitch_rad: f64,
    pub max_pitch_rad: f64,
    pub fov_y_deg: f32,
    pub aperture: f32,
}

impl Default for FreeOrbitConfig {
    fn default() -> Self {
        Self {
            default_distance_m: 6.5,
            min_distance_m: 2.0,
            max_distance_m: 45.0,
            min_pitch_rad: -0.15,
            max_pitch_rad: 1.25,
            fov_y_deg: 46.0,
            aperture: 4.0,
        }
    }
}
