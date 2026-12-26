//! The skier: a skeleton, a [`look`] as data, clothes and gear made from it
//! ([`wear`]), analytic two-bone IK, per-frame animation from
//! `firn_sim::snapshot::Snapshot` to `SkinPose`, and drawing.
//!
//! See `SPEC.md` section 10 and stage 7 in section 16.

pub mod animate;
mod clear;
pub mod draw;
mod fall;
mod flight;
mod hair;
pub mod ik;
mod joints;
pub mod look;
pub mod model;
pub mod people;
mod plant;
pub mod skeleton;
mod slide;
pub(crate) mod springs;
pub mod wear;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

pub use animate::{AnimView, Animator, THICK};
pub use flight::FlightTuning;
pub use look::Look;
pub use skeleton::{Bone, SKI_BONES, Skeleton};

/// Tunables loaded from `data/character.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharacterTuning {
    pub ski_half_length: f64,
    pub leg_soft_ratio: f64,
    pub arm_soft_ratio: f64,
    pub cruise_leg_ratio: f64,
    pub bump_hip_roll_gain: f64,
    pub torso_lag_omega: f64,
    pub landing_compress_depth: f64,
    pub landing_omega: f64,
    pub landing_zeta: f64,
    pub turn_glance_rad: f64,
    pub knee_turn_drive: f64,
    pub look_ahead_secs: f64,
    pub head_smooth_tau: f64,
    pub hand_spring_omega: f64,
    /// Hands on a rail, from the chest: out, up and forward, m.
    pub slide_hand: [f64; 3],
    pub pole_plant_lead_secs: f64,
    pub pole_plant_hold_secs: f64,
    pub pole_plant_release_secs: f64,
    /// How far clear of the snow a skier carries the pole tips, m.
    pub pole_carry: f64,
    pub pole_swing_omega: f64,
    pub pole_swing_zeta: f64,
    pub scarf_omega: f64,
    pub scarf_zeta: f64,
    pub hood_omega: f64,
    pub hood_zeta: f64,
    pub hem_omega: f64,
    pub hem_zeta: f64,
    /// The hem of the jacket in the wind of a flight: how much that lifts it,
    /// how much it shakes, and how much farther it may open, rad.
    pub hem_wind: [f64; 3],
    pub ragdoll_blend_secs: f64,
    /// Seconds to blend from the last pose on the way up into live steering.
    pub rise_blend_secs: f64,
    /// Time to lose a full coating at cruising speed on firm snow.
    pub snow_cling_fade_secs: f64,
    pub micro_shake_scale: f64,
    pub breathing_hz: f64,
    pub flight: FlightTuning,
}

impl Default for CharacterTuning {
    fn default() -> Self {
        Self::from_ron(include_str!("../../../../data/character.ron"))
            .expect("embedded data/character.ron must be valid RON")
    }
}

impl CharacterTuning {
    /// Parses tuning data from a RON string (works on native and `wasm32`).
    pub fn from_ron(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src)
    }
}

#[cfg(test)]
mod flight_tests;
#[cfg(test)]
mod pose_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod motion_tests;
