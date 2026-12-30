//! Top-level game flow, state machine, attract pilot, map and replay,
//! and pause-exact session controller (SPEC section 14).

mod attract;
mod commands;
mod company;
pub mod expedition;
pub mod finishes;
mod group;
pub(crate) mod hints;
mod lifts;
pub mod loader;
pub mod lobby;
pub(crate) mod map;
mod menus;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod movie;
pub use menus::{Confirm, Guide, MenuItem, Tone};
pub(crate) use menus::{OverviewOrigin, weather_sliders};
pub(crate) mod photo;
pub mod places;
pub(crate) mod playback;
pub mod race;
mod runs;
mod skiing;
pub use skiing::TURNED_OVER;
mod stats;
pub mod wardrobe;
use attract::AttractPilot;
use runs::fallback_drop_infos;
use stats::{RunStats, Slide};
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
    skier::{Landed, SkierTuning, Trick},
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::SnowTuning,
    terrain::Terrain,
    test_hill::Lane,
    weather::{CustomWeather, WeatherPreset, custom as custom_weather, presets as weather_presets},
};
use firn_world::{Mountain, World, mountains};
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
    /// Legacy mountains, parks and practice.
    Places,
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

/// Active category filter inside the Mountains / Places screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacesTab {
    #[default]
    All,
    Mountains,
    Parks,
}

impl PlacesTab {
    pub const ALL: [Self; 3] = [Self::All, Self::Mountains, Self::Parks];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Mountains => "Mountains",
            Self::Parks => "Parks",
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::All => Self::Parks,
            Self::Mountains => Self::All,
            Self::Parks => Self::Mountains,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Mountains,
            Self::Mountains => Self::Parks,
            Self::Parks => Self::All,
        }
    }

    pub fn matches(self, place: &places::Place) -> bool {
        if place.id == firn_world::HOME {
            return false;
        }
        match self {
            Self::All => true,
            Self::Mountains => place.kind == "MOUNTAIN",
            Self::Parks => place.kind == "PARK",
        }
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
            Self::DropPoint => "Runs",
            Self::Conditions => "Conditions",
            Self::GearAndLight => "Skis & light",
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
    /// Authored difficulty is available for terrain park lanes.
    pub level: Option<firn_world::park::parts::Level>,
    /// Equally spaced samples, in metres above sea level.
    pub heights: [f32; 65],
}

/// Actions requested by clicking UI widgets (merged with gamepad/keyboard navigation).
#[derive(Clone, Debug, PartialEq)]
pub enum UiCommand {
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    OpenAfterglow,
    None,
    NewExpedition,
    ExpeditionChoice(expedition::Choice),
    GoHome,
    OpenTogether,
    Together(lobby::Action),
    GoPlaces,
    SelectPlacesTab(PlacesTab),
    SelectPlace(usize),
    /// Goes to the place in focus.
    ChoosePlace,
    /// Goes to the place in focus and picks a specific drop on it.
    ChoosePlaceDrop(usize),
    GoOverview,
    GoParks,
    /// Straight onto the Test Hill, for captures and tests.
    #[cfg(not(target_arch = "wasm32"))]
    DropTestHill,
    OpenSettings,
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
    DropIn,
    ScoutDrop,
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
    ReplaySaveClip,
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
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    pub(crate) afterglow_open: bool,
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    pub(crate) paused_ridge: Option<Box<crate::rhythm::Stage>>,
    pub replay_buffer: ReplayBuffer,
    pub replay_player: Option<ReplayPlayer>,
    pub(crate) playback: playback::Playback,
    pub(crate) photo: Option<photo::Photo>,
    pub last_replay_frame: Option<ReplayFrame>,
    pub trail: Trail,
    pub(crate) map: map::MountainMap,
    pub overlay: LineOverlay,
    pub last_snapshot: Snapshot,
    pub last_view: View,
    /// The live rig continues following the skier during a rear glance.
    forward_view: Option<View>,
    /// In a replay, the skier's own camera. None shows the director's shots.
    pub replay_camera: Option<Camera>,
    live_view: View,
    /// A replay entered from the pause menu must not silently resume skiing.
    playback_from_pause: bool,
    pub drop_infos: Vec<DropInfo>,
    pub weather_presets: Vec<WeatherPreset>,
    pub(crate) hints: hints::Hints,
    pub restart_hold_progress: f32,
    pub crash_timer: f64,
    /// A click on Get up sends the same pulse as the Confirm button.
    get_up_requested: bool,
    pub transition_t: f32,
    pub status_banner: Option<(String, f32)>,
    /// The last trick and how long its line still shows, s.
    pub trick_note: Option<(Trick, Landed, f32)>,
    pub slide: Option<Slide>,
    pub camera_cut_needed: bool,
    pub quit_requested: bool,
    pub settings_dirty: bool,
    pub scout_from_overview: bool,
    // Menu focus indices for seamless gamepad/keyboard navigation
    pub title_focus: usize,
    /// Counts in `places()`.
    pub places_focus: usize,
    pub places_tab: PlacesTab,
    pub overview_tab: OverviewTab,
    pub parks_only: bool,
    pub(crate) gear_row: GearRow,
    /// 0 selects the custom preset, 1 the seed, 2..=7 its sliders.
    pub(crate) custom_focus: usize,
    /// Set when keys or the pad move the focus, so the list scrolls to it.
    pub(crate) scroll_to_focus: bool,
    pub pause_focus: usize,
    /// An accidental removal can be undone until this pause menu closes.
    removed_pin: Option<firn_sim::sim::Spawn>,
    pub options_tab: OptionsTab,
    pub options_focus: usize,
    /// Only the active setting over the scene. A paused run stays frozen.
    pub settings_preview: bool,
    /// Open confirmation dialog. It takes all input until answered.
    pub confirm: Option<Confirm>,
    /// Focused button index in the open confirmation dialog.
    pub confirm_choice: usize,
    /// True when `Screen::Controls` was opened from `Screen::Settings`.
    pub(crate) controls_from_settings: bool,
    pub(crate) guide: Guide,
    /// Back from a run returns to the menu that opened the mountain.
    pub(crate) overview_return: OverviewOrigin,
    pub stats: RunStats,
    /// Clock and poles of the race courses here, if there are any.
    pub race: race::RaceDay,
    /// Ski-through finish portal crossings and non-blocking arrival feedback.
    pub finishes: finishes::FinishTracker,
    /// One-shot alpine arrival bell trigger for audio.
    finish_chime: bool,
    /// There while [`Screen::Wardrobe`] is.
    pub wardrobe: Option<Box<wardrobe::Wardrobe>>,
    /// Smoothed frames per second, measured by the window loop.
    pub fps: f32,
    /// True while the native feedback note box is open (freezes gameplay & network pose sending like Pause).
    pub note_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub pacing: Option<crate::pace::Report>,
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
    pending_spray: Vec<(f64, firn_sim::snow::Thrown)>,
    clear_spray_needed: bool,
    replay_spray_cursor: Option<(u32, f64)>,
    pending_marks: Vec<firn_sim::snow::SkiMark>,
    pub(crate) replay_tiles: Option<firn_sim::snow::SnowTiles>,
    replay_marks_cursor: Option<(u32, f64)>,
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
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            afterglow_open: false,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            paused_ridge: None,
            replay_buffer: ReplayBuffer::new(&replay_cfg),
            replay_player: None,
            playback: Default::default(),
            photo: None,
            last_replay_frame: None,
            trail: Trail::default(),
            map: Default::default(),
            overlay: LineOverlay::Speed,
            last_snapshot,
            last_view: View::default(),
            forward_view: None,
            replay_camera: None,
            live_view: View::default(),
            playback_from_pause: false,
            drop_infos,
            weather_presets,
            hints: Default::default(),
            restart_hold_progress: 0.0,
            crash_timer: 0.0,
            get_up_requested: false,
            transition_t: 1.0,
            status_banner: None,
            trick_note: None,
            slide: None,
            camera_cut_needed: true,
            quit_requested: false,
            settings_dirty: false,
            scout_from_overview: false,
            title_focus: 0,
            places_focus: 0,
            places_tab: PlacesTab::All,
            overview_tab: OverviewTab::DropPoint,
            parks_only: false,
            gear_row: GearRow::Skis,
            pause_focus: 0,
            removed_pin: None,
            options_tab: OptionsTab::default(),
            options_focus: 0,
            settings_preview: false,
            confirm: None,
            confirm_choice: 0,
            controls_from_settings: false,
            guide: Guide::default(),
            overview_return: OverviewOrigin::Places,
            race: race::RaceDay::default(),
            finishes: finishes::FinishTracker::default(),
            finish_chime: false,
            stats: RunStats::default(),
            wardrobe: None,
            fps: 0.0,
            note_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            pacing: None,
            company: None,
            lobby: Default::default(),
            custom_focus: 0,
            scroll_to_focus: false,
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
            pending_spray: Vec::new(),
            clear_spray_needed: false,
            replay_spray_cursor: None,
            pending_marks: Vec::new(),
            replay_tiles: None,
            replay_marks_cursor: None,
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
            let mountain = session.settings.mountain().unwrap_or(&mountains()[0]);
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
                weather_index: self.settings.weather_index,
                custom: self.settings.custom_weather,
                snow_tune: self.snow_tune.clone(),
            });
        }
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

    pub fn take_finish_chime(&mut self) -> bool {
        std::mem::take(&mut self.finish_chime)
    }

    pub fn take_camera_cut(&mut self) -> bool {
        std::mem::replace(&mut self.camera_cut_needed, false)
    }

    /// Drains spray parcels queued for the renderer (live skiing or replay),
    /// returning `(clear_existing_particles, parcels_with_sim_time)`.
    pub fn take_pending_spray(&mut self) -> (bool, Vec<(f64, firn_sim::snow::Thrown)>) {
        let clear = std::mem::replace(&mut self.clear_spray_needed, false);
        let items = std::mem::take(&mut self.pending_spray);
        (clear, items)
    }

    /// Drains the ski marks a replay has made since the last call. After a jump
    /// these are all of its marks so far, along with new snow.
    pub fn take_pending_marks(&mut self) -> Vec<firn_sim::snow::SkiMark> {
        std::mem::take(&mut self.pending_marks)
    }

    /// The skier on screen may be riding through the past.
    pub(crate) fn audible_sluff(&self) -> Option<&firn_sim::snow::Sluff> {
        if self.screen == Screen::Replay {
            self.replay_tiles.as_ref().map(|tiles| &tiles.sluff)
        } else {
            self.ride.sim().map(|sim| &sim.tiles.sluff)
        }
    }

    /// Active replay-local snow tiles while in `Screen::Replay`, or `None` when
    /// live simulation snow should be rendered.
    #[cfg(test)]
    pub fn replay_tiles(&self) -> Option<&firn_sim::snow::SnowTiles> {
        self.replay_tiles.as_ref()
    }

    /// Records live-run marks drained after rendering with timestamps spread
    /// across the frame's physics span so slow-mo replay stays continuous.
    pub fn record_live_marks(&mut self, marks: &[firn_sim::snow::SkiMark]) {
        let t0 = self.last_mark_record_time;
        let t1 = self.replay_buffer.record_time();
        self.replay_buffer.record_marks_span(t0, marks);
        self.last_mark_record_time = t1;
    }

    fn reset_replay_snow_state(&mut self) {
        self.replay_tiles = None;
        self.replay_marks_cursor = None;
        self.pending_marks.clear();
    }

    /// The camera can still move while the skiers and snow stay put.
    pub(crate) fn holds_skiers(&self) -> bool {
        self.note_open || self.photo.is_some() || self.screen.pauses_run()
    }

    /// Keep render scale, spray and flake budgets stable across still frames.
    pub(crate) fn holds_detail(&self) -> bool {
        self.holds_skiers()
            || self.screen == Screen::Replay
                && self
                    .replay_player
                    .as_ref()
                    .is_none_or(ReplayPlayer::is_paused)
    }

    /// True only during active live skiing (not pause, menus, replay, map, or scout).
    pub fn wants_active_haptics(&self) -> bool {
        self.screen == Screen::Skiing && self.camera.mode != CamMode::Scout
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
            self.replay_player
                .as_ref()
                .is_none_or(ReplayPlayer::is_paused)
        } else {
            !self.wants_active_haptics()
        }
    }

    /// Saves settings via `storage` whenever modified.
    pub fn flush_settings(&mut self, storage: &dyn Storage) {
        if self.settings_dirty {
            self.settings = self.settings.clone().sanitized();
            // Previewing a different line must not replace the active setup
            // on disk. Changes made in Settings still save immediately.
            let mut original;
            let saved = if let OverviewOrigin::Pause(run) = &self.overview_return {
                original = self.settings.clone();
                run.keep_run(&mut original);
                &original
            } else {
                &self.settings
            };
            let mut offline;
            let saved = if self.lobby.seat.is_some() || self.lobby.group.is_some() {
                offline = saved.clone();
                self.lobby.restore_solo(&mut offline);
                &offline
            } else {
                saved
            };
            if let Err(e) = saved.save(storage) {
                log::warn!("failed to save settings: {e}");
                // A newer schema cannot become writable by retrying this build.
                if self.settings.schema_version <= 1 {
                    return;
                }
            }
            self.settings_dirty = false;
        }
    }

    /// Pushes `UserSettings`, active weather, and time-of-day into `render_cfg`,
    /// `camera`, and the live `Sim.setup`.
    pub fn sync_settings_to_subsystems(&mut self) {
        self.settings.time_of_day.apply(&mut self.render_cfg);
        self.settings.tier.apply(&mut self.render_cfg);
        self.render_cfg.graphics = self.settings.graphics;
        self.settings.resolution.apply(&mut self.render_cfg);
        self.light_wardrobe();

        self.camera.user_fov = Some(f64::from(self.settings.fov));
        self.camera.reduced_motion = self.settings.reduced_motion;
        self.camera.shake = f64::from(self.settings.camera_shake);
        self.camera.curve = f64::from(self.settings.lens_curve);
        self.render_cfg.glass = if self.settings.reduced_motion {
            0.0
        } else {
            self.settings.lens_snow
        };
        if let Some(player) = &mut self.replay_player {
            player.set_reduced_motion(self.settings.reduced_motion);
        }
        if self.ride.is_playing_back() || matches!(self.overview_return, OverviewOrigin::Pause(_)) {
            return;
        }
        let preset = self.active_weather();
        let next = if self.expedition.is_some() {
            Setup::in_weather(self.settings.ski, &preset)
        } else {
            build_setup(&self.settings, &preset)
        };
        let weather = |s: &Setup| (s.wind, s.gusts, s.sky);
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.is_recording()
            && (self.ride.sim()).is_some_and(|s| weather(&s.setup) != weather(&next))
        {
            self.ride.stop_recording();
            self.show_banner("Recording ended before settings changed", 2.0);
        }
        if let Some(sim) = self.ride.sim_mut() {
            (sim.setup.wind, sim.setup.gusts, sim.setup.sky) = weather(&next);
        }
    }

    fn set_screen(&mut self, next: Screen) {
        if self.screen != next {
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            {
                self.afterglow_open = false;
            }
            self.end_glance();
            if self.screen == Screen::Pause {
                self.removed_pin = None;
            }
            if self.screen == Screen::Replay {
                #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                self.end_ridge_capture();
                self.replay_player = None;
                self.playback = Default::default();
                self.replay_camera = None;
                self.last_replay_frame = None;
                self.replay_spray_cursor = None;
                self.pending_spray.clear();
                self.clear_spray_needed = true;
                self.reset_replay_snow_state();
            }
            if matches!(self.screen, Screen::Wardrobe { .. }) {
                self.leave_wardrobe();
                self.sync_settings_to_subsystems();
            }
            self.get_up_requested = false;
            if next != Screen::MountainMap {
                self.map.ascent = None;
            }
            self.screen = next;
            self.settings_preview = false;
            self.confirm = None;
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
        self.pause_focus = 0;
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

    fn show_banner(&mut self, msg: impl Into<String>, secs: f32) {
        self.status_banner = Some((msg.into(), secs));
    }

    /// Advances the entire session by one frame (`dt` seconds).
    ///
    /// Guarantees **pause exactness**: while in `Screen::Pause` (or `Settings`
    /// opened from Pause), zero simulation ticks run and `Ride` remainder is
    /// completely untouched.
    pub fn step_frame(&mut self, dt: f64, input: InputFrame, look: DVec2, actions: MenuActions) {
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
        if self.settings.reduced_motion {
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
            Screen::Places => self.step_places(actions),
            Screen::Overview => self.step_overview(dt_clamped, look, actions),
            Screen::Skiing => self.step_skiing(dt_clamped, input, look, actions, camera_confirm),
            Screen::MountainMap => self.step_map(dt_clamped, input, look, actions, camera_confirm),
            Screen::Pause | Screen::Replay
                if !self.playback.exporting()
                    && (actions.photo.open
                        || self.screen == Screen::Replay && actions.photo.pad_down) =>
            {
                self.frame_photo(photo::Command::Open);
            }
            Screen::Replay => self.step_replay(dt_clamped, input, look, actions, camera_confirm),
            Screen::Pause => self.step_pause(actions),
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
                    self.apply_command(UiCommand::SelectGuide(self.guide.adjacent(true)));
                } else if actions.tab_prev || actions.left || actions.up {
                    self.apply_command(UiCommand::SelectGuide(self.guide.adjacent(false)));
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
            weather_index: self.weather_index,
            custom_weather: self.custom,
            ..UserSettings::default()
        };
        active_weather_preset(&firn_sim::weather::presets(), &settings)
    }
}

fn active_weather_preset(presets: &[WeatherPreset], settings: &UserSettings) -> WeatherPreset {
    if settings.weather_index < presets.len() {
        presets[settings.weather_index].clone()
    } else {
        custom_weather(settings.custom_weather)
    }
}

/// On a race hill the air is still and the sky stays as it is: a head wind took 10 km/h
/// off a slalom run, and times would only mean something in the same weather.
fn still_air(settings: &UserSettings) -> bool {
    settings.mountain().is_some_and(|m| {
        m.courses
            .iter()
            .any(|c| !c.plan.through || c.plan.drop == settings.drop_index)
    })
}

fn build_setup(settings: &UserSettings, preset: &WeatherPreset) -> Setup {
    let mut setup = Setup::in_weather(settings.ski, preset);
    // Every drop of every mountain has its own squalls, and the same again on the next try.
    let place: u64 = settings.place.bytes().map(u64::from).sum();
    setup.seed += 16 * place + settings.drop_index as u64;
    if still_air(settings) {
        setup.wind = DVec3::ZERO;
        setup.sky.change = 0.0;
    }
    setup
}

#[cfg(test)]
mod tests;
