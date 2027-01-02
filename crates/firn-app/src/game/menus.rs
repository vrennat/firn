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
            camera_preset: game.settings.view.camera,
            drop: game.settings.run.drop_index,
            weather: game.settings.run.weather_index,
            custom: game.settings.run.custom_weather,
            light: game.settings.run.time_of_day,
            ski: game.settings.ski,
            poles: game.settings.look.part(Part::Poles),
        })
    }

    pub(super) fn keep_run(&self, settings: &mut UserSettings) {
        settings.run.drop_index = self.drop;
        settings.run.weather_index = self.weather;
        settings.run.custom_weather = self.custom;
        settings.run.time_of_day = self.light;
        settings.ski = self.ski;
        *settings.look.part_mut(Part::Poles) = self.poles;
    }

    pub(super) fn resume(self, game: &mut GameSession) {
        self.keep_run(&mut game.settings);
        game.camera = self.camera;
        if game.settings.view.camera != self.camera_preset {
            game.camera
                .set_mode(CamMode::from_preset(game.settings.view.camera));
        }
        game.last_view = game.live_view;
        game.menus.custom_focus = 0;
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

/// Where the menus are: the open tab and the chosen row of each. They stay put while the
/// player skis and comes back.
#[derive(Default)]
pub struct Menus {
    pub title_focus: usize,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) updates: crate::updates::Check,
    pub overview_tab: OverviewTab,
    pub(crate) gear_row: GearRow,
    /// 0 selects the custom preset, 1 the seed, 2..=7 its sliders.
    pub(crate) custom_focus: usize,
    /// Set when keys or the pad move the focus, so the list scrolls to it.
    pub(crate) scroll_to_focus: bool,
    pub pause_focus: usize,
    pub(super) replay_parent: Option<usize>,
    pub options_tab: OptionsTab,
    pub options_focus: usize,
    /// Focused button index in the open confirmation dialog.
    pub confirm_choice: usize,
    pub(crate) guide: Guide,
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
    #[cfg(not(target_arch = "wasm32"))]
    Download,
    Quit,
    /// End the current activity and return to the main menu.
    Leave,
    LeaveGroup,
    ClearTracks,
    ResetOptions(OptionsTab),
}

impl Confirm {
    pub(super) fn command(self) -> UiCommand {
        match self {
            Self::Quit => UiCommand::Quit,
            Self::Leave => UiCommand::QuitToTitle,
            Self::LeaveGroup => UiCommand::LeaveGroup,
            Self::ClearTracks => UiCommand::ClearTracks,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Download => UiCommand::OpenDownloadPage,
            Self::ResetOptions(tab) => UiCommand::ResetOptions(tab),
        }
    }

    /// The same action label appears in the menu and on the confirmation button.
    pub fn prompt(self, game: &GameSession) -> (&'static str, &'static str) {
        match self {
            Self::Quit => ("Quit Firn?", "Quit Firn"),
            Self::Leave if game.on_ridge() => ("Leave Afterglow?", "Leave Afterglow"),
            Self::Leave if game.expedition.is_some() => ("End this expedition?", "End expedition"),
            Self::Leave => ("Return to the main menu?", "Main menu"),
            Self::LeaveGroup if game.lobby.guest => ("Leave the group?", "Leave group"),
            Self::LeaveGroup => ("End the group?", "End group"),
            Self::ClearTracks => ("Clear tracks?", "Clear"),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Download => ("Open your browser?", "Open page"),
            Self::ResetOptions(_) => ("Reset this section?", "Reset"),
        }
    }

    fn item(self, game: &GameSession) -> MenuItem {
        MenuItem::new(self.prompt(game).1, UiCommand::Ask(self), Tone::Danger)
    }

    pub fn body(self, game: &GameSession) -> String {
        match self {
            Self::Quit if game.screen == Screen::Title => "Your settings and pins are saved.",
            Self::Quit if game.expedition.is_some() => "You’ll lose your expedition progress.",
            Self::Leave if game.expedition.is_some() => {
                "You’ll lose your expedition progress and return to the main menu."
            }
            Self::Quit if game.on_ridge() => "You’ll lose this Afterglow run and its replay.",
            Self::Leave if game.on_ridge() => {
                "You’ll return to the main menu and lose this run and its replay."
            }
            Self::Leave if game.lobby.group_active() => {
                "You’ll lose this run and its replay. The group stays open."
            }
            Self::LeaveGroup => {
                let reason = if game.lobby.guest {
                    "To return, join with the current invite."
                } else {
                    "The invite closes for both of you."
                };
                return if game.screen == Screen::Pause {
                    format!("You’ll lose this run and its replay. {reason}")
                } else {
                    reason.into()
                };
            }
            Self::Quit | Self::Leave => "You’ll lose this run and its replay.",
            Self::ClearTracks => "Smooths every track on the mountain. This cannot be undone.",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Download => crate::updates::PAGE,
            Self::ResetOptions(tab) => {
                return format!(
                    "Only {} settings will return to their defaults.",
                    tab.label()
                );
            }
        }
        .into()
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
    fn skier_item(&self) -> MenuItem {
        let item = MenuItem::new("Skier", UiCommand::OpenWardrobe, Tone::Normal);
        if self.note_open {
            item
        } else {
            item.detail(&self.settings.run.skier_name)
        }
    }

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
        if let Some((light, weather)) = self.shared_sky() {
            return format!("{weather}  •  {light}  •  {}", ski.name());
        }
        format!(
            "{}  •  {}  •  {}",
            self.active_weather().name,
            self.settings.run.time_of_day.label(),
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
            let notice = if self.settings.run.place == firn_world::HOME {
                "Public beta · Cloudflare relays skier & tracks"
            } else {
                "Takes you to Alderhorn · Public beta, Cloudflare relay"
            };
            items.push(
                MenuItem::new("Ride with others", UiCommand::RideOnline, Warm).detail(notice),
            );
        }
        if !cfg!(target_arch = "wasm32") {
            let session = MenuItem::new(
                if solo { "Private group" } else { "Session" },
                UiCommand::OpenTogether,
                Normal,
            );
            items.push(if solo {
                session.detail("Invite or join one friend")
            } else if self.lobby.shared {
                session.detail("Disconnect to change weather")
            } else {
                session
            });
        }
        items.push(MenuItem::new(
            "Mountain map",
            UiCommand::EnterMountainMap,
            Normal,
        ));
        if !self.lobby.group_guest() && !self.lobby.mountain_requested() {
            for other in std::iter::once(firn_world::home()).chain(firn_world::other_mountains()) {
                if other.id != self.settings.run.place {
                    items.push(MenuItem::new(
                        match other.id.as_str() {
                            firn_world::HOME => "Go to Alderhorn",
                            "horseshoe" => "Go to Horseshoe",
                            _ => &other.name,
                        },
                        UiCommand::Visit(&other.id),
                        Normal,
                    ));
                }
            }
        }
        if self.big_air().is_some() {
            items.push(MenuItem::new("Big Air", UiCommand::BigAir, Normal));
        }
        if solo {
            if !cfg!(target_arch = "wasm32") {
                items.push(MenuItem::new("Afterglow", UiCommand::OpenAfterglow, Warm));
            }
            items.push(MenuItem::new(
                "Expedition",
                UiCommand::NewExpedition,
                Normal,
            ));
        }
        items.push(self.skier_item());
        items.push(MenuItem::new("Help", UiCommand::OpenControls, Normal));
        items.push(MenuItem::new("Settings", UiCommand::OpenSettings, Normal));
        if CAN_QUIT {
            items.push(Confirm::Quit.item(self));
        }
        items
    }

    pub(super) fn open_afterglow(&mut self) {
        if (self.screen == Screen::Title || self.results.is_some())
            && self.company.is_none()
            && self.expedition.is_none()
            && !self.note_open
            && self.confirm.is_none()
        {
            self.afterglow_open = true;
            self.play_ui(UiSound::Select);
        }
    }

    pub(crate) fn on_ridge(&self) -> bool {
        self.paused_ridge.is_some()
    }

    pub fn pause_items(&self) -> Vec<MenuItem> {
        if let Some(results) = &self.results {
            return self.finish_items(results);
        }
        if self.choosing_replay() {
            return self.replay_items();
        }
        use Tone::*;
        let normal = |label, command| MenuItem::new(label, command, Normal);
        let map = normal("Mountain map", UiCommand::EnterMountainMap);
        let replay = normal(
            "Watch replay",
            if !self.on_ridge() && self.history.has_rides() {
                UiCommand::ChooseReplay
            } else {
                UiCommand::EnterReplay
            },
        );
        let photo = normal("Photo mode", UiCommand::Photo(photo::Command::Open));
        let help = normal("Help", UiCommand::OpenControls);
        let mut items = Vec::with_capacity(11);
        items.push(normal("Resume", UiCommand::Resume));
        if self.on_ridge() {
            items.extend([replay, photo]);
        } else if let Some(e) = &self.expedition {
            if e.recoveries > 0 && e.outcome.is_none() {
                items.push(
                    MenuItem::new(
                        "Retry line",
                        UiCommand::ExpeditionChoice(expedition::Choice::Retry),
                        Warm,
                    )
                    .detail(format!("Spend one recovery   /   {} left", e.recoveries)),
                );
            }
            items.extend([map, photo, help]);
        } else {
            let restart = if self.ride.pin().is_some() {
                "Restart from pin"
            } else {
                "Restart run"
            };
            items.push(MenuItem::new(restart, UiCommand::RestartRun, Warm));
            if !self.ride.is_playing_back() {
                items.push(normal("Run setup", UiCommand::GoOverview));
            }
            items.extend([map, replay, photo, self.skier_item(), help]);
        }
        items.push(normal("Settings", UiCommand::OpenSettings));
        if self.lobby.group_active() && self.expedition.is_none() && !self.on_ridge() {
            items.push(Confirm::LeaveGroup.item(self));
        }
        items.push(Confirm::Leave.item(self));
        if CAN_QUIT {
            items.push(Confirm::Quit.item(self));
        }
        items
    }

    pub(crate) fn shared_sky(&self) -> Option<(&'static str, &'static str)> {
        if !self.lobby.shared {
            return None;
        }
        self.lobby
            .sky_ms
            .map(crate::ride::sky::labels)
            .or_else(|| self.ride.sky_now())
    }

    pub(super) fn shared_weather_hint(&mut self) {
        self.show_banner("Light and weather change for everyone.", 3.);
    }

    fn step_conditions(&mut self, actions: MenuActions) {
        if self.lobby.shared {
            if actions.up || actions.down || actions.confirm {
                self.shared_weather_hint();
            }
            return;
        }
        let custom = self.custom_weather_index();
        if self.lobby.group_active() {
            if actions.up || actions.down {
                let step = if actions.down { 1 } else { custom - 1 };
                let preset = (self.settings.run.weather_index + step) % custom;
                self.apply_command(UiCommand::SelectWeather(preset));
            }
            return;
        }
        // Preset rows (0..custom) + Custom button + seed + 6 sliders.
        let rows = custom + 8;
        if actions.up || actions.down {
            let current = self.settings.run.weather_index + self.menus.custom_focus;
            let row = if actions.down {
                (current + 1) % rows
            } else if current == 0 {
                custom
            } else {
                current - 1
            };
            self.settings.run.weather_index = row.min(custom);
            self.menus.custom_focus = row.saturating_sub(custom);
        } else if self.menus.custom_focus > 0 && (actions.left || actions.right) {
            let weather = &mut self.settings.run.custom_weather;
            if self.menus.custom_focus == 1 {
                weather.seed = if actions.right {
                    weather.seed.wrapping_add(1)
                } else {
                    weather.seed.wrapping_sub(1)
                };
            } else {
                let (_, value, range, step) = weather_sliders(weather)
                    .into_iter()
                    .nth(self.menus.custom_focus - 2)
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
        let drop = self.settings.run.drop_index;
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
            if self.settings_preview && self.menus.options_tab == OptionsTab::Camera {
                CamMode::from_preset(self.settings.view.camera)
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
        #[cfg(not(target_arch = "wasm32"))]
        if actions.action_y && self.update_notice().is_some() {
            self.ask(Confirm::Download);
            return;
        }
        let items = self.title_items();
        let mut focus = self.menus.title_focus.min(items.len() - 1);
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
        self.menus.title_focus = focus;
        self.apply_command(command);
    }

    pub(super) fn step_overview(&mut self, dt_clamped: f64, look: DVec2, actions: MenuActions) {
        // Frame the selected drop point live on the 3D mountain.
        if let Some(world) = self.ride.hill.world() {
            self.last_view =
                self.camera
                    .overview_view(world, self.settings.run.drop_index, look, dt_clamped);
        } else {
            self.last_view = self.camera.update(
                &self.last_snapshot,
                &*self.ride.hill,
                dt_clamped,
                InputFrame::default(),
                look,
            );
        }

        self.menus.scroll_to_focus |=
            actions.tab_prev || actions.tab_next || actions.up || actions.down;
        if actions.tab_prev != actions.tab_next {
            self.menus.overview_tab = self.menus.overview_tab.other();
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
            match self.menus.overview_tab {
                OverviewTab::Conditions => self.step_conditions(actions),
                OverviewTab::GearAndLight => self.step_gear(actions),
            }
        }
    }

    pub(super) fn next_ski(&self, right: bool) -> SkiPreset {
        let skis = SkiPreset::ALL;
        let mut i = skis.iter().position(|&s| s == self.settings.ski).unwrap();
        for _ in skis {
            i = (i + if right { 1 } else { skis.len() - 1 }) % skis.len();
            if self.settings.progress.ski(skis[i]) {
                return skis[i];
            }
        }
        self.settings.ski
    }

    fn step_gear(&mut self, actions: MenuActions) {
        if actions.outfit_next {
            self.apply_command(UiCommand::PreviewPoles);
            return;
        }
        if actions.up != actions.down {
            let row = match (self.menus.gear_row, actions.down) {
                (GearRow::Skis, true) | (GearRow::Light, false) => GearRow::Poles,
                (GearRow::Poles, true) if !self.lobby.shared => GearRow::Light,
                (GearRow::Poles, false) => GearRow::Skis,
                _ => return,
            };
            self.menus.gear_row = row;
            self.play_ui(UiSound::Move);
            return;
        }
        if actions.left == actions.right {
            return;
        }
        let next = |i: usize, n: usize| (i + if actions.right { 1 } else { n - 1 }) % n;
        match self.menus.gear_row {
            GearRow::Skis => {
                self.apply_command(UiCommand::SelectSki(self.next_ski(actions.right)));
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
                    .position(|&t| t == self.settings.run.time_of_day)
                    .unwrap();
                self.apply_command(UiCommand::SelectTimeOfDay(times[next(i, times.len())]));
            }
        }
    }

    /// One shortcut for the current run, shared by pointer, keyboard and pad.
    pub(crate) fn pause_pin_action(&self) -> Option<(&'static str, UiCommand)> {
        if self.on_ridge()
            || self.screen != Screen::Pause
            || self.choosing_replay()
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
            self.apply_command(if self.choosing_replay() {
                UiCommand::Back
            } else {
                UiCommand::Resume
            });
            return;
        }
        if actions.mountain_map && !self.on_ridge() && !self.choosing_replay() {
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
        let mut focus = self.menus.pause_focus;
        let command = self.step_list(&items, &mut focus, actions);
        self.menus.pause_focus = focus;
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

    pub(super) fn ask(&mut self, confirm: Confirm) {
        self.play_ui(UiSound::Select);
        self.confirm = Some(confirm);
        self.menus.confirm_choice = 0;
    }

    /// The second button of a question goes ahead with it.
    pub(super) fn answer(&mut self, index: usize) {
        if let Some(confirm) = self.confirm.take() {
            if index == 1 {
                self.apply_command(confirm.command());
            } else if confirm == Confirm::LeaveGroup && self.screen == Screen::Pause {
                self.apply_command(UiCommand::Resume);
            } else {
                self.play_ui(UiSound::Back);
            }
        }
    }

    pub(super) fn step_confirm(&mut self, actions: MenuActions) {
        if actions.back {
            self.apply_command(UiCommand::ChooseConfirm(0));
        } else if actions.confirm {
            self.apply_command(UiCommand::ChooseConfirm(self.menus.confirm_choice));
        } else if !actions.nav_repeat
            && (actions.left || actions.up || actions.right || actions.down)
        {
            self.menus.confirm_choice = 1 - self.menus.confirm_choice;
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
        let options = self.menus.options_tab.options();
        let step = if down { 1 } else { options.len() - 1 };
        for _ in 0..options.len() {
            self.menus.options_focus = (self.menus.options_focus + step) % options.len();
            let control =
                options[self.menus.options_focus].control(&self.settings, self.display_refresh());
            if !matches!(control, crate::options::Control::Unavailable(_)) {
                break;
            }
        }
    }

    pub(super) fn move_setting(&mut self, down: bool) {
        self.seek_setting(down);
        self.play_ui(UiSound::Move);
    }

    #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
    pub(crate) fn debug_shortcut(&mut self) {
        if self.note_open || self.confirm.is_some() || self.photo.is_some() || self.afterglow_open {
            return;
        }
        if self.screen == Screen::Skiing && !self.pause() {
            return;
        }
        match self.screen {
            Screen::Settings { .. } if self.menus.options_tab == OptionsTab::Debug => {
                self.apply_command(UiCommand::Back);
                return;
            }
            Screen::Settings { .. } => {}
            Screen::Title | Screen::Overview | Screen::Pause => {
                self.apply_command(UiCommand::OpenSettings)
            }
            _ => return,
        }
        self.apply_command(UiCommand::SelectOptionsTab(OptionsTab::Debug));
    }

    pub(super) fn step_settings(&mut self, actions: MenuActions) {
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        if self.menus.options_tab == OptionsTab::Debug {
            if self.debug_tools {
                if actions.back {
                    self.apply_command(UiCommand::Back);
                }
                return;
            }
            if !actions.back && (actions.action_y || actions.confirm) {
                self.apply_command(if actions.action_y {
                    UiCommand::CopyFeel
                } else {
                    UiCommand::DebugTools
                });
                return;
            }
        }
        // Moving the window to a slower display can leave just one legal
        // VSync rate. Focus its parent without applying a stray adjustment.
        let focused = self.menus.options_tab.options()[self.menus.options_focus];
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
            self.apply_command(UiCommand::Ask(Confirm::ResetOptions(
                self.menus.options_tab,
            )));
            return;
        }
        if actions.action_y && self.menus.options_tab.has_preview() {
            self.apply_command(UiCommand::ToggleSettingsPreview);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if actions.action_y && self.menus.options_tab == OptionsTab::Interface {
            self.apply_command(UiCommand::OpenReports);
            return;
        }
        if actions.action_y && self.menus.options_tab == OptionsTab::Controls {
            self.apply_command(UiCommand::OpenControls);
            return;
        }
        if actions.tab_prev || actions.tab_next {
            let tab = self
                .menus
                .options_tab
                .step(if actions.tab_next { 1 } else { -1 });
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
