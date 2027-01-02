//! What the player chooses about the menus and what they show on the hill.

use serde::{Deserialize, Serialize};

/// The keys of the menus in the saved settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub hud: HudMode,
    pub minimap: bool,
    pub reduced_motion: bool,
    pub units: Units,
    pub button_hints: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub check_updates: bool,
    /// Flips and whole spins landed so far, up to [`TRICKS_LEARNT`]. Until then the game
    /// says in words to let go.
    pub flips_landed: u8,
    pub spins_landed: u8,
    pub ui_size: UiSize,
    pub show_fps: bool,
    /// Leaves everything but the number out of the overlay of `show_fps`.
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    pub fps_only: bool,
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    pub build_label_menus_only: bool,
}

/// Who has landed this many flips or spins knows what to do with the stick.
pub const TRICKS_LEARNT: u8 = 3;

impl Default for Prefs {
    fn default() -> Self {
        Self {
            hud: HudMode::Minimal,
            minimap: true,
            reduced_motion: false,
            units: Units::default(),
            button_hints: true,
            #[cfg(not(target_arch = "wasm32"))]
            check_updates: true,
            flips_landed: 0,
            spins_landed: 0,
            ui_size: UiSize::Normal,
            show_fps: false,
            fps_only: false,
            build_label_menus_only: false,
        }
    }
}

/// In-run HUD display mode (SPEC 14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HudMode {
    Off,
    #[default]
    Minimal,
}

/// Units for speeds and distances shown to the player. The simulation is SI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Units {
    Metric,
    #[default]
    Imperial,
}

impl Units {
    /// Converts metres per second to the displayed number and its label.
    pub fn speed(self, ms: f64) -> (f64, &'static str) {
        match self {
            Self::Metric => (ms * 3.6, "km/h"),
            Self::Imperial => (ms * 2.236_936, "mph"),
        }
    }

    /// Converts metres to the displayed number and its label.
    pub fn height(self, m: f64) -> (f64, &'static str) {
        match self {
            Self::Metric => (m, "m"),
            Self::Imperial => (m * 3.280_84, "ft"),
        }
    }

    pub fn speed_text(self, ms: f64) -> String {
        let (v, unit) = self.speed(ms);
        format!("{v:.0} {unit}")
    }

    pub fn height_text(self, m: f64) -> String {
        let (v, unit) = self.height(m);
        format!("{v:.0} {unit}")
    }

    /// Distance along the ground, in the larger unit once it reads better.
    pub fn distance_text(self, m: f64) -> String {
        match self {
            Self::Metric if m >= 1000.0 => format!("{:.2} km", m / 1000.0),
            Self::Imperial if m >= 804.672 => format!("{:.2} mi", m / 1609.344),
            _ => self.height_text(m),
        }
    }

    /// Distance to something the skier is closing in on, in steps that can be read at speed.
    pub fn approach_text(self, m: f64) -> String {
        let step = match self {
            Self::Metric => 10.,
            Self::Imperial => 25.,
        };
        let (v, unit) = self.height(m);
        format!("{:.0} {unit}", (v / step).round().max(1.) * step)
    }
}

#[cfg(test)]
mod tests {
    use super::Units;

    #[test]
    fn the_way_to_the_finish_can_be_read_at_speed() {
        assert_eq!(Units::Metric.approach_text(184.), "180 m");
        assert_eq!(Units::Imperial.approach_text(184.), "600 ft");
        for units in [Units::Metric, Units::Imperial] {
            // One second at 28 m/s, drawn 120 times.
            let mut shown: Vec<_> = (0..120)
                .map(|i| units.approach_text(200. - 28. * f64::from(i) / 120.))
                .collect();
            shown.dedup();
            assert!(shown.len() <= 5, "{shown:?}");
        }
    }
}

/// Size of menus and HUD relative to the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiSize {
    Small,
    #[default]
    Normal,
    Large,
}

impl UiSize {
    pub fn factor(self) -> f32 {
        match self {
            Self::Small => 0.88,
            Self::Normal => 1.0,
            Self::Large => 1.15,
        }
    }
}
