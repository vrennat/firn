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
    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    Debug,
}

impl OptionsTab {
    pub const ALL: [Self;
        6 + cfg!(all(feature = "private-tuning", not(target_arch = "wasm32"))) as usize] = [
        Self::Interface,
        Self::Controls,
        Self::Camera,
        Self::Display,
        Self::Graphics,
        Self::Audio,
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        Self::Debug,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Interface => "Interface",
            Self::Controls => "Controls",
            Self::Camera => "Camera",
            Self::Display => "Display",
            Self::Graphics => "Graphics",
            Self::Audio => "Audio",
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            Self::Debug => "Debug",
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
            Self::Interface => {
                const BASIC: &[OptionId] = &[
                    UiSize,
                    Units,
                    Hud,
                    Minimap,
                    ButtonHints,
                    LocalSkiers,
                    PracticePartner,
                ];
                #[cfg(target_arch = "wasm32")]
                return BASIC;
                #[cfg(not(target_arch = "wasm32"))]
                match (crate::updates::offered(), crate::reports::offered()) {
                    (false, false) => BASIC,
                    (false, true) => &[
                        UiSize,
                        Units,
                        Hud,
                        Minimap,
                        ButtonHints,
                        LocalSkiers,
                        PracticePartner,
                        ShareReports,
                    ],
                    (true, false) => &[
                        UiSize,
                        Units,
                        Hud,
                        Minimap,
                        ButtonHints,
                        LocalSkiers,
                        PracticePartner,
                        CheckUpdates,
                    ],
                    (true, true) => &[
                        UiSize,
                        Units,
                        Hud,
                        Minimap,
                        ButtonHints,
                        LocalSkiers,
                        PracticePartner,
                        CheckUpdates,
                        ShareReports,
                    ],
                }
            }
            Self::Controls => {
                const ROWS: &[OptionId] = &[
                    SkiLayout,
                    LookSensitivity,
                    InvertLookY,
                    InvertLookX,
                    StickDeadzone,
                    Rumble,
                    #[cfg(any(
                        target_os = "macos",
                        target_os = "windows",
                        target_arch = "wasm32"
                    ))]
                    AdaptiveTriggers,
                ];
                #[cfg(target_arch = "wasm32")]
                if !crate::haptics::trigger_link::available() {
                    return &ROWS[..ROWS.len() - 1];
                }
                ROWS
            }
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
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            Self::Debug => {
                use crate::panel::feel::Adjustment::*;
                &[
                    RideFeel(Carve),
                    RideFeel(Slide),
                    RideFeel(Snap),
                    RideFeel(Pop),
                    RideFeel(Ridge),
                ]
            }
            Self::Audio => &[
                MasterVolume,
                #[cfg(not(target_arch = "wasm32"))]
                MusicVolume,
                SnowVolume,
                WindVolume,
                AmbienceVolume,
                UiVolume,
                #[cfg(target_os = "macos")]
                SpatialAudio,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionId {
    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    RideFeel(crate::panel::feel::Adjustment),
    Units,
    Hud,
    Minimap,
    ButtonHints,
    #[cfg(not(target_arch = "wasm32"))]
    ShareReports,
    LocalSkiers,
    PracticePartner,
    #[cfg(not(target_arch = "wasm32"))]
    CheckUpdates,
    SkiLayout,
    LookSensitivity,
    InvertLookY,
    InvertLookX,
    StickDeadzone,
    Rumble,
    #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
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
    #[cfg(not(target_arch = "wasm32"))]
    MusicVolume,
    SnowVolume,
    WindVolume,
    AmbienceVolume,
    UiVolume,
    #[cfg(target_os = "macos")]
    SpatialAudio,
}

/// Range and presentation of a slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    format: Scale,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scale {
    Percent,
    Degrees,
    Crowd,
}

impl Slider {
    fn percent(value: f32, min: f32, max: f32, step: f32) -> Self {
        Self {
            value,
            min,
            max,
            step,
            format: Scale::Percent,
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
        if self.format == Scale::Crowd {
            return ["Off", "Quiet", "Mixed", "Busy"][self.snap(self.value) as usize].to_owned();
        }
        if self.format == Scale::Degrees {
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

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// The player's saved value is retained until the overriding option is lifted.
    Unavailable(&'static str),
    /// Labels, and which one is selected.
    Choice(&'static [&'static str], usize),
    Rates(Vec<FrameRate>, usize),
    Slider(Slider),
}

/// A new value for an option: a choice index, or a slider position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Index(usize),
    Number(f32),
    Auto,
}

pub(crate) const OFF_ON: &[&str] = &["Off", "On"];

fn index_of<T: PartialEq>(all: &[T], value: T) -> usize {
    all.iter().position(|v| *v == value).unwrap_or(0)
}

const UNITS: [Units; 2] = [Units::Metric, Units::Imperial];
const PARTNERS: [LocalSkiers; 4] = [
    LocalSkiers::Off,
    LocalSkiers::Learner,
    LocalSkiers::Cruiser,
    LocalSkiers::Racer,
];
const CROWD: [LocalSkiers; 4] = [
    LocalSkiers::Off,
    LocalSkiers::Quiet,
    LocalSkiers::Mixed,
    LocalSkiers::Busy,
];
const LAYOUTS: [SkiControls; 2] = [SkiControls::Classic, SkiControls::Advanced];
const HUDS: [HudMode; 2] = [HudMode::Off, HudMode::Minimal];
const TIERS: [GraphicsTier; 3] = [GraphicsTier::Low, GraphicsTier::Medium, GraphicsTier::High];
/// Fixed choices use the same clock as playback. Keep the selected cap when
/// moving between screens, even if the new display needs a different divisor.
fn rates(s: &UserSettings, refresh: Option<f64>) -> (Vec<FrameRate>, usize) {
    use FrameRate::{Display, Fps};
    let refresh = refresh.unwrap_or(1. / 60.);
    let target = |limit| {
        crate::pace::Goal {
            refresh,
            sync: s.window.vsync != Some(false),
            limit,
        }
        .period()
        .recip()
        .round() as u16
    };
    let max = target(Display);
    let current = target(s.window.frame_rate);
    let mut rates = Vec::with_capacity(13);
    for fps in [30, 40, 60, 90, 120, 144, 165, 180, 240, 360, 480] {
        let rate = target(Fps(fps));
        if rate < max && rates.last() != Some(&Fps(rate)) {
            rates.push(Fps(rate));
        }
    }
    let selected = if current < max {
        let index = rates.partition_point(|v| matches!(v, Fps(n) if *n < current));
        if rates.get(index) != Some(&Fps(current)) {
            rates.insert(index, Fps(current));
        }
        index
    } else {
        rates.len()
    };
    rates.push(Display);
    (rates, selected)
}

const UI_SIZES: [UiSize; 3] = [UiSize::Small, UiSize::Normal, UiSize::Large];

impl OptionId {
    pub fn label(self) -> &'static str {
        match self {
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            Self::RideFeel(knob) => knob.label(),
            Self::Units => "Units",
            Self::Hud => "On-snow HUD",
            Self::Minimap => "Minimap",
            Self::ButtonHints => "Button hints",
            #[cfg(not(target_arch = "wasm32"))]
            Self::CheckUpdates => "Check for updates",
            #[cfg(not(target_arch = "wasm32"))]
            Self::ShareReports => "Share reports",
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
            Self::LocalSkiers => "Crowd",
            Self::PracticePartner => "Practice partner",
            Self::SkiLayout => "Ski controls",
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            Self::AdaptiveTriggers => "Adaptive triggers",
            Self::Fullscreen => "Fullscreen",
            Self::VSync => "VSync",
            Self::FrameRate => "Frame limit (fps)",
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
            #[cfg(not(target_arch = "wasm32"))]
            Self::MusicVolume => "Music",
            Self::SnowVolume => "Skis & snow",
            Self::WindVolume => "Wind",
            Self::AmbienceVolume => "Mountain ambience",
            Self::UiVolume => "Menu sounds",
            #[cfg(target_os = "macos")]
            Self::SpatialAudio => "Spatial audio",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            Self::RideFeel(knob) => knob.help(),
            Self::Units => "Switch speed, height and distance between metric and imperial units.",
            Self::Hud => "Show speed, weather, switch stance and an uphill warning.",
            #[cfg(not(target_arch = "wasm32"))]
            Self::ShareReports => {
                "Send play stats and new feedback (F) with logs, solo screenshots and runs. Off keeps them here."
            }
            Self::Minimap => "Show nearby runs and your direction on the on-snow HUD.",
            Self::ButtonHints => "Show coaching on snow and boarding controls near lifts.",
            #[cfg(not(target_arch = "wasm32"))]
            Self::CheckUpdates => "Check at launch. You choose when to download and install.",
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
            Self::LocalSkiers => {
                "On public runs, see up to 2, 5 or 8 local skiers. Off hides them all. Hidden skiers can’t hit you."
            }
            Self::PracticePartner => {
                "Ski with one partner instead of a crowd. On public runs, only that local skier is visible."
            }
            Self::SkiLayout => {
                "Classic uses the right stick to shift your weight. Advanced uses it to slide."
            }
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            Self::AdaptiveTriggers => {
                "Feel speed and scraping skis on the left trigger and pole pushes on the right."
            }
            Self::VSync => "Time each frame to a refresh of your screen.",
            Self::FrameRate => "Max follows the refresh rate of this screen.",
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
            #[cfg(not(target_arch = "wasm32"))]
            Self::MusicVolume => "Adjust the soundtrack and Afterglow. Set to zero to mute music.",
            Self::SnowVolume => "Edges, spray, pole pushes and impacts.",
            Self::WindVolume => "Air rushing past as you pick up speed.",
            Self::AmbienceVolume => "Distant sounds around the mountain.",
            Self::UiVolume => "Clicks and confirmations as you move through menus.",
            #[cfg(target_os = "macos")]
            Self::SpatialAudio => {
                "Hear where skiers pass you in AirPods or stereo headphones. Follows the camera."
            }
        }
    }

    fn toggle(self, s: &mut UserSettings) -> Option<&mut bool> {
        Some(match self {
            Self::Minimap => &mut s.ui.minimap,
            Self::ButtonHints => &mut s.ui.button_hints,
            #[cfg(not(target_arch = "wasm32"))]
            Self::CheckUpdates => &mut s.ui.check_updates,
            #[cfg(not(target_arch = "wasm32"))]
            Self::ShareReports => s.reports.share_reports.get_or_insert(false),
            Self::InvertLookY => &mut s.controls.invert_look_y,
            Self::InvertLookX => &mut s.controls.invert_look_x,
            Self::ReducedMotion => &mut s.ui.reduced_motion,
            Self::Fullscreen => &mut s.window.fullscreen,
            Self::VSync => s.window.vsync.get_or_insert(true),
            Self::BuildLabel => &mut s.ui.build_label_menus_only,
            Self::FarShadows => &mut s.picture.graphics.far_shadows,
            Self::Shading => &mut s.picture.graphics.shading,
            Self::Bloom => &mut s.picture.graphics.bloom,
            #[cfg(target_os = "macos")]
            Self::SpatialAudio => &mut s.volumes.spatial,
            _ => return None,
        })
    }

    fn number(self, s: &mut UserSettings) -> Option<&mut f32> {
        Some(match self {
            Self::LookSensitivity => &mut s.controls.look_sensitivity,
            Self::StickDeadzone => &mut s.controls.stick_deadzone,
            Self::Rumble => &mut s.haptics.rumble,
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            Self::AdaptiveTriggers => &mut s.haptics.adaptive_triggers,
            Self::FieldOfView => &mut s.view.fov,
            Self::CameraShake => &mut s.view.camera_shake,
            Self::MotionBlur => &mut s.view.motion_blur,
            Self::LensCurve => &mut s.view.lens_curve,
            Self::LensSnow => &mut s.view.lens_snow,
            Self::Particles => &mut s.picture.graphics.particles,
            Self::Sharpening => &mut s.picture.graphics.sharpening,
            Self::MasterVolume => &mut s.volumes.master,
            #[cfg(not(target_arch = "wasm32"))]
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
            Self::CameraShake | Self::MotionBlur | Self::LensSnow if s.ui.reduced_motion => {
                Unavailable("Off with reduced motion")
            }
            Self::FarShadows | Self::Shading if s.picture.tier == GraphicsTier::Low => {
                Unavailable("Off at low quality")
            }
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            Self::RideFeel(knob) => {
                let (min, max) = knob.range();
                let mut feel = s.feel;
                Range(Slider::percent(
                    f32::from(*feel.value(knob)) / 100.,
                    min,
                    max,
                    0.01,
                ))
            }
            Self::Units => Choice(&["Metric", "Imperial"], index_of(&UNITS, s.ui.units)),
            Self::LocalSkiers => Range(Slider {
                value: index_of(&CROWD, s.local_skiers) as f32,
                min: 0.,
                max: 3.,
                step: 1.,
                format: Scale::Crowd,
            }),
            Self::PracticePartner => Choice(
                &["Off", "Learner", "Cruiser", "Racer"],
                index_of(&PARTNERS, s.local_skiers),
            ),
            Self::SkiLayout => Choice(
                &["Classic", "Advanced"],
                index_of(&LAYOUTS, s.controls.ski_controls),
            ),
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            Self::AdaptiveTriggers => amount(s.haptics.adaptive_triggers),
            Self::Hud => Choice(OFF_ON, index_of(&HUDS, s.ui.hud)),
            Self::Minimap => on(s.ui.minimap),
            Self::ButtonHints => on(s.ui.button_hints),
            #[cfg(not(target_arch = "wasm32"))]
            Self::CheckUpdates => on(s.ui.check_updates),
            #[cfg(not(target_arch = "wasm32"))]
            Self::ShareReports => on(s.reports.sharing()),
            Self::LookSensitivity => {
                Range(Slider::percent(s.controls.look_sensitivity, 0.25, 2., 0.05))
            }
            Self::InvertLookY => on(s.controls.invert_look_y),
            Self::InvertLookX => on(s.controls.invert_look_x),
            Self::StickDeadzone => {
                Range(Slider::percent(s.controls.stick_deadzone, 0.02, 0.40, 0.02))
            }
            Self::Rumble => amount(s.haptics.rumble),
            Self::Camera => Choice(
                const { &CameraPreset::LABELS },
                index_of(&CameraPreset::ALL, s.view.camera),
            ),
            Self::FieldOfView => Range(Slider {
                value: s.view.fov,
                min: 42.,
                max: 95.,
                step: 1.,
                format: Scale::Degrees,
            }),
            Self::CameraShake => amount(s.view.camera_shake),
            Self::MotionBlur => amount(s.view.motion_blur),
            Self::LensSnow => amount(s.view.lens_snow),
            Self::LensCurve => amount(s.view.lens_curve),
            Self::ReducedMotion => on(s.ui.reduced_motion),
            Self::Fullscreen => on(s.window.fullscreen),
            Self::VSync => on(s.window.vsync != Some(false)),
            Self::FrameRate => {
                let (rates, selected) = rates(s, refresh);
                if rates.len() == 1 {
                    Unavailable("Display rate")
                } else {
                    Control::Rates(rates, selected)
                }
            }
            Self::Resolution => Range(Slider::percent(
                s.picture.resolution.share().unwrap_or(1.),
                0.5,
                1.,
                0.01,
            )),
            Self::Graphics => Choice(&["Low", "Medium", "High"], index_of(&TIERS, s.picture.tier)),
            Self::FarShadows => on(s.picture.graphics.far_shadows),
            Self::Shading => on(s.picture.graphics.shading),
            Self::Particles => Range(Slider::percent(
                s.picture.graphics.particles,
                0.25,
                1.,
                0.05,
            )),
            Self::Bloom => on(s.picture.graphics.bloom),
            Self::Sharpening => amount(s.picture.graphics.sharpening),
            Self::UiSize => Choice(
                &["Small", "Normal", "Large"],
                index_of(&UI_SIZES, s.ui.ui_size),
            ),
            Self::BuildLabel => Choice(
                &["Always", "Menus"],
                usize::from(s.ui.build_label_menus_only),
            ),
            Self::ShowFps if cfg!(target_arch = "wasm32") => on(s.ui.show_fps),
            Self::ShowFps => {
                let index = if !s.ui.show_fps {
                    0
                } else if s.ui.fps_only {
                    1
                } else {
                    2
                };
                Choice(&["Off", "FPS", "Detailed"], index)
            }
            Self::MasterVolume => amount(s.volumes.master),
            #[cfg(not(target_arch = "wasm32"))]
            Self::MusicVolume => amount(s.volumes.music),
            Self::SnowVolume => amount(s.volumes.snow),
            Self::WindVolume => amount(s.volumes.wind),
            Self::AmbienceVolume => amount(s.volumes.ambience),
            Self::UiVolume => amount(s.volumes.ui),
            #[cfg(target_os = "macos")]
            Self::SpatialAudio => on(s.volumes.spatial),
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
            (Control::Rates(rates, current), Value::Index(i))
                if i < rates.len() && i != current =>
            {
                value
            }
            (Control::Slider(_), Value::Auto)
                if self == Self::Resolution && s.picture.resolution != Resolution::Automatic =>
            {
                value
            }
            (Control::Slider(slider), Value::Number(v)) if v.is_finite() => {
                let next = slider.snap(v);
                if (next - slider.value).abs() < f32::EPSILON
                    && !(self == Self::Resolution && s.picture.resolution == Resolution::Automatic)
                {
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
            Value::Auto => s.picture.resolution = Resolution::Automatic,
            Value::Number(v) => match self {
                Self::LocalSkiers => s.local_skiers = CROWD[v as usize],
                Self::Resolution => {
                    s.picture.resolution = Resolution::Percent((v * 100.).round() as u8)
                }
                #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
                Self::RideFeel(knob) => *s.feel.value(knob) = (v * 100.).round() as u16,
                _ => *self.number(s).expect("numeric option") = v,
            },
            Value::Index(i) => match self {
                Self::Units => s.ui.units = UNITS[i],
                Self::PracticePartner => s.local_skiers = PARTNERS[i],
                Self::SkiLayout => s.controls.ski_controls = LAYOUTS[i],
                Self::Hud => s.ui.hud = HUDS[i],
                Self::Camera => s.view.camera = CameraPreset::ALL[i],
                Self::FrameRate => s.window.frame_rate = rates(s, refresh).0[i],
                Self::Graphics => s.picture.tier = TIERS[i],
                Self::UiSize => s.ui.ui_size = UI_SIZES[i],
                Self::ShowFps => {
                    s.ui.show_fps = i != 0;
                    s.ui.fps_only = !cfg!(target_arch = "wasm32") && i == 1;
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
            Control::Choice(labels, i) => Value::Index(self.next_index(i, labels.len(), dir)),
            Control::Rates(rates, i) => Value::Index(self.next_index(i, rates.len(), dir)),
            Control::Slider(_)
                if self == Self::Resolution && s.picture.resolution == Resolution::Automatic =>
            {
                if dir > 0 {
                    return false;
                }
                Value::Number(1.)
            }
            Control::Slider(slider)
                if self == Self::Resolution && (dir == 0 || (dir > 0 && slider.value >= 1.)) =>
            {
                Value::Auto
            }
            Control::Slider(slider) => {
                Value::Number(slider.value + slider.step * if dir < 0 { -1. } else { 1. })
            }
        };
        self.set(s, value, refresh)
    }

    fn next_index(self, i: usize, len: usize, dir: i32) -> usize {
        if dir == 0 {
            (i + 1) % len
        } else if self == Self::Camera {
            (i as i32 + dir).rem_euclid(len as i32) as usize
        } else {
            (i as i32 + dir).clamp(0, len as i32 - 1) as usize
        }
    }

    pub fn reset(self, s: &mut UserSettings, defaults: &UserSettings) {
        // Whether to share is the player's answer and has no default.
        #[cfg(not(target_arch = "wasm32"))]
        if self == Self::ShareReports {
            return;
        }
        // Both solo controls describe one saved choice.
        if matches!(self, Self::LocalSkiers | Self::PracticePartner) {
            s.local_skiers = defaults.local_skiers;
            return;
        }
        let value = match self.control(defaults, None) {
            Control::Choice(_, i) => Value::Index(i),
            Control::Rates(..) => {
                s.window.frame_rate = defaults.window.frame_rate;
                return;
            }
            Control::Slider(_)
                if self == Self::Resolution
                    && defaults.picture.resolution == Resolution::Automatic =>
            {
                Value::Auto
            }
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
    fn crowd_and_partner_share_one_saved_setting() {
        let mut settings = UserSettings::default();
        for mode in CROWD.into_iter().chain(PARTNERS) {
            settings.local_skiers = mode;
            let loaded = UserSettings::from_ron_recover(&settings.to_ron().unwrap());
            assert_eq!(loaded.local_skiers, mode);
            let Control::Slider(level) = OptionId::LocalSkiers.control(&loaded, None) else {
                panic!()
            };
            let Control::Choice(_, partner) = OptionId::PracticePartner.control(&loaded, None)
            else {
                panic!()
            };
            assert_eq!(
                if partner == 0 {
                    CROWD[level.value as usize]
                } else {
                    PARTNERS[partner]
                },
                mode
            );
        }
        // When practising, the crowd is already Off. Leave practice by
        // turning the partner off, or by choosing a crowd.
        assert_eq!(settings.local_skiers, LocalSkiers::Racer);
        assert!(!OptionId::LocalSkiers.set(&mut settings, Value::Number(0.), None));
        assert_eq!(settings.local_skiers, LocalSkiers::Racer);
        assert!(OptionId::PracticePartner.set(&mut settings, Value::Index(0), None));
        assert_eq!(settings.local_skiers, LocalSkiers::Off);
        assert!(OptionId::LocalSkiers.adjust(&mut settings, 1, None));
        for (i, label) in ["Off", "Quiet", "Mixed", "Busy"].into_iter().enumerate() {
            let id = OptionId::LocalSkiers;
            let Control::Slider(s) = id.control(&settings, None) else {
                panic!()
            };
            id.set(
                &mut settings,
                Value::Number(s.at_fraction(i as f32 / 3.)),
                None,
            );
            assert_eq!(settings.local_skiers, CROWD[i]);
            let Control::Slider(v) = id.control(&settings, None) else {
                panic!()
            };
            assert_eq!(v.text(), label);
        }
        assert!(OptionId::PracticePartner.adjust(&mut settings, 1, None));
        assert_eq!(settings.local_skiers, LocalSkiers::Learner);
        assert!(OptionId::LocalSkiers.adjust(&mut settings, 1, None));
        assert_eq!(settings.local_skiers, LocalSkiers::Quiet);
    }

    #[test]
    fn ski_layouts_round_trip_and_removed_ones_load_as_advanced() {
        assert_eq!(
            UserSettings::default().controls.ski_controls,
            SkiControls::Classic
        );
        for ski_controls in LAYOUTS {
            let saved = UserSettings {
                controls: crate::controls::Prefs {
                    ski_controls,
                    ..Default::default()
                },
                ..Default::default()
            }
            .to_ron()
            .unwrap();
            assert_eq!(
                UserSettings::from_ron_recover(&saved).controls.ski_controls,
                ski_controls
            );
        }
        let mut current = UserSettings::default();
        let layout = OptionId::SkiLayout;
        assert!(layout.set(&mut current, Value::Index(1), None));
        assert_eq!(current.controls.ski_controls, SkiControls::Advanced);
        layout.reset(&mut current, &UserSettings::default());
        assert_eq!(current.controls.ski_controls, SkiControls::Classic);
        // A file the game wrote, with other choices away from their defaults.
        let mut mine = UserSettings {
            controls: crate::controls::Prefs {
                invert_look_x: true,
                invert_look_y: true,
                look_sensitivity: 1.5,
                stick_deadzone: 0.2,
                ski_controls: SkiControls::Advanced,
            },
            ..Default::default()
        };
        mine.view.fov = 72.;
        mine.haptics.rumble = 0.42;
        mine.haptics.adaptive_triggers = 0.3;
        let saved = mine.to_ron().unwrap();
        let mine = UserSettings::from_ron_recover(&saved);
        assert_eq!((mine.view.fov, mine.haptics.rumble), (72., 0.42));
        // Ignore unknown tuning fields without resetting the selected layout.
        for mode in ["Classic", "Advanced"] {
            let saved = saved.replace("Advanced", mode);
            let with_kick = saved.replacen("ski_controls:", "kick: 125, ski_controls:", 1);
            assert_ne!(with_kick, saved);
            assert_eq!(
                UserSettings::from_ron_recover(&with_kick),
                UserSettings::from_ron_recover(&saved)
            );
        }
        for name in ["Carve", "TwoFeet", "TwinEdges", "TriggerTurns"] {
            let old = saved.replace("Advanced", name);
            assert_eq!(old.matches(name).count(), 1);
            assert_eq!(UserSettings::from_ron_recover(&old), mine, "{name}");
        }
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
        assert!(!s.ui.build_label_menus_only);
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
            assert_eq!(s.ui.show_fps, i != 0);
            assert!(s.ui.build_label_menus_only);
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
                let changed = s.clone();
                id.reset(&mut s, &default);
                if id == OptionId::ShareReports {
                    assert_eq!(s, changed, "an answer was taken back");
                    continue;
                }
                assert_eq!(s, default, "{id:?} did not reset");
            }
        }
    }

    #[test]
    fn frame_options_follow_whole_refreshes_and_never_offer_duplicate_limits() {
        let mut s = UserSettings::default();
        for sync in [true, false] {
            s.window.vsync = Some(sync);
            for hz in [
                24., 30., 50., 59.94, 60., 75., 119.98, 144., 165., 240., 360., 540.,
            ] {
                let refresh = 1. / hz;
                let (values, selected) = rates(&s, Some(refresh));
                assert_eq!(values[selected], FrameRate::Display);
                let mut prev = 0.;
                for (i, limit) in values.iter().copied().enumerate() {
                    let actual = crate::pace::Goal {
                        refresh,
                        sync,
                        limit,
                    }
                    .period()
                    .recip();
                    assert!(
                        actual <= hz + 0.001 && actual.round() > prev,
                        "{hz} {sync} {values:?}"
                    );
                    if let FrameRate::Fps(n) = limit {
                        assert_eq!(actual.round(), f64::from(n));
                    }
                    prev = actual.round();
                    let mut copy = s.clone();
                    OptionId::FrameRate.set(&mut copy, Value::Index(i), Some(refresh));
                    assert_eq!(copy.window.frame_rate, limit);
                }
                if hz == 240. {
                    assert!(values.contains(&FrameRate::Fps(120)));
                }
            }
        }
        s.window.frame_rate = FrameRate::Fps(144);
        let (values, i) = rates(&s, Some(1. / 60.));
        assert_eq!(values[i], FrameRate::Display);
        assert_eq!(s.window.frame_rate, FrameRate::Fps(144));
    }

    #[test]
    fn scale_slider_keeps_old_percentages_and_auto_next_to_native() {
        let id = OptionId::Resolution;
        let mut s = UserSettings::default();
        for next in [Resolution::Percent(100), Resolution::Automatic] {
            assert!(id.adjust(&mut s, 0, None));
            assert_eq!(s.picture.resolution, next);
        }
        for (old, n) in [
            ("Full", 100),
            ("Percent85", 85),
            ("Percent75", 75),
            ("Percent67", 67),
            ("Percent50", 50),
        ] {
            s = UserSettings::from_ron_recover(&format!("(frame_rate: Sixty, resolution: {old})"));
            assert_eq!(s.window.frame_rate, FrameRate::Fps(60));
            assert_eq!(s.picture.resolution, Resolution::Percent(n));
        }
        s.window.frame_rate = FrameRate::Fps(120);
        for n in 50..=100 {
            id.set(&mut s, Value::Number(f32::from(n) / 100.), None);
            assert_eq!(s.picture.resolution, Resolution::Percent(n));
            assert_eq!(UserSettings::from_ron_recover(&s.to_ron().unwrap()), s);
        }
        assert!(id.adjust(&mut s, 1, None));
        assert_eq!(s.picture.resolution, Resolution::Automatic);
    }

    #[test]
    fn reduced_motion_protects_the_players_normal_strengths() {
        let mut settings = UserSettings {
            ui: crate::ui::Prefs {
                reduced_motion: true,
                ..Default::default()
            },
            ..UserSettings::default()
        };
        let original = settings.clone();
        for id in [OptionId::CameraShake, OptionId::MotionBlur] {
            id.adjust(&mut settings, -1, None);
            assert_eq!(settings.view.camera_shake, original.view.camera_shake);
            assert_eq!(settings.view.motion_blur, original.view.motion_blur);
        }
    }

    #[test]
    fn invalid_selections_cannot_change_a_toggle_or_bypass_vsync() {
        let mut settings = UserSettings::default();
        OptionId::ButtonHints.set(&mut settings, Value::Index(12), None);
        assert!(settings.ui.button_hints);
        OptionId::FrameRate.set(&mut settings, Value::Index(100), None);
        assert_eq!(settings.window.frame_rate, FrameRate::Display);
    }
}
