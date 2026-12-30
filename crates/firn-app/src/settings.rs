//! Render configuration (`Settings`), hot-reload helper, and persistent user
//! preferences (`UserSettings`) behind the [`Storage`] trait (SPEC 5.1, 14).

mod pins;

use firn_sim::{
    sim::Spawn,
    ski::SkiPreset,
    weather::{CustomWeather, PRESETS},
};
use firn_world::{HOME, Mountain};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, sync::Arc};

/// Default user settings baked from `data/settings.ron`.
pub const DEFAULT_SETTINGS_RON: &str = include_str!("../../../data/settings.ron");
/// Storage key used for user settings across native and browser backends.
pub const SETTINGS_KEY: &str = "settings.ron";

/// Pins and recordings need to distinguish two terrains with the same
/// public place ID and seed. Menus and multiplayer still use HOME.
pub(crate) const EXPANDED_ALDERHORN: &str = "alderhorn-5376";

pub(crate) fn saved_place(place: &str) -> &str {
    if place == HOME {
        EXPANDED_ALDERHORN
    } else {
        place
    }
}

/// Independent render layers for matched captures and live art tuning.
/// These never change the snow that the skis ride on.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SnowLayers {
    pub settle: bool,
    pub fill: bool,
    pub transmission: bool,
    pub powder: bool,
    pub crystals: bool,
}

impl Default for SnowLayers {
    fn default() -> Self {
        Self {
            settle: true,
            fill: true,
            transmission: true,
            powder: true,
            crystals: true,
        }
    }
}

/// Rendering parameters loaded from `data/render.ron`. Kept intact for the
/// renderer and capture pipelines.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Settings {
    /// Derived from the selected time, including in an offscreen capture.
    #[serde(skip)]
    pub night: bool,
    pub sun: [f32; 3],
    pub direct: [f32; 3],
    pub ambient: [f32; 3],
    pub sparkle: f32,
    pub fog: f32,
    pub threshold: f32,
    pub bloom: f32,
    pub streak: f32,
    pub radius: f32,
    pub exposure: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    /// The weather of the frame drawn last, 0 to 1. The renderer asks the run for it.
    #[serde(skip)]
    pub snowfall: f32,
    #[serde(skip)]
    pub storm: f32,
    /// Density of ground drift on loose, exposed snow.
    pub spindrift: f32,
    pub plume: f32,
    #[serde(default)]
    pub snow_layers: SnowLayers,
    pub medium: bool,
    /// Lighter still than `medium`, which it includes.
    #[serde(default)]
    pub low: bool,
    /// Applied only to the copy used to draw a frame. Keep the adaptive
    /// budget and the hot-reloaded art settings independent of these limits.
    #[serde(skip)]
    pub graphics: GraphicsOptions,
    /// Share of the shade in hollows and of the light shafts that is shown. At 0 they
    /// are not worked out at all.
    #[serde(skip, default = "whole")]
    pub effects: f32,
    pub particles: f32,
    pub dynamic: bool,
    pub scale: f32,
    pub ao: f32,
    pub contact: f32,
    pub shafts: f32,
    pub flare: f32,
    /// Share of the blur of the camera's own shutter that is shown.
    pub motion_blur: f32,
    /// How much bumps and tracks are raised out of the snow around them.
    pub clarity: f32,
    pub sharpen: f32,
    pub grain: f32,
    /// Share of the snow on the lens that is shown.
    pub glass: f32,
    /// Share of the blue taken out of snow in shade.
    pub shade: f32,
    /// How far the colour of the light is balanced to white.
    pub white: f32,
    /// The light meter: share of a change it evens out, the brightness it aims
    /// at and the most it does (both in stops), and how fast, per second.
    pub meter: f32,
    pub grey: f32,
    pub meter_range: f32,
    pub meter_speed: f32,
}

fn whole() -> f32 {
    1.0
}

/// What the hour of the day gives a picture, see [`TimeOfDay::apply`].
#[derive(Clone, Copy)]
pub struct Hour {
    pub night: bool,
    pub sun: [f32; 3],
    pub direct: [f32; 3],
    pub ambient: [f32; 3],
    pub exposure: f32,
}

impl Settings {
    /// Physical pixels of the 3D target. The interface always uses `full`.
    pub fn picture_size(&self, full: [u32; 2]) -> [u32; 2] {
        let scale = self.scale.clamp(0.4, 1.);
        full.map(|n| ((n as f32 * scale) as u32).max(1))
    }

    pub fn far_shadows(&self) -> bool {
        !self.low && self.graphics.far_shadows
    }

    pub fn picture(mut self) -> Self {
        if !self.graphics.shading {
            self.effects = 0.;
        }
        if !self.graphics.bloom {
            self.bloom = 0.;
            self.streak = 0.;
            self.flare = 0.;
        }
        self.sharpen *= self.graphics.sharpening;
        self.particles = self.particles.min(self.graphics.particles);
        self
    }

    pub fn hour(&self) -> Hour {
        Hour {
            night: self.night,
            sun: self.sun,
            direct: self.direct,
            ambient: self.ambient,
            exposure: self.exposure,
        }
    }

    /// The same picture at another hour.
    pub fn at(self, hour: Hour) -> Self {
        let Hour {
            night,
            sun,
            direct,
            ambient,
            exposure,
        } = hour;
        Self {
            night,
            sun,
            direct,
            ambient,
            exposure,
            ..self
        }
    }

    /// Whether there are shade in hollows and shafts of light.
    pub fn shaded(&self) -> bool {
        !self.low && self.effects > 0.
    }
}
impl Default for Settings {
    fn default() -> Self {
        let mut cfg: Self = ron::from_str(include_str!("../../../data/render.ron")).unwrap();
        if cfg!(target_arch = "wasm32") {
            cfg.medium = true;
        }
        cfg
    }
}

/// Checks `data/<path>` for edits once a second on native builds.
#[derive(Default)]
pub struct Reload {
    #[cfg(not(target_arch = "wasm32"))]
    stamp: Option<std::time::SystemTime>,
}

/// Whether this game still lies where cargo built it. A copy someone plays keeps the
/// data it was built with, whatever is tried out in the sources meanwhile.
#[cfg(not(target_arch = "wasm32"))]
fn at_the_workbench() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HERE.get_or_init(|| {
        std::env::current_exe().is_ok_and(|exe| exe.components().any(|c| c.as_os_str() == "target"))
    })
}

impl Reload {
    pub fn update<T: DeserializeOwned>(&mut self, _path: &str, _value: &mut T) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Only a packaged game for Windows or Linux knows its commit.
            if option_env!("FIRN_COMMIT").is_some() || !at_the_workbench() {
                return;
            }
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../data")
                .join(_path);
            let Ok(time) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                return;
            };
            if self.stamp == Some(time) {
                return;
            }
            self.stamp = Some(time);
            if let Ok(data) = std::fs::read_to_string(path) {
                match ron::from_str(&data) {
                    Ok(v) => *_value = v,
                    Err(e) => eprintln!("{_path}: {e}"),
                }
            }
        }
    }
}

/// How much work goes into a picture of the same size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphicsTier {
    #[default]
    High,
    Medium,
    Low,
}

impl GraphicsTier {
    pub fn apply(self, c: &mut Settings) {
        c.low = self == Self::Low;
        c.medium = self != Self::High;
    }
}

/// Gamepad layout while skiing. Menus, the map, replay and the keyboard keep
/// their bindings in every layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkiControls {
    #[default]
    Classic,
    TriggerTurns,
    // Keep both sticks and the familiar brake and go triggers on older saves.
    #[serde(alias = "TwinEdges")]
    TwoFeet,
    Carve,
}

/// Offline free skiing. Every skier on the slope leaves physical tracks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalSkiers {
    #[default]
    Off,
    Learner,
    Cruiser,
    Racer,
    Mixed,
}

/// Personal limits within a quality tier. Defaults leave the original
/// picture and the automatic frame budget alone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsOptions {
    pub far_shadows: bool,
    pub shading: bool,
    pub particles: f32,
    pub bloom: bool,
    pub sharpening: f32,
}

impl Default for GraphicsOptions {
    fn default() -> Self {
        Self {
            far_shadows: true,
            shading: true,
            particles: 1.,
            bloom: true,
            sharpening: 1.,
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
}

/// Size of menus and HUD relative to the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiSize {
    Small,
    #[default]
    Normal,
    Large,
}

/// The most frames a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRate {
    /// One for every refresh of the screen, 120 a second on a MacBook Pro.
    #[default]
    Display,
    /// 60, to spare the battery and keep the fans quiet.
    Sixty,
    /// As many as the machine can. Only without VSync, which waits for the screen.
    Unlimited,
}

/// Size of the picture before it is enlarged to the window. Menus are always sharp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    /// As large as the frame rate allows, see `pace.rs`.
    #[default]
    Automatic,
    Full,
    Percent85,
    Percent75,
    Percent67,
    Percent50,
}

impl Resolution {
    /// The share of the width and height, if the player chose one.
    pub fn share(self) -> Option<f32> {
        match self {
            Self::Automatic => None,
            Self::Full => Some(1.0),
            Self::Percent85 => Some(0.85),
            Self::Percent75 => Some(0.75),
            Self::Percent67 => Some(0.67),
            Self::Percent50 => Some(0.5),
        }
    }

    pub fn apply(self, c: &mut Settings) {
        c.dynamic = self.share().is_none();
        c.scale = self.share().unwrap_or(c.scale);
    }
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

/// Preferred skiing camera mode persisted in user settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraPreset {
    #[default]
    Action,
    Chase,
    /// On the helmet. Keeps the name it was first saved under.
    First,
    Chest,
    Ski,
    Drone,
}

impl CameraPreset {
    /// Settings and replay preserve every mount, including older preferences.
    pub const ALL: [Self; 6] = [
        Self::Action,
        Self::Chase,
        Self::First,
        Self::Chest,
        Self::Ski,
        Self::Drone,
    ];

    /// The camera button always gets back to the player's starting view.
    pub fn on_snow(self) -> &'static [Self] {
        use CameraPreset::*;
        match self {
            Chase => &[Action, Chase, First, Ski, Drone],
            Chest => &[Action, First, Chest, Ski, Drone],
            _ => &[Action, First, Ski, Drone],
        }
    }

    /// [`Self::label`] of [`Self::ALL`].
    pub const LABELS: [&'static str; 6] = {
        let mut labels = [""; 6];
        let mut i = 0;
        while i < labels.len() {
            labels[i] = Self::ALL[i].label();
            i += 1;
        }
        labels
    };

    pub const fn label(self) -> &'static str {
        match self {
            Self::Action => "Action cam",
            Self::Chase => "Chase",
            Self::First => "Helmet",
            Self::Chest => "Chest",
            Self::Ski => "Ski height",
            Self::Drone => "Drone",
        }
    }
}

/// Sun angle presets selectable in the mountain overview. Defaults to Low Sun
/// per the player's preference for a low camera with low sun.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeOfDay {
    Dawn,
    Morning,
    Midday,
    #[default]
    LowSun,
    Alpenglow,
    Night,
}

impl TimeOfDay {
    pub const ALL: [Self; 6] = [
        Self::Dawn,
        Self::Morning,
        Self::Midday,
        Self::LowSun,
        Self::Alpenglow,
        Self::Night,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dawn => "Dawn",
            Self::Morning => "Morning",
            Self::Midday => "Midday",
            Self::LowSun => "Low Sun",
            Self::Alpenglow => "Alpenglow",
            Self::Night => "Night",
        }
    }

    pub fn hour_label(self) -> &'static str {
        match self {
            Self::Dawn => "07:45",
            Self::Morning => "10:15",
            Self::Midday => "13:00",
            Self::LowSun => "16:15",
            Self::Alpenglow => "17:10",
            Self::Night => "21:30",
        }
    }

    pub fn apply(self, cfg: &mut Settings) {
        cfg.night = self == Self::Night;
        (cfg.sun, cfg.direct, cfg.ambient, cfg.exposure) = self.lighting();
    }

    /// Returns `(sun_direction, direct_rgb, ambient_rgb, exposure)` tuned for the
    /// art direction while preserving readable snow contrast.
    pub fn lighting(self) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
        match self {
            Self::Dawn => (
                [0.86, 0.19, 0.47],
                [1.12, 0.84, 0.62],
                [0.104, 0.173, 0.384],
                1.26,
            ),
            Self::Morning => (
                [0.64, 0.46, 0.61],
                [1.06, 0.99, 0.86],
                [0.101, 0.186, 0.378],
                1.24,
            ),
            Self::Midday => (
                [-0.18, 0.68, 0.71],
                [1.05, 1.03, 0.96],
                [0.111, 0.20, 0.39],
                1.20,
            ),
            // Matches the calibrated low-sun default in data/render.ron.
            Self::LowSun => (
                [-0.88, 0.22, 0.32],
                [1.09, 0.93, 0.67],
                [0.093, 0.173, 0.372],
                1.29,
            ),
            Self::Alpenglow => (
                [-0.92, 0.14, 0.36],
                [1.18, 0.72, 0.48],
                [0.101, 0.148, 0.36],
                1.32,
            ),
            Self::Night => (
                [-0.29, 0.37, 0.88],
                [0.066, 0.105, 0.175],
                [0.017, 0.035, 0.078],
                1.05,
            ),
        }
    }
}

/// Group volume multipliers (`0.0..=1.0`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Volumes {
    pub master: f32,
    pub music: f32,
    pub snow: f32,
    pub wind: f32,
    pub ambience: f32,
    pub ui: f32,
}

impl Default for Volumes {
    fn default() -> Self {
        Self {
            master: 0.90,
            music: 1.00,
            snow: 1.00,
            wind: 0.90,
            ambience: 0.85,
            ui: 0.80,
        }
    }
}

impl Volumes {
    pub fn sanitized(self) -> Self {
        let clamp = |v: f32, d: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { d };
        let def = Self::default();
        Self {
            master: clamp(self.master, def.master),
            music: clamp(self.music, def.music),
            snow: clamp(self.snow, def.snow),
            wind: clamp(self.wind, def.wind),
            ambience: clamp(self.ambience, def.ambience),
            ui: clamp(self.ui, def.ui),
        }
    }

    /// Both music players run outside the mountain sound mixer.
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    pub(crate) fn music_gain(self) -> f32 {
        if self.master.is_finite() && self.music.is_finite() {
            self.master.clamp(0., 1.) * self.music.clamp(0., 1.)
        } else {
            0.
        }
    }

    pub fn to_mix(self, paused: bool) -> crate::audio::MixVolumes {
        let s = self.sanitized();
        crate::audio::MixVolumes {
            master: s.master,
            snow: s.snow,
            wind: s.wind,
            ambience: s.ambience,
            ui: s.ui,
            paused,
        }
    }
}

/// Persistent per-user game settings (SPEC 14).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub schema_version: u32,
    pub camera: CameraPreset,
    pub fov: f32,
    pub tier: GraphicsTier,
    pub graphics: GraphicsOptions,
    pub volumes: Volumes,
    pub rumble: f32,
    /// Scales resistance and vibration at the triggers alone.
    pub adaptive_triggers: f32,
    pub hud: HudMode,
    pub reduced_motion: bool,
    pub invert_look_x: bool,
    pub invert_look_y: bool,
    pub look_sensitivity: f32,
    /// Stick travel ignored around the centre, as a fraction of full travel.
    pub stick_deadzone: f32,
    pub ski_controls: SkiControls,
    pub local_skiers: LocalSkiers,
    pub units: Units,
    pub button_hints: bool,
    /// Flips and whole spins landed so far, up to [`TRICKS_LEARNT`]. Until then the game
    /// says in words to let go.
    #[serde(default)]
    pub flips_landed: u8,
    #[serde(default)]
    pub spins_landed: u8,
    /// 0 to 1.
    pub motion_blur: f32,
    pub camera_shake: f32,
    /// How much a wide lens bends the picture near its edge, 0 to 1.
    pub lens_curve: f32,
    pub lens_snow: f32,
    pub ui_size: UiSize,
    pub show_fps: bool,
    /// Older native saves with show_fps enabled showed the full overlay.
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    pub fps_only: bool,
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    pub build_label_menus_only: bool,
    /// Native window options. The browser owns them.
    pub fullscreen: bool,
    /// Whether pictures wait for the screen. Not said in files from before the option:
    /// there Unlimited meant without, and the others with.
    #[serde(default)]
    pub vsync: Option<bool>,
    pub frame_rate: FrameRate,
    pub resolution: Resolution,
    /// The mountain or park chosen last, or [`TEST_HILL`].
    #[serde(default)]
    pub place: String,
    /// The drop chosen last there.
    pub drop_index: usize,
    /// Those chosen last in the other places.
    pub drops: BTreeMap<String, usize>,
    pub ski: SkiPreset,
    pub progress: crate::progression::Progress,
    /// `0..presets().len()` for weather presets, `presets().len()` for Custom.
    pub weather_index: usize,
    pub custom_weather: CustomWeather,
    pub time_of_day: TimeOfDay,
    /// A pin per run. Older saves used the place alone as the key.
    pub pins: BTreeMap<String, Spawn>,
    /// The best run down every race course.
    pub bests: crate::game::race::Bests,
    /// Body, clothes and gear of the skier.
    pub look: crate::character::Look,
    /// Complete looks saved when the skier rolls a new outfit.
    pub outfits: crate::game::wardrobe::Outfits,
}

/// Who has landed this many flips or spins knows what to do with the stick.
pub const TRICKS_LEARNT: u8 = 3;

/// Stands for the Test Hill where others have the id of a mountain.
pub const TEST_HILL: &str = "test-hill";

impl Default for UserSettings {
    fn default() -> Self {
        let mut s = Self {
            schema_version: 1,
            camera: CameraPreset::Action,
            fov: 57.0,
            tier: GraphicsTier::High,
            graphics: GraphicsOptions::default(),
            volumes: Volumes::default(),
            rumble: 0.85,
            adaptive_triggers: 1.0,
            hud: HudMode::Minimal,
            reduced_motion: false,
            invert_look_x: false,
            invert_look_y: false,
            look_sensitivity: 1.0,
            stick_deadzone: 0.10,
            ski_controls: SkiControls::Classic,
            // Browsers run every skier on the main thread.
            local_skiers: if cfg!(target_arch = "wasm32") {
                LocalSkiers::Off
            } else {
                LocalSkiers::Mixed
            },
            units: Units::default(),
            button_hints: true,
            flips_landed: 0,
            spins_landed: 0,
            motion_blur: 1.0,
            camera_shake: 1.0,
            lens_curve: 1.0,
            lens_snow: 1.0,
            ui_size: UiSize::Normal,
            show_fps: false,
            fps_only: false,
            build_label_menus_only: false,
            fullscreen: false,
            vsync: None,
            frame_rate: FrameRate::Display,
            resolution: Resolution::Automatic,
            place: HOME.into(),
            drop_index: 0,
            drops: BTreeMap::new(),
            ski: SkiPreset::AllMountain,
            progress: Default::default(),
            weather_index: 0,
            custom_weather: CustomWeather::default(),
            time_of_day: TimeOfDay::LowSun,
            pins: BTreeMap::new(),
            bests: BTreeMap::new(),
            look: Default::default(),
            outfits: Default::default(),
        };
        if cfg!(target_arch = "wasm32") {
            s.tier = GraphicsTier::Medium;
        }
        s.sanitized()
    }
}

impl UserSettings {
    /// Share of the camera's motion blur to show.
    pub fn blur(&self) -> f64 {
        if self.reduced_motion {
            0.0
        } else {
            f64::from(self.motion_blur)
        }
    }

    /// The mountain or park to ski, or none for the Test Hill.
    pub fn mountain(&self) -> Option<&'static Arc<Mountain>> {
        firn_world::mountain(&self.place)
    }

    /// Goes to another place, at the drop chosen last there.
    pub fn choose_place(&mut self, id: &str) {
        let left = std::mem::replace(&mut self.place, id.into());
        self.drops.insert(left, self.drop_index);
        self.drop_index = self.drops.remove(id).unwrap_or(0);
        self.settle_place();
    }

    /// Makes sure there is such a place and such a drop.
    fn settle_place(&mut self) {
        if self.place.is_empty() {
            self.place = HOME.into();
        }
        if !self.progress.place(&self.place) {
            self.place = HOME.into();
            self.drop_index = 0;
        }
        if self.place != TEST_HILL && self.mountain().is_none() {
            log::warn!("there is no place {:?}", self.place);
            self.place = HOME.into();
            self.drop_index = 0;
        }
        let drops = self.mountain().map_or(1, |m| m.drops.len());
        self.drop_index = self.drop_index.min(drops - 1);
    }

    /// Clamps every numeric and indexed field into valid ranges.
    pub fn sanitized(mut self) -> Self {
        self.schema_version = self.schema_version.max(1);
        let finite = |v: f32, default: f32, min: f32, max: f32| {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            }
        };
        self.fov = finite(self.fov, 57.0, 42.0, 95.0);
        self.rumble = finite(self.rumble, 0.85, 0.0, 1.0);
        self.adaptive_triggers = finite(self.adaptive_triggers, 1.0, 0.0, 1.0);
        for share in [
            &mut self.motion_blur,
            &mut self.camera_shake,
            &mut self.lens_curve,
            &mut self.lens_snow,
            &mut self.graphics.sharpening,
        ] {
            *share = finite(*share, 1.0, 0.0, 1.0);
        }
        self.graphics.particles = finite(self.graphics.particles, 1., 0.25, 1.);
        self.look_sensitivity = finite(self.look_sensitivity, 1.0, 0.25, 2.0);
        self.stick_deadzone = finite(self.stick_deadzone, 0.10, 0.02, 0.40);
        self.volumes = self.volumes.sanitized();
        (self.vsync).get_or_insert(self.frame_rate != FrameRate::Unlimited);
        self.settle_place();
        self.weather_index = self.weather_index.min(PRESETS);
        let range = |v: f64, default: f64, min: f64, max: f64| {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            }
        };
        let w = &mut self.custom_weather;
        let d = CustomWeather::default();
        w.storm_snowfall_mm = range(w.storm_snowfall_mm, d.storm_snowfall_mm, 0.0, 120.0);
        w.storm_temp_c = range(w.storm_temp_c, d.storm_temp_c, -20.0, 2.0);
        w.wind_ms = range(w.wind_ms, d.wind_ms, 0.0, 25.0);
        w.days_since_storm = range(w.days_since_storm, d.days_since_storm, 0.0, 7.0);
        w.sun = range(w.sun, d.sun, 0.0, 1.0);
        w.rain_mm = range(w.rain_mm, d.rain_mm, 0.0, 40.0);
        if !self.progress.ski(self.ski) {
            self.ski = SkiPreset::default();
        }
        self.look = self.progress.fit(self.look.sanitized(), Default::default());
        self
    }

    /// Parses RON settings with partial recovery: if one field is corrupt or from
    /// an older schema, every other valid field is kept and only the bad field
    /// falls back to its default.
    pub fn from_ron_recover(src: &str) -> Self {
        if let Ok(parsed) = ron::from_str::<Self>(src) {
            return parsed.sanitized();
        }
        let Some(entries) = split_ron_struct_fields(src) else {
            return Self::default();
        };
        // Retain the last decodable occurrence of each key. Duplicate keys
        // would otherwise invalidate even the rebuilt, partially recovered RON.
        let mut kept = std::collections::BTreeMap::new();
        for (key, raw_val) in entries {
            // CustomWeather is a sim contract with required fields. Recover
            // individual sliders here so older partial files remain useful.
            if key == "custom_weather"
                && let Some(fields) = split_ron_struct_fields(raw_val)
            {
                let mut weather = CustomWeather::default();
                for (field, raw) in fields {
                    match field {
                        "seed" => weather.seed = ron::from_str(raw).unwrap_or(weather.seed),
                        "storm_snowfall_mm" => {
                            weather.storm_snowfall_mm =
                                ron::from_str(raw).unwrap_or(weather.storm_snowfall_mm)
                        }
                        "storm_temp_c" => {
                            weather.storm_temp_c =
                                ron::from_str(raw).unwrap_or(weather.storm_temp_c)
                        }
                        "wind_ms" => {
                            weather.wind_ms = ron::from_str(raw).unwrap_or(weather.wind_ms)
                        }
                        "days_since_storm" => {
                            weather.days_since_storm =
                                ron::from_str(raw).unwrap_or(weather.days_since_storm)
                        }
                        "sun" => weather.sun = ron::from_str(raw).unwrap_or(weather.sun),
                        "rain_mm" => {
                            weather.rain_mm = ron::from_str(raw).unwrap_or(weather.rain_mm)
                        }
                        _ => {}
                    }
                }
                if let Ok(value) = ron::to_string(&weather) {
                    kept.insert(key, format!("{key}: {value}"));
                }
                continue;
            }
            let trial = format!("({key}: {raw_val})");
            if ron::from_str::<Self>(&trial).is_ok() {
                kept.insert(key, format!("{key}: {raw_val}"));
            } else if let Some(sub_entries) = split_ron_struct_fields(raw_val) {
                let mut sub_kept = std::collections::BTreeMap::new();
                for (sk, sv) in sub_entries {
                    let sub_trial = format!("({key}: ({sk}: {sv}))");
                    if ron::from_str::<Self>(&sub_trial).is_ok() {
                        sub_kept.insert(sk, format!("{sk}: {sv}"));
                    }
                }
                if !sub_kept.is_empty() {
                    kept.insert(
                        key,
                        format!(
                            "{key}: ({})",
                            sub_kept.into_values().collect::<Vec<_>>().join(", ")
                        ),
                    );
                }
            }
        }
        // The codes of outfits stand in quotes, and each has a check of its own. So they are
        // found whatever has become of the list around them.
        let codes: Vec<_> = (src.split('"'))
            .filter(|text| crate::character::Look::from_code(text).is_ok())
            .collect();
        if !codes.is_empty() {
            kept.insert("outfits", format!("outfits: {codes:?}"));
        }
        if kept.is_empty() {
            return Self::default();
        }
        let rebuilt = format!("({})", kept.into_values().collect::<Vec<_>>().join(", "));
        ron::from_str::<Self>(&rebuilt)
            .unwrap_or_default()
            .sanitized()
    }

    pub fn to_ron(&self) -> Result<String, String> {
        let pretty = ron::ser::PrettyConfig::new()
            .depth_limit(4)
            .separate_tuple_members(true);
        ron::ser::to_string_pretty(self, pretty).map_err(|e| e.to_string())
    }

    pub fn load(storage: &dyn Storage) -> Self {
        match storage.load(SETTINGS_KEY) {
            Some(text) => Self::from_ron_recover(&text),
            None => {
                let mut s = Self::from_ron_recover(DEFAULT_SETTINGS_RON);
                // The shared file names the native tier. Browsers start on Medium.
                s.tier = Self::default().tier;
                s
            }
        }
    }

    pub fn save(&self, storage: &dyn Storage) -> Result<(), String> {
        if self.schema_version > 1 {
            return Err(format!(
                "Settings version {} is newer than this build",
                self.schema_version
            ));
        }
        let data = self.to_ron()?;
        storage.save(SETTINGS_KEY, &data)
    }
}

/// Splits a RON struct literal `(a: 1, b: (c: 2))` into top-level `(key, value)`
/// slices while respecting nested delimiters, strings, and comments.
fn split_ron_struct_fields(src: &str) -> Option<Vec<(&str, &str)>> {
    let trimmed = src.trim();
    let start = trimmed.find('(')?;
    // An interrupted write may end between fields or midway through a value.
    let end = trimmed
        .rfind(')')
        .filter(|&i| trimmed[i + 1..].trim().is_empty())
        .unwrap_or(trimmed.len());
    if end <= start {
        return None;
    }
    let inner = &trimmed[start + 1..end];
    let bytes = inner.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(&inner[seg_start..i]);
                seg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if seg_start < inner.len() {
        parts.push(&inner[seg_start..]);
    }
    let mut out = Vec::new();
    for part in parts {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((k, v)) = p.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                out.push((k, v));
            }
        }
    }
    Some(out)
}

/// Platform persistence abstraction (SPEC section 5.1).
pub trait Storage {
    fn load(&self, key: &str) -> Option<String>;
    fn save(&self, key: &str, data: &str) -> Result<(), String>;
}

/// Native filesystem storage under the OS user config directory.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct FileStorage {
    dir: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl FileStorage {
    /// Resolves the platform's standard per-user Firn config directory without
    /// requiring extra dependencies.
    pub fn platform_default() -> Self {
        let base = if cfg!(target_os = "macos") {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|h| h.join("Library").join("Application Support").join("Firn"))
        } else if cfg!(target_os = "windows") {
            std::env::var_os("APPDATA")
                .map(std::path::PathBuf::from)
                .map(|p| p.join("Firn"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|dir| !dir.is_empty())
                .map(std::path::PathBuf::from)
                .map(|p| p.join("firn"))
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(std::path::PathBuf::from)
                        .map(|h| h.join(".config").join("firn"))
                })
        };
        Self {
            dir: base.unwrap_or_else(|| std::path::PathBuf::from(".firn")),
        }
    }

    /// Root folder (`~/Library/Application Support/Firn` on macOS).
    pub fn root(&self) -> &std::path::Path {
        &self.dir
    }

    /// Where runs are written down.
    pub fn runs(&self) -> std::path::PathBuf {
        self.dir.join("runs")
    }

    fn path_for(&self, key: &str) -> std::path::PathBuf {
        let clean = key.replace(['/', '\\'], "_");
        self.dir.join(clean)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage for FileStorage {
    fn load(&self, key: &str) -> Option<String> {
        std::fs::read_to_string(self.path_for(key)).ok()
    }

    fn save(&self, key: &str, data: &str) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let target = self.path_for(key);
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Each writer owns its staging file until rename. Sharing one
        // lets a concurrent save continue writing into the live file.
        let (tmp, mut file) = loop {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let tmp = target.with_extension(format!("{}.{}.tmp", std::process::id(), seq));
            match std::fs::File::create_new(&tmp) {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let result = file
            .write_all(data.as_bytes())
            .and_then(|_| file.sync_all());
        drop(file);
        result
            .and_then(|_| std::fs::rename(&tmp, &target))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                e.to_string()
            })
    }
}

/// Browser `localStorage` backend on `wasm32`.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug, Default)]
pub struct WebStorage;

#[cfg(target_arch = "wasm32")]
impl Storage for WebStorage {
    fn load(&self, key: &str) -> Option<String> {
        let win = web_sys::window()?;
        let store = win.local_storage().ok()??;
        store.get_item(&format!("firn:{key}")).ok()?
    }

    fn save(&self, key: &str, data: &str) -> Result<(), String> {
        let win = web_sys::window().ok_or("no window")?;
        let store = win
            .local_storage()
            .map_err(|_| "localStorage unavailable")?
            .ok_or("localStorage missing")?;
        store
            .set_item(&format!("firn:{key}"), data)
            .map_err(|_| "localStorage write failed".into())
    }
}

/// In-memory storage for deterministic headless runs and tests.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub struct MemoryStorage {
    entries: std::cell::RefCell<std::collections::BTreeMap<String, String>>,
}

#[cfg(test)]
impl Storage for MemoryStorage {
    fn load(&self, key: &str) -> Option<String> {
        self.entries.borrow().get(key).cloned()
    }

    fn save(&self, key: &str, data: &str) -> Result<(), String> {
        self.entries
            .borrow_mut()
            .insert(key.to_string(), data.to_string());
        Ok(())
    }
}

/// Returns the default platform [`Storage`] implementation.
pub fn default_storage() -> Box<dyn Storage> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Box::new(FileStorage::platform_default())
    }
    #[cfg(target_arch = "wasm32")]
    {
        Box::new(WebStorage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_settings_use_miles_and_feet_and_saved_metric_stays_metric() {
        for units in [
            Units::default(),
            UserSettings::default().units,
            UserSettings::from_ron_recover("(camera: Chase)").units,
        ] {
            assert_eq!(units.speed_text(10.), "22 mph");
            assert_eq!(units.height_text(100.), "328 ft");
        }
        let saved = UserSettings::from_ron_recover("(units: Metric)");
        assert_eq!(saved.units.speed_text(10.), "36 km/h");
        assert_eq!(saved.units.height_text(100.), "100 m");
    }

    #[test]
    fn removed_keys_are_ignored_without_resetting_remaining_settings() {
        let src = r#"(
            schema_version: 1,
            camera: Chase,
            camera_set: 1,
            fov: 64.0,
            units: Imperial,
            pause_on_focus_loss: true,
            tracks: Felt,
            motion_blur: 0.35,
            camera_shake: 7.0,
            lens_snow: 1.0,
            show_fps: true,
            fullscreen: true,
            place: "cinderbank",
            drop_index: 0,
            drops: { "firn": 2, "sidetrack": 4 },
            ski: Carver,
            skier_size: 102.0,
            weather_index: 1,
            time_of_day: Morning,
            pins: { "firn": (x: 1148.25, z: 674.5, heading: (0.0, 0.0, 1.0), speed: 0.0) },
        )"#;
        let s = UserSettings::from_ron_recover(src);
        assert_eq!(s.camera, CameraPreset::Chase);
        assert_eq!(s.fov, 64.0);
        assert_eq!(s.units, Units::Imperial);
        assert_eq!(s.motion_blur, 0.35);
        assert_eq!(s.camera_shake, 1.0);
        assert!(s.show_fps && s.fullscreen);
        assert_eq!(s.place, "cinderbank");
        assert_eq!(s.drops.get("firn"), Some(&2));
        assert_eq!(s.drops.get("sidetrack"), Some(&4));
        assert_eq!(s.ski, SkiPreset::Carver);
        assert_eq!(s.weather_index, 1);
        assert_eq!(s.time_of_day, TimeOfDay::Morning);
        assert_eq!(s.pins["firn"].x, 1148.25);
    }

    #[test]
    fn existing_profiles_keep_their_lenses_and_scale_when_graphics_options_are_added() {
        for camera in CameraPreset::ALL {
            for resolution in [
                Resolution::Automatic,
                Resolution::Full,
                Resolution::Percent85,
                Resolution::Percent75,
                Resolution::Percent67,
            ] {
                let old = format!("(camera: {camera:?}, resolution: {resolution:?}, fov: 63.0)");
                let read = UserSettings::from_ron_recover(&old);
                assert_eq!(
                    (read.camera, read.resolution, read.fov),
                    (camera, resolution, 63.)
                );
                assert_eq!(read.graphics, GraphicsOptions::default());
            }
        }
        let partial = UserSettings::from_ron_recover(
            "(camera: Chest, graphics: (bloom: false, shading: broken, particles: 0.1, sharpening: 2.0))",
        );
        assert_eq!(partial.camera, CameraPreset::Chest);
        assert_eq!(
            partial.graphics,
            GraphicsOptions {
                bloom: false,
                particles: 0.25,
                ..Default::default()
            }
        );
        assert_eq!(
            UserSettings::from_ron_recover(&partial.to_ron().unwrap()),
            partial
        );
    }

    #[test]
    fn a_file_from_before_vsync_keeps_what_it_meant() {
        let load = |text: &str| UserSettings::from_ron_recover(text);
        let old = load("(tier: High, fullscreen: true, frame_rate: Unlimited)");
        assert_eq!(old.vsync, Some(false));
        assert_eq!(old.frame_rate, FrameRate::Unlimited);
        assert_eq!(old.resolution, Resolution::Automatic);
        assert_eq!(load("(frame_rate: Display)").vsync, Some(true));
        assert_eq!(load("()").vsync, Some(true));
        // With the option, the player has the last word.
        let new = load("(vsync: Some(true), frame_rate: Unlimited)");
        assert_eq!(new.vsync, Some(true));
        assert_eq!(load(&new.to_ron().unwrap()), new);
    }

    #[test]
    fn truncated_settings_keep_complete_fields_and_version() {
        for (text, fov) in [
            (
                "(schema_version: 19, volumes: (wind: 0.1, wind: 0.5, snow: bad), fov: 75.0)",
                75.,
            ),
            ("(schema_version: 19, fov: 78.0, rumble: ", 78.),
        ] {
            let s = UserSettings::from_ron_recover(text);
            assert_eq!((s.schema_version, s.fov), (19, fov), "{text}");
            assert!(s.save(&MemoryStorage::default()).is_err(), "{text}");
            if text.contains("wind") {
                assert_eq!(s.volumes.wind, 0.5);
            }
        }
        let s =
            UserSettings::from_ron_recover("(fov: 70.0, hud: invalid, rumble: 0.25, fov: 79.0)");
        assert_eq!((s.rumble, s.fov), (0.25, 79.));
    }

    #[test]
    fn partial_corruption_keeps_all_other_valid_fields() {
        // `fov` has a bad type, `unknown_legacy_key` is old, `volumes.wind` is corrupt,
        // `assist` has gone, while `rumble`, `invert_look_y`, and `volumes.master` are valid.
        let broken = r#"(
            schema_version: 0,
            unknown_legacy_key: 999,
            assist: TrainingWheels,
            fov: "not_a_number",
            rumble: 0.42,
            invert_look_y: true,
            volumes: (
                master: 0.33,
                wind: "broken",
            ),
        )"#;
        let recovered = UserSettings::from_ron_recover(broken);
        let def = UserSettings::default();
        assert!((recovered.rumble - 0.42).abs() < 1e-6);
        assert!(recovered.invert_look_y);
        assert!((recovered.volumes.master - 0.33).abs() < 1e-6);
        // Corrupt fields fall back cleanly to defaults.
        assert_eq!(recovered.fov, def.fov);
        assert_eq!(recovered.volumes.wind, def.volumes.wind);

        let recovered = UserSettings::from_ron_recover("{{{not valid ron at all!!!");
        assert_eq!(recovered, UserSettings::default());

        let settings = UserSettings::from_ron_recover(
            "(custom_weather:(wind_ms: 12.0, sun: NaN), rumble: 0.4)",
        );
        assert_eq!(settings.custom_weather.wind_ms, 12.0);
        assert_eq!(settings.custom_weather.sun, CustomWeather::default().sun);
        assert_eq!(settings.rumble, 0.4);
        let mut bad = UserSettings::default();
        bad.custom_weather.wind_ms = f64::NAN;
        assert!(bad.sanitized().custom_weather.wind_ms.is_finite());
    }

    #[test]
    fn a_look_is_saved_and_files_without_or_with_a_broken_one_still_open() {
        use crate::character::Look;
        let mut settings = UserSettings {
            fov: 63.,
            ..Default::default()
        };
        // From before there was a wardrobe.
        assert!(!DEFAULT_SETTINGS_RON.contains(" look:"));
        let old = UserSettings::from_ron_recover(DEFAULT_SETTINGS_RON);
        assert_eq!(old.look, Look::default());
        settings.look = Look::random(9);
        let store = MemoryStorage::default();
        settings.ski = SkiPreset::Powder;
        settings.save(&store).unwrap();
        assert_eq!(UserSettings::load(&store), settings);
        let text = store.load(SETTINGS_KEY).unwrap();
        // A hand that slipped, or a part that a later version has renamed.
        let start = text.find(" look:").unwrap() + 1;
        for broken in [
            "look: 7,\n)",
            "look: (skin: 9999),\n)",
            "look: (jacket: (sty",
        ] {
            let text = format!("{}{broken}", &text[..start]);
            let read = UserSettings::from_ron_recover(&text);
            assert_eq!(read.fov, 63., "{broken}");
            assert_eq!(read.look, read.look.sanitized(), "{broken}");
        }
    }

    #[test]
    fn out_of_range_and_nan_values_are_sanitized() {
        let s = UserSettings {
            fov: f32::NAN,
            rumble: 9.0,
            volumes: Volumes {
                master: -3.0,
                music: f32::NAN,
                ..Default::default()
            },
            drop_index: 999,
            drops: [("firn".into(), 999)].into(),
            weather_index: 42,
            ..Default::default()
        };
        let clean = s.sanitized();
        assert!((clean.fov - 57.0).abs() < 1e-6);
        assert_eq!(clean.rumble, 1.0);
        assert_eq!(clean.volumes.master, 0.0);
        assert_eq!(clean.volumes.music, 1.0);
        let last = firn_world::mountain(HOME).unwrap().drops.len() - 1;
        assert_eq!(clean.drop_index, last);
        assert_eq!(clean.weather_index, PRESETS);
    }

    #[test]
    fn every_place_remembers_its_drop() {
        let mut s = UserSettings {
            place: "firn".into(),
            drop_index: 5,
            ..UserSettings::default()
        };
        s.choose_place(TEST_HILL);
        assert_eq!(s.drop_index, 0);
        let mut s = UserSettings::from_ron_recover(&s.to_ron().unwrap());
        s.choose_place("firn");
        assert_eq!((s.place.as_str(), s.drop_index), ("firn", 5));
        // A place that is gone, or not here yet.
        let s = UserSettings::from_ron_recover("(place: \"atlantis\", drop_index: 4)");
        assert_eq!((s.place.as_str(), s.drop_index), (HOME, 0));
    }

    #[test]
    fn removed_place_and_pins_are_ignored_cleanly() {
        let pin = "(x: 1500.0, z: 900.0, heading: (0.0, 0.0, 1.0), speed: 0.0)";
        let saved = format!(
            "(schema_version: 1, place: \"sunbowl\", drop_index: 3, \
             drops: {{\"timberwolf\": 2, \"firn\": 4}}, \
             pins: {{\"bigtop\": {pin}, \"firn\": {pin}}})"
        );
        let s = UserSettings::from_ron_recover(&saved);
        assert_eq!((s.place.as_str(), s.drop_index), (HOME, 0));
        assert!(s.mountain().is_some());
        assert_eq!(s.pins["firn"].x, 1500.0);
    }

    #[test]
    fn future_settings_are_not_overwritten_by_this_build() {
        let storage = MemoryStorage::default();
        let future = "(schema_version: 55, fov: 63.0, future_mode: true)";
        storage.save(SETTINGS_KEY, future).unwrap();
        let s = UserSettings::load(&storage);
        assert_eq!(s.fov, 63.0);
        assert!(s.save(&storage).is_err());
        assert_eq!(storage.load(SETTINGS_KEY).as_deref(), Some(future));
    }

    #[test]
    fn atomic_save_does_not_overwrite_another_writers_temp() {
        let store = FileStorage {
            dir: format!("settings-test-{}", std::process::id()).into(),
        };
        std::fs::create_dir(&store.dir).unwrap();
        let other = store.path_for(SETTINGS_KEY).with_extension("tmp");
        std::fs::write(&other, "in progress").unwrap();
        store.save(SETTINGS_KEY, "ours").unwrap();
        let original = std::fs::read_to_string(&other).ok();
        let saved = store.load(SETTINGS_KEY);
        if other.exists() {
            std::fs::remove_file(&other).unwrap();
        }
        std::fs::remove_file(store.path_for(SETTINGS_KEY)).unwrap();
        std::fs::remove_dir(store.dir).unwrap();
        assert_eq!(saved.as_deref(), Some("ours"));
        assert_eq!(original.as_deref(), Some("in progress"));
    }
}
