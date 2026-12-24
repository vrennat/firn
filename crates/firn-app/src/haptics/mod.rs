//! Controller rumble mix and platform haptics backends (`SPEC.md` section 13.3).
//!
//! - [`config`]: `data/haptics.ron` parameters with serde defaults.
//! - [`mix`]: pure frame-rate tactile mixer ([`HapticMix`]) producing stereo dual-band
//!   [`HapticFrame`]s with a quiet-language average budget.
//! - [`sink`]: [`HapticsSink`] trait, [`SilentSink`], and lifecycle-managed [`HapticsController`].
//! - [`triggers`]: how the triggers of a DualSense push back.
//! - `macos` (`cfg(target_os = "macos")`): Apple `GameController` + `CoreHaptics` backend.
//! - `gilrs_sink` (`cfg(not(target_arch = "wasm32"))`): `gilrs` force-feedback backend for Windows/Linux.

pub mod config;
#[cfg(not(target_arch = "wasm32"))]
pub mod gilrs_sink;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod mix;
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
#[cfg(not(target_arch = "wasm32"))]
pub use gilrs_sink::GilrsSink;
#[cfg(target_os = "macos")]
pub use macos::MacOsSink;
pub use mix::{HapticFrame, HapticMix, SideRumble};
pub use sink::{HapticsController, HapticsSink, SilentSink};
pub use triggers::{TriggerConfig, TriggerFeel};

/// Constructs the default platform haptics sink.
///
/// - macOS: [`MacOsSink`] (Apple `GameController` + `CoreHaptics`)
/// - Windows / Linux: [`GilrsSink`] (`gilrs` force feedback)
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
