//! The numbers of a picture, from `data/render.ron`, and what the player chooses about it.

use serde::{Deserialize, Serialize};

use crate::settings::within;

/// The keys of the picture in the saved settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub tier: GraphicsTier,
    pub graphics: GraphicsOptions,
    pub resolution: Resolution,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            tier: if cfg!(target_arch = "wasm32") {
                GraphicsTier::Medium
            } else {
                GraphicsTier::High
            },
            graphics: GraphicsOptions::default(),
            resolution: Resolution::Automatic,
        }
    }
}

impl Prefs {
    pub fn sanitized(mut self) -> Self {
        let g = &mut self.graphics;
        g.sharpening = within(g.sharpening, 1.0, 0.0, 1.0);
        g.particles = within(g.particles, 1.0, 0.25, 1.0);
        self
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
        let mut cfg: Self = ron::from_str(include_str!("../../../../data/render.ron")).unwrap();
        if cfg!(target_arch = "wasm32") {
            cfg.medium = true;
        }
        cfg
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
    /// Choose a starting level of detail. Automatic resolution still follows
    /// the measured frame budget, including on a slower discrete card.
    pub fn for_device(backend: wgpu::Backend, kind: wgpu::DeviceType) -> Self {
        use wgpu::DeviceType::*;
        match kind {
            Cpu => Self::Low,
            DiscreteGpu => Self::High,
            // The Apple silicon build shares memory with the CPU.
            IntegratedGpu if backend == wgpu::Backend::Metal => Self::High,
            // WebGPU normally identifies a hardware adapter as Other.
            Other | VirtualGpu | IntegratedGpu => Self::Medium,
        }
    }

    pub fn apply(self, c: &mut Settings) {
        c.low = self == Self::Low;
        c.medium = self != Self::High;
    }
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

/// Size of the picture before it is enlarged to the window. Menus are always sharp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SavedResolution")]
pub enum Resolution {
    #[default]
    Automatic,
    Percent(u8),
}

#[derive(Deserialize)]
enum SavedResolution {
    Automatic,
    Full,
    Percent85,
    Percent75,
    Percent67,
    Percent50,
    Percent(u8),
}

impl From<SavedResolution> for Resolution {
    fn from(scale: SavedResolution) -> Self {
        use SavedResolution::*;
        match scale {
            Automatic => Self::Automatic,
            Full => Self::Percent(100),
            Percent85 => Self::Percent(85),
            Percent75 => Self::Percent(75),
            Percent67 => Self::Percent(67),
            Percent50 => Self::Percent(50),
            Percent(n) => Self::Percent(n.clamp(50, 100)),
        }
    }
}

impl Resolution {
    pub fn share(self) -> Option<f32> {
        match self {
            Self::Automatic => None,
            Self::Percent(n) => Some(f32::from(n) / 100.),
        }
    }

    pub fn apply(self, c: &mut Settings) {
        c.dynamic = self.share().is_none();
        c.scale = self.share().unwrap_or(c.scale);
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
