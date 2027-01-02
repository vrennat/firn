//! Controller rumble mix and platform haptics backends (`SPEC.md` section 13.3).
//!
//! - [`config`]: `data/haptics.ron` parameters with serde defaults.
//! - [`mix`]: pure frame-rate tactile mixer ([`HapticMix`]) producing stereo dual-band
//!   [`HapticFrame`]s with a quiet-language average budget.
//! - [`sink`]: [`HapticsSink`] trait and lifecycle-managed [`HapticsController`].
//! - [`triggers`]: how the triggers of a DualSense push back.
//! - `macos` (`cfg(target_os = "macos")`): Apple `GameController` + `CoreHaptics` backend.
//! - `gilrs_sink` (not on macOS or `wasm32`): `gilrs` force-feedback backend for Windows/Linux.

pub mod config;
#[cfg(any(target_os = "windows", target_arch = "wasm32", test))]
mod dualsense;
#[cfg(target_arch = "wasm32")]
pub(crate) use dualsense::browser as trigger_link;
#[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
mod gilrs_sink;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod mix;
mod prefs;
pub mod sink;
pub mod triggers;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use web::WebSink as PlatformSink;
#[cfg(not(target_arch = "wasm32"))]
pub type PlatformSink = Box<dyn HapticsSink>;

#[cfg(test)]
mod tests;

pub use config::{DEFAULT_HAPTICS_RON, HapticsConfig};
#[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
pub use gilrs_sink::GilrsSink;
#[cfg(target_os = "macos")]
pub use macos::MacOsSink;
pub use prefs::Prefs;
pub use sink::{HapticsController, HapticsSink};

/// Constructs the default platform haptics sink.
///
/// - macOS: [`MacOsSink`] (Apple `GameController` + `CoreHaptics`)
/// - Windows / Linux: [`GilrsSink`] (direct DualSense output on Windows, otherwise `gilrs`)
/// - `wasm32`: Gamepad API dual rumble when available
pub fn default_sink() -> PlatformSink {
    #[cfg(target_os = "macos")]
    {
        Box::new(MacOsSink::new())
    }
    #[cfg(all(not(target_os = "macos"), not(target_arch = "wasm32")))]
    {
        Box::new(GilrsSink::new())
    }
    #[cfg(target_arch = "wasm32")]
    {
        PlatformSink::default()
    }
}
