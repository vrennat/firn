//! The skier: a skeleton, a [`look`] as data, clothes and gear made from it
//! ([`wear`]), analytic two-bone IK, per-frame animation from
//! `firn_sim::snapshot::Snapshot` to `SkinPose`, and drawing.
//!
//! See `SPEC.md` section 10 and stage 7 in section 16.

pub mod animate;
pub mod draw;
mod fall;
pub mod ik;
mod joints;
pub mod look;
pub mod model;
mod plant;
pub mod skeleton;
mod slide;
pub mod wear;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

pub use animate::{AnimDiagnostics, AnimView, Animator};
pub use ik::{TwoBoneSolution, solve_two_bone};
pub use look::Look;
pub use skeleton::{BONE_COUNT, Bone, JointLimits, RigidTransform, SKI_BONES, Skeleton};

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
    pub ragdoll_blend_secs: f64,
    /// The same after getting up, and how long the skier brushes snow off then.
    pub rise_blend_secs: f64,
    pub brush_secs: f64,
    pub snow_cling_fade_secs: f64,
    pub micro_shake_scale: f64,
    pub breathing_hz: f64,
    pub flight: FlightTuning,
}

/// How the skier is drawn in the air. Lengths belong to a skier of 1.80 m.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlightTuning {
    /// Seconds in the air at which the knees start to come up, and are up.
    pub fold_from: f64,
    pub fold_full: f64,
    /// How far the hips sink towards the boots and go back, m.
    pub knees: f64,
    pub hips_back: f64,
    /// How far the chest folds over the knees, rad, and how far it bends
    /// forward on any flight.
    pub hips: f64,
    pub ready: f64,
    /// Hands from the chest, m: outwards, up, forward.
    pub hands: [f64; 3],
    /// What the hands add to that for the landing.
    pub open: [f64; 3],
    /// Small movements for balance, m.
    pub sway: f64,
    /// Poles from the hands: outwards, down, back.
    pub poles: [f64; 3],
    /// How far ahead the landing is seen, s, and how long before it the legs
    /// reach for the snow.
    pub foresee: f64,
    pub reach_secs: f64,
    /// Leaning to the side in the air at which the arms start to fight for
    /// balance, and at which they do nothing else, rad.
    pub lost_from: f64,
    pub lost_full: f64,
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

    /// Loads tuning data from a file on disk on native targets.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_file(path: impl AsRef<std::path::Path>) -> Result<Self, String> {
        let src = std::fs::read_to_string(path.as_ref())
            .map_err(|e| format!("failed to read {}: {e}", path.as_ref().display()))?;
        Self::from_ron(&src)
            .map_err(|e| format!("failed to parse {}: {e}", path.as_ref().display()))
    }
}

#[cfg(test)]
mod pose_tests;
