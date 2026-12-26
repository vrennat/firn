//! Every player-facing option: its tab, wording, range and access to
//! [`UserSettings`]. The settings screen draws from this table and keyboard and
//! pad navigation edits through it, so the two cannot disagree.

use crate::settings::{
    CameraPreset, FrameRate, GraphicsTier, HudMode, Resolution, Tracks, UiSize, Units, UserSettings,
};
use firn_sim::skier::SkierSize;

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
            Self::Gameplay => &[
                Units,
                Hud,
                ButtonHints,
                PauseOnFocusLoss,
                OthersTracks,
                EquippedWeight,
            ],
            Self::Controls => &[
                LookSensitivity,
                InvertLookY,
                InvertLookX,
                StickDeadzone,
                Rumble,
            ],
            Self::Camera => &[
                Camera,
                FieldOfView,
                CameraShake,
                MotionBlur,
                LensCurve,
                LensSnow,
                ReducedMotion,
            ],
            // The browser owns its window and frame pacing.
            Self::Display if cfg!(target_arch = "wasm32") => &[Graphics, UiSize, ShowFps],
            Self::Display => &[
                Fullscreen, VSync, FrameRate, Resolution, Graphics, UiSize, ShowFps,
            ],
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
    Units,
    Hud,
    OthersTracks,
    EquippedWeight,
    ButtonHints,
    PauseOnFocusLoss,
    LookSensitivity,
    InvertLookY,
    InvertLookX,
    StickDeadzone,
    Rumble,
    Camera,
    FieldOfView,
    CameraShake,
    MotionBlur,
    LensCurve,
    LensSnow,
    ReducedMotion,
    Fullscreen,
    VSync,
    FrameRate,
    Resolution,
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

const UNITS: [Units; 2] = [Units::Metric, Units::Imperial];
const TRACKS: [Tracks; 2] = [Tracks::Felt, Tracks::Seen];
const HUDS: [HudMode; 2] = [HudMode::Off, HudMode::Minimal];
const TIERS: [GraphicsTier; 3] = [GraphicsTier::Low, GraphicsTier::Medium, GraphicsTier::High];
/// Unlimited comes last: with VSync there is no such choice.
const FRAME_RATES: [FrameRate; 3] = [FrameRate::Display, FrameRate::Sixty, FrameRate::Unlimited];
const RESOLUTIONS: [Resolution; 5] = [
    Resolution::Automatic,
    Resolution::Full,
    Resolution::Percent85,
    Resolution::Percent75,
    Resolution::Percent67,
];

/// The choices of a frame rate, with the number of the screen where it is known. VSync
/// waits for the screen, so there is nothing beyond it, and 60 is as near as whole
/// refreshes come: 72 at 144 Hz.
pub fn frame_rates(vsync: bool, screen_hz: Option<f64>) -> &'static [&'static str] {
    macro_rules! table {
        ($hz:expr, $sixty:literal, $($known:literal)*) => {
            match $hz {
                $($known => &[concat!("Screen (", $known, ")"), $sixty, "Unlimited"],)*
                _ => &["Screen", $sixty, "Unlimited"],
            }
        };
    }
    let hz = screen_hz.map_or(0, |hz| hz.round() as u32);
    let all: &[&str] = if vsync && !hz.is_multiple_of(60) {
        table!(hz, "About 60", 72 75 90 100 144 165 170 200)
    } else {
        table!(hz, "60", 60 72 75 90 100 120 144 165 170 180 200 240 360)
    };
    &all[..if vsync { 2 } else { 3 }]
}
const UI_SIZES: [UiSize; 3] = [UiSize::Small, UiSize::Normal, UiSize::Large];

impl OptionId {
    pub fn label(self) -> &'static str {
        match self {
            Self::Units => "Units",
            Self::Hud => "Speed & Slope HUD",
            Self::EquippedWeight => "Skier Weight",
            Self::OthersTracks => "Friends' Tracks",
            Self::ButtonHints => "Button Hints",
            Self::PauseOnFocusLoss => "Pause in Background",
            Self::LookSensitivity => "Look Sensitivity",
            Self::InvertLookY => "Invert Look Y",
            Self::InvertLookX => "Invert Look X",
            Self::StickDeadzone => "Stick Dead Zone",
            Self::Rumble => "Rumble Strength",
            Self::Camera => "Default Camera",
            Self::FieldOfView => "Field of View",
            Self::CameraShake => "Camera Shake",
            Self::MotionBlur => "Motion Blur",
            Self::LensCurve => "Wide Lens Curve",
            Self::LensSnow => "Snow on the Lens",
            Self::ReducedMotion => "Reduced Motion",
            Self::Fullscreen => "Fullscreen",
            Self::VSync => "VSync",
            Self::FrameRate => "Frame Rate Limit",
            Self::Resolution => "Resolution",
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
    pub fn help(self) -> &'static str {
        match self {
            Self::Units => "Used for speed, height and distance everywhere in the game.",
            Self::Hud => "Speed and slope angle in the corner while you ski.",
            Self::EquippedWeight => {
                "Includes gear. Affects turns and depth in powder on your next drop."
            }
            Self::OthersTracks => "Whether your skis feel the tracks of others. New tracks only.",
            Self::ButtonHints => "The strip of button prompts along the bottom while you ski.",
            Self::PauseOnFocusLoss => "Pause the run when you switch to another window.",
            Self::LookSensitivity => "How far the camera swings for the same stick or mouse move.",
            Self::InvertLookY => "Push up to look down.",
            Self::InvertLookX => "Push right to look left.",
            Self::StickDeadzone => "Raise this if the skier drifts with the stick at rest.",
            Self::Rumble => "Controller vibration from snow, chatter and landings.",
            Self::Camera => "The view each run starts in. You can still switch while skiing.",
            Self::FieldOfView => "Added to every view. Wider feels faster and shows more.",
            Self::CameraShake => "Knocks from landings and the sway of the camera's arm.",
            Self::MotionBlur => "Blur from fast movement. Reduced Motion turns this off too.",
            Self::LensCurve => "How much a wide lens bends the edges. 0% keeps lines straight.",
            Self::LensSnow => "Flakes on the glass after deep snow or a fall. They blow away.",
            Self::ReducedMotion => "Removes camera shake, sway, motion blur and sliding menus.",
            Self::Fullscreen => "Fill the screen. F11 switches at any time.",
            Self::VSync => {
                "Even frames in step with the screen. Off never waits, but frames come unevenly."
            }
            Self::FrameRate => "Screen draws one frame per refresh. 60 saves battery and noise.",
            Self::Resolution => {
                "Automatic draws as sharp as the frame rate allows. Menus are always sharp."
            }
            Self::Graphics => {
                "Lower ones simplify shadows, effects and snow for a higher rate or resolution."
            }
            Self::UiSize => "Size of text, menus and the HUD.",
            Self::ShowFps => "Frames per second, picture size and what limits them, top left.",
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
            Self::ReducedMotion => &mut s.reduced_motion,
            Self::Fullscreen => &mut s.fullscreen,
            Self::VSync => s.vsync.get_or_insert(true),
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
            Self::CameraShake => &mut s.camera_shake,
            Self::MotionBlur => &mut s.motion_blur,
            Self::LensCurve => &mut s.lens_curve,
            Self::LensSnow => &mut s.lens_snow,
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
            Self::Units => Control::Choice(&["Metric", "Imperial"], index_of(&UNITS, s.units)),
            Self::Hud => Control::Choice(OFF_ON, index_of(&HUDS, s.hud)),
            Self::EquippedWeight => Control::Choice(
                if s.units == Units::Metric {
                    &["72 kg", "87 kg", "102 kg"]
                } else {
                    &["159 lb", "192 lb", "225 lb"]
                },
                index_of(&SkierSize::ALL, s.skier_size),
            ),
            Self::OthersTracks => {
                Control::Choice(&["Felt", "Only Seen"], index_of(&TRACKS, s.tracks))
            }
            Self::Camera => Control::Choice(
                const { &CameraPreset::LABELS },
                index_of(&CameraPreset::ALL, s.camera),
            ),
            Self::FrameRate => Control::Choice(
                frame_rates(s.vsync != Some(false), None),
                match s.frame_rate {
                    FrameRate::Unlimited if s.vsync != Some(false) => 0,
                    rate => index_of(&FRAME_RATES, rate),
                },
            ),
            Self::Resolution => Control::Choice(
                &["Auto", "100%", "85%", "75%", "67%"],
                index_of(&RESOLUTIONS, s.resolution),
            ),
            Self::Graphics => Control::Choice(&["Low", "Medium", "High"], index_of(&TIERS, s.tier)),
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
                    Self::Units => pick(&UNITS, i, &mut s.units),
                    Self::Hud => pick(&HUDS, i, &mut s.hud),
                    Self::EquippedWeight => pick(&SkierSize::ALL, i, &mut s.skier_size),
                    Self::OthersTracks => pick(&TRACKS, i, &mut s.tracks),
                    Self::Camera => pick(&CameraPreset::ALL, i, &mut s.camera),
                    Self::FrameRate => pick(&FRAME_RATES, i, &mut s.frame_rate),
                    Self::Resolution => pick(&RESOLUTIONS, i, &mut s.resolution),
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
                assert!(!id.help().is_empty());
                id.reset(&mut s);
                assert_eq!(s, default, "{id:?} did not reset");
            }
        }
        assert_eq!(seen.len(), 30);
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
        let before = s.camera;
        for _ in CameraPreset::ALL {
            OptionId::Camera.adjust(&mut s, 1);
        }
        assert_eq!(s.camera, before);
    }

    #[test]
    fn vsync_leaves_no_rate_beyond_the_screen() {
        let mut s = UserSettings::default();
        assert_eq!(s.vsync, Some(true));
        for _ in 0..4 {
            OptionId::FrameRate.adjust(&mut s, 1);
            assert_ne!(s.frame_rate, FrameRate::Unlimited);
        }
        OptionId::VSync.adjust(&mut s, 1);
        OptionId::FrameRate.adjust(&mut s, -1);
        assert_eq!(s.frame_rate, FrameRate::Unlimited);
        // Back on, it is shown as what it is then.
        OptionId::VSync.adjust(&mut s, 1);
        let shown = OptionId::FrameRate.control(&s);
        assert_eq!(shown, Control::Choice(&["Screen", "60"], 0));
        assert_eq!(frame_rates(true, Some(119.98)), ["Screen (120)", "60"]);
        assert_eq!(frame_rates(false, Some(59.0))[0], "Screen");
        // Whole refreshes of these screens never come to 60.
        assert_eq!(
            frame_rates(true, Some(143.98)),
            ["Screen (144)", "About 60"]
        );
        assert_eq!(frame_rates(false, Some(143.98))[1], "60");
    }

    #[test]
    fn tabs_wrap() {
        assert_eq!(OptionsTab::Gameplay.step(-1), OptionsTab::Audio);
        assert_eq!(OptionsTab::Audio.step(1), OptionsTab::Gameplay);
    }
}
