//! Every player-facing option: its tab, wording, range and access to
//! [`UserSettings`]. The settings screen draws from this table and keyboard and
//! pad navigation edits through it, so the two cannot disagree.

use crate::settings::{CameraPreset, GraphicsTier, HudMode, UiSize, Units, UserSettings};
use firn_sim::{input::ControlScheme, skier::Assist};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OptionsTab {
    #[default]
    Gameplay,
    Controls,
    Camera,
    Display,
    Audio,
}

impl OptionsTab {
    pub const ALL: [Self; 5] = [
        Self::Gameplay,
        Self::Controls,
        Self::Camera,
        Self::Display,
        Self::Audio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gameplay => "GAMEPLAY",
            Self::Controls => "CONTROLS",
            Self::Camera => "CAMERA",
            Self::Display => "DISPLAY",
            Self::Audio => "AUDIO",
        }
    }

    /// The tab `by` places along, wrapping at both ends.
    pub fn step(self, by: isize) -> Self {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as isize;
        Self::ALL[(i + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }

    pub fn options(self) -> &'static [OptionId] {
        use OptionId::*;
        match self {
            Self::Gameplay => &[Assist, Units, Hud, ButtonHints, PauseOnFocusLoss],
            Self::Controls => &[
                Scheme,
                LookSensitivity,
                InvertLookY,
                InvertLookX,
                StickDeadzone,
                Rumble,
            ],
            Self::Camera => &[Camera, FieldOfView, MotionBlur, ReducedMotion],
            // The browser owns its window and frame pacing.
            Self::Display if cfg!(target_arch = "wasm32") => &[Graphics, UiSize, ShowFps],
            Self::Display => &[Fullscreen, Vsync, Graphics, UiSize, ShowFps],
            Self::Audio => &[
                MasterVolume,
                SnowVolume,
                WindVolume,
                AmbienceVolume,
                UiVolume,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionId {
    Assist,
    Units,
    Hud,
    ButtonHints,
    PauseOnFocusLoss,
    Scheme,
    LookSensitivity,
    InvertLookY,
    InvertLookX,
    StickDeadzone,
    Rumble,
    Camera,
    FieldOfView,
    MotionBlur,
    ReducedMotion,
    Fullscreen,
    Vsync,
    Graphics,
    UiSize,
    ShowFps,
    MasterVolume,
    SnowVolume,
    WindVolume,
    AmbienceVolume,
    UiVolume,
}

/// Range and presentation of a slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    degrees: bool,
}

impl Slider {
    fn percent(value: f32, min: f32, max: f32, step: f32) -> Self {
        Self {
            value,
            min,
            max,
            step,
            degrees: false,
        }
    }

    pub fn fraction(self) -> f32 {
        ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// The nearest step to `fraction` of the way along the track.
    pub fn at_fraction(self, fraction: f32) -> f32 {
        self.snap(self.min + (self.max - self.min) * fraction.clamp(0.0, 1.0))
    }

    pub fn text(self) -> String {
        if self.degrees {
            format!("{:.0}°", self.value)
        } else {
            format!("{:.0}%", self.value * 100.0)
        }
    }

    fn snap(self, v: f32) -> f32 {
        let steps = ((v - self.min) / self.step).round();
        (self.min + steps * self.step).clamp(self.min, self.max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// Labels, and which one is selected.
    Choice(&'static [&'static str], usize),
    Slider(Slider),
}

/// A new value for an option: a choice index, or a slider position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Index(usize),
    Number(f32),
}

const OFF_ON: &[&str] = &["Off", "On"];

fn index_of<T: PartialEq>(all: &[T], value: T) -> usize {
    all.iter().position(|v| *v == value).unwrap_or(0)
}

const ASSISTS: [Assist; 3] = [Assist::Raw, Assist::SkilledLegs, Assist::TrainingWheels];
const SCHEMES: [ControlScheme; 2] = [ControlScheme::ExtendFlex, ControlScheme::PopDrift];
const UNITS: [Units; 2] = [Units::Metric, Units::Imperial];
const HUDS: [HudMode; 2] = [HudMode::Off, HudMode::Minimal];
const TIERS: [GraphicsTier; 2] = [GraphicsTier::Medium, GraphicsTier::High];
const UI_SIZES: [UiSize; 3] = [UiSize::Small, UiSize::Normal, UiSize::Large];

impl OptionId {
    pub fn label(self) -> &'static str {
        match self {
            Self::Assist => "Assist Level",
            Self::Units => "Units",
            Self::Hud => "Speed & Slope HUD",
            Self::ButtonHints => "Button Hints",
            Self::PauseOnFocusLoss => "Pause in Background",
            Self::Scheme => "Control Scheme",
            Self::LookSensitivity => "Look Sensitivity",
            Self::InvertLookY => "Invert Look Y",
            Self::InvertLookX => "Invert Look X",
            Self::StickDeadzone => "Stick Dead Zone",
            Self::Rumble => "Rumble Strength",
            Self::Camera => "Default Camera",
            Self::FieldOfView => "Field of View",
            Self::MotionBlur => "Motion Blur",
            Self::ReducedMotion => "Reduced Motion",
            Self::Fullscreen => "Fullscreen",
            Self::Vsync => "V-Sync",
            Self::Graphics => "Graphics Quality",
            Self::UiSize => "Menu & HUD Size",
            Self::ShowFps => "Show Frame Rate",
            Self::MasterVolume => "Master Volume",
            Self::SnowVolume => "Snow & Skis",
            Self::WindVolume => "Wind",
            Self::AmbienceVolume => "Ambience",
            Self::UiVolume => "Menu Sounds",
        }
    }

    /// One line for the help strip. Explains the current choice where they differ.
    pub fn help(self, s: &UserSettings) -> &'static str {
        match self {
            Self::Assist => match s.assist {
                Assist::Raw => "Raw: the stick leans you directly. Nothing helps you balance.",
                Assist::SkilledLegs => {
                    "Skilled: your legs balance and absorb terrain, within human strength."
                }
                Assist::TrainingWheels => {
                    "Assisted: skilled legs, plus a gentle push back upright when you tip."
                }
            },
            Self::Units => "Used for speed, height and distance everywhere in the game.",
            Self::Hud => "Speed and slope angle in the corner while you ski.",
            Self::ButtonHints => "The strip of button prompts along the bottom while you ski.",
            Self::PauseOnFocusLoss => "Pause the run when you switch to another window.",
            Self::Scheme => match s.scheme {
                ControlScheme::ExtendFlex => {
                    "Extend / Flex: right trigger presses the skis, left trigger lightens them."
                }
                ControlScheme::PopDrift => {
                    "Pop / Drift: release right trigger to pop, hold left trigger to drift."
                }
            },
            Self::LookSensitivity => "How far the camera swings for the same stick or mouse move.",
            Self::InvertLookY => "Push up to look down.",
            Self::InvertLookX => "Push right to look left.",
            Self::StickDeadzone => "Raise this if the skier drifts with the stick at rest.",
            Self::Rumble => "Controller vibration from snow, chatter and landings.",
            Self::Camera => "The view each run starts in. You can still switch while skiing.",
            Self::FieldOfView => "Wider feels faster and shows more. Narrower is calmer.",
            Self::MotionBlur => "Blur from fast movement. Reduced Motion turns this off too.",
            Self::ReducedMotion => "Removes camera shake, motion blur and sliding menus.",
            Self::Fullscreen => "Fill the screen. F11 switches at any time.",
            Self::Vsync => "Stops tearing. Turn off for the lowest input delay.",
            Self::Graphics => {
                "Medium lightens snow, shadows and effects for a steadier frame rate."
            }
            Self::UiSize => "Size of text, menus and the HUD.",
            Self::ShowFps => "Frames per second in the top left corner.",
            Self::MasterVolume => "Everything. The - and = keys change this at any time.",
            Self::SnowVolume => "Edges, spray and impacts.",
            Self::WindVolume => "Air rushing past as you speed up.",
            Self::AmbienceVolume => "The mountain around you.",
            Self::UiVolume => "Clicks and confirmations.",
        }
    }

    fn toggle(self, s: &mut UserSettings) -> Option<&mut bool> {
        Some(match self {
            Self::ButtonHints => &mut s.button_hints,
            Self::PauseOnFocusLoss => &mut s.pause_on_focus_loss,
            Self::InvertLookY => &mut s.invert_look_y,
            Self::InvertLookX => &mut s.invert_look_x,
            Self::MotionBlur => &mut s.motion_blur,
            Self::ReducedMotion => &mut s.reduced_motion,
            Self::Fullscreen => &mut s.fullscreen,
            Self::Vsync => &mut s.vsync,
            Self::ShowFps => &mut s.show_fps,
            _ => return None,
        })
    }

    fn number(self, s: &mut UserSettings) -> Option<&mut f32> {
        Some(match self {
            Self::LookSensitivity => &mut s.look_sensitivity,
            Self::StickDeadzone => &mut s.stick_deadzone,
            Self::Rumble => &mut s.rumble,
            Self::FieldOfView => &mut s.fov,
            Self::MasterVolume => &mut s.volumes.master,
            Self::SnowVolume => &mut s.volumes.snow,
            Self::WindVolume => &mut s.volumes.wind,
            Self::AmbienceVolume => &mut s.volumes.ambience,
            Self::UiVolume => &mut s.volumes.ui,
            _ => return None,
        })
    }

    pub fn control(self, s: &UserSettings) -> Control {
        let mut copy = s.clone();
        if let Some(on) = self.toggle(&mut copy) {
            return Control::Choice(OFF_ON, usize::from(*on));
        }
        if let Some(&mut v) = self.number(&mut copy) {
            return Control::Slider(match self {
                Self::FieldOfView => Slider {
                    value: v,
                    min: 42.0,
                    max: 95.0,
                    step: 1.0,
                    degrees: true,
                },
                Self::LookSensitivity => Slider::percent(v, 0.25, 2.0, 0.05),
                Self::StickDeadzone => Slider::percent(v, 0.02, 0.40, 0.02),
                _ => Slider::percent(v, 0.0, 1.0, 0.05),
            });
        }
        match self {
            Self::Assist => Control::Choice(
                &["Raw", "Skilled", "Assisted"],
                index_of(&ASSISTS, s.assist),
            ),
            Self::Scheme => Control::Choice(
                &["Extend / Flex", "Pop / Drift"],
                index_of(&SCHEMES, s.scheme),
            ),
            Self::Units => Control::Choice(&["Metric", "Imperial"], index_of(&UNITS, s.units)),
            Self::Hud => Control::Choice(OFF_ON, index_of(&HUDS, s.hud)),
            Self::Camera => Control::Choice(
                &["Chase", "Close", "First Person"],
                index_of(&CameraPreset::ALL, s.camera),
            ),
            Self::Graphics => Control::Choice(&["Medium", "High"], index_of(&TIERS, s.tier)),
            Self::UiSize => Control::Choice(
                &["Small", "Normal", "Large"],
                index_of(&UI_SIZES, s.ui_size),
            ),
            _ => unreachable!("{self:?} is a toggle or a slider"),
        }
    }

    /// Stores `value`. An index past the end or the wrong kind of value is ignored.
    pub fn set(self, s: &mut UserSettings, value: Value) {
        match value {
            Value::Number(v) => {
                if let Some(slot) = self.number(s) {
                    *slot = v;
                }
            }
            Value::Index(i) => {
                if let Some(on) = self.toggle(s) {
                    *on = i == 1;
                    return;
                }
                fn pick<T: Copy>(all: &[T], i: usize, slot: &mut T) {
                    if let Some(v) = all.get(i) {
                        *slot = *v;
                    }
                }
                match self {
                    Self::Assist => pick(&ASSISTS, i, &mut s.assist),
                    Self::Scheme => pick(&SCHEMES, i, &mut s.scheme),
                    Self::Units => pick(&UNITS, i, &mut s.units),
                    Self::Hud => pick(&HUDS, i, &mut s.hud),
                    Self::Camera => pick(&CameraPreset::ALL, i, &mut s.camera),
                    Self::Graphics => pick(&TIERS, i, &mut s.tier),
                    Self::UiSize => pick(&UI_SIZES, i, &mut s.ui_size),
                    _ => {}
                }
            }
        }
    }

    /// Moves one step left (`-1`) or right (`1`). Choices wrap; sliders stop.
    pub fn adjust(self, s: &mut UserSettings, dir: i32) {
        let value = match self.control(s) {
            Control::Choice(labels, i) => {
                Value::Index((i as i32 + dir).rem_euclid(labels.len() as i32) as usize)
            }
            Control::Slider(slider) => {
                Value::Number(slider.snap(slider.value + slider.step * dir as f32))
            }
        };
        self.set(s, value);
    }

    pub fn reset(self, s: &mut UserSettings) {
        let value = match self.control(&UserSettings::default()) {
            Control::Choice(_, i) => Value::Index(i),
            Control::Slider(slider) => Value::Number(slider.value),
        };
        self.set(s, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_changes_resets_and_survives_sanitizing() {
        let default = UserSettings::default();
        let mut seen = std::collections::HashSet::new();
        for tab in OptionsTab::ALL {
            for &id in tab.options() {
                assert!(seen.insert(id), "{id:?} is listed twice");
                let mut s = default.clone();
                id.adjust(&mut s, -1);
                if s == default {
                    id.adjust(&mut s, 1);
                }
                assert_ne!(s, default, "{id:?} does nothing");
                assert_eq!(s.clone().sanitized(), s, "{id:?} left its valid range");
                assert!(!id.help(&s).is_empty());
                id.reset(&mut s);
                assert_eq!(s, default, "{id:?} did not reset");
            }
        }
        assert_eq!(seen.len(), 25);
    }

    #[test]
    fn sliders_stop_at_both_ends_and_choices_wrap() {
        let mut s = UserSettings::default();
        for _ in 0..200 {
            OptionId::FieldOfView.adjust(&mut s, 1);
        }
        assert_eq!(s.fov, 95.0);
        for _ in 0..200 {
            OptionId::MasterVolume.adjust(&mut s, -1);
        }
        assert_eq!(s.volumes.master, 0.0);
        let before = s.assist;
        for _ in 0..3 {
            OptionId::Assist.adjust(&mut s, 1);
        }
        assert_eq!(s.assist, before);
    }

    #[test]
    fn tabs_wrap() {
        assert_eq!(OptionsTab::Gameplay.step(-1), OptionsTab::Audio);
        assert_eq!(OptionsTab::Audio.step(1), OptionsTab::Gameplay);
    }
}
