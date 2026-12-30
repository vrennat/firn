//! Every player-facing option: its tab, wording, range and access to
//! [`UserSettings`]. The settings screen draws from this table and keyboard and
//! pad navigation edits through it, so the two cannot disagree.

use crate::settings::{
    CameraPreset, FrameRate, GraphicsTier, HudMode, LocalSkiers, Resolution, SkiControls, UiSize,
    Units, UserSettings,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OptionsTab {
    #[default]
    Interface,
    Controls,
    Camera,
    Display,
    Graphics,
    Audio,
}

impl OptionsTab {
    pub const ALL: [Self; 6] = [
        Self::Interface,
        Self::Controls,
        Self::Camera,
        Self::Display,
        Self::Graphics,
        Self::Audio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Interface => "Interface",
            Self::Controls => "Controls",
            Self::Camera => "Camera",
            Self::Display => "Display",
            Self::Graphics => "Graphics",
            Self::Audio => "Audio",
        }
    }

    /// The tab `by` places along, wrapping at both ends.
    pub fn step(self, by: isize) -> Self {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as isize;
        Self::ALL[(i + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }

    pub fn has_preview(self) -> bool {
        matches!(self, Self::Camera | Self::Display | Self::Graphics)
    }

    pub fn options(self) -> &'static [OptionId] {
        use OptionId::*;
        match self {
            Self::Interface => &[UiSize, Units, Hud, ButtonHints, LocalSkiers],
            Self::Controls => &[
                SkiLayout,
                LookSensitivity,
                InvertLookY,
                InvertLookX,
                StickDeadzone,
                Rumble,
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                AdaptiveTriggers,
            ],
            Self::Camera => &[
                Camera,
                FieldOfView,
                LensCurve,
                ReducedMotion,
                CameraShake,
                MotionBlur,
                LensSnow,
            ],
            // The browser owns the window and frame pacing.
            Self::Display if cfg!(target_arch = "wasm32") => &[Resolution, ShowFps],
            Self::Display => &[
                Fullscreen, VSync, FrameRate, Resolution, BuildLabel, ShowFps,
            ],
            Self::Graphics => &[
                OptionId::Graphics,
                FarShadows,
                Shading,
                Particles,
                Bloom,
                Sharpening,
            ],
            Self::Audio => &[
                MasterVolume,
                #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                MusicVolume,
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
    ButtonHints,
    LocalSkiers,
    SkiLayout,
    LookSensitivity,
    InvertLookY,
    InvertLookX,
    StickDeadzone,
    Rumble,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    AdaptiveTriggers,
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
    FarShadows,
    Shading,
    Particles,
    Bloom,
    Sharpening,
    UiSize,
    BuildLabel,
    ShowFps,
    MasterVolume,
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    MusicVolume,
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
            let offset = self.value - crate::camera::PLAIN_FOV as f32;
            if offset.abs() < 0.5 {
                "0°".into()
            } else {
                format!("{offset:+.0}°")
            }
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
    /// The player's saved value is retained until the overriding option is lifted.
    Unavailable(&'static str),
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

pub(crate) const OFF_ON: &[&str] = &["Off", "On"];

fn index_of<T: PartialEq>(all: &[T], value: T) -> usize {
    all.iter().position(|v| *v == value).unwrap_or(0)
}

const UNITS: [Units; 2] = [Units::Metric, Units::Imperial];
const SKIERS: [LocalSkiers; 5] = [
    LocalSkiers::Off,
    LocalSkiers::Learner,
    LocalSkiers::Cruiser,
    LocalSkiers::Racer,
    LocalSkiers::Mixed,
];
const LAYOUTS: [SkiControls; 4] = [
    SkiControls::Classic,
    SkiControls::TriggerTurns,
    SkiControls::TwoFeet,
    SkiControls::Carve,
];
const HUDS: [HudMode; 2] = [HudMode::Off, HudMode::Minimal];
const TIERS: [GraphicsTier; 3] = [GraphicsTier::Low, GraphicsTier::Medium, GraphicsTier::High];
const RESOLUTIONS: [Resolution; 6] = [
    Resolution::Percent50,
    Resolution::Percent67,
    Resolution::Percent75,
    Resolution::Percent85,
    Resolution::Full,
    Resolution::Automatic,
];

/// The 60 fps target has to land on a whole refresh with VSync. At 144 Hz
/// it is 72, at 165 Hz it is 55, and at 75 Hz it is the display rate itself.
fn sixty_target(sync: bool, refresh: f64) -> f64 {
    crate::pace::Goal {
        refresh,
        sync,
        limit: FrameRate::Sixty,
    }
    .period()
    .recip()
}

/// Describe the actual pacing target, even when the display cannot divide
/// its refresh rate into 60 equal frames.
pub(crate) fn frame_label(s: &UserSettings, refresh: f64, i: usize) -> String {
    match rates(s, Some(refresh)).1[i] {
        FrameRate::Display => format!("Display · {:.0} fps", refresh.recip()),
        FrameRate::Sixty => format!("{:.0} fps", sixty_target(s.vsync != Some(false), refresh)),
        FrameRate::Unlimited => "Unlimited".into(),
    }
}

/// The same list drives the labels, the stored value and both input paths.
fn rates(
    s: &UserSettings,
    refresh: Option<f64>,
) -> (&'static [&'static str], &'static [FrameRate]) {
    use FrameRate::*;
    let sync = s.vsync != Some(false);
    let duplicate = refresh.is_some_and(|t| t.recip().round() == sixty_target(sync, t).round());
    match (sync, duplicate) {
        (true, true) => (&["Display"], &[Display]),
        (false, true) => (&["Display", "Unlimited"], &[Display, Unlimited]),
        (true, false) => (&["Display", "60 fps"], &[Display, Sixty]),
        (false, false) => (
            &["Display", "60 fps", "Unlimited"],
            &[Display, Sixty, Unlimited],
        ),
    }
}

const UI_SIZES: [UiSize; 3] = [UiSize::Small, UiSize::Normal, UiSize::Large];

impl OptionId {
    pub fn label(self) -> &'static str {
        match self {
            Self::Units => "Units",
            Self::Hud => "On-snow HUD",
            Self::ButtonHints => "Button hints",
            Self::LookSensitivity => "Look sensitivity",
            Self::InvertLookY => "Invert vertical look",
            Self::InvertLookX => "Invert horizontal look",
            Self::StickDeadzone => "Stick dead zone",
            Self::Rumble => "Controller vibration",
            Self::Camera => "Starting view",
            Self::FieldOfView => "Field of view offset",
            Self::CameraShake => "Camera shake",
            Self::MotionBlur => "Motion blur",
            Self::LensCurve => "Lens curvature",
            Self::LensSnow => "Snow on lens",
            Self::ReducedMotion => "Reduced motion",
            Self::LocalSkiers => "Local skiers",
            Self::SkiLayout => "Ski controls",
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Self::AdaptiveTriggers => "Adaptive triggers",
            Self::Fullscreen => "Fullscreen",
            Self::VSync => "VSync",
            Self::FrameRate => "Frame limit",
            Self::Resolution => "Render scale",
            Self::Graphics => "Base quality",
            Self::FarShadows => "Distant shadows",
            Self::Shading => "Soft shading & light shafts",
            Self::Particles => "Snow particles",
            Self::Bloom => "Bloom & lens flare",
            Self::Sharpening => "Sharpening",
            Self::UiSize => "Menu & HUD size",
            Self::BuildLabel => "Build label",
            Self::ShowFps => "Performance overlay",
            Self::MasterVolume => "Master volume",
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::MusicVolume => "Music",
            Self::SnowVolume => "Skis & snow",
            Self::WindVolume => "Wind",
            Self::AmbienceVolume => "Mountain ambience",
            Self::UiVolume => "Menu sounds",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Units => "Switch speed, height and distance between metric and imperial units.",
            Self::Hud => "Show speed, weather, switch stance and an uphill warning.",
            Self::ButtonHints => "Show coaching on snow and boarding controls near lifts.",
            Self::LookSensitivity => {
                "Adjust how far the camera moves with your mouse or right stick."
            }
            Self::InvertLookY => "Move up to look down.",
            Self::InvertLookX => "Move right to look left.",
            Self::StickDeadzone => {
                "Raise this if the skier or camera drifts when both sticks are at rest."
            }
            Self::Rumble => "Feel snow, rough edges and landings on supported controllers.",
            Self::Camera => "Choose the view you start each run with.",
            Self::FieldOfView => "Widen or narrow the lens on every view.",
            Self::LensCurve => "Set to zero to keep straight lines straight at the edges.",
            Self::ReducedMotion => {
                "Steady the horizon and zoom. Disable shake, blur, lens snow and menu slides."
            }
            Self::CameraShake => "Set how much the camera sways and jolts on landing.",
            Self::MotionBlur => "Soften the edges of the picture at speed.",
            Self::LensSnow => "Set how much spray and falling snow can stick to the lens.",
            Self::Fullscreen => "Switch between a window and borderless fullscreen.",
            Self::LocalSkiers => "Practice on groomed runs offline. Mixed brings all three skiers.",
            Self::SkiLayout => "Steer with the left stick, the triggers, or one stick per ski.",
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Self::AdaptiveTriggers => {
                "Feel grip and slip. In Trigger Turns each finger feels the outside ski."
            }
            Self::VSync => {
                "Time frames to your display. Turn off to allow an unlimited frame rate."
            }
            Self::FrameRate => "Choose a frame limit. Unlimited can use more power.",
            Self::Resolution => {
                "Auto scales the scene from 50% to 100% to keep up. The interface stays at full size."
            }
            Self::Graphics => "Choose how much detail to draw in terrain, lighting and snow.",
            Self::FarShadows => "Draw shadows farther down the slope. Nearby shadows stay on.",
            Self::Shading => "Add depth around objects and rays of sunlight through trees.",
            Self::Particles => {
                "Limit spray and falling flakes within this quality level. Snow feel stays the same."
            }
            Self::Bloom => "Add a glow to bright highlights and a lens flare near the sun.",
            Self::Sharpening => {
                "Bring out fine edges in the scene, especially at lower render scales."
            }
            Self::UiSize => "Resize text, menus and the on-snow HUD together.",
            Self::BuildLabel => "The version always appears in menus and feedback.",
            Self::ShowFps if cfg!(target_arch = "wasm32") => "Show frames per second.",
            Self::ShowFps => "Detailed adds the target, render scale and performance limits.",
            Self::MasterVolume => "Adjust all sound together. Set to zero to mute.",
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::MusicVolume => "Adjust the soundtrack and Afterglow. Set to zero to mute music.",
            Self::SnowVolume => "Edges, spray, pole pushes and impacts.",
            Self::WindVolume => "Air rushing past as you pick up speed.",
            Self::AmbienceVolume => "Distant sounds around the mountain.",
            Self::UiVolume => "Clicks and confirmations as you move through menus.",
        }
    }

    fn toggle(self, s: &mut UserSettings) -> Option<&mut bool> {
        Some(match self {
            Self::ButtonHints => &mut s.button_hints,
            Self::InvertLookY => &mut s.invert_look_y,
            Self::InvertLookX => &mut s.invert_look_x,
            Self::ReducedMotion => &mut s.reduced_motion,
            Self::Fullscreen => &mut s.fullscreen,
            Self::VSync => s.vsync.get_or_insert(true),
            Self::BuildLabel => &mut s.build_label_menus_only,
            Self::FarShadows => &mut s.graphics.far_shadows,
            Self::Shading => &mut s.graphics.shading,
            Self::Bloom => &mut s.graphics.bloom,
            _ => return None,
        })
    }

    fn number(self, s: &mut UserSettings) -> Option<&mut f32> {
        Some(match self {
            Self::LookSensitivity => &mut s.look_sensitivity,
            Self::StickDeadzone => &mut s.stick_deadzone,
            Self::Rumble => &mut s.rumble,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Self::AdaptiveTriggers => &mut s.adaptive_triggers,
            Self::FieldOfView => &mut s.fov,
            Self::CameraShake => &mut s.camera_shake,
            Self::MotionBlur => &mut s.motion_blur,
            Self::LensCurve => &mut s.lens_curve,
            Self::LensSnow => &mut s.lens_snow,
            Self::Particles => &mut s.graphics.particles,
            Self::Sharpening => &mut s.graphics.sharpening,
            Self::MasterVolume => &mut s.volumes.master,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::MusicVolume => &mut s.volumes.music,
            Self::SnowVolume => &mut s.volumes.snow,
            Self::WindVolume => &mut s.volumes.wind,
            Self::AmbienceVolume => &mut s.volumes.ambience,
            Self::UiVolume => &mut s.volumes.ui,
            _ => return None,
        })
    }

    pub fn control(self, s: &UserSettings, refresh: Option<f64>) -> Control {
        use Control::{Choice, Slider as Range, Unavailable};
        let on = |v: bool| Choice(OFF_ON, usize::from(v));
        let amount = |v| Range(Slider::percent(v, 0., 1., 0.05));
        match self {
            Self::CameraShake | Self::MotionBlur | Self::LensSnow if s.reduced_motion => {
                Unavailable("Off with reduced motion")
            }
            Self::FarShadows | Self::Shading if s.tier == GraphicsTier::Low => {
                Unavailable("Off at low quality")
            }
            Self::Units => Choice(&["Metric", "Imperial"], index_of(&UNITS, s.units)),
            Self::LocalSkiers => Choice(
                &["Off", "Learner", "Cruiser", "Racer", "Mixed"],
                index_of(&SKIERS, s.local_skiers),
            ),
            Self::SkiLayout => Choice(
                &["Classic", "Trigger Turns", "Two Feet", "Carve"],
                index_of(&LAYOUTS, s.ski_controls),
            ),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Self::AdaptiveTriggers => amount(s.adaptive_triggers),
            Self::Hud => Choice(OFF_ON, index_of(&HUDS, s.hud)),
            Self::ButtonHints => on(s.button_hints),
            Self::LookSensitivity => Range(Slider::percent(s.look_sensitivity, 0.25, 2., 0.05)),
            Self::InvertLookY => on(s.invert_look_y),
            Self::InvertLookX => on(s.invert_look_x),
            Self::StickDeadzone => Range(Slider::percent(s.stick_deadzone, 0.02, 0.40, 0.02)),
            Self::Rumble => amount(s.rumble),
            Self::Camera => Choice(
                const { &CameraPreset::LABELS },
                index_of(&CameraPreset::ALL, s.camera),
            ),
            Self::FieldOfView => Range(Slider {
                value: s.fov,
                min: 42.,
                max: 95.,
                step: 1.,
                degrees: true,
            }),
            Self::CameraShake => amount(s.camera_shake),
            Self::MotionBlur => amount(s.motion_blur),
            Self::LensSnow => amount(s.lens_snow),
            Self::LensCurve => amount(s.lens_curve),
            Self::ReducedMotion => on(s.reduced_motion),
            Self::Fullscreen => on(s.fullscreen),
            Self::VSync => on(s.vsync != Some(false)),
            Self::FrameRate => {
                let (labels, rates) = rates(s, refresh);
                if rates.len() == 1 {
                    Unavailable("Display rate with VSync")
                } else {
                    Choice(labels, index_of(rates, s.frame_rate))
                }
            }
            Self::Resolution => Choice(
                &["50%", "67%", "75%", "85%", "100%", "Auto"],
                index_of(&RESOLUTIONS, s.resolution),
            ),
            Self::Graphics => Choice(&["Low", "Medium", "High"], index_of(&TIERS, s.tier)),
            Self::FarShadows => on(s.graphics.far_shadows),
            Self::Shading => on(s.graphics.shading),
            Self::Particles => Range(Slider::percent(s.graphics.particles, 0.25, 1., 0.05)),
            Self::Bloom => on(s.graphics.bloom),
            Self::Sharpening => amount(s.graphics.sharpening),
            Self::UiSize => Choice(
                &["Small", "Normal", "Large"],
                index_of(&UI_SIZES, s.ui_size),
            ),
            Self::BuildLabel => Choice(&["Always", "Menus"], usize::from(s.build_label_menus_only)),
            Self::ShowFps if cfg!(target_arch = "wasm32") => on(s.show_fps),
            Self::ShowFps => {
                let index = if !s.show_fps {
                    0
                } else if s.fps_only {
                    1
                } else {
                    2
                };
                Choice(&["Off", "FPS", "Detailed"], index)
            }
            Self::MasterVolume => amount(s.volumes.master),
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::MusicVolume => amount(s.volumes.music),
            Self::SnowVolume => amount(s.volumes.snow),
            Self::WindVolume => amount(s.volumes.wind),
            Self::AmbienceVolume => amount(s.volumes.ambience),
            Self::UiVolume => amount(s.volumes.ui),
        }
    }

    /// Pointer and directional edits pass the same validation. Resets can
    /// restore a temporarily unavailable control without enabling its effect.
    pub fn set(self, s: &mut UserSettings, value: Value, refresh: Option<f64>) -> bool {
        let value = match (self.control(s, refresh), value) {
            (Control::Choice(labels, current), Value::Index(i))
                if i < labels.len() && i != current =>
            {
                value
            }
            (Control::Slider(slider), Value::Number(v)) if v.is_finite() => {
                let next = slider.snap(v);
                if (next - slider.value).abs() < f32::EPSILON {
                    return false;
                }
                Value::Number(next)
            }
            _ => return false,
        };
        self.store(s, value, refresh);
        true
    }

    fn store(self, s: &mut UserSettings, value: Value, refresh: Option<f64>) {
        match value {
            Value::Number(v) => *self.number(s).expect("numeric option") = v,
            Value::Index(i) => match self {
                Self::Units => s.units = UNITS[i],
                Self::LocalSkiers => s.local_skiers = SKIERS[i],
                Self::SkiLayout => s.ski_controls = LAYOUTS[i],
                Self::Hud => s.hud = HUDS[i],
                Self::Camera => s.camera = CameraPreset::ALL[i],
                Self::FrameRate => s.frame_rate = rates(s, refresh).1[i],
                Self::Resolution => s.resolution = RESOLUTIONS[i],
                Self::Graphics => s.tier = TIERS[i],
                Self::UiSize => s.ui_size = UI_SIZES[i],
                Self::ShowFps => {
                    s.show_fps = i != 0;
                    s.fps_only = !cfg!(target_arch = "wasm32") && i == 1;
                }
                _ => *self.toggle(s).expect("binary option") = i == 1,
            },
        }
    }

    /// Directional input stops at the ends of a scale. Confirm cycles choices
    /// except that leaving Auto always selects native size, never the minimum.
    pub fn adjust(self, s: &mut UserSettings, dir: i32, refresh: Option<f64>) -> bool {
        let value = match self.control(s, refresh) {
            Control::Unavailable(_) => return false,
            Control::Choice(labels, i) => {
                let n = labels.len() as i32;
                let next = if dir == 0
                    && self == Self::Resolution
                    && s.resolution == Resolution::Automatic
                {
                    index_of(&RESOLUTIONS, Resolution::Full) as i32
                } else if dir == 0 {
                    (i as i32 + 1) % n
                } else if self == Self::Camera {
                    (i as i32 + dir).rem_euclid(n)
                } else {
                    (i as i32 + dir).clamp(0, n - 1)
                };
                Value::Index(next as usize)
            }
            Control::Slider(slider) => {
                Value::Number(slider.value + slider.step * if dir < 0 { -1. } else { 1. })
            }
        };
        self.set(s, value, refresh)
    }

    pub fn reset(self, s: &mut UserSettings, defaults: &UserSettings) {
        let value = match self.control(defaults, None) {
            Control::Choice(_, i) => Value::Index(i),
            Control::Slider(slider) => Value::Number(slider.value),
            Control::Unavailable(_) => unreachable!("defaults expose every control"),
        };
        self.store(s, value, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ski_layouts_round_trip_and_old_pads_keep_their_brake() {
        assert_eq!(UserSettings::default().ski_controls, SkiControls::Classic);
        assert_eq!(
            LAYOUTS,
            [
                SkiControls::Classic,
                SkiControls::TriggerTurns,
                SkiControls::TwoFeet,
                SkiControls::Carve,
            ]
        );
        for ski_controls in LAYOUTS {
            let saved = UserSettings {
                ski_controls,
                ..Default::default()
            }
            .to_ron()
            .unwrap();
            assert_eq!(
                UserSettings::from_ron_recover(&saved).ski_controls,
                ski_controls
            );
        }
        let mut current = UserSettings::default();
        let layout = OptionId::SkiLayout;
        assert!(layout.set(&mut current, Value::Index(3), None));
        assert_eq!(current.ski_controls, SkiControls::Carve);
        layout.reset(&mut current, &UserSettings::default());
        assert_eq!(current.ski_controls, SkiControls::Classic);
        let old = UserSettings::from_ron_recover("(ski_controls:TwinEdges, fov:72.0, rumble:0.42)");
        assert_eq!(
            (old.ski_controls, old.fov, old.rumble),
            (SkiControls::TwoFeet, 72., 0.42)
        );
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn display_choices_keep_old_overlays_and_round_trip() {
        use crate::settings::MemoryStorage;
        use OptionId::{BuildLabel, ShowFps};
        let storage = MemoryStorage::default();
        let overlay = |s: &UserSettings| ShowFps.control(s, None);
        let labels = &["Off", "FPS", "Detailed"];
        let mut s = UserSettings::from_ron_recover("(show_fps: true)");
        assert_eq!(overlay(&s), Control::Choice(labels, 2));
        assert!(!s.build_label_menus_only);
        assert!(!ShowFps.adjust(&mut s, 1, None));
        assert!(ShowFps.adjust(&mut s, -1, None));
        assert_eq!(overlay(&s), Control::Choice(labels, 1));

        let mut s = UserSettings::from_ron_recover("(show_fps: false)");
        assert_eq!(overlay(&s), Control::Choice(labels, 0));
        assert!(!ShowFps.set(&mut s, Value::Index(3), None));
        assert!(BuildLabel.adjust(&mut s, 1, None));
        for i in [1, 2, 0] {
            assert!(ShowFps.adjust(&mut s, 0, None));
            s.save(&storage).unwrap();
            s = UserSettings::load(&storage);
            assert_eq!(overlay(&s), Control::Choice(labels, i));
            assert_eq!(s.show_fps, i != 0);
            assert!(s.build_label_menus_only);
        }
    }

    #[test]
    fn every_option_changes_resets_and_survives_sanitizing() {
        let default = UserSettings::default();
        let mut seen = std::collections::HashSet::new();
        for tab in OptionsTab::ALL {
            for &id in tab.options() {
                assert!(seen.insert(id), "{id:?} is listed twice");
                let mut s = default.clone();
                id.adjust(&mut s, -1, None);
                if s == default {
                    id.adjust(&mut s, 1, None);
                }
                assert_ne!(s, default, "{id:?} does nothing");
                assert_eq!(s.clone().sanitized(), s, "{id:?} left its valid range");
                id.reset(&mut s, &default);
                assert_eq!(s, default, "{id:?} did not reset");
            }
        }
    }

    #[test]
    fn frame_options_follow_whole_refreshes_and_never_offer_duplicate_limits() {
        let mut s = UserSettings::default();
        for (hz, target) in [
            (60., 60.),
            (75., 75.),
            (119.98, 60.),
            (144., 72.),
            (165., 55.),
        ] {
            let t = 1. / hz;
            assert_eq!(sixty_target(true, t).round(), target);
            assert_eq!(sixty_target(false, t).round(), 60.);
            let (labels, values) = rates(&s, Some(t));
            assert_eq!(labels.len(), if hz <= 75. { 1 } else { 2 });
            assert!(!values.contains(&FrameRate::Unlimited));
            if values.contains(&FrameRate::Sixty) {
                assert_eq!(frame_label(&s, t, 1), format!("{target:.0} fps"));
            }
        }
        let t = Some(1. / 60.);
        OptionId::VSync.adjust(&mut s, -1, t);
        OptionId::FrameRate.adjust(&mut s, 1, t);
        assert_eq!(s.frame_rate, FrameRate::Unlimited);
        OptionId::VSync.adjust(&mut s, 1, t);
        assert!(matches!(
            OptionId::FrameRate.control(&s, t),
            Control::Unavailable(_)
        ));
        assert_eq!(
            OptionId::FrameRate.control(&s, None),
            Control::Choice(&["Display", "60 fps"], 0)
        );
        OptionId::VSync.adjust(&mut s, -1, t);
        assert_eq!(
            s.frame_rate,
            FrameRate::Unlimited,
            "saved uncapped preference"
        );
    }

    #[test]
    fn confirm_switches_between_native_and_auto_without_a_jump_to_half_size() {
        let mut settings = UserSettings::default();
        for next in [Resolution::Full, Resolution::Automatic] {
            assert!(OptionId::Resolution.adjust(&mut settings, 0, None));
            assert_eq!(settings.resolution, next);
        }
    }

    #[test]
    fn fixed_scales_increase_from_left_to_right() {
        let mut settings = UserSettings::default();
        let Control::Choice(choices, _) = OptionId::Resolution.control(&settings, None) else {
            panic!()
        };
        let mut previous = 0.;
        for i in 0..choices.len() {
            OptionId::Resolution.set(&mut settings, Value::Index(i), None);
            if let Some(scale) = settings.resolution.share() {
                assert!(scale > previous, "scale went from {previous} to {scale}");
                previous = scale;
            }
        }
        assert_eq!(previous, 1.);
    }

    #[test]
    fn reduced_motion_protects_the_players_normal_strengths() {
        let mut settings = UserSettings {
            reduced_motion: true,
            ..UserSettings::default()
        };
        let original = settings.clone();
        for id in [OptionId::CameraShake, OptionId::MotionBlur] {
            id.adjust(&mut settings, -1, None);
            assert_eq!(settings.camera_shake, original.camera_shake);
            assert_eq!(settings.motion_blur, original.motion_blur);
        }
    }

    #[test]
    fn invalid_selections_cannot_change_a_toggle_or_bypass_vsync() {
        let mut settings = UserSettings::default();
        OptionId::ButtonHints.set(&mut settings, Value::Index(12), None);
        assert!(settings.button_hints);
        OptionId::FrameRate.set(&mut settings, Value::Index(2), None);
        assert_eq!(settings.frame_rate, FrameRate::Display);
    }
}
