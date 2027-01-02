//! The skier: a skeleton, a [`look`] as data, body, clothes and gear made from
//! it ([`people`]), analytic two-bone IK, per-frame animation from
//! `firn_sim::snapshot::Snapshot` to `SkinPose`, and drawing.
//!
//! See `SPEC.md` section 10 and stage 7 in section 16.

pub mod animate;
mod arms;
mod back;
mod balance;
mod clear;
mod cling;
pub(crate) mod cloth;
mod contact;
pub mod draw;
pub(crate) mod dusted;
mod fall;
mod flight;
mod hair;
mod head;
mod hips;
pub mod ik;
mod joints;
mod landing;
mod legs;
pub mod look;
pub mod model;
mod mood;
mod motion;
pub mod people;
mod pivot;
mod plant;
mod reading;
pub mod skeleton;
pub(crate) mod ski;
mod slide;
pub(crate) mod springs;
mod trunk;
mod tumble;
mod tuning;
mod wet;

#[cfg(test)]
mod tests;

pub use animate::{AnimView, Animator, THICK};
pub use flight::FlightTuning;
pub use look::Look;
pub use skeleton::{Bone, SKI_BONES};
pub use tuning::CharacterTuning;

#[cfg(test)]
mod flight_tests;
#[cfg(test)]
mod pose_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod motion_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod rehearsal_tests;
