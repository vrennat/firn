//! Top-level game flow, state machine, attract pilot, replay/look-back wiring,
//! and pause-exact session controller (SPEC section 14).

pub mod loader;
pub mod trail;

use crate::{
    audio::UiSound,
    camera::{Camera, Mode as CamMode, View},
    controls::MenuActions,
    replay::{
        ReplayBuffer, ReplayConfig, ReplayFrame, ReplayPlayer, enter_free_orbit, exit_free_orbit,
        next_shot, orbit_camera, prev_shot, scrub, scrub_delta,
        toggle_pause as replay_toggle_pause, toggle_slow_motion,
    },
    ride::{Ride, drop_spawn, wind_from_preset},
    settings::{
        CameraPreset, GraphicsTier, HudMode, Settings as RenderSettings, Storage, TimeOfDay,
        UserSettings,
    },
};
use firn_sim::{
    input::{Buttons, ControlScheme, InputFrame},
    sim::Setup,
    ski::SkiPreset,
    skier::{Assist, SkierTuning},
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::SnowTuning,
    terrain::Terrain,
    test_hill::Lane,
    weather::{CustomWeather, WeatherPreset, custom as custom_weather, presets as weather_presets},
};
use firn_world::World;
use glam::{DVec2, DVec3};

use loader::{LoadProgress, WorldLoader};
use trail::{LineOverlay, Trail};

/// Which screen to enter once an asynchronous mountain/weather load finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostLoadTarget {
    Title,
    DropIn,
}

/// Which screen Settings returns to on Back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsReturn {
    Title,
    Overview,
    Pause,
}

/// Active screen in the game flow (SPEC section 14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Loading { next: PostLoadTarget },
    Title,
    Overview,
    Skiing,
    LookBack,
    Replay,
    Pause,
    Settings { return_to: SettingsReturn },
}

/// Active tab inside the Mountain Overview screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewTab {
    #[default]
    DropPoint,
    Conditions,
    GearAndLight,
}

impl OverviewTab {
    pub const ALL: [Self; 3] = [Self::DropPoint, Self::Conditions, Self::GearAndLight];

    pub fn label(self) -> &'static str {
        match self {
            Self::DropPoint => "DROP POINT",
            Self::Conditions => "CONDITIONS",
            Self::GearAndLight => "SKI & LIGHT",
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::DropPoint => Self::GearAndLight,
            Self::Conditions => Self::DropPoint,
            Self::GearAndLight => Self::Conditions,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::DropPoint => Self::Conditions,
            Self::Conditions => Self::GearAndLight,
            Self::GearAndLight => Self::DropPoint,
        }
    }
}

/// Fingerprint of the weather & snow tuning currently baked into the loaded `World`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WeatherKey {
    weather_index: usize,
    custom: CustomWeather,
    snow_tune: SnowTuning,
}

/// Static metadata for the six mountain drop points + Test Hill option.
#[derive(Clone, Debug)]
pub struct DropInfo {
    pub name: String,
    pub elevation_m: i32,
    pub vertical_m: i32,
    pub pitch_deg: i32,
    pub tagline: &'static str,
    pub is_test_hill: bool,
}

const DROP_TAGLINES: [&str; 6] = [
    "Wide summit apron into rolling bowls and glades",
    "Steep alpine chute funneling onto a high-speed apron",
    "Exposed wind-scoured spine ridge with sustained pitch",
    "Classic freeride amphitheatre with open fall-line turns",
    "Playful tree-line pillows and natural rollovers",
    "Top-to-bottom groomed corduroy piste with banked turns",
];

/// Simple deterministic attract-mode pilot producing real [`InputFrame`]s so the
/// Title screen showcases live real-physics skiing.
#[derive(Clone, Copy, Debug, Default)]
struct AttractPilot {
    clock: f64,
    crash_wait: f64,
}

impl AttractPilot {
    fn input(&mut self, snap: &Snapshot, dt: f64) -> InputFrame {
        self.clock += dt;
        if snap.mode == SkierMode::Crashed {
            self.crash_wait += dt;
            if self.crash_wait > 1.8 {
                // Hold restart to stand cleanly back up on the attract run.
                return InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::RESTART);
            }
            return InputFrame::default();
        }
        self.crash_wait = 0.0;
        let steer = (self.clock * 1.15).sin() * 0.42;
        let stance = 0.12 + 0.08 * (self.clock * 2.3).cos();
        let right = (0.25 + 0.20 * steer.abs()).clamp(0.0, 0.6);
        InputFrame::from_axes(steer, stance, right, 0.0, Buttons::default())
    }
}

/// Actions requested by clicking UI widgets (merged with gamepad/keyboard navigation).
#[derive(Clone, Debug, PartialEq)]
pub enum UiCommand {
    None,
    GoOverview,
    DropTestHill,
    OpenSettings,
    Back,
    Quit,
    DropIn,
    ScoutDrop,
    SelectDrop(usize),
    SelectOverviewTab(OverviewTab),
    SelectWeather(usize),
    SelectSki(SkiPreset),
    SelectTimeOfDay(TimeOfDay),
    Resume,
    RestartRun,
    EnterLookBack,
    EnterReplay,
    ClearTracks,
    CycleOverlay,
    ReplayTogglePause,
    ReplayToggleSlowMo,
    ReplayNextShot,
    ReplayPrevShot,
    ReplayToggleOrbit,
    ReplayScrub(f64),
    ExitReplay,
    SaveSettings,
}

/// Complete gameplay session owning the mountain, real `Sim`, camera, replay,
/// trail, settings, and UI navigation state.
pub struct GameSession {
    pub screen: Screen,
    pub ride: Ride,
    pub camera: Camera,
    pub settings: UserSettings,
    pub render_cfg: RenderSettings,
    pub skier_tune: SkierTuning,
    pub snow_tune: SnowTuning,
    pub replay_buffer: ReplayBuffer,
    pub replay_player: Option<ReplayPlayer>,
    pub last_replay_frame: Option<ReplayFrame>,
    pub trail: Trail,
    pub overlay: LineOverlay,
    pub last_snapshot: Snapshot,
    pub last_view: View,
    pub drop_infos: Vec<DropInfo>,
    pub weather_presets: Vec<WeatherPreset>,
    pub restart_hold_progress: f32,
    pub crash_timer: f64,
    pub pin_toast_timer: f32,
    pub transition_t: f32,
    pub status_banner: Option<(String, f32)>,
    pub camera_cut_needed: bool,
    pub quit_requested: bool,
    pub settings_dirty: bool,
    pub scout_from_overview: bool,
    // Menu focus indices for seamless gamepad/keyboard navigation
    pub title_focus: usize,
    pub overview_tab: OverviewTab,
    pub pause_focus: usize,
    pub settings_focus: usize,
    // Internals
    loader: WorldLoader,
    weather_key: Option<WeatherKey>,
    attract: AttractPilot,
    cached_world: Option<World>,
    ui_sounds: Vec<UiSound>,
    replay_cfg: ReplayConfig,
    load_error: Option<String>,
    menu_buttons: Buttons,
    menu_extend: bool,
}

impl GameSession {
    /// Creates a new interactive session starting on the non-blocking Loading
    /// screen so the window opens immediately while the mountain loads/generates.
    pub fn new_async(settings: UserSettings, initial_drop: Option<usize>) -> Self {
        let mut settings = settings.sanitized();
        if let Some(d) = initial_drop {
            settings.drop_index = d.min(6);
        }
        let weather_presets = weather_presets();
        let snow_tune = SnowTuning::default();
        let skier_tune = SkierTuning::default();
        let replay_cfg =
            ReplayConfig::from_ron(crate::replay::DEFAULT_REPLAY_RON).unwrap_or_default();

        // Placeholder Test Hill ride while the mountain loads asynchronously.
        let placeholder = Ride::real_test_hill(
            Lane::Groomed,
            Setup::default(),
            skier_tune.clone(),
            snow_tune.clone(),
        );
        let last_snapshot = placeholder.snapshot().clone();

        let mut loader = WorldLoader::new();
        let preset = active_weather_preset(&weather_presets, &settings);
        loader.start_initial_load(preset, snow_tune.clone());

        let mut session = Self {
            screen: Screen::Loading {
                next: PostLoadTarget::Title,
            },
            ride: placeholder,
            camera: Camera::default(),
            settings,
            render_cfg: RenderSettings::default(),
            skier_tune,
            snow_tune,
            replay_buffer: ReplayBuffer::new(&replay_cfg),
            replay_player: None,
            last_replay_frame: None,
            trail: Trail::default(),
            overlay: LineOverlay::Speed,
            last_snapshot,
            last_view: View::default(),
            drop_infos: fallback_drop_infos(),
            weather_presets,
            restart_hold_progress: 0.0,
            crash_timer: 0.0,
            pin_toast_timer: 0.0,
            transition_t: 0.0,
            status_banner: None,
            camera_cut_needed: true,
            quit_requested: false,
            settings_dirty: false,
            scout_from_overview: false,
            title_focus: 0,
            overview_tab: OverviewTab::DropPoint,
            pause_focus: 0,
            settings_focus: 0,
            loader,
            weather_key: None,
            attract: AttractPilot::default(),
            cached_world: None,
            ui_sounds: Vec::new(),
            replay_cfg,
            load_error: None,
            menu_buttons: Buttons::default(),
            menu_extend: false,
        };
        session.sync_settings_to_subsystems();
        session
    }

    /// Creates a synchronously loaded session (for headless scenarios and tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_sync(settings: UserSettings, use_mountain: bool) -> Result<Self, String> {
        let settings = settings.sanitized();
        let weather_presets = weather_presets();
        let snow_tune = SnowTuning::default();
        let skier_tune = SkierTuning::default();
        let replay_cfg =
            ReplayConfig::from_ron(crate::replay::DEFAULT_REPLAY_RON).unwrap_or_default();

        let (ride, drop_infos, weather_key) = if use_mountain {
            let preset = active_weather_preset(&weather_presets, &settings);
            let world = loader::load_or_generate_sync(&preset, &snow_tune)?;
            let infos = build_drop_infos(&world);
            let spawn = drop_spawn(&world, settings.drop_index.min(5))?;
            let setup = build_setup(&settings, &preset);
            let ride =
                Ride::real_mountain(world, spawn, setup, skier_tune.clone(), snow_tune.clone())?;
            let key = WeatherKey {
                weather_index: settings.weather_index,
                custom: settings.custom_weather,
                snow_tune: snow_tune.clone(),
            };
            (ride, infos, Some(key))
        } else {
            let preset = active_weather_preset(&weather_presets, &settings);
            let setup = build_setup(&settings, &preset);
            let ride =
                Ride::real_test_hill(Lane::Groomed, setup, skier_tune.clone(), snow_tune.clone());
            (ride, fallback_drop_infos(), None)
        };

        let last_snapshot = ride.snapshot().clone();
        let mut session = Self {
            screen: Screen::Title,
            ride,
            camera: Camera::default(),
            settings,
            render_cfg: RenderSettings::default(),
            skier_tune,
            snow_tune,
            replay_buffer: ReplayBuffer::new(&replay_cfg),
            replay_player: None,
            last_replay_frame: None,
            trail: Trail::default(),
            overlay: LineOverlay::Speed,
            last_snapshot,
            last_view: View::default(),
            drop_infos,
            weather_presets,
            restart_hold_progress: 0.0,
            crash_timer: 0.0,
            pin_toast_timer: 0.0,
            transition_t: 1.0,
            status_banner: None,
            camera_cut_needed: true,
            quit_requested: false,
            settings_dirty: false,
            scout_from_overview: false,
            title_focus: 0,
            overview_tab: OverviewTab::DropPoint,
            pause_focus: 0,
            settings_focus: 0,
            loader: WorldLoader::new(),
            weather_key,
            attract: AttractPilot::default(),
            cached_world: None,
            ui_sounds: Vec::new(),
            replay_cfg,
            load_error: None,
            menu_buttons: Buttons::default(),
            menu_extend: false,
        };
        session.sync_settings_to_subsystems();
        session.last_view = session.camera.update(
            &session.last_snapshot,
            &*session.ride.hill,
            0.0,
            InputFrame::default(),
            DVec2::ZERO,
        );
        Ok(session)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn recorded_mountain(&self) -> Option<(u64, WeatherKey)> {
        Some((self.ride.hill.world()?.seed(), self.weather_key.clone()?))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn rebake(&mut self) {
        let preset = self.active_weather();
        if let Some(world) = self.ride.hill.world_mut() {
            world.apply_conditions(&preset, &self.snow_tune);
            self.weather_key = Some(WeatherKey {
                weather_index: self.settings.weather_index,
                custom: self.settings.custom_weather,
                snow_tune: self.snow_tune.clone(),
            });
        }
    }

    pub fn active_weather(&self) -> WeatherPreset {
        active_weather_preset(&self.weather_presets, &self.settings)
    }

    pub fn load_progress(&self) -> LoadProgress {
        self.loader.progress()
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    pub fn drain_ui_sounds(&mut self) -> Vec<UiSound> {
        std::mem::take(&mut self.ui_sounds)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn take_camera_cut(&mut self) -> bool {
        std::mem::replace(&mut self.camera_cut_needed, false)
    }

    /// True only during active live skiing (not pause, menus, replay, look-back, or scout).
    pub fn wants_active_haptics(&self) -> bool {
        self.screen == Screen::Skiing && self.camera.mode != CamMode::Scout
    }

    /// True when gameplay audio should be muted/paused (pause, loading, settings from pause).
    pub fn wants_paused_audio(&self) -> bool {
        self.replay_player
            .as_ref()
            .is_some_and(ReplayPlayer::is_paused)
            || matches!(
                self.screen,
                Screen::Pause
                    | Screen::LookBack
                    | Screen::Loading { .. }
                    | Screen::Settings {
                        return_to: SettingsReturn::Pause
                    }
            )
    }

    /// Saves settings via `storage` whenever modified.
    pub fn flush_settings(&mut self, storage: &dyn Storage) {
        if self.settings_dirty {
            self.settings = self.settings.clone().sanitized();
            if let Err(e) = self.settings.save(storage) {
                log::warn!("failed to save settings: {e}");
            }
            self.settings_dirty = false;
        }
    }

    /// Pushes `UserSettings`, active weather, and time-of-day into `render_cfg`,
    /// `camera`, and the live `Sim.setup`.
    pub fn sync_settings_to_subsystems(&mut self) {
        let preset = self.active_weather();
        let (sun, direct, ambient, exposure) = self.settings.time_of_day.lighting();
        self.render_cfg.sun = sun;
        self.render_cfg.direct = direct;
        self.render_cfg.ambient = ambient;
        self.render_cfg.exposure = exposure;
        self.render_cfg.medium = self.settings.tier.is_medium();
        self.render_cfg.storm = preset.murk as f32;
        self.render_cfg.snowfall = preset.falling_snow as f32;
        let wind_mag = wind_from_preset(&preset).length() as f32;
        self.render_cfg.wind = wind_mag.max(0.8);
        self.render_cfg.spindrift = ((wind_mag - 4.0) / 10.0).clamp(0.0, 1.0);

        self.camera.user_fov = Some(f64::from(self.settings.fov));
        self.camera.reduced_motion = self.settings.reduced_motion;
        if let Some(player) = &mut self.replay_player {
            player.set_reduced_motion(self.settings.reduced_motion);
        }
        if self.ride.is_playing_back() {
            return;
        }
        let wind = wind_from_preset(&preset);
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.is_recording()
            && self.ride.sim().is_some_and(|s| {
                s.setup.assist != self.settings.assist
                    || s.setup.scheme != self.settings.scheme
                    || s.setup.wind != wind
            })
        {
            self.ride.stop_recording();
            self.show_banner("Recording ended before settings changed", 2.0);
        }
        if let Some(sim) = self.ride.sim_mut() {
            sim.setup.assist = self.settings.assist;
            sim.setup.scheme = self.settings.scheme;
            sim.setup.wind = wind;
        }
    }

    fn set_screen(&mut self, next: Screen) {
        if self.screen != next {
            self.screen = next;
            self.transition_t = if self.settings.reduced_motion {
                1.0
            } else {
                0.0
            };
            self.camera_cut_needed = true;
        }
    }

    fn play_ui(&mut self, sound: UiSound) {
        self.ui_sounds.push(sound);
    }

    fn show_banner(&mut self, msg: impl Into<String>, secs: f32) {
        self.status_banner = Some((msg.into(), secs));
    }

    /// Re-applies current `UserSettings` weather/drop/ski and enters `Skiing`.
    /// If the world needs a fresh weather bake, runs asynchronously via `Loading`.
    pub fn begin_drop_in(&mut self) {
        if matches!(self.screen, Screen::Loading { .. }) {
            return;
        }
        self.play_ui(UiSound::Drop);
        self.scout_from_overview = false;
        let preset = self.active_weather();
        let setup = build_setup(&self.settings, &preset);

        // Drop index 6 is the Test Hill.
        if self.settings.drop_index >= 6 {
            let old = std::mem::replace(
                &mut self.ride,
                Ride::real_test_hill(
                    Lane::Groomed,
                    setup,
                    self.skier_tune.clone(),
                    self.snow_tune.clone(),
                ),
            );
            if let Some(world) = old.into_world() {
                self.cached_world = Some(world);
            }
            self.finish_enter_skiing();
            return;
        }

        let desired_key = WeatherKey {
            weather_index: self.settings.weather_index,
            custom: self.settings.custom_weather,
            snow_tune: self.snow_tune.clone(),
        };

        // Recover our cached World if we were on Test Hill.
        if self.ride.hill.world().is_none()
            && let Some(world) = self.cached_world.take()
            && let Ok(spawn) = drop_spawn(&world, self.settings.drop_index.min(5))
            && let Ok(new_ride) = Ride::real_mountain(
                world,
                spawn,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            )
        {
            self.ride = new_ride;
        }

        // If weather changed, bake asynchronously without freezing the window.
        if self.weather_key.as_ref() != Some(&desired_key) && self.ride.hill.world().is_some() {
            let placeholder = Ride::real_test_hill(
                Lane::Groomed,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            );
            let old = std::mem::replace(&mut self.ride, placeholder);
            if let Some(world) = old.into_world() {
                self.loader
                    .start_weather_bake(world, preset, self.snow_tune.clone());
                self.set_screen(Screen::Loading {
                    next: PostLoadTarget::DropIn,
                });
                return;
            }
        }

        // Same weather: simply reset skier to the chosen drop point.
        if let Some(world) = self.ride.hill.world()
            && let Ok(spawn) = drop_spawn(world, self.settings.drop_index.min(5))
        {
            self.ride.reset_sim(
                spawn,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            );
        }
        self.finish_enter_skiing();
    }

    /// Synchronous drop-in helper used by headless scenarios (`cargo xtask scenario shell`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drop_in_sync(&mut self) -> Result<(), String> {
        let preset = self.active_weather();
        let setup = build_setup(&self.settings, &preset);
        let desired_key = WeatherKey {
            weather_index: self.settings.weather_index,
            custom: self.settings.custom_weather,
            snow_tune: self.snow_tune.clone(),
        };
        if self.settings.drop_index >= 6 {
            let old = std::mem::replace(
                &mut self.ride,
                Ride::real_test_hill(
                    Lane::Groomed,
                    setup,
                    self.skier_tune.clone(),
                    self.snow_tune.clone(),
                ),
            );
            if let Some(w) = old.into_world() {
                self.cached_world = Some(w);
            }
            self.finish_enter_skiing();
            return Ok(());
        }
        if self.ride.hill.world().is_none()
            && let Some(world) = self.cached_world.take()
        {
            let spawn = drop_spawn(&world, self.settings.drop_index.min(5))?;
            self.ride = Ride::real_mountain(
                world,
                spawn,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            )?;
        }
        if self.weather_key.as_ref() != Some(&desired_key)
            && let Some(world) = self.ride.hill.world_mut()
        {
            world.apply_conditions(&preset, &self.snow_tune);
            self.drop_infos = build_drop_infos(world);
            self.weather_key = Some(desired_key);
        }
        if let Some(world) = self.ride.hill.world() {
            let spawn = drop_spawn(world, self.settings.drop_index.min(5))?;
            self.ride.reset_sim(
                spawn,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            );
        }
        self.finish_enter_skiing();
        Ok(())
    }

    fn restore_pin(&mut self) {
        let pin = match self.ride.hill.world() {
            Some(world) => self
                .settings
                .mountain_pin
                .filter(|(seed, _)| *seed == world.seed())
                .map(|(_, p)| p),
            None => self.settings.test_hill_pin,
        };
        let valid = pin.filter(|p| {
            self.ride.hill.bounds().contains(p.x, p.z)
                && p.speed == 0.0
                && p.heading.is_finite()
                && (p.heading.length_squared() - 1.0).abs() < 1e-6
        });
        if let Some(sim) = self.ride.sim_mut() {
            sim.set_pin(valid);
        }
    }

    fn finish_enter_skiing(&mut self) {
        self.restore_pin();
        self.pin_toast_timer = 0.0;
        self.sync_settings_to_subsystems();
        self.replay_buffer.clear();
        self.replay_player = None;
        self.last_replay_frame = None;
        self.trail.clear();
        self.restart_hold_progress = 0.0;
        self.crash_timer = 0.0;
        self.camera
            .set_mode(CamMode::from_preset(self.settings.camera));
        self.camera.reset_cut();
        self.last_snapshot = self.ride.snapshot().clone();
        self.trail.record(&self.last_snapshot);
        self.replay_buffer.record(&self.last_snapshot, &[], &[]);
        self.set_screen(Screen::Skiing);
    }

    /// Enters Scout free-flight camera above the currently selected drop point.
    pub fn enter_scout_from_overview(&mut self) {
        self.play_ui(UiSound::Select);
        self.scout_from_overview = true;
        if let Some(world) = self.ride.hill.world() {
            let idx = self.settings.drop_index.min(5);
            if let Some(dp) = world.drop_points().get(idx) {
                self.camera.snap_scout_to(dp.position, dp.facing);
            }
        } else {
            let pos = self.last_snapshot.com;
            self.camera.snap_scout_to(pos, DVec3::Z);
        }
        self.set_screen(Screen::Skiing);
    }

    /// Freezes the current replay clip (preserving the skiing approach before a
    /// crash so crash replays show the full lead-in) and enters `Screen::Replay`.
    pub fn enter_replay(&mut self) {
        let clip = self.replay_buffer.freeze_clip();
        if clip.is_empty() {
            self.show_banner("No run recorded yet", 2.0);
            return;
        }
        let mut player = ReplayPlayer::new(clip, &*self.ride.hill, self.replay_cfg.clone());
        player.set_reduced_motion(self.settings.reduced_motion);
        if let Some(frame) = player.step(0.0, &*self.ride.hill) {
            self.last_view = View::from_replay(&frame);
            self.last_snapshot = frame.snapshot.clone();
            self.last_replay_frame = Some(frame);
        }
        self.replay_player = Some(player);
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::Replay);
    }

    /// Enters Look-Back mode framing the uphill face and skied trail.
    pub fn enter_look_back(&mut self) {
        self.camera.reset_look_back();
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::LookBack);
    }

    /// Executes a UI command produced by pointer clicks or keyboard/gamepad menus.
    pub fn apply_command(&mut self, cmd: UiCommand) {
        // The pending job owns the world and its selected conditions.
        if matches!(self.screen, Screen::Loading { .. }) && cmd != UiCommand::Quit {
            return;
        }
        match cmd {
            UiCommand::None => {}
            UiCommand::GoOverview => {
                self.play_ui(UiSound::Select);
                self.restore_world_if_needed();
                self.set_screen(Screen::Overview);
            }
            UiCommand::DropTestHill => {
                self.settings.drop_index = 6;
                self.settings_dirty = true;
                self.begin_drop_in();
            }
            UiCommand::OpenSettings => {
                self.play_ui(UiSound::Select);
                let return_to = match self.screen {
                    Screen::Title => SettingsReturn::Title,
                    Screen::Overview => SettingsReturn::Overview,
                    _ => SettingsReturn::Pause,
                };
                self.settings_focus = 0;
                self.set_screen(Screen::Settings { return_to });
            }
            UiCommand::Back => match self.screen {
                Screen::Overview => {
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Title);
                }
                Screen::Settings { return_to } => {
                    self.play_ui(UiSound::Back);
                    self.settings_dirty = true;
                    let target = match return_to {
                        SettingsReturn::Title => Screen::Title,
                        SettingsReturn::Overview => Screen::Overview,
                        SettingsReturn::Pause => Screen::Pause,
                    };
                    self.set_screen(target);
                }
                Screen::Pause => {
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Skiing);
                }
                Screen::LookBack => {
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Skiing);
                }
                Screen::Replay => {
                    self.play_ui(UiSound::Back);
                    self.replay_player = None;
                    self.last_replay_frame = None;
                    self.last_snapshot = self.ride.advance(0.0, InputFrame::default());
                    self.set_screen(Screen::Skiing);
                }
                _ => {}
            },
            UiCommand::Quit => {
                self.quit_requested = true;
            }
            UiCommand::DropIn => self.begin_drop_in(),
            UiCommand::ScoutDrop => self.enter_scout_from_overview(),
            UiCommand::SelectDrop(i) => {
                self.settings.drop_index = i.min(6);
                self.settings_dirty = true;
                self.play_ui(UiSound::Move);
            }
            UiCommand::SelectOverviewTab(tab) => {
                if self.overview_tab != tab {
                    self.overview_tab = tab;
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::SelectWeather(i) => {
                self.settings.weather_index = i.min(4);
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
                self.play_ui(UiSound::Move);
            }
            UiCommand::SelectSki(ski) => {
                self.settings.ski = ski;
                self.settings_dirty = true;
                self.play_ui(UiSound::Move);
            }
            UiCommand::SelectTimeOfDay(tod) => {
                self.settings.time_of_day = tod;
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
                self.play_ui(UiSound::Move);
            }
            UiCommand::Resume => {
                self.play_ui(UiSound::Select);
                self.set_screen(Screen::Skiing);
            }
            UiCommand::RestartRun => {
                self.play_ui(UiSound::Drop);
                let target = self.ride.pin().or_else(|| Some(self.ride.spawn()));
                self.ride.restart(target);
                self.replay_player = None;
                self.last_replay_frame = None;
                self.last_snapshot = self.ride.snapshot().clone();
                // Sim::restart appends to the previous tick's event list.
                self.last_snapshot.events.clear();
                self.last_snapshot.events.push(SimEvent::Restart);
                self.replay_buffer.clear();
                self.replay_buffer.record(&self.last_snapshot, &[], &[]);
                self.trail.record(&self.last_snapshot);
                self.sync_settings_to_subsystems();
                self.crash_timer = 0.0;
                self.restart_hold_progress = 0.0;
                self.camera.reset_cut();
                self.set_screen(Screen::Skiing);
            }
            UiCommand::EnterLookBack => self.enter_look_back(),
            UiCommand::EnterReplay => self.enter_replay(),
            UiCommand::ClearTracks => {
                self.play_ui(UiSound::Select);
                self.ride.clear_tracks();
                self.trail.clear();
                self.show_banner("Fresh snow — tracks cleared", 2.2);
            }
            UiCommand::CycleOverlay => {
                self.overlay = self.overlay.cycle();
                self.play_ui(UiSound::Move);
            }
            UiCommand::ReplayTogglePause => {
                if let Some(p) = &mut self.replay_player {
                    replay_toggle_pause(p);
                    self.play_ui(UiSound::Select);
                }
            }
            UiCommand::ReplayToggleSlowMo => {
                if let Some(p) = &mut self.replay_player {
                    toggle_slow_motion(p);
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayNextShot => {
                if let Some(p) = &mut self.replay_player {
                    next_shot(p);
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayPrevShot => {
                if let Some(p) = &mut self.replay_player {
                    prev_shot(p);
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayToggleOrbit => {
                if let Some(p) = &mut self.replay_player {
                    if p.is_free_orbit() {
                        exit_free_orbit(p);
                    } else {
                        enter_free_orbit(p);
                    }
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayScrub(t) => {
                if let Some(p) = &mut self.replay_player {
                    scrub(p, t);
                }
            }
            UiCommand::ExitReplay => self.apply_command(UiCommand::Back),
            UiCommand::SaveSettings => {
                if matches!(self.screen, Screen::Settings { .. }) {
                    self.camera
                        .set_mode(CamMode::from_preset(self.settings.camera));
                }
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
            }
        }
    }

    fn restore_world_if_needed(&mut self) {
        if self.ride.hill.world().is_none()
            && let Some(world) = self.cached_world.take()
        {
            let preset = self.active_weather();
            let setup = build_setup(&self.settings, &preset);
            if let Ok(spawn) = drop_spawn(&world, self.settings.drop_index.min(5))
                && let Ok(ride) = Ride::real_mountain(
                    world,
                    spawn,
                    setup,
                    self.skier_tune.clone(),
                    self.snow_tune.clone(),
                )
            {
                self.ride = ride;
            }
        }
    }

    /// Advances the entire session by one frame (`dt` seconds).
    ///
    /// Guarantees **pause exactness**: while in `Screen::Pause` (or `Settings`
    /// opened from Pause), zero simulation ticks run and `Ride` remainder is
    /// completely untouched.
    pub fn step_frame(&mut self, dt: f64, input: InputFrame, look: DVec2, actions: MenuActions) {
        // A retained pose can span many redraws. Events belong to one frame.
        self.last_snapshot.events.clear();
        // Shared menu/ski buttons (A, X, Y, Enter and Space) must be
        // released after navigation before they can act on the skier.
        if self.screen != Screen::Skiing || self.scout_from_overview {
            self.menu_buttons = input.buttons;
            self.menu_extend = actions.confirm && input.right_trigger == u16::MAX
                || self.menu_extend && input.right_trigger != 0;
        }
        self.menu_buttons.0 &= input.buttons.0;
        self.menu_extend &= input.right_trigger != 0;
        let dt_clamped = dt.clamp(0.0, 0.05);
        if self.settings.reduced_motion {
            self.transition_t = 1.0;
        } else {
            self.transition_t = (self.transition_t + dt_clamped as f32 * 5.2).min(1.0);
        }
        if self.pin_toast_timer > 0.0 {
            self.pin_toast_timer = (self.pin_toast_timer - dt_clamped as f32).max(0.0);
        }
        if let Some((_, t)) = &mut self.status_banner {
            *t -= dt_clamped as f32;
            if *t <= 0.0 {
                self.status_banner = None;
            }
        }

        match self.screen {
            Screen::Loading { next } => {
                if let Some(res) = self.loader.poll() {
                    match res {
                        Ok(world) => {
                            self.drop_infos = build_drop_infos(&world);
                            let preset = self.active_weather();
                            let setup = build_setup(&self.settings, &preset);
                            let idx = self.settings.drop_index.min(5);
                            let spawn = drop_spawn(&world, idx).unwrap_or_default();
                            if let Ok(ride) = Ride::real_mountain(
                                world,
                                spawn,
                                setup,
                                self.skier_tune.clone(),
                                self.snow_tune.clone(),
                            ) {
                                self.ride = ride;
                                self.weather_key = Some(WeatherKey {
                                    weather_index: self.settings.weather_index,
                                    custom: self.settings.custom_weather,
                                    snow_tune: self.snow_tune.clone(),
                                });
                                self.last_snapshot = self.ride.snapshot().clone();
                            }
                            match next {
                                PostLoadTarget::Title => {
                                    self.camera.set_mode(CamMode::Chase);
                                    self.camera.reset_cut();
                                    self.set_screen(Screen::Title);
                                }
                                PostLoadTarget::DropIn => self.finish_enter_skiing(),
                            }
                        }
                        Err(err) => {
                            log::error!("world load error: {err}");
                            self.load_error = Some(err);
                            self.set_screen(Screen::Title);
                        }
                    }
                }
            }

            Screen::Title => {
                // Live attract scene: real physics skier carving down the mountain.
                let pilot_input = self.attract.input(&self.last_snapshot, dt_clamped);
                let snap = self.ride.advance(dt_clamped, pilot_input);
                if snap.com.z > 2950.0 {
                    let spawn = self.ride.spawn();
                    self.ride.restart(Some(spawn));
                }
                self.last_snapshot = snap;
                self.camera.set_mode(CamMode::Chase);
                self.last_view = self.camera.update(
                    &self.last_snapshot,
                    &*self.ride.hill,
                    dt_clamped,
                    InputFrame::default(),
                    DVec2::ZERO,
                );

                // Keyboard / gamepad navigation on Title.
                let count = if cfg!(target_arch = "wasm32") { 3 } else { 4 };
                if actions.up {
                    self.title_focus = (self.title_focus + count - 1) % count;
                    self.play_ui(UiSound::Move);
                }
                if actions.down {
                    self.title_focus = (self.title_focus + 1) % count;
                    self.play_ui(UiSound::Move);
                }
                if actions.confirm {
                    match self.title_focus {
                        0 => self.apply_command(UiCommand::GoOverview),
                        1 => self.apply_command(UiCommand::DropTestHill),
                        2 => self.apply_command(UiCommand::OpenSettings),
                        _ => self.apply_command(UiCommand::Quit),
                    }
                }
            }

            Screen::Overview => {
                // Frame the selected drop point live on the 3D mountain.
                if let Some(world) = self.ride.hill.world() {
                    self.last_view = self.camera.overview_view(
                        world,
                        self.settings.drop_index.min(5),
                        look,
                        dt_clamped,
                    );
                } else {
                    self.last_view = self.camera.update(
                        &self.last_snapshot,
                        &*self.ride.hill,
                        dt_clamped,
                        InputFrame::default(),
                        look,
                    );
                }

                if actions.tab_prev {
                    self.overview_tab = self.overview_tab.prev();
                    self.play_ui(UiSound::Move);
                }
                if actions.tab_next {
                    self.overview_tab = self.overview_tab.next();
                    self.play_ui(UiSound::Move);
                }
                if actions.back {
                    self.apply_command(UiCommand::Back);
                } else if actions.action_y {
                    self.apply_command(UiCommand::ScoutDrop);
                } else if actions.confirm {
                    self.apply_command(UiCommand::DropIn);
                } else {
                    match self.overview_tab {
                        OverviewTab::DropPoint => {
                            if actions.up {
                                self.settings.drop_index = (self.settings.drop_index + 6) % 7;
                                self.settings_dirty = true;
                                self.play_ui(UiSound::Move);
                            }
                            if actions.down {
                                self.settings.drop_index = (self.settings.drop_index + 1) % 7;
                                self.settings_dirty = true;
                                self.play_ui(UiSound::Move);
                            }
                        }
                        OverviewTab::Conditions => {
                            if actions.up {
                                self.settings.weather_index = (self.settings.weather_index + 4) % 5;
                                self.settings_dirty = true;
                                self.sync_settings_to_subsystems();
                                self.play_ui(UiSound::Move);
                            }
                            if actions.down {
                                self.settings.weather_index = (self.settings.weather_index + 1) % 5;
                                self.settings_dirty = true;
                                self.sync_settings_to_subsystems();
                                self.play_ui(UiSound::Move);
                            }
                        }
                        OverviewTab::GearAndLight => {
                            if actions.left || actions.right {
                                let idx = SkiPreset::ALL
                                    .iter()
                                    .position(|&s| s == self.settings.ski)
                                    .unwrap_or(1);
                                let next = if actions.right {
                                    (idx + 1) % SkiPreset::ALL.len()
                                } else {
                                    (idx + SkiPreset::ALL.len() - 1) % SkiPreset::ALL.len()
                                };
                                self.settings.ski = SkiPreset::ALL[next];
                                self.settings_dirty = true;
                                self.play_ui(UiSound::Move);
                            }
                            if actions.up || actions.down {
                                let idx = TimeOfDay::ALL
                                    .iter()
                                    .position(|&t| t == self.settings.time_of_day)
                                    .unwrap_or(3);
                                let next = if actions.down {
                                    (idx + 1) % TimeOfDay::ALL.len()
                                } else {
                                    (idx + TimeOfDay::ALL.len() - 1) % TimeOfDay::ALL.len()
                                };
                                self.settings.time_of_day = TimeOfDay::ALL[next];
                                self.settings_dirty = true;
                                self.sync_settings_to_subsystems();
                                self.play_ui(UiSound::Move);
                            }
                        }
                    }
                }
            }

            Screen::Skiing => {
                // Scout launched from overview: Back returns to overview, Confirm drops in!
                if self.scout_from_overview && self.camera.mode == CamMode::Scout {
                    if actions.back {
                        self.scout_from_overview = false;
                        self.play_ui(UiSound::Back);
                        self.set_screen(Screen::Overview);
                        return;
                    }
                    if actions.confirm {
                        self.begin_drop_in();
                        return;
                    }
                    self.last_view = self.camera.update(
                        &self.last_snapshot,
                        &*self.ride.hill,
                        dt_clamped,
                        input,
                        look,
                    );
                    return;
                }

                if actions.pause {
                    self.pause_focus = 0;
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Pause);
                    return;
                }
                if actions.look_back {
                    self.enter_look_back();
                    return;
                }
                if actions.camera_cycle {
                    self.camera.cycle_ski_mode();
                    self.play_ui(UiSound::Move);
                    self.show_banner(format!("Camera: {}", self.camera.mode.label()), 1.4);
                }

                // After a crash has settled, Y/North launches instant Replay!
                if self.last_snapshot.mode == SkierMode::Crashed
                    && self.crash_timer > 0.6
                    && actions.action_y
                {
                    self.enter_replay();
                    return;
                }

                let in_scout = self.camera.mode == CamMode::Scout;
                let sim_input = if in_scout {
                    InputFrame::default()
                } else {
                    InputFrame {
                        buttons: Buttons(input.buttons.0 & !self.menu_buttons.0),
                        right_trigger: if self.menu_extend {
                            0
                        } else {
                            input.right_trigger
                        },
                        ..input
                    }
                };

                let old_pin = self.ride.pin();
                let playback = self.ride.is_playing_back();
                let snap = self.ride.advance_with_ticks(dt_clamped, sim_input, |tick| {
                    if tick.events.contains(&SimEvent::Restart) {
                        self.replay_buffer.clear();
                    }
                    self.replay_buffer.record(tick, &[], &[]);
                });
                if !playback
                    && let Some(pin) = self.ride.pin()
                    && Some(pin) != old_pin
                {
                    if let Some(world) = self.ride.hill.world() {
                        self.settings.mountain_pin = Some((world.seed(), pin));
                    } else {
                        self.settings.test_hill_pin = Some(pin);
                    }
                    self.settings_dirty = true;
                    self.pin_toast_timer = 1.6;
                    self.play_ui(UiSound::Select);
                }
                self.restart_hold_progress = self.ride.restart_progress();
                if playback && !self.ride.is_playing_back() {
                    self.restore_pin();
                    self.sync_settings_to_subsystems();
                }
                if snap.events.iter().any(|e| matches!(e, SimEvent::Restart)) {
                    self.crash_timer = 0.0;
                    self.restart_hold_progress = 0.0;
                    self.camera.reset_cut();
                    self.camera_cut_needed = true;
                }
                if snap.mode == SkierMode::Crashed {
                    self.crash_timer += dt_clamped;
                } else {
                    self.crash_timer = 0.0;
                }

                self.trail.record(&snap);
                self.last_snapshot = snap;

                self.last_view = self.camera.update(
                    &self.last_snapshot,
                    &*self.ride.hill,
                    dt_clamped,
                    input,
                    look,
                );
            }

            Screen::LookBack => {
                if actions.back || actions.look_back {
                    self.apply_command(UiCommand::Back);
                    return;
                }
                if actions.action_y || actions.confirm {
                    self.apply_command(UiCommand::CycleOverlay);
                }
                if actions.action_x {
                    self.enter_replay();
                    return;
                }
                let orbit = DVec2::new(look.x + input.steer() * 0.9, look.y + input.stance() * 0.7);
                let zoom = input.right() - input.left();
                self.last_view = self.camera.look_back_view(
                    &self.trail,
                    self.last_snapshot.com,
                    &*self.ride.hill,
                    orbit,
                    zoom,
                    dt_clamped,
                );
            }

            Screen::Replay => {
                if actions.back {
                    self.apply_command(UiCommand::ExitReplay);
                    return;
                }
                if actions.confirm {
                    self.apply_command(UiCommand::ReplayTogglePause);
                }
                if actions.slow_mo {
                    self.apply_command(UiCommand::ReplayToggleSlowMo);
                }
                if actions.tab_next {
                    self.apply_command(UiCommand::ReplayNextShot);
                }
                if actions.tab_prev {
                    self.apply_command(UiCommand::ReplayPrevShot);
                }
                if actions.free_orbit {
                    self.apply_command(UiCommand::ReplayToggleOrbit);
                }
                if let Some(player) = &mut self.replay_player {
                    if player.is_free_orbit() {
                        let yaw = (look.x + input.steer()) * dt_clamped * 1.8;
                        let pitch = (look.y + input.stance()) * dt_clamped * 1.2;
                        let zoom = (input.left() - input.right()) * dt_clamped * 9.0;
                        if yaw.abs() > 1e-5 || pitch.abs() > 1e-5 || zoom.abs() > 1e-5 {
                            orbit_camera(player, yaw, pitch, zoom);
                        }
                    } else {
                        if actions.left {
                            scrub_delta(player, -0.75);
                        }
                        if actions.right {
                            scrub_delta(player, 0.75);
                        }
                    }
                    if let Some(frame) = player.step(dt_clamped, &*self.ride.hill) {
                        if frame.cut {
                            self.camera_cut_needed = true;
                        }
                        self.last_view = View::from_replay(&frame);
                        self.last_snapshot = frame.snapshot.clone();
                        self.last_replay_frame = Some(frame);
                    }
                }
            }

            Screen::Pause => {
                // Exact pause: DO NOT step `self.ride` or mutate its remainder!
                let count = if cfg!(target_arch = "wasm32") { 7 } else { 8 };
                if actions.pause || actions.back {
                    self.apply_command(UiCommand::Resume);
                    return;
                }
                if actions.up {
                    self.pause_focus = (self.pause_focus + count - 1) % count;
                    self.play_ui(UiSound::Move);
                }
                if actions.down {
                    self.pause_focus = (self.pause_focus + 1) % count;
                    self.play_ui(UiSound::Move);
                }
                if actions.confirm {
                    match self.pause_focus {
                        0 => self.apply_command(UiCommand::Resume),
                        1 => self.apply_command(UiCommand::RestartRun),
                        2 => self.apply_command(UiCommand::EnterLookBack),
                        3 => self.apply_command(UiCommand::EnterReplay),
                        4 => self.apply_command(UiCommand::GoOverview),
                        5 => self.apply_command(UiCommand::ClearTracks),
                        6 => self.apply_command(UiCommand::OpenSettings),
                        _ => self.apply_command(UiCommand::Quit),
                    }
                }
            }

            Screen::Settings { return_to } => {
                // Keep live attract view gently animated only when opened from Title.
                if return_to == SettingsReturn::Title {
                    let pilot_input = self.attract.input(&self.last_snapshot, dt_clamped);
                    self.last_snapshot = self.ride.advance(dt_clamped, pilot_input);
                    self.last_view = self.camera.update(
                        &self.last_snapshot,
                        &*self.ride.hill,
                        dt_clamped,
                        InputFrame::default(),
                        DVec2::ZERO,
                    );
                }
                if actions.back {
                    self.apply_command(UiCommand::Back);
                    return;
                }
                const ROW_COUNT: usize = 15;
                if actions.up {
                    self.settings_focus = (self.settings_focus + ROW_COUNT - 1) % ROW_COUNT;
                    self.play_ui(UiSound::Move);
                }
                if actions.down {
                    self.settings_focus = (self.settings_focus + 1) % ROW_COUNT;
                    self.play_ui(UiSound::Move);
                }
                if actions.left || actions.right || actions.confirm {
                    let dir: i32 = if actions.left { -1 } else { 1 };
                    self.adjust_setting_row(self.settings_focus, dir);
                }
            }
        }
    }

    fn adjust_setting_row(&mut self, row: usize, dir: i32) {
        let step = 0.05 * dir as f32;
        match row {
            0 => {
                let all = [Assist::Raw, Assist::SkilledLegs, Assist::TrainingWheels];
                let i = all
                    .iter()
                    .position(|&a| a == self.settings.assist)
                    .unwrap_or(1);
                self.settings.assist = all[(i as i32 + dir).rem_euclid(3) as usize];
            }
            1 => {
                self.settings.scheme = match self.settings.scheme {
                    ControlScheme::ExtendFlex => ControlScheme::PopDrift,
                    ControlScheme::PopDrift => ControlScheme::ExtendFlex,
                };
            }
            2 => {
                let i = CameraPreset::ALL
                    .iter()
                    .position(|&c| c == self.settings.camera)
                    .unwrap_or(0);
                self.settings.camera = CameraPreset::ALL[(i as i32 + dir).rem_euclid(3) as usize];
                self.camera
                    .set_mode(CamMode::from_preset(self.settings.camera));
            }
            3 => {
                self.settings.fov = (self.settings.fov + 2.0 * dir as f32).clamp(42.0, 95.0);
            }
            4 => {
                self.settings.tier = match self.settings.tier {
                    GraphicsTier::High => GraphicsTier::Medium,
                    GraphicsTier::Medium => GraphicsTier::High,
                };
            }
            5 => self.settings.volumes.master = (self.settings.volumes.master + step).clamp(0., 1.),
            6 => self.settings.volumes.snow = (self.settings.volumes.snow + step).clamp(0., 1.),
            7 => self.settings.volumes.wind = (self.settings.volumes.wind + step).clamp(0., 1.),
            8 => {
                self.settings.volumes.ambience =
                    (self.settings.volumes.ambience + step).clamp(0., 1.)
            }
            9 => self.settings.volumes.ui = (self.settings.volumes.ui + step).clamp(0., 1.),
            10 => self.settings.rumble = (self.settings.rumble + step).clamp(0., 1.),
            11 => {
                self.settings.hud = match self.settings.hud {
                    HudMode::Off => HudMode::Minimal,
                    HudMode::Minimal => HudMode::Off,
                };
            }
            12 => self.settings.reduced_motion = !self.settings.reduced_motion,
            13 => self.settings.invert_look_y = !self.settings.invert_look_y,
            14 => self.settings.invert_look_x = !self.settings.invert_look_x,
            _ => return,
        }
        self.settings_dirty = true;
        self.sync_settings_to_subsystems();
        self.play_ui(UiSound::Move);
    }
}

fn active_weather_preset(presets: &[WeatherPreset], settings: &UserSettings) -> WeatherPreset {
    if settings.weather_index < presets.len() {
        presets[settings.weather_index].clone()
    } else {
        custom_weather(settings.custom_weather)
    }
}

fn build_setup(settings: &UserSettings, preset: &WeatherPreset) -> Setup {
    Setup {
        ski: settings.ski,
        scheme: settings.scheme,
        assist: settings.assist,
        wind: wind_from_preset(preset),
        seed: preset.seed,
    }
}

fn build_drop_infos(world: &World) -> Vec<DropInfo> {
    let valley_y = world.ground().iter().copied().fold(f32::INFINITY, f32::min) as f64;
    let mut infos: Vec<DropInfo> = world
        .drop_points()
        .iter()
        .enumerate()
        .map(|(i, dp)| {
            let s = world.surface(dp.position.x, dp.position.z);
            let pitch = s.dhdx.hypot(s.dhdz).atan().to_degrees().round() as i32;
            DropInfo {
                name: dp.name.clone(),
                elevation_m: dp.position.y.round() as i32,
                vertical_m: (dp.position.y - valley_y).max(0.0).round() as i32,
                pitch_deg: pitch,
                tagline: DROP_TAGLINES
                    .get(i)
                    .copied()
                    .unwrap_or("Alpine freeride face"),
                is_test_hill: false,
            }
        })
        .collect();
    infos.push(DropInfo {
        name: "Test Hill".into(),
        elevation_m: 220,
        vertical_m: 205,
        pitch_deg: 25,
        tagline: "Calibration lanes: groomed, powder, ice, crust, moguls, gully",
        is_test_hill: true,
    });
    infos
}

fn fallback_drop_infos() -> Vec<DropInfo> {
    let names = [
        "Summit Bowl",
        "North Couloir",
        "Spine Ridge",
        "Blue Amphitheatre",
        "Pillow Glades",
        "Piste Express",
    ];
    let mut infos: Vec<DropInfo> = names
        .iter()
        .enumerate()
        .map(|(i, name)| DropInfo {
            name: (*name).into(),
            elevation_m: 2800 - i as i32 * 40,
            vertical_m: 1180 - i as i32 * 40,
            pitch_deg: 32,
            tagline: DROP_TAGLINES[i],
            is_test_hill: false,
        })
        .collect();
    infos.push(DropInfo {
        name: "Test Hill".into(),
        elevation_m: 220,
        vertical_m: 205,
        pitch_deg: 25,
        tagline: "Calibration lanes: groomed, powder, ice, crust, moguls, gully",
        is_test_hill: true,
    });
    infos
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MemoryStorage;

    #[test]
    fn state_transitions_cover_full_flow_and_pause_is_exact() {
        let mut session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        assert_eq!(session.screen, Screen::Title);
        assert!(!session.wants_active_haptics());

        // Title -> Overview -> Drop In -> Skiing
        session.apply_command(UiCommand::GoOverview);
        assert_eq!(session.screen, Screen::Overview);
        assert!(!session.wants_active_haptics());

        session.settings.drop_index = 6; // Test Hill for fast unit test
        session.begin_drop_in();
        assert_eq!(session.screen, Screen::Skiing);
        assert!(session.wants_active_haptics());

        // Ski for 0.5 s
        let carve = InputFrame::from_axes(0.3, 0.1, 0.2, 0.0, Buttons::default());
        for _ in 0..30 {
            session.step_frame(1.0 / 60.0, carve, DVec2::ZERO, MenuActions::default());
        }
        let before_pause = session.ride.snapshot().clone();

        // Pause for 5 seconds of frames: simulation must NOT advance by even 1 tick!
        session.step_frame(
            1.0 / 60.0,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions {
                pause: true,
                ..Default::default()
            },
        );
        assert_eq!(session.screen, Screen::Pause);
        assert!(!session.wants_active_haptics());
        assert!(session.wants_paused_audio());

        for _ in 0..300 {
            session.step_frame(1.0 / 60.0, carve, DVec2::ZERO, MenuActions::default());
        }
        assert_eq!(session.ride.snapshot().tick, before_pause.tick);
        assert_eq!(session.ride.snapshot().pelvis, before_pause.pelvis);

        // Pause -> Settings -> Back -> Pause -> Resume
        session.apply_command(UiCommand::OpenSettings);
        assert_eq!(
            session.screen,
            Screen::Settings {
                return_to: SettingsReturn::Pause
            }
        );
        session.apply_command(UiCommand::Back);
        assert_eq!(session.screen, Screen::Pause);
        session.apply_command(UiCommand::Resume);
        assert_eq!(session.screen, Screen::Skiing);

        // Pin via InputFrame, ski on, return via hold RESTART
        session.step_frame(
            1.0 / 60.0,
            InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::SET_PIN),
            DVec2::ZERO,
            MenuActions::default(),
        );
        assert!(session.ride.pin().is_some());

        // Look-Back & Replay transitions
        session.apply_command(UiCommand::EnterLookBack);
        assert_eq!(session.screen, Screen::LookBack);
        assert!(!session.wants_active_haptics());
        let before_overlay = session.overlay;
        session.apply_command(UiCommand::CycleOverlay);
        assert_ne!(session.overlay, before_overlay);

        session.apply_command(UiCommand::EnterReplay);
        assert_eq!(session.screen, Screen::Replay);
        assert!(session.replay_player.is_some());
        session.step_frame(
            1.0 / 60.0,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        assert!(session.last_replay_frame.is_some());

        session.apply_command(UiCommand::ExitReplay);
        assert_eq!(session.screen, Screen::Skiing);

        // Settings persistence check
        let store = MemoryStorage::default();
        session.settings.fov = 65.0;
        session.settings_dirty = true;
        session.flush_settings(&store);
        assert_eq!(UserSettings::load(&store).fov, 65.0);
    }

    #[test]
    fn playback_survives_settings_refresh_and_presents_the_final_tick() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.ride.start_recording(None);
        let input = InputFrame::from_axes(0.45, 0.1, 0.8, 0.0, Buttons::POLE_PUSH);
        for _ in 0..5 {
            game.step_frame(0.02, input, DVec2::ZERO, MenuActions::default());
        }
        let expected = game.ride.snapshot().clone();
        let recording = game.ride.stop_recording().unwrap();
        let data = ron::to_string(&recording).unwrap();
        game.settings.scheme = ControlScheme::PopDrift;
        game.ride
            .start_playback(ron::from_str(&data).unwrap())
            .unwrap();
        while game.ride.is_playing_back() {
            game.sync_settings_to_subsystems();
            game.step_frame(
                0.033,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
        }
        assert_eq!(game.ride.snapshot().pelvis, expected.pelvis);
        assert_eq!(game.ride.snapshot(), &expected);
        assert_eq!(game.last_snapshot.pelvis, expected.pelvis);
    }

    #[test]
    fn cinematic_sampling_and_event_times_are_independent_of_redraws() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        for _ in 0..5 {
            game.step_frame(
                0.05,
                InputFrame {
                    buttons: Buttons::POLE_PUSH,
                    ..Default::default()
                },
                DVec2::ZERO,
                MenuActions::default(),
            );
        }
        let clip = game.replay_buffer.freeze_clip();
        assert_eq!(clip.snapshots.len(), 31);
        let pushes: Vec<_> = clip
            .events
            .iter()
            .filter(|e| e.event == SimEvent::PolePush)
            .collect();
        assert_eq!(pushes.len(), 1);
        assert_eq!(pushes[0].record_time, 0.001);
    }

    #[test]
    fn look_back_and_pause_do_not_repeat_pole_push() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.step_frame(
            0.01,
            InputFrame {
                buttons: Buttons::POLE_PUSH,
                ..Default::default()
            },
            DVec2::ZERO,
            MenuActions::default(),
        );
        assert!(game.last_snapshot.events.contains(&SimEvent::PolePush));
        for action in [
            MenuActions {
                look_back: true,
                ..Default::default()
            },
            MenuActions::default(),
            MenuActions {
                back: true,
                ..Default::default()
            },
            MenuActions {
                pause: true,
                ..Default::default()
            },
        ] {
            game.step_frame(0.01, Default::default(), DVec2::ZERO, action);
            assert!(game.last_snapshot.events.is_empty());
        }
    }

    #[test]
    fn menu_restart_cuts_history_and_dismisses_replay() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.step_frame(
            0.04,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        game.enter_replay();
        game.apply_command(UiCommand::RestartRun);
        assert!(game.replay_player.is_none() && game.last_replay_frame.is_none());
        assert_eq!(game.trail.points().last().unwrap().segment, 1);
        assert_eq!(
            game.replay_buffer
                .freeze_clip()
                .events
                .last()
                .unwrap()
                .event,
            SimEvent::Restart
        );
        assert_eq!(game.screen, Screen::Skiing);
    }

    #[test]
    fn restart_ring_stays_empty_after_one_restart_until_release() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let hold = InputFrame {
            buttons: Buttons::RESTART,
            ..Default::default()
        };
        for _ in 0..12 {
            game.step_frame(0.05, hold, DVec2::ZERO, MenuActions::default());
        }
        assert_eq!(game.restart_hold_progress, 0.0);
        game.step_frame(
            0.05,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        game.step_frame(0.05, hold, DVec2::ZERO, MenuActions::default());
        assert!(game.restart_hold_progress > 0.0);
    }

    #[test]
    fn recorded_run_survives_a_tuning_change() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.ride.start_recording(None);
        for _ in 0..4 {
            game.step_frame(
                0.05,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
        }
        let expected = game.ride.snapshot().pelvis;
        let rec = game.ride.stop_recording().unwrap();
        game.ride.sim_mut().unwrap().skier.tune.leg[1] -= 0.08;
        game.ride.start_playback(rec).unwrap();
        while game.ride.is_playing_back() {
            game.step_frame(
                0.05,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
        }
        assert_eq!(game.ride.snapshot().pelvis, expected);
    }

    #[test]
    fn held_menu_confirm_does_not_push_poles_after_drop() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::GoOverview);
        game.apply_command(UiCommand::SelectDrop(6));
        let enter = InputFrame {
            buttons: Buttons::POLE_PUSH,
            ..Default::default()
        };
        game.step_frame(
            0.01,
            enter,
            DVec2::ZERO,
            MenuActions {
                confirm: true,
                ..Default::default()
            },
        );
        game.step_frame(0.01, enter, DVec2::ZERO, MenuActions::default());
        assert!(!game.last_snapshot.events.contains(&SimEvent::PolePush));
        game.step_frame(
            0.01,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        game.step_frame(0.01, enter, DVec2::ZERO, MenuActions::default());
        assert!(game.last_snapshot.events.contains(&SimEvent::PolePush));
    }

    #[test]
    fn pin_survives_a_new_session_and_weather_change_on_same_hill() {
        let store = MemoryStorage::default();
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.step_frame(
            0.01,
            InputFrame {
                buttons: Buttons::SET_PIN,
                ..Default::default()
            },
            DVec2::ZERO,
            MenuActions::default(),
        );
        let pin = game.ride.pin().unwrap();
        game.flush_settings(&store);
        drop(game);
        let mut game = GameSession::new_sync(UserSettings::load(&store), false).unwrap();
        game.apply_command(UiCommand::SelectWeather(1));
        game.apply_command(UiCommand::DropTestHill);
        assert_eq!(game.ride.pin(), Some(pin));
    }

    #[test]
    fn settings_navigation_reaches_invert_x_and_applies_pointer_camera() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.step_frame(
            0.01,
            Default::default(),
            DVec2::ZERO,
            MenuActions {
                pause: true,
                ..Default::default()
            },
        );
        game.apply_command(UiCommand::OpenSettings);
        game.step_frame(
            0.01,
            Default::default(),
            DVec2::ZERO,
            MenuActions {
                up: true,
                ..Default::default()
            },
        );
        game.step_frame(
            0.01,
            Default::default(),
            DVec2::ZERO,
            MenuActions {
                confirm: true,
                ..Default::default()
            },
        );
        assert!(game.settings.invert_look_x);
        game.settings.camera = CameraPreset::First;
        game.apply_command(UiCommand::SaveSettings);
        assert_eq!(game.camera.mode, CamMode::from_preset(CameraPreset::First));
    }

    #[test]
    fn loading_ignores_stale_navigation_but_allows_quit() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let loading = Screen::Loading {
            next: PostLoadTarget::DropIn,
        };
        game.screen = loading;
        game.apply_command(UiCommand::DropTestHill);
        assert_eq!(game.screen, loading);
        game.apply_command(UiCommand::Quit);
        assert!(game.quit_requested);
    }
}
