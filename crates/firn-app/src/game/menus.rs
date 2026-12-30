//! Keyboard and controller navigation for the menus.

use super::*;
use crate::character::look::{Choice, Part};

/// Keep the pointer ranges and directional controls in sync.
pub(crate) fn weather_sliders(
    w: &mut CustomWeather,
) -> [(&'static str, &mut f64, std::ops::RangeInclusive<f64>, f64); 6] {
    [
        ("Snowfall (mm)", &mut w.storm_snowfall_mm, 0.0..=120.0, 1.0),
        ("Temp (°C)", &mut w.storm_temp_c, -20.0..=2.0, 0.5),
        ("Wind (m/s)", &mut w.wind_ms, 0.0..=25.0, 0.5),
        ("Settled (d)", &mut w.days_since_storm, 0.0..=7.0, 0.25),
        ("Clear Sky", &mut w.sun, 0.0..=1.0, 0.05),
        ("Rain (mm)", &mut w.rain_mm, 0.0..=40.0, 1.0),
    ]
}

/// Browsers close the game by closing the tab.
const CAN_QUIT: bool = !cfg!(target_arch = "wasm32");

/// Pages of Help. Basics answers questions about the game, the others list
/// the controls. The active page never changes bindings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Guide {
    #[default]
    Basics,
    Skiing,
    Tricks,
    Camera,
}

impl Guide {
    pub const ALL: [Self; 4] = [Self::Basics, Self::Skiing, Self::Tricks, Self::Camera];

    pub(super) fn adjacent(self, forward: bool) -> Self {
        let i = Self::ALL.iter().position(|page| *page == self).unwrap();
        Self::ALL[(i + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }
}

/// Run choices are provisional when the player can still resume a run.
/// Keep camera state across Scout, but leave unrelated settings editable.
pub(crate) struct PausedRun {
    camera: Camera,
    camera_preset: CameraPreset,
    drop: usize,
    weather: usize,
    custom: CustomWeather,
    light: TimeOfDay,
    ski: SkiPreset,
    poles: Choice,
}

impl PausedRun {
    pub(super) fn capture(game: &GameSession) -> Box<Self> {
        Box::new(Self {
            camera: game.camera.clone(),
            camera_preset: game.settings.camera,
            drop: game.settings.drop_index,
            weather: game.settings.weather_index,
            custom: game.settings.custom_weather,
            light: game.settings.time_of_day,
            ski: game.settings.ski,
            poles: game.settings.look.part(Part::Poles),
        })
    }

    pub(super) fn keep_run(&self, settings: &mut UserSettings) {
        settings.drop_index = self.drop;
        settings.weather_index = self.weather;
        settings.custom_weather = self.custom;
        settings.time_of_day = self.light;
        settings.ski = self.ski;
        *settings.look.part_mut(Part::Poles) = self.poles;
    }

    pub(super) fn resume(self, game: &mut GameSession) {
        self.keep_run(&mut game.settings);
        game.camera = self.camera;
        if game.settings.camera != self.camera_preset {
            game.camera
                .set_mode(CamMode::from_preset(game.settings.camera));
        }
        game.last_view = game.live_view;
        game.custom_focus = 0;
        game.sync_settings_to_subsystems();
    }
}

pub(crate) struct OverviewOrigin {
    pub back: Screen,
    pub run: Option<Box<PausedRun>>,
}

impl Default for OverviewOrigin {
    fn default() -> Self {
        Self {
            back: Screen::Title,
            run: None,
        }
    }
}

/// Colour family of a menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Warm,
    Danger,
}

/// One entry of the title or pause menu, drawn and navigated from the same list.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: &'static str,
    pub detail: String,
    pub command: UiCommand,
    pub tone: Tone,
}

impl MenuItem {
    pub(super) fn new(label: &'static str, command: UiCommand, tone: Tone) -> Self {
        Self {
            label,
            detail: String::new(),
            command,
            tone,
        }
    }

    pub(super) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }
}

/// An action worth a second look before it happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    Quit,
    Leave,
    QuitToTitle,
    ClearTracks,
    ResetOptions(OptionsTab),
}

impl Confirm {
    pub fn title(self) -> &'static str {
        match self {
            Self::Quit => "Quit Firn?",
            Self::Leave => "Leave this run?",
            Self::QuitToTitle => "End this expedition?",
            Self::ClearTracks => "Clear tracks?",
            Self::ResetOptions(_) => "Reset this section?",
        }
    }

    pub fn body(self) -> String {
        match self {
            Self::Quit => "Settings and pins are saved. The current run is not.".into(),
            Self::Leave => "This run and its replay will not be saved.".into(),
            Self::QuitToTitle => "You’ll lose your progress and return to the title screen.".into(),
            Self::ClearTracks => {
                "Smooths every track on the mountain. This cannot be undone.".into()
            }
            Self::ResetOptions(tab) => format!(
                "Only {} settings will return to their defaults.",
                tab.label()
            ),
        }
    }

    /// Buttons shown in the dialog: `(label, tone, command)`.
    pub fn choices(self) -> Vec<(&'static str, Tone, UiCommand)> {
        use Tone::*;
        match self {
            Self::Quit => vec![
                ("Cancel", Normal, UiCommand::None),
                ("Quit", Danger, UiCommand::Quit),
            ],
            Self::Leave if CAN_QUIT => vec![
                ("To title", Warm, UiCommand::QuitToTitle),
                ("Cancel", Normal, UiCommand::None),
                ("Quit", Danger, UiCommand::Quit),
            ],
            Self::Leave | Self::QuitToTitle => vec![
                ("Cancel", Normal, UiCommand::None),
                (
                    if self == Self::QuitToTitle {
                        "End expedition"
                    } else {
                        "End run"
                    },
                    Danger,
                    UiCommand::QuitToTitle,
                ),
            ],
            Self::ClearTracks => vec![
                ("Cancel", Normal, UiCommand::None),
                ("Clear", Danger, UiCommand::ClearTracks),
            ],
            Self::ResetOptions(tab) => vec![
                ("Cancel", Normal, UiCommand::None),
                ("Reset", Danger, UiCommand::ResetOptions(tab)),
            ],
        }
    }

    /// Index of the safe default (`Cancel`) button when the dialog opens.
    pub fn cancel_index(self) -> usize {
        if matches!(self, Self::Leave) && CAN_QUIT {
            1
        } else {
            0
        }
    }
}

/// Close to the edge of the map, and on the way there.
pub(super) fn leaving(hill: &dyn Terrain, s: &Snapshot) -> bool {
    let b = hill.bounds();
    let near = 0.08 * (b.max_z - b.min_z);
    let to_edge = [
        (s.com.x - b.min_x, -s.velocity.x),
        (b.max_x - s.com.x, s.velocity.x),
        (s.com.z - b.min_z, -s.velocity.z),
        (b.max_z - s.com.z, s.velocity.z),
    ];
    let straight = 0.5 * s.velocity.length();
    to_edge.iter().any(|&(left, v)| left < near && v > straight)
}

impl GameSession {
    /// Index of the Custom weather entry, directly after `weather::presets()`.
    pub fn custom_weather_index(&self) -> usize {
        self.weather_presets.len()
    }

    /// Short active setup string shared across menus and cards.
    pub fn setup_summary(&self) -> String {
        let ski = self
            .expedition
            .as_ref()
            .map_or(self.settings.ski, |e| e.ski);
        format!(
            "{}  •  {}  •  {}",
            self.active_weather().name,
            self.settings.time_of_day.label(),
            ski.name(),
        )
    }

    pub(super) fn big_air(&self) -> Option<usize> {
        self.settings
            .mountain()?
            .drops
            .iter()
            .position(|d| d.name == "Big Air")
    }

    pub fn title_items(&self) -> Vec<MenuItem> {
        use Tone::*;
        let solo = self.company.is_none();
        let mut items = vec![MenuItem::new(
            if solo { "Ride solo" } else { "Keep riding" },
            UiCommand::DropIn,
            Normal,
        )];
        if solo && lobby::HAS_MOUNTAIN {
            items.push(
                MenuItem::new("Ride with others", UiCommand::RideOnline, Warm)
                    .detail("Public  ·  Cloudflare relays skier & tracks"),
            );
        }
        items.push(MenuItem::new(
            "Mountain map",
            UiCommand::EnterMountainMap,
            Normal,
        ));
        if self.big_air().is_some() {
            items.push(MenuItem::new("Big Air", UiCommand::BigAir, Normal));
        } else if self.settings.place != firn_world::HOME && !self.lobby.group_guest() {
            items.push(MenuItem::new(
                "Return to Alderhorn",
                UiCommand::GoHome,
                Normal,
            ));
        }
        if solo {
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            items.push(MenuItem::new("Afterglow", UiCommand::OpenAfterglow, Warm));
            items.push(MenuItem::new(
                "Expedition",
                UiCommand::NewExpedition,
                Normal,
            ));
        }
        if !cfg!(target_arch = "wasm32") {
            items.push(MenuItem::new(
                if solo { "Private group" } else { "Session" },
                UiCommand::OpenTogether,
                Normal,
            ));
        }
        items.push(MenuItem::new("Skier", UiCommand::OpenWardrobe, Normal));
        items.push(MenuItem::new("Help", UiCommand::OpenControls, Normal));
        items.push(MenuItem::new("Settings", UiCommand::OpenSettings, Normal));
        if CAN_QUIT {
            items.push(MenuItem::new("Quit", UiCommand::Ask(Confirm::Quit), Danger));
        }
        items
    }

    pub(crate) fn on_ridge(&self) -> bool {
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        return self.paused_ridge.is_some();
        #[cfg(not(all(feature = "rhythm", not(target_arch = "wasm32"))))]
        false
    }

    pub fn pause_items(&self) -> Vec<MenuItem> {
        use Tone::*;
        if self.on_ridge() {
            return vec![
                MenuItem::new("Resume", UiCommand::Resume, Normal),
                MenuItem::new("Watch replay", UiCommand::EnterReplay, Normal),
                MenuItem::new("Photo mode", UiCommand::Photo(photo::Command::Open), Normal),
                MenuItem::new("Settings", UiCommand::OpenSettings, Normal),
                MenuItem::new("Leave Afterglow", UiCommand::Ask(Confirm::Leave), Danger),
            ];
        }
        if let Some(e) = &self.expedition {
            let mut items = vec![
                MenuItem::new("Resume", UiCommand::Resume, Normal),
                MenuItem::new("Mountain map", UiCommand::EnterMountainMap, Normal),
                MenuItem::new("Photo mode", UiCommand::Photo(photo::Command::Open), Normal),
                MenuItem::new("Help", UiCommand::OpenControls, Normal),
                MenuItem::new("Settings", UiCommand::OpenSettings, Normal),
                MenuItem::new(
                    "End expedition",
                    UiCommand::Ask(Confirm::QuitToTitle),
                    Danger,
                ),
            ];
            if e.recoveries > 0 && e.outcome.is_none() {
                items.insert(
                    1,
                    MenuItem::new(
                        "Retry line",
                        UiCommand::ExpeditionChoice(expedition::Choice::Retry),
                        Warm,
                    )
                    .detail(format!("Spend one recovery   /   {} left", e.recoveries)),
                );
            }
            return items;
        }
        let restart = if self.ride.pin().is_some() {
            "Restart from pin"
        } else {
            "Restart run"
        };
        vec![
            MenuItem::new("Resume", UiCommand::Resume, Normal),
            MenuItem::new(restart, UiCommand::RestartRun, Warm),
            MenuItem::new("Mountain map", UiCommand::EnterMountainMap, Normal),
            MenuItem::new("Watch replay", UiCommand::EnterReplay, Normal),
            MenuItem::new("Photo mode", UiCommand::Photo(photo::Command::Open), Normal),
            MenuItem::new("Skier", UiCommand::OpenWardrobe, Normal),
            MenuItem::new("Help", UiCommand::OpenControls, Normal),
            MenuItem::new("Settings", UiCommand::OpenSettings, Normal),
            MenuItem::new("Leave run", UiCommand::Ask(Confirm::Leave), Danger),
        ]
    }

    fn step_conditions(&mut self, actions: MenuActions) {
        if self.lobby.shared {
            if actions.up || actions.down || actions.confirm {
                self.show_banner("Shared Alderhorn uses Bluebird powder", 3.);
            }
            return;
        }
        let custom = self.custom_weather_index();
        if self.lobby.group_active() {
            if actions.up || actions.down {
                let step = if actions.down { 1 } else { custom - 1 };
                let preset = (self.settings.weather_index + step) % custom;
                self.apply_command(UiCommand::SelectWeather(preset));
            }
            return;
        }
        // Preset rows (0..custom) + Custom button + seed + 6 sliders.
        let rows = custom + 8;
        if actions.up || actions.down {
            let current = self.settings.weather_index + self.custom_focus;
            let row = if actions.down {
                (current + 1) % rows
            } else if current == 0 {
                custom
            } else {
                current - 1
            };
            self.settings.weather_index = row.min(custom);
            self.custom_focus = row.saturating_sub(custom);
        } else if self.custom_focus > 0 && (actions.left || actions.right) {
            let weather = &mut self.settings.custom_weather;
            if self.custom_focus == 1 {
                weather.seed = if actions.right {
                    weather.seed.wrapping_add(1)
                } else {
                    weather.seed.wrapping_sub(1)
                };
            } else {
                let (_, value, range, step) = weather_sliders(weather)
                    .into_iter()
                    .nth(self.custom_focus - 2)
                    .unwrap();
                let delta = if actions.right { step } else { -step };
                *value = (*value + delta).clamp(*range.start(), *range.end());
            }
        } else {
            return;
        }
        self.settings_dirty = true;
        self.sync_settings_to_subsystems();
        self.play_ui(UiSound::Move);
    }

    fn step_attract(&mut self, dt_clamped: f64) {
        let drop = self.settings.drop_index;
        let pilot = &mut self.attract;
        let snap = self
            .ride
            .advance_driven(dt_clamped, |ride| pilot.input(ride, drop), |_| {});
        if leaving(&*self.ride.hill, &snap) {
            self.ride.restart(Some(self.ride.spawn()));
            self.attract = AttractPilot::default();
            self.last_snapshot = self.ride.snapshot().clone();
        } else {
            self.last_snapshot = snap;
        }
        self.camera.set_mode(
            if self.settings_preview && self.options_tab == OptionsTab::Camera {
                CamMode::from_preset(self.settings.camera)
            } else {
                CamMode::Chase
            },
        );
        self.last_view = self.camera.update(
            &self.last_snapshot,
            &*self.ride.hill,
            dt_clamped,
            InputFrame::default(),
            DVec2::ZERO,
        );
    }

    pub(super) fn step_title(&mut self, dt_clamped: f64, actions: MenuActions) {
        self.step_attract(dt_clamped);
        if self.load_error.is_some() && actions.action_y {
            self.apply_command(UiCommand::RetryLoad);
            return;
        }
        if actions.back && CAN_QUIT {
            self.apply_command(UiCommand::Ask(Confirm::Quit));
            return;
        }
        let items = self.title_items();
        let mut focus = self.title_focus.min(items.len() - 1);
        let start = items
            .iter()
            .position(|item| item.command == UiCommand::OpenControls)
            .unwrap();
        if focus >= start && actions.left != actions.right {
            let count = items.len() - start;
            focus = start + (focus - start + if actions.right { 1 } else { count - 1 }) % count;
            self.play_ui(UiSound::Move);
        }
        let command = self.step_list(&items, &mut focus, actions);
        self.title_focus = focus;
        self.apply_command(command);
    }

    /// The skier behind the list stands still. He is hardly visible there, and a
    /// browser needs the time for the model.
    pub(super) fn step_places(&mut self, actions: MenuActions) {
        if actions.tab_prev {
            self.apply_command(UiCommand::SelectPlacesTab(self.places_tab.prev()));
            return;
        }
        if actions.tab_next {
            self.apply_command(UiCommand::SelectPlacesTab(self.places_tab.next()));
            return;
        }
        let visible: Vec<usize> = places::places()
            .iter()
            .enumerate()
            .filter_map(|(i, p)| self.places_tab.matches(p).then_some(i))
            .collect();
        let count = visible.len();
        if count == 0 {
            if actions.back {
                self.apply_command(UiCommand::Back);
            }
            return;
        }
        let pos = visible
            .iter()
            .position(|&i| i == self.places_focus)
            .unwrap_or(0);
        if actions.up || actions.down {
            let step = if actions.down { 1 } else { count - 1 };
            self.scroll_to_focus = true;
            self.apply_command(UiCommand::SelectPlace(visible[(pos + step) % count]));
        } else if actions.left || actions.right {
            let jump = 5usize.min(count.saturating_sub(1));
            let next = if actions.right {
                (pos + jump).min(count - 1)
            } else {
                pos.saturating_sub(jump)
            };
            if next != pos {
                self.scroll_to_focus = true;
                self.apply_command(UiCommand::SelectPlace(visible[next]));
            }
        } else if actions.confirm {
            self.apply_command(UiCommand::ChoosePlace);
        } else if actions.back {
            self.apply_command(UiCommand::Back);
        }
    }

    pub(super) fn step_overview(&mut self, dt_clamped: f64, look: DVec2, actions: MenuActions) {
        // Frame the selected drop point live on the 3D mountain.
        if let Some(world) = self.ride.hill.world() {
            self.last_view =
                self.camera
                    .overview_view(world, self.settings.drop_index, look, dt_clamped);
        } else {
            self.last_view = self.camera.update(
                &self.last_snapshot,
                &*self.ride.hill,
                dt_clamped,
                InputFrame::default(),
                look,
            );
        }

        self.scroll_to_focus |= actions.tab_prev || actions.tab_next || actions.up || actions.down;
        if actions.tab_prev != actions.tab_next {
            self.overview_tab = self.overview_tab.other();
            self.play_ui(UiSound::Move);
        }
        if actions.back {
            self.apply_command(UiCommand::Back);
        } else if actions.action_y {
            self.apply_command(UiCommand::ScoutDrop);
        } else if actions.action_x {
            self.apply_command(UiCommand::OpenSettings);
        } else if actions.confirm {
            self.apply_command(UiCommand::DropIn);
        } else {
            match self.overview_tab {
                OverviewTab::Conditions => self.step_conditions(actions),
                OverviewTab::GearAndLight => self.step_gear(actions),
            }
        }
    }

    fn step_gear(&mut self, actions: MenuActions) {
        if actions.outfit_next {
            self.apply_command(UiCommand::PreviewPoles);
            return;
        }
        if actions.up != actions.down {
            let row = match (self.gear_row, actions.down) {
                (GearRow::Skis, true) | (GearRow::Light, false) => GearRow::Poles,
                (GearRow::Poles, true) => GearRow::Light,
                (GearRow::Poles, false) => GearRow::Skis,
                _ => return,
            };
            self.gear_row = row;
            self.play_ui(UiSound::Move);
            return;
        }
        if actions.left == actions.right {
            return;
        }
        let next = |i: usize, n: usize| (i + if actions.right { 1 } else { n - 1 }) % n;
        match self.gear_row {
            GearRow::Skis => {
                let skis = SkiPreset::ALL;
                let mut i = skis.iter().position(|&s| s == self.settings.ski).unwrap();
                for _ in 0..skis.len() {
                    i = next(i, skis.len());
                    if self.settings.progress.ski(skis[i]) {
                        self.apply_command(UiCommand::SelectSki(skis[i]));
                        break;
                    }
                }
            }
            GearRow::Poles => {
                let styles = Part::Poles.styles();
                let mut i = usize::from(self.settings.look.part(Part::Poles).style);
                for _ in styles {
                    i = next(i, styles.len());
                    if wardrobe::Row::Style.offered(Part::Poles, i, self.settings.progress) {
                        self.apply_command(UiCommand::SelectPoles(i));
                        break;
                    }
                }
            }
            GearRow::Light => {
                let times = TimeOfDay::ALL;
                let i = times
                    .iter()
                    .position(|&t| t == self.settings.time_of_day)
                    .unwrap();
                self.apply_command(UiCommand::SelectTimeOfDay(times[next(i, times.len())]));
            }
        }
    }

    /// One shortcut for the current run, shared by pointer, keyboard and pad.
    pub(crate) fn pause_pin_action(&self) -> Option<(&'static str, UiCommand)> {
        if self.on_ridge()
            || self.screen != Screen::Pause
            || self.expedition.is_some()
            || self.confirm.is_some()
        {
            return None;
        }
        if self.ride.pin().is_some() {
            Some(("Remove restart pin", UiCommand::ClearPin))
        } else {
            self.removed_pin
                .map(|_| ("Undo pin removal", UiCommand::UndoClearPin))
        }
    }

    pub(super) fn step_pause(&mut self, actions: MenuActions) {
        // Exact pause: DO NOT step `self.ride` or mutate its remainder!
        if actions.pause || actions.back {
            self.apply_command(UiCommand::Resume);
            return;
        }
        if actions.mountain_map && !self.on_ridge() {
            self.enter_map();
            return;
        }
        if actions.action_y
            && let Some((_, command)) = self.pause_pin_action()
        {
            self.apply_command(command);
            return;
        }
        let items = self.pause_items();
        let mut focus = self.pause_focus;
        let command = self.step_list(&items, &mut focus, actions);
        self.pause_focus = focus;
        self.apply_command(command);
    }

    /// Moves the focus through a vertical menu and returns the confirmed command.
    pub(super) fn step_list(
        &mut self,
        items: &[MenuItem],
        focus: &mut usize,
        actions: MenuActions,
    ) -> UiCommand {
        let count = items.len();
        // The list can change between visits.
        *focus = (*focus).min(count - 1);
        if actions.up || actions.down {
            *focus = (*focus + if actions.down { 1 } else { count - 1 }) % count;
            self.play_ui(UiSound::Move);
        }
        if actions.confirm {
            items[*focus].command.clone()
        } else {
            UiCommand::None
        }
    }

    pub(super) fn step_confirm(&mut self, actions: MenuActions) {
        let Some(confirm) = self.confirm else {
            return;
        };
        let count = confirm.choices().len();
        if actions.back {
            self.apply_command(UiCommand::ChooseConfirm(confirm.cancel_index()));
        } else if actions.confirm {
            self.apply_command(UiCommand::ChooseConfirm(self.confirm_choice));
        } else if actions.left || actions.up {
            self.confirm_choice = (self.confirm_choice + count - 1) % count;
            self.play_ui(UiSound::Move);
        } else if actions.right || actions.down {
            self.confirm_choice = (self.confirm_choice + 1) % count;
            self.play_ui(UiSound::Move);
        }
    }

    /// Keeps the attract run moving behind screens opened from the title. A
    /// paused run stays exactly where it was.
    pub(super) fn step_backdrop(&mut self, return_to: ReturnTo, dt: f64) {
        if return_to == ReturnTo::Title {
            self.step_attract(dt);
        }
    }

    pub(crate) fn display_refresh(&self) -> Option<f64> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(report) = &self.pacing {
            return Some(report.goal.refresh);
        }
        None
    }

    /// Disabled rows keep their place and explain why. Directional input
    /// visits only the controls the player can actually change.
    fn seek_setting(&mut self, down: bool) {
        let options = self.options_tab.options();
        let step = if down { 1 } else { options.len() - 1 };
        for _ in 0..options.len() {
            self.options_focus = (self.options_focus + step) % options.len();
            let control =
                options[self.options_focus].control(&self.settings, self.display_refresh());
            if !matches!(control, crate::options::Control::Unavailable(_)) {
                break;
            }
        }
    }

    pub(super) fn move_setting(&mut self, down: bool) {
        self.seek_setting(down);
        self.play_ui(UiSound::Move);
    }

    pub(super) fn step_settings(&mut self, actions: MenuActions) {
        // Moving the window to a slower display can leave just one legal
        // VSync rate. Focus its parent without applying a stray adjustment.
        let focused = self.options_tab.options()[self.options_focus];
        let refresh = self.display_refresh();
        if matches!(
            focused.control(&self.settings, refresh),
            crate::options::Control::Unavailable(_)
        ) && !actions.down
            && !actions.up
        {
            self.seek_setting(false);
        }
        if actions.back {
            self.apply_command(UiCommand::Back);
            return;
        }
        if actions.action_x && !self.settings_preview {
            self.apply_command(UiCommand::Ask(Confirm::ResetOptions(self.options_tab)));
            return;
        }
        if actions.action_y && self.options_tab.has_preview() {
            self.apply_command(UiCommand::ToggleSettingsPreview);
            return;
        }
        if actions.action_y && self.options_tab == OptionsTab::Controls {
            self.apply_command(UiCommand::OpenControls);
            return;
        }
        if actions.tab_prev || actions.tab_next {
            let tab = self.options_tab.step(if actions.tab_next { 1 } else { -1 });
            self.apply_command(UiCommand::SelectOptionsTab(tab));
            return;
        }
        if actions.up || actions.down {
            self.apply_command(UiCommand::StepSetting { down: actions.down });
            return;
        }
        if actions.left || actions.right || actions.confirm {
            let dir = i32::from(actions.right) - i32::from(actions.left);
            if focused.adjust(&mut self.settings, dir, refresh) {
                self.apply_command(UiCommand::OptionChanged(focused));
                self.play_ui(UiSound::Move);
            }
        }
    }
}
