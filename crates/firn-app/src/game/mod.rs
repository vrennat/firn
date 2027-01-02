//! Top-level game flow, state machine, attract pilot, map and replay,
//! and pause-exact session controller (SPEC section 14).

mod ashore;
mod attract;
mod carried;
mod commands;
mod company;
pub mod expedition;
pub mod finishes;
#[cfg(not(target_arch = "wasm32"))]
mod friend;
mod group;
pub(crate) mod hints;
mod history;
mod lifts;
pub mod loader;
pub mod lobby;
pub(crate) mod map;
mod menus;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod movie;
pub(crate) mod name;
pub use menus::{Confirm, Guide, MenuItem, Tone};
pub(crate) use menus::{OverviewOrigin, weather_sliders};
mod options;
pub(crate) mod photo;
pub mod places;
pub(crate) mod playback;
mod prefs;
pub mod race;
mod restart;
mod ridge;
pub use ridge::Encore;
pub(crate) use ridge::Results;
mod runs;
pub mod score;
mod setup;
mod skiing;
pub use prefs::Prefs;
pub use skiing::TURNED_OVER;
mod stats;
pub mod wardrobe;
use attract::AttractPilot;
pub(crate) use runs::build_drop_infos;
use runs::fallback_drop_infos;
use stats::Slide;
pub mod trail;

use crate::{
    audio::UiSound,
    camera::{Camera, Mode as CamMode, View},
    controls::MenuActions,
    options::{OptionId, OptionsTab},
    replay::{
        ReplayBuffer, ReplayConfig, ReplayFrame, ReplayPlayer, exit_free_orbit, next_shot,
        orbit_camera, prev_shot, scrub, scrub_delta, toggle_pause as replay_toggle_pause,
        toggle_slow_motion,
    },
    ride::{Ride, drop_spawn},
    settings::{
        CameraPreset, Settings as RenderSettings, Storage, TEST_HILL, TimeOfDay, UserSettings,
    },
    ui::prompts::PadStyle,
};
use firn_sim::{
    input::{Buttons, InputFrame},
    sim::Setup,
    ski::SkiPreset,
    skier::{Landed, SkierTuning},
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::SnowTuning,
    terrain::Terrain,
    test_hill::Lane,
    weather::{CustomWeather, WeatherPreset, custom as custom_weather, presets as weather_presets},
};
use firn_world::{Mountain, World, home};
use glam::{DVec2, DVec3};
use std::sync::Arc;

use loader::{LoadProgress, WorldLoader};
use trail::{LineOverlay, Trail};

/// Which screen to enter once an asynchronous mountain/weather load finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostLoadTarget {
    Title,
    Overview,
    DropIn,
}

/// Which screen Settings, Controls and the wardrobe return to on Back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnTo {
    Title,
    Overview,
    Pause,
}

/// Active screen in the game flow (SPEC section 14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Loading {
        next: PostLoadTarget,
    },
    Title,
    Together,
    Expedition,
    Overview,
    Skiing,
    MountainMap,
    Replay,
    Pause,
    Settings {
        return_to: ReturnTo,
    },
    /// Reference card for the skiing controls.
    Controls {
        return_to: ReturnTo,
    },
    /// Body, clothes and gear of the skier.
    Wardrobe {
        return_to: ReturnTo,
    },
}

impl Screen {
    /// Leave the same skiers and snow behind menus over the current run.
    pub(crate) fn pauses_run(self) -> bool {
        matches!(
            self,
            Self::Pause
                | Self::MountainMap
                | Self::Settings {
                    return_to: ReturnTo::Pause
                }
                | Self::Controls {
                    return_to: ReturnTo::Pause
                }
        )
    }
}

/// Changing focus leaves the selected equipment and light alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GearRow {
    #[default]
    Skis,
    Poles,
    Light,
}

/// The run is selected on the mountain map. Both setup tabs preview it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewTab {
    #[default]
    Conditions,
    GearAndLight,
}

impl OverviewTab {
    pub const ALL: [Self; 2] = [Self::Conditions, Self::GearAndLight];
    pub fn label(self) -> &'static str {
        match self {
            Self::Conditions => "Conditions",
            Self::GearAndLight => "Skis & light",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Conditions => Self::GearAndLight,
            Self::GearAndLight => Self::Conditions,
        }
    }
}

/// Fingerprint of the weather & snow tuning currently baked into the loaded `World`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WeatherKey {
    weather_index: usize,
    custom: CustomWeather,
    snow_tune: SnowTuning,
}

/// What the menus say about a drop.
#[derive(Clone, Debug)]
pub struct DropInfo {
    pub name: String,
    pub elevation_m: i32,
    pub vertical_m: i32,
    pub pitch_deg: i32,
    pub tagline: String,
    pub is_test_hill: bool,
    pub profile: Option<RunProfile>,
}

/// Centre line sampled once when the mountain loads. Distance is on the map.
#[derive(Clone, Debug)]
pub struct RunProfile {
    pub length_m: f64,
    /// Equally spaced samples, in metres above sea level.
    pub heights: [f32; 65],
}

/// Actions requested by clicking UI widgets (merged with gamepad/keyboard navigation).
#[derive(Clone, Debug, PartialEq)]
pub enum UiCommand {
    OpenAfterglow,
    Encore(Encore),
    None,
    NewExpedition,
    ExpeditionChoice(expedition::Choice),
    Visit(&'static str),
    OpenTogether,
    Together(lobby::Action),
    GoOverview,
    RideOnline,
    BigAir,
    /// Straight onto the Test Hill, for captures and tests.
    #[cfg(not(target_arch = "wasm32"))]
    DropTestHill,
    OpenSettings,
    #[cfg(not(target_arch = "wasm32"))]
    OpenReports,
    #[cfg(not(target_arch = "wasm32"))]
    OpenDownloadPage,
    /// The answer to the question of the first launch.
    #[cfg(not(target_arch = "wasm32"))]
    ShareReports(bool),
    OpenControls,
    SelectGuide(Guide),
    OpenWardrobe,
    Dress(wardrobe::Dress),
    ConfirmWardrobe,
    Back,
    /// Opens a confirmation dialog.
    Ask(Confirm),
    /// Picks one button in the open confirmation dialog by index.
    ChooseConfirm(usize),
    Quit,
    QuitToTitle,
    LeaveGroup,
    DropIn,
    ScoutDrop,
    ScoutFlyover,
    #[cfg(any(test, not(target_arch = "wasm32")))]
    SelectDrop(usize),
    SelectOverviewTab(OverviewTab),
    SelectWeather(usize),
    SelectSki(SkiPreset),
    SelectPoles(usize),
    PreviewPoles,
    SelectTimeOfDay(TimeOfDay),
    Pause,
    Resume,
    GetUp,
    RestartRun,
    Gondola,
    EnterMountainMap,
    MapRun(usize),
    MapSkier(u8),
    RideNearby(u8),
    MapStart,
    MapCentre,
    MapMark,
    ChooseReplay,
    PreviousRide(usize),
    EnterReplay,
    Photo(photo::Command),
    ClearTracks,
    ClearPin,
    UndoClearPin,
    CycleOverlay,
    ReplayTogglePause,
    ReplayToggleSlowMo,
    ReplayNextShot,
    ReplayPrevShot,
    ReplayToggleOrbit,
    ReplayRecenter,
    /// From the director's shots to the views to ski with, and back.
    ReplayNextView,
    ReplayScrub(f64),
    #[cfg(not(target_arch = "wasm32"))]
    ReplayNote,
    #[cfg(not(target_arch = "wasm32"))]
    ReplayTrim,
    #[cfg(not(target_arch = "wasm32"))]
    ReplaySaveClip,
    #[cfg(not(target_arch = "wasm32"))]
    ReplaySaveFullReplay,
    #[cfg(not(target_arch = "wasm32"))]
    ReplayShowClip,
    #[cfg(not(target_arch = "wasm32"))]
    ReplayCancelClip,
    ExitReplay,
    SaveSettings,
    SelectOptionsTab(OptionsTab),
    OptionChanged(OptionId),
    ToggleSettingsPreview,
    StepSetting {
        down: bool,
    },
    ResetOptions(OptionsTab),
    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    CopyFeel,
    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    DebugTools,
    RetryLoad,
}

/// Complete gameplay session owning the mountain, real `Sim`, camera, replay,
/// trail, settings, and UI navigation state.
pub struct GameSession {
    pub screen: Screen,
    pub expedition: Option<expedition::Expedition>,
    pub ride: Ride,
    pub camera: Camera,
    pub settings: UserSettings,
    pub render_cfg: RenderSettings,
    pub skier_tune: SkierTuning,
    pub snow_tune: SnowTuning,
    pub(crate) afterglow_open: bool,
    pub(crate) paused_ridge: Option<Box<crate::rhythm::Stage>>,
    /// The song on the paused ridge is over.
    pub(crate) results: Option<Box<Results>>,
    pub(crate) encore: Option<Encore>,
    pub replay_buffer: ReplayBuffer,
    history: history::History,
    #[cfg(not(target_arch = "wasm32"))]
    friend_track: friend::Track,
    /// What [`Screen::Replay`] shows. Empty on every other screen.
    pub(crate) replay: playback::Watching,
    pub(crate) photo: Option<photo::Photo>,
    pub trail: Trail,
    pub(crate) map: map::MountainMap,
    pub overlay: LineOverlay,
    pub last_snapshot: Snapshot,
    pub last_view: View,
    /// The live rig continues following the skier during a rear glance.
    forward_view: Option<View>,
    live_view: View,
    /// A replay entered from the pause menu must not silently resume skiing.
    playback_from_pause: bool,
    pub drop_infos: Vec<DropInfo>,
    pub weather_presets: Vec<WeatherPreset>,
    pub(crate) hints: hints::Hints,
    /// A click on Get up sends the same pulse as the Confirm button.
    get_up_requested: bool,
    pub transition_t: f32,
    pub status_banner: Option<(String, f32)>,
    pub camera_cut_needed: bool,
    /// What the run in progress has added up. A new one starts empty.
    pub segment: stats::Segment,
    pub quit_requested: bool,
    pub settings_dirty: bool,
    pub scout_from_overview: bool,
    pub menus: menus::Menus,
    /// An accidental removal can be undone until this pause menu closes.
    removed_pin: Option<firn_sim::sim::Spawn>,
    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    pub(crate) debug_tools: bool,
    /// Only the active setting over the scene. A paused run stays frozen.
    pub settings_preview: bool,
    /// Open confirmation dialog. It takes all input until answered.
    pub confirm: Option<Confirm>,
    /// True when `Screen::Controls` was opened from `Screen::Settings`.
    pub(crate) controls_from_settings: bool,
    /// Back from a run returns to the menu that opened the mountain.
    pub(crate) overview_return: OverviewOrigin,
    /// Clock and poles of the race courses here, if there are any.
    pub race: race::RaceDay,
    /// Ski-through finish portal crossings and non-blocking arrival feedback.
    pub finishes: finishes::FinishTracker,
    /// There while [`Screen::Wardrobe`] is.
    pub wardrobe: Option<Box<wardrobe::Wardrobe>>,
    pub(crate) name_editor: Option<name::Editor>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) archive: Option<crate::reports::Archive>,
    /// Waits for the title and stays until it is answered.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) question: Option<crate::reports::Question>,
    /// The player does not want to share, and that could not be saved yet.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) no_unsaved: bool,
    /// Smoothed frames per second, measured by the window loop.
    pub fps: f32,
    /// True while the native feedback note box is open (freezes gameplay & network pose sending like Pause).
    pub note_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub pacing: Option<crate::pace::Report>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) pilot_wait: f64,
    /// What to say about the other player. None without `--host` or `--join`.
    pub company: Option<crate::net::Company>,
    pub lobby: lobby::Lobby,
    // Internals
    /// One final loading frame to upload the hill before the first view.
    pub(crate) preparing: bool,
    loader: Option<WorldLoader>,
    weather_key: Option<WeatherKey>,
    attract: AttractPilot,
    cached_world: Option<loader::Loaded>,
    ui_sounds: Vec<UiSound>,
    replay_cfg: ReplayConfig,
    load_error: Option<String>,
    menu_buttons: Buttons,
    menu_space: bool,
    pad_style: PadStyle,
    controller_name: Option<String>,
    pub(crate) queued: playback::Queued,
    last_mark_record_time: f64,
}

impl GameSession {
    /// Creates a new interactive session starting on the non-blocking Loading
    /// screen so the window opens immediately while the mountain loads/generates.
    pub fn new_async(settings: UserSettings) -> Self {
        let mut session = Self::with_test_hill(settings.sanitized());
        session.start_loading();
        // The models for the list take a moment. Have them ready.
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(places::places);
        session.screen = Screen::Loading {
            next: PostLoadTarget::Title,
        };
        session.transition_t = 0.0;
        session
    }

    // Interactive loading and headless scenarios start with identical
    // controls, presentation and replay state.
    fn with_test_hill(settings: UserSettings) -> Self {
        let weather_presets = weather_presets();
        let snow_tune = SnowTuning::default();
        let skier_tune = SkierTuning::default();
        let replay_cfg =
            ReplayConfig::from_ron(crate::replay::DEFAULT_REPLAY_RON).unwrap_or_default();

        let setup = build_setup(
            &settings,
            &active_weather_preset(&weather_presets, &settings),
        );
        let ride =
            Ride::real_test_hill(Lane::Groomed, setup, skier_tune.clone(), snow_tune.clone());
        let last_snapshot = ride.snapshot().clone();
        let drop_infos = fallback_drop_infos(settings.mountain());
        let mut session = Self {
            screen: Screen::Title,
            expedition: None,
            ride,
            camera: Camera::default(),
            settings,
            render_cfg: RenderSettings::default(),
            skier_tune,
            snow_tune,
            afterglow_open: false,
            paused_ridge: None,
            results: None,
            encore: None,
            replay_buffer: ReplayBuffer::for_skiing(&replay_cfg),
            history: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            friend_track: Default::default(),
            replay: Default::default(),
            photo: None,
            trail: Trail::default(),
            map: Default::default(),
            overlay: LineOverlay::Speed,
            last_snapshot,
            last_view: View::default(),
            forward_view: None,
            live_view: View::default(),
            playback_from_pause: false,
            drop_infos,
            weather_presets,
            hints: Default::default(),
            get_up_requested: false,
            transition_t: 1.0,
            status_banner: None,
            camera_cut_needed: true,
            segment: Default::default(),
            quit_requested: false,
            settings_dirty: false,
            scout_from_overview: false,
            menus: Default::default(),
            removed_pin: None,
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            debug_tools: false,
            settings_preview: false,
            confirm: None,
            controls_from_settings: false,
            overview_return: OverviewOrigin::default(),
            race: race::RaceDay::default(),
            finishes: finishes::FinishTracker::default(),
            wardrobe: None,
            name_editor: None,
            #[cfg(not(target_arch = "wasm32"))]
            archive: None,
            #[cfg(not(target_arch = "wasm32"))]
            question: None,
            #[cfg(not(target_arch = "wasm32"))]
            no_unsaved: false,
            fps: 0.0,
            note_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            pacing: None,
            #[cfg(not(target_arch = "wasm32"))]
            pilot_wait: 0.,
            company: None,
            lobby: Default::default(),
            preparing: false,
            loader: None,
            weather_key: None,
            attract: AttractPilot::default(),
            cached_world: None,
            ui_sounds: Vec::new(),
            replay_cfg,
            load_error: None,
            menu_buttons: Buttons::default(),
            menu_space: false,
            pad_style: PadStyle::Xbox,
            controller_name: None,
            queued: Default::default(),
            last_mark_record_time: 0.0,
        };
        session.sync_settings_to_subsystems();
        session
    }

    /// Creates a synchronously loaded session (for headless scenarios and tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_sync(settings: UserSettings, use_mountain: bool) -> Result<Self, String> {
        let mut session = Self::with_test_hill(settings.sanitized());
        if use_mountain {
            let mountain = session.settings.mountain().unwrap_or(home());
            let world =
                loader::load_or_build(mountain, &session.active_weather(), &session.snow_tune)?;
            session.install_world(world);
        }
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
        Some((
            self.ride.hill.world()?.mountain().seed,
            self.weather_key.clone()?,
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn rebake(&mut self) {
        let preset = self.active_weather();
        if let Some(world) = self.ride.world_mut() {
            world.apply_conditions(&preset, &self.snow_tune);
            self.weather_key = Some(WeatherKey {
                weather_index: self.settings.run.weather_index,
                custom: self.settings.run.custom_weather,
                snow_tune: self.snow_tune.clone(),
            });
        }
    }

    fn live_setup(&self, preset: &WeatherPreset) -> Setup {
        let mut setup = build_setup(&self.settings, preset);
        // A player's solo light must not put a working groomer on a public slope.
        if self.lobby.shared {
            setup.night_shift = false;
        }
        setup
    }

    pub fn active_weather(&self) -> WeatherPreset {
        if let Some(e) = &self.expedition {
            return e.weather();
        }
        active_weather_preset(&self.weather_presets, &self.settings)
    }

    pub fn load_progress(&self) -> LoadProgress {
        self.loader
            .as_ref()
            .map(WorldLoader::progress)
            .unwrap_or_default()
    }

    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// Updates the connected controller's display name and prompt glyph style.
    /// Pass `None` when no controller is connected.
    pub fn set_controller(&mut self, name: Option<&str>, style: PadStyle) {
        self.pad_style = style;
        match name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(n) => {
                if self.controller_name.as_deref() != Some(n) {
                    self.controller_name = Some(n.to_owned());
                }
            }
            None => self.controller_name = None,
        }
    }

    pub fn pad_style(&self) -> PadStyle {
        self.pad_style
    }

    pub fn controller_name(&self) -> Option<&str> {
        let name = self.controller_name.as_deref()?;
        Some(if self.note_open { "Controller" } else { name })
    }

    pub fn drain_ui_sounds(&mut self) -> Vec<UiSound> {
        std::mem::take(&mut self.ui_sounds)
    }

    pub fn take_camera_cut(&mut self) -> bool {
        std::mem::replace(&mut self.camera_cut_needed, false)
    }

    /// Drains spray parcels queued for the renderer (live skiing or replay),
    /// returning `(clear_existing_particles, parcels_with_sim_time)`.
    pub fn take_pending_spray(&mut self) -> (bool, Vec<(f64, firn_sim::snow::Thrown)>) {
        let clear = std::mem::take(&mut self.queued.clear);
        let items = std::mem::take(&mut self.queued.spray);
        (clear, items)
    }

    /// Drains the ski marks a replay has made since the last call. After a jump
    /// these are all of its marks so far, along with new snow.
    pub fn take_pending_marks(&mut self) -> Vec<firn_sim::snow::SkiMark> {
        std::mem::take(&mut self.queued.marks)
    }

    /// The skier on screen may be riding through the past.
    pub(crate) fn audible_sluff(&self) -> Option<&firn_sim::snow::Sluff> {
        if self.screen == Screen::Replay {
            self.replay.tiles.as_ref().map(|tiles| &tiles.sluff)
        } else {
            self.ride.sim().map(|sim| &sim.tiles.sluff)
        }
    }

    /// Active replay-local snow tiles while in `Screen::Replay`, or `None` when
    /// live simulation snow should be rendered.
    #[cfg(test)]
    pub fn replay_tiles(&self) -> Option<&firn_sim::snow::SnowTiles> {
        self.replay.tiles.as_ref()
    }

    /// Records live-run marks drained after rendering with timestamps spread
    /// across the frame's physics span so slow-mo replay stays continuous.
    pub fn record_live_marks(&mut self, marks: &[firn_sim::snow::SkiMark]) {
        let t0 = self.last_mark_record_time;
        let t1 = self.replay_buffer.record_time();
        self.replay_buffer.record_marks_span(t0, marks);
        self.last_mark_record_time = t1;
    }

    /// The camera can still move while the skiers and snow stay put.
    pub(crate) fn holds_skiers(&self) -> bool {
        self.note_open || self.photo.is_some() || self.screen.pauses_run()
    }

    /// Counts a frame that came `dt` seconds after the last one.
    pub(crate) fn count_frame(&mut self, dt: f64) {
        if dt > 0.0 {
            let sample = 1.0 / dt as f32;
            let alpha = 1.0 - (-dt * 5.0).exp() as f32;
            self.fps = if self.fps <= 0.0 {
                sample
            } else {
                self.fps + (sample - self.fps) * alpha
            };
        }
    }

    /// Keep render scale, spray and flake budgets stable across still frames.
    pub(crate) fn holds_detail(&self) -> bool {
        self.holds_skiers()
            || self.screen == Screen::Replay
                && self
                    .replay
                    .player
                    .as_ref()
                    .is_none_or(ReplayPlayer::is_paused)
    }

    /// True only during active live skiing (not pause, menus, replay, map, or scout).
    pub fn wants_active_haptics(&self) -> bool {
        self.screen == Screen::Skiing && self.camera.mode != CamMode::Scout
    }

    /// In a race, or on the way down to a song.
    pub fn seconds_count(&self) -> bool {
        self.race.on().is_some() || matches!(self.ride.hill, crate::ride::Hill::Descent(_))
    }

    /// Skiing with nothing under the skis.
    pub fn aloft(&self) -> bool {
        let s = &self.last_snapshot;
        let light = s.skis.iter().all(|k| k.load < 1.0) && s.grind.stance == 0.0;
        self.wants_active_haptics()
            && (s.mode == SkierMode::Airborne || s.mode == SkierMode::Skiing && light)
    }

    /// Off the snow for long enough to come round in a flip. Over a roll a brake stays a
    /// brake.
    pub fn soaring(&self) -> bool {
        const LONG: f64 = 1.1;
        self.aloft()
            && self.ride.sim().is_some_and(|sim| {
                let left = sim.skier.control.flight.left;
                sim.skier.ride.flight().map_or(left, |[_, left]| left) > LONG
            })
    }

    /// Only a running simulation or playing replay supplies fresh world audio.
    pub fn wants_paused_audio(&self) -> bool {
        if self.photo.is_some() {
            true
        } else if self.screen == Screen::Replay {
            self.replay
                .player
                .as_ref()
                .is_none_or(ReplayPlayer::is_paused)
        } else {
            !self.wants_active_haptics()
        }
    }

    /// Whether this run came to its end, on the race course or at the bottom.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn reached_finish(&self) -> bool {
        self.race.result().is_some() || self.finishes.arrival().is_some_and(|a| a.is_target)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn asks_to_share(&self) -> bool {
        self.question.is_some() && self.screen == Screen::Title
    }

    /// Take the settings the player should find at the next launch. A run
    /// preview or a friend's choice of mountain must never replace their own.
    pub(crate) fn take_settings(&mut self) -> Option<UserSettings> {
        if !self.settings_dirty {
            return None;
        }
        self.settings = self.settings.clone().sanitized();
        let mut saved = self.settings.clone();
        if let Some(run) = &self.overview_return.run {
            run.keep_run(&mut saved);
        }
        if self.lobby.seat.is_some() || self.lobby.group.is_some() {
            self.lobby.restore_solo(&mut saved);
        }
        self.settings_dirty = false;
        Some(saved)
    }

    pub(crate) fn settings_saved(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            log::warn!("failed to save settings: {e}");
            // A newer schema cannot become writable by retrying this build.
            // A successful older write must not clear a more recent change.
            self.settings_dirty |= self.settings.schema_version <= 1;
        }
    }

    /// Saves settings via `storage` whenever modified.
    pub fn flush_settings(&mut self, storage: &dyn Storage) {
        if let Some(saved) = self.take_settings() {
            self.settings_saved(saved.save(storage));
        }
    }

    /// Pushes `UserSettings`, active weather, and time-of-day into `render_cfg`,
    /// `camera`, and the live `Sim.setup`.
    pub fn sync_settings_to_subsystems(&mut self) {
        self.settings.run.time_of_day.apply(&mut self.render_cfg);
        self.settings.picture.tier.apply(&mut self.render_cfg);
        self.render_cfg.graphics = self.settings.picture.graphics;
        self.settings.picture.resolution.apply(&mut self.render_cfg);
        self.light_wardrobe();

        self.camera.user_fov = Some(f64::from(self.settings.view.fov));
        self.camera.reduced_motion = self.settings.ui.reduced_motion;
        self.camera.shake = f64::from(self.settings.view.camera_shake);
        self.camera.curve = f64::from(self.settings.view.lens_curve);
        self.render_cfg.glass = if self.settings.ui.reduced_motion {
            0.0
        } else {
            self.settings.view.lens_snow
        };
        if let Some(player) = &mut self.replay.player {
            player.set_reduced_motion(self.settings.ui.reduced_motion);
        }
        if self.ride.is_playing_back() || self.overview_return.run.is_some() {
            return;
        }
        let preset = self.active_weather();
        let next = if self.expedition.is_some() {
            Setup::in_weather(self.settings.ski, &preset)
        } else {
            self.live_setup(&preset)
        };
        let weather = |s: &Setup| (s.wind, s.gusts, s.sky, s.night_shift);
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.is_recording()
            && (self.ride.sim()).is_some_and(|s| weather(&s.setup) != weather(&next))
        {
            self.ride.stop_recording();
            self.show_banner("Recording ended before settings changed", 2.0);
        }
        self.ride.set_night_shift(next.night_shift);
        if let Some(sim) = self.ride.sim_mut() {
            (
                sim.setup.wind,
                sim.setup.gusts,
                sim.setup.sky,
                sim.setup.night_shift,
            ) = weather(&next);
        }
    }

    fn set_screen(&mut self, next: Screen) {
        if self.screen != next {
            self.afterglow_open = false;
            self.end_glance();
            if !matches!(next, Screen::Replay | Screen::Pause) {
                self.menus.replay_parent = None;
            }
            if self.screen == Screen::Pause {
                self.removed_pin = None;
            }
            if self.screen == Screen::Replay {
                self.end_ridge_capture();
                self.replay = Default::default();
                self.queued.start_over();
            }
            if matches!(self.screen, Screen::Wardrobe { .. }) {
                self.leave_wardrobe();
                self.sync_settings_to_subsystems();
            }
            self.get_up_requested = false;
            if next != Screen::MountainMap {
                self.map.ascent = None;
            }
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            {
                self.debug_tools = false;
            }
            self.map.unloading = false;
            self.screen = next;
            self.name_editor = None;
            self.settings_preview = false;
            self.confirm = None;
            self.transition_t = if self.settings.ui.reduced_motion {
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

    /// Changes master volume from the global quick keys and says so on screen.
    pub fn nudge_master_volume(&mut self, delta: f32) {
        let volume = &mut self.settings.volumes.master;
        *volume = (*volume + delta).clamp(0.0, 1.0);
        let percent = *volume * 100.0;
        self.settings_dirty = true;
        self.show_banner(format!("Volume {percent:.0}%"), 1.2);
    }

    /// Pauses a live run. Does nothing on any other screen.
    fn pause(&mut self) -> bool {
        if self.screen != Screen::Skiing || self.scout_from_overview {
            return false;
        }
        self.menus.pause_focus = 0;
        self.play_ui(UiSound::Back);
        self.set_screen(Screen::Pause);
        true
    }

    /// The window lost focus.
    pub fn focus_lost(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if (self.lobby.mountain_requested()
            && (self.lobby.seat.is_none() || matches!(self.screen, Screen::Loading { .. })))
            || (self.lobby.invited()
                && matches!(
                    self.screen,
                    Screen::Loading {
                        next: PostLoadTarget::DropIn
                    }
                ))
        {
            self.lobby.pause_on_drop = true;
        }
        self.pause();
    }

    /// The controller being used to ski disappeared.
    pub fn controller_lost(&mut self) {
        if self.pause() {
            self.show_banner("Controller disconnected", 3.0);
        }
    }

    /// Says once that a no to sharing could not be saved. The help of the
    /// setting says so for as long as it lasts.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sharing_unsaved(&mut self, unsaved: bool) {
        if unsaved && !self.no_unsaved {
            self.show_banner("Nothing is shared, but your choice could not be saved.", 6.);
        }
        self.no_unsaved = unsaved;
    }

    fn show_banner(&mut self, msg: impl Into<String>, secs: f32) {
        self.status_banner = Some((msg.into(), secs));
    }

    /// Advances the entire session by one frame (`dt` seconds).
    ///
    /// Guarantees **pause exactness**: while in `Screen::Pause` (or `Settings`
    /// opened from Pause), zero simulation ticks run and `Ride` remainder is
    /// completely untouched.
    pub fn step_frame(&mut self, dt: f64, input: InputFrame, look: DVec2, actions: MenuActions) {
        self.step_with_skiers(dt, input, look, actions, None);
    }

    pub(crate) fn step_with_skiers(
        &mut self,
        dt: f64,
        input: InputFrame,
        look: DVec2,
        actions: MenuActions,
        locals: Option<&mut crate::net::local::Locals>,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.archive.is_some() || self.asks_to_share() {
            return;
        }
        let dt_clamped = dt.clamp(0.0, 0.05);
        if let Some((_, t)) = &mut self.status_banner {
            *t -= dt_clamped as f32;
            if *t <= 0.0 {
                self.status_banner = None;
            }
        }
        if self.photo.is_some() {
            self.step_photo(dt_clamped, input, look, actions);
            return;
        }
        // A retained pose can span many redraws. Events belong to one frame.
        self.last_snapshot.events.clear();
        // Shared menu/ski buttons (A, X, Y, Enter and Space) must be
        // released after navigation before they can act on the skier.
        if self.screen != Screen::Skiing || self.scout_from_overview {
            self.menu_buttons = input.buttons;
            self.menu_space =
                actions.confirm && input.go == u16::MAX || self.menu_space && input.go != 0;
        } else {
            self.menu_space &= input.body != 0;
        }
        self.menu_buttons.0 &= input.buttons.0;
        if self.settings.ui.reduced_motion {
            self.transition_t = 1.0;
        } else {
            self.transition_t = (self.transition_t + dt_clamped as f32 * 5.2).min(1.0);
        }

        // The scene behind a dialog keeps moving, but only the dialog hears input.
        let (actions, input, look) = if self.confirm.is_some() {
            self.step_confirm(actions);
            (MenuActions::default(), InputFrame::default(), DVec2::ZERO)
        } else {
            (actions, input, look)
        };
        // Space doubles as menu confirm but controls elevation or zoom in camera views.
        // Enter and pad A also set POLE_PUSH, even with a trigger held.
        let camera_confirm =
            actions.confirm && (input.go != u16::MAX || input.buttons.has(Buttons::POLE_PUSH));
        // InputFrame::go() combines the trigger with a pole push. On the map
        // and in orbit, holding Confirm must not zoom after the button edge.
        let mut input = input;
        if matches!(self.screen, Screen::MountainMap | Screen::Replay) {
            input.buttons.0 &= !Buttons::POLE_PUSH.0;
        }

        match self.screen {
            Screen::Loading { next } => self.step_loading(next),
            Screen::Expedition => self.step_expedition(actions),
            Screen::Title => self.step_title(dt_clamped, actions),
            Screen::Together => self.step_together(actions),
            Screen::Overview => self.step_overview(dt_clamped, look, actions),
            Screen::Skiing => {
                self.step_skiing(dt_clamped, input, look, actions, camera_confirm, locals)
            }
            Screen::MountainMap => self.step_map(dt_clamped, input, look, actions, camera_confirm),
            Screen::Pause | Screen::Replay
                if !self.replay.playback.exporting()
                    && self.results.as_ref().is_none_or(|r| r.settled())
                    && (actions.photo.open
                        || self.screen == Screen::Replay && actions.photo.pad_down) =>
            {
                self.frame_photo(photo::Command::Open);
            }
            Screen::Replay => self.step_replay(dt_clamped, input, look, actions, camera_confirm),
            Screen::Pause => {
                if self.results_ready(dt_clamped, &actions) {
                    self.step_pause(actions);
                }
            }
            Screen::Settings { return_to } => {
                // Apply the selected lens before drawing the title skier.
                // Otherwise the camera cut lands on the previous view.
                self.step_settings(actions);
                self.step_backdrop(return_to, dt_clamped);
            }
            Screen::Controls { return_to } => {
                self.step_backdrop(return_to, dt_clamped);
                if actions.back || actions.confirm {
                    self.apply_command(UiCommand::Back);
                } else if actions.tab_next || actions.right || actions.down {
                    self.apply_command(UiCommand::SelectGuide(self.menus.guide.adjacent(true)));
                } else if actions.tab_prev || actions.left || actions.up {
                    self.apply_command(UiCommand::SelectGuide(self.menus.guide.adjacent(false)));
                }
            }
            Screen::Wardrobe { .. } => self.step_wardrobe(dt_clamped, look, actions),
        }
        if let Some(photo) = &mut self.photo {
            photo.release_first(input, look);
        }
    }
}

impl WeatherKey {
    /// The weather this names.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn preset(&self) -> WeatherPreset {
        let settings = UserSettings {
            run: crate::game::Prefs {
                weather_index: self.weather_index,
                custom_weather: self.custom,
                ..Default::default()
            },
            ..UserSettings::default()
        };
        active_weather_preset(&firn_sim::weather::presets(), &settings)
    }
}

fn active_weather_preset(presets: &[WeatherPreset], settings: &UserSettings) -> WeatherPreset {
    if settings.run.weather_index < presets.len() {
        presets[settings.run.weather_index].clone()
    } else {
        custom_weather(settings.run.custom_weather)
    }
}

/// On a race course the air is still and the sky stays as it is. A head wind takes
/// 10 km/h off a slalom run, and times only mean something in the same weather.
fn still_air(settings: &UserSettings) -> bool {
    settings.mountain().is_some_and(|m| {
        m.courses
            .iter()
            .any(|c| c.plan.drop == settings.run.drop_index)
    })
}

fn build_setup(settings: &UserSettings, preset: &WeatherPreset) -> Setup {
    let mut setup = Setup::in_weather(settings.ski, preset);
    setup.night_shift = settings.run.time_of_day == TimeOfDay::Night;
    setup.pack = crate::character::people::has_pack(&settings.look);
    // Every drop has its own squalls, and the same again on the next try.
    let place: u64 = settings.run.place.bytes().map(u64::from).sum();
    setup.seed += 16 * place + settings.run.drop_index as u64;
    if still_air(settings) {
        setup.wind = DVec3::ZERO;
        setup.sky.change = 0.0;
    }
    setup
}

#[cfg(test)]
mod tests;
