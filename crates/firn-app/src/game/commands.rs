//! Commands shared by pointer, keyboard and gamepad controls.

use super::places::{Place, places};
use super::*;
use crate::character::look::Part;

impl GameSession {
    fn return_to(&self) -> ReturnTo {
        match self.screen {
            Screen::Title => ReturnTo::Title,
            Screen::Overview => ReturnTo::Overview,
            _ => ReturnTo::Pause,
        }
    }

    /// Start a fresh segment without erasing the mountain's snow or the
    /// line just skied. No replay frame, spray or statistics cross a lift.
    pub(super) fn finish_restart(&mut self) {
        self.end_glance();
        self.slide = None;
        self.trick_note = None;
        self.finishes.place(&self.ride);
        self.finishes.reset();
        self.finish_chime = false;
        self.replay_player = None;
        self.last_replay_frame = None;
        self.replay_spray_cursor = None;
        self.pending_spray.clear();
        self.clear_spray_needed = true;
        self.last_snapshot = self.ride.snapshot().clone();
        // Sim::restart appends to the previous tick's event list.
        self.last_snapshot.events.clear();
        self.last_snapshot.events.push(SimEvent::Restart);
        self.replay_buffer.clear();
        self.replay_buffer.record(&self.last_snapshot, &[], &[]);
        self.last_mark_record_time = 0.0;
        self.reset_replay_snow_state();
        self.trail.record(&self.last_snapshot);
        self.stats.record(&self.last_snapshot);
        self.score = score::Score::default();
        self.sync_settings_to_subsystems();
        self.crash_timer = 0.0;
        self.hints.restart();
        self.restart_hold_progress = 0.0;
        self.camera.reset_cut();
        self.last_view = self.camera.update(
            &self.last_snapshot,
            &*self.ride.hill,
            0.0,
            InputFrame::default(),
            DVec2::ZERO,
        );
        self.camera_cut_needed = true;
        self.set_screen(Screen::Skiing);
    }

    /// Executes a UI command produced by pointer clicks or keyboard/gamepad menus.
    pub fn apply_command(&mut self, cmd: UiCommand) {
        if self.photo.is_some() && cmd != UiCommand::Quit {
            match cmd {
                UiCommand::Back => {
                    self.photo = None;
                    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                    if self.screen == Screen::Pause {
                        self.end_ridge_capture();
                    }
                    if self.screen == Screen::Replay {
                        self.playback.wake();
                    }
                    self.camera_cut_needed = true;
                    self.play_ui(UiSound::Back);
                }
                UiCommand::Photo(action) => self.frame_photo(action),
                _ => {}
            }
            return;
        }
        // An export owns the clip, its camera and its clock. Leaving would
        // drop all three under it, so Back cancels first.
        #[cfg(not(target_arch = "wasm32"))]
        if self.screen == Screen::Replay && self.playback.exporting() && cmd != UiCommand::Quit {
            if matches!(
                cmd,
                UiCommand::Back | UiCommand::ExitReplay | UiCommand::ReplayCancelClip
            ) && self.playback.cancel_clip()
            {
                self.play_ui(UiSound::Back);
            }
            return;
        }
        if self.map.ascent.is_some() && cmd != UiCommand::Quit {
            match cmd {
                UiCommand::Back => self.cancel_lift(),
                UiCommand::Gondola => self.finish_lift(),
                _ => {}
            }
            return;
        }
        // The pending job owns the world and its selected conditions.
        if matches!(self.screen, Screen::Loading { .. }) && cmd != UiCommand::Quit {
            return;
        }
        match cmd {
            UiCommand::None => {}
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            UiCommand::OpenAfterglow => {
                if self.screen == Screen::Title
                    && self.company.is_none()
                    && self.expedition.is_none()
                    && !self.note_open
                    && self.confirm.is_none()
                {
                    self.afterglow_open = true;
                    self.play_ui(UiSound::Select);
                }
            }
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            UiCommand::Back if self.afterglow_open => {
                self.afterglow_open = false;
                self.play_ui(UiSound::Back);
            }
            UiCommand::NewExpedition => self.new_expedition(),
            UiCommand::RideOnline => {
                if self.screen == Screen::Title && self.company.is_none() && lobby::HAS_MOUNTAIN {
                    self.open_together();
                    self.together(lobby::Action::Mountain);
                }
            }
            UiCommand::BigAir => {
                if self.screen == Screen::Title
                    && let Some(index) = self.big_air()
                {
                    self.settings.drop_index = index;
                    self.settings_dirty = true;
                    self.begin_drop_in();
                }
            }
            UiCommand::OpenTogether => self.open_together(),
            UiCommand::Together(action) => self.together(action),
            UiCommand::ExpeditionChoice(choice) => self.choose_expedition(choice),
            UiCommand::GoHome
                if self.lobby.group_guest() && self.settings.place != firn_world::HOME =>
            {
                self.show_banner("The host chooses the mountain", 3.);
            }
            UiCommand::GoHome => {
                self.settings.choose_place(firn_world::HOME);
                self.settings_dirty = true;
                self.title_focus = 0;
                self.play_ui(UiSound::Select);
                self.enter_place(PostLoadTarget::Title);
            }
            UiCommand::GoPlaces | UiCommand::ChoosePlace | UiCommand::ChoosePlaceDrop(_)
                if self.lobby.shared =>
            {
                self.show_banner("Disconnect in Session to change mountains", 3.);
            }
            UiCommand::GoPlaces => {
                self.play_ui(UiSound::Select);
                let chosen = |p: &Place| p.id == self.settings.place;
                self.places_focus = places()
                    .iter()
                    .position(|p| chosen(p) && p.id != firn_world::HOME)
                    .unwrap_or(0);
                if !self.places_tab.matches(&places()[self.places_focus]) {
                    self.places_tab = PlacesTab::All;
                }
                self.scroll_to_focus = true;
                self.set_screen(Screen::Places);
            }
            UiCommand::SelectPlacesTab(tab) => {
                if self.places_tab != tab {
                    self.places_tab = tab;
                    let all = places();
                    if !tab.matches(&all[self.places_focus])
                        && let Some(first) = all.iter().position(|p| tab.matches(p))
                    {
                        self.places_focus = first;
                    }
                    self.scroll_to_focus = true;
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::SelectPlace(i) => {
                self.places_focus = i.min(places().len() - 1);
                self.play_ui(UiSound::Move);
            }
            UiCommand::ChoosePlace | UiCommand::ChoosePlaceDrop(_) => {
                let id = &places()[self.places_focus].id;
                if self.lobby.group_guest() && id != &self.settings.place {
                    self.show_banner("The host chooses the mountain", 3.);
                    return;
                }
                if !self.settings.progress.place(id) {
                    self.show_banner("Retired • Choose a run on Alderhorn", 2.);
                    return;
                }
                self.settings.choose_place(id);
                if let UiCommand::ChoosePlaceDrop(drop_index) = cmd
                    && let Some(m) = self.settings.mountain()
                    && !m.drops.is_empty()
                {
                    self.settings.drop_index = drop_index.min(m.drops.len() - 1);
                }
                self.settings_dirty = true;
                self.apply_command(UiCommand::GoOverview);
            }
            UiCommand::GoOverview => {
                let from_map = self.screen == Screen::MountainMap;
                if from_map && !self.can_set_up_run() {
                    return;
                }
                let live = self.screen == Screen::Pause || (from_map && !self.map.from_title);
                if self.screen == Screen::Pause {
                    if self.on_ridge()
                        || self.expedition.is_some()
                        || self.ride.is_playing_back()
                        || self.note_open
                        || self.confirm.is_some()
                    {
                        return;
                    }
                    self.live_view = self.last_view;
                }
                self.overview_return = OverviewOrigin {
                    back: self.screen,
                    run: live.then(|| menus::PausedRun::capture(self)),
                };
                if from_map && self.map.selected < self.drop_infos.len() {
                    self.settings.drop_index = self.map.selected;
                }
                self.overview_tab = OverviewTab::Conditions;
                self.gear_row = GearRow::Skis;
                self.scroll_to_focus = true;
                self.play_ui(UiSound::Select);
                self.enter_place(PostLoadTarget::Overview);
            }
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::DropTestHill => {
                if self.lobby.group_guest() && self.settings.place != TEST_HILL {
                    self.show_banner("The host chooses the mountain", 3.);
                    return;
                }
                if self.lobby.shared {
                    self.show_banner("Disconnect in Session to change mountains", 3.);
                    return;
                }
                self.settings.choose_place(TEST_HILL);
                self.settings_dirty = true;
                self.begin_drop_in();
            }
            UiCommand::OpenSettings => {
                self.play_ui(UiSound::Select);
                let return_to = self.return_to();
                self.options_focus = 0;
                self.scroll_to_focus = true;
                self.set_screen(Screen::Settings { return_to });
            }
            UiCommand::OpenControls => {
                self.play_ui(UiSound::Select);
                let (return_to, from_settings) = match self.screen {
                    Screen::Settings { return_to } => (return_to, true),
                    _ => (self.return_to(), false),
                };
                self.controls_from_settings = from_settings;
                // View controls in Settings goes straight to the bindings.
                self.guide = if from_settings {
                    Guide::Skiing
                } else {
                    Guide::Basics
                };
                self.set_screen(Screen::Controls { return_to });
            }
            UiCommand::SelectGuide(page) => {
                if self.guide != page {
                    self.guide = page;
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::OpenWardrobe => {
                self.play_ui(UiSound::Select);
                let return_to = self.return_to();
                let tab = if self.settings.progress.next().is_some()
                    && self.settings.look == Default::default()
                {
                    wardrobe::Tab::Body
                } else {
                    wardrobe::Tab::Looks
                };
                self.open_wardrobe(return_to, tab);
            }
            UiCommand::Dress(dress) => self.dress(dress),
            UiCommand::ConfirmWardrobe => self.wardrobe_input(MenuActions {
                confirm: true,
                ..Default::default()
            }),
            UiCommand::Ask(confirm) => {
                self.play_ui(UiSound::Select);
                self.confirm = Some(confirm);
                self.confirm_choice = 0;
            }
            UiCommand::ChooseConfirm(idx) => {
                if let Some(confirm) = self.confirm.take() {
                    if idx == 1 {
                        self.apply_command(confirm.command());
                    } else {
                        self.play_ui(UiSound::Back);
                    }
                }
            }
            UiCommand::Back => match self.screen {
                Screen::Together => self.leave_lobby(),
                Screen::Skiing if self.scout_from_overview => {
                    self.scout_from_overview = false;
                    self.camera
                        .set_mode(CamMode::from_preset(self.settings.camera));
                    self.restore_world_if_needed();
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Overview);
                }
                Screen::Overview => {
                    let origin = std::mem::take(&mut self.overview_return);
                    if let Some(run) = origin.run {
                        run.resume(self);
                    }
                    self.play_ui(UiSound::Back);
                    self.set_screen(origin.back);
                }
                Screen::Places => {
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Title);
                }
                Screen::Controls { return_to } => {
                    self.play_ui(UiSound::Back);
                    let target = if std::mem::take(&mut self.controls_from_settings) {
                        Screen::Settings { return_to }
                    } else {
                        match return_to {
                            ReturnTo::Title => Screen::Title,
                            ReturnTo::Overview => Screen::Overview,
                            ReturnTo::Pause => Screen::Pause,
                        }
                    };
                    self.set_screen(target);
                }
                Screen::Wardrobe { .. } if self.wardrobe.as_ref().is_some_and(|w| w.in_palette) => {
                    if let Some(room) = self.wardrobe.as_mut() {
                        room.in_palette = false;
                        self.scroll_to_focus = true;
                    }
                }
                Screen::Wardrobe { .. }
                    if self
                        .wardrobe
                        .as_ref()
                        .is_some_and(|w| w.tab == wardrobe::Tab::Share) =>
                {
                    self.dress(wardrobe::Dress::Tab(wardrobe::Tab::Looks));
                }
                Screen::Settings { .. } if self.settings_preview => {
                    self.apply_command(UiCommand::ToggleSettingsPreview);
                }
                Screen::Settings { return_to } | Screen::Wardrobe { return_to } => {
                    self.play_ui(UiSound::Back);
                    let target = match return_to {
                        ReturnTo::Title => Screen::Title,
                        ReturnTo::Overview => Screen::Overview,
                        ReturnTo::Pause => Screen::Pause,
                    };
                    self.set_screen(target);
                }
                Screen::Pause => {
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Skiing);
                }
                Screen::MountainMap if self.map.from_title => {
                    self.play_ui(UiSound::Back);
                    self.set_screen(Screen::Title);
                }
                from @ (Screen::MountainMap | Screen::Replay) => {
                    self.play_ui(UiSound::Back);
                    if from == Screen::Replay {
                        self.last_view = self.live_view;
                        self.last_snapshot = self.ride.advance(0.0, InputFrame::default());
                    }
                    // Replays opened on snow (including a fall) return to live play.
                    self.set_screen(if self.playback_from_pause {
                        Screen::Pause
                    } else {
                        Screen::Skiing
                    });
                }
                _ => {}
            },
            UiCommand::Quit => {
                self.quit_requested = true;
            }
            UiCommand::QuitToTitle => {
                self.play_ui(UiSound::Back);
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
                if self.expedition.take().is_some() {
                    self.reload_title_world();
                    return;
                }
                self.restore_world_if_needed();
                // The attract run starts fresh, not mid-crash or off at the pin.
                self.ride.restart(Some(self.ride.spawn()));
                self.attract = AttractPilot::default();
                self.last_snapshot = self.ride.snapshot().clone();
                self.last_snapshot.events.clear();
                self.pending_spray.clear();
                self.clear_spray_needed = true;
                self.reset_replay_snow_state();
                self.camera.reset_cut();
                self.title_focus = 0;
                self.set_screen(Screen::Title);
            }
            UiCommand::DropIn => {
                self.begin_drop_in();
            }
            UiCommand::ScoutDrop => self.enter_scout_from_overview(),
            #[cfg(any(test, not(target_arch = "wasm32")))]
            UiCommand::SelectDrop(i) => {
                if i >= self.drop_infos.len() {
                    return;
                }
                self.scroll_to_focus = true;
                self.settings.drop_index = i.min(self.drop_infos.len() - 1);
                self.settings_dirty = true;
                self.play_ui(UiSound::Move);
            }
            UiCommand::SelectOverviewTab(tab) => {
                if self.overview_tab != tab {
                    self.overview_tab = tab;
                    self.scroll_to_focus = true;
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::SelectWeather(_) if self.lobby.shared => {
                self.show_banner("Shared Alderhorn uses Bluebird powder", 3.);
            }
            UiCommand::SelectWeather(_) if self.lobby.group_guest() => {
                self.show_banner("The host chooses snow and weather", 3.);
            }
            UiCommand::SelectWeather(i)
                if self.lobby.group_active() && i >= self.custom_weather_index() =>
            {
                self.show_banner("Choose a preset to share conditions", 3.);
            }
            UiCommand::SelectWeather(i) => {
                self.scroll_to_focus = true;
                self.custom_focus = 0;
                self.settings.weather_index = i.min(self.custom_weather_index());
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
                self.play_ui(UiSound::Move);
            }
            UiCommand::SelectSki(ski) => {
                if !self.settings.progress.ski(ski) {
                    return;
                }
                self.gear_row = GearRow::Skis;
                self.settings.ski = ski;
                self.settings_dirty = true;
                self.play_ui(UiSound::Move);
            }
            UiCommand::SelectPoles(i) => {
                if i >= Part::Poles.styles().len()
                    || !wardrobe::Row::Style.offered(Part::Poles, i, self.settings.progress)
                {
                    return;
                }
                self.gear_row = GearRow::Poles;
                self.settings.look.part_mut(Part::Poles).style = i as u8;
                self.settings_dirty = true;
                self.play_ui(UiSound::Move);
            }
            UiCommand::PreviewPoles => {
                self.gear_row = GearRow::Poles;
                self.play_ui(UiSound::Select);
                self.open_wardrobe(ReturnTo::Overview, wardrobe::Tab::POLES);
            }
            UiCommand::SelectTimeOfDay(tod) => {
                self.gear_row = GearRow::Light;
                self.settings.time_of_day = tod;
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
                self.play_ui(UiSound::Move);
            }
            UiCommand::Pause => {
                self.pause();
            }
            UiCommand::Resume => {
                self.play_ui(UiSound::Select);
                self.set_screen(Screen::Skiing);
            }
            UiCommand::GetUp => {
                self.get_up_requested =
                    self.screen == Screen::Skiing && self.last_snapshot.mode == SkierMode::Crashed;
            }
            UiCommand::RestartRun => {
                if self.expedition.is_some() {
                    return;
                }
                self.play_ui(UiSound::Drop);
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
                self.ride.restart(self.ride.pin());
                self.finish_restart();
            }
            UiCommand::Gondola => {
                self.board();
            }
            UiCommand::EnterMountainMap => self.enter_map(),
            UiCommand::MapRun(index) => self.select_map_run(index),
            UiCommand::MapSkier(seat) => self.select_skier(seat),
            UiCommand::RideNearby(seat) => self.ride_nearby(seat),
            UiCommand::MapStart => self.start_map_run(),
            UiCommand::MapCentre => self.centre_map(),
            UiCommand::MapMark => self.mark_map(),
            UiCommand::EnterReplay => self.enter_replay(),
            UiCommand::Photo(action) => self.frame_photo(action),
            UiCommand::ClearTracks => {
                self.play_ui(UiSound::Select);
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
                self.ride.clear_tracks();
                self.trail.clear();
                self.pending_spray.clear();
                self.clear_spray_needed = true;
                self.reset_replay_snow_state();
                self.show_banner("Fresh snow — tracks cleared", 2.2);
            }
            UiCommand::ClearPin | UiCommand::UndoClearPin => {
                if self.expedition.is_some() || self.confirm.is_some() {
                    return;
                }
                let (pin, message) = if cmd == UiCommand::ClearPin {
                    let Some(pin) = self.ride.pin() else {
                        return;
                    };
                    self.removed_pin = (self.screen == Screen::Pause).then_some(pin);
                    (None, "Restart pin removed")
                } else {
                    if self.screen != Screen::Pause || self.ride.pin().is_some() {
                        return;
                    }
                    let Some(pin) = self.removed_pin.take() else {
                        return;
                    };
                    (Some(pin), "Restart pin restored")
                };
                self.play_ui(UiSound::Select);
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
                self.settings.set_run_pin(self.ride.place(), pin);
                self.settings_dirty = true;
                self.restore_pin();
                self.show_banner(message, 2.2);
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
                    self.refresh_replay();
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayPrevShot => {
                if let Some(p) = &mut self.replay_player {
                    prev_shot(p);
                    self.refresh_replay();
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayToggleOrbit => {
                if let Some(p) = &mut self.replay_player {
                    if p.is_free_orbit() {
                        exit_free_orbit(p);
                    } else {
                        p.orbit_from(self.last_view.eye, self.last_view.fov.to_radians());
                    }
                    self.camera_cut_needed = true;
                    self.refresh_replay();
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayRecenter => {
                if let Some(p) = &mut self.replay_player
                    && p.is_free_orbit()
                {
                    p.recenter_orbit(&self.last_snapshot);
                    self.camera_cut_needed = true;
                    self.refresh_replay();
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::ReplayNextView => {
                self.next_replay_view();
                self.refresh_replay();
                self.play_ui(UiSound::Move);
            }
            UiCommand::ReplayScrub(t) => {
                if let Some(p) = &mut self.replay_player {
                    if !p.is_paused() {
                        replay_toggle_pause(p);
                    }
                    scrub(p, t);
                    self.refresh_replay();
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplayShowClip => {
                if self.screen == Screen::Replay
                    && self
                        .playback
                        .notice(false)
                        .is_some_and(|(_, failed, _)| !failed)
                    && self.photo.is_none()
                    && !self.note_open
                    && self.confirm.is_none()
                {
                    self.playback.show_clip = true;
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplaySaveClip => {
                let ready = self.screen == Screen::Replay
                    && self.confirm.is_none()
                    && !self.note_open
                    && self
                        .replay_player
                        .as_ref()
                        .is_some_and(|p| !p.clip().is_empty());
                if ready {
                    self.playback.request_clip();
                    self.play_ui(UiSound::Select);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplaySaveFullReplay => self.request_full_replay(),
            // A running export was cancelled above. There is none here.
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplayCancelClip => {}
            UiCommand::ExitReplay => self.apply_command(UiCommand::Back),
            UiCommand::SaveSettings => {
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
            }
            UiCommand::SelectOptionsTab(tab) => {
                if self.options_tab != tab {
                    self.options_tab = tab;
                    self.settings_preview = false;
                    self.camera_cut_needed = true;
                    self.options_focus = 0;
                    self.scroll_to_focus = true;
                    self.play_ui(UiSound::Move);
                }
            }
            UiCommand::StepSetting { down } => self.move_setting(down),
            UiCommand::ToggleSettingsPreview => {
                if matches!(self.screen, Screen::Settings { .. }) && self.options_tab.has_preview()
                {
                    self.settings_preview = !self.settings_preview;
                    self.camera_cut_needed = true;
                    self.play_ui(if self.settings_preview {
                        UiSound::Select
                    } else {
                        UiSound::Back
                    });
                }
            }
            UiCommand::OptionChanged(id) => {
                // Other options must not undo a camera picked while skiing.
                if id == OptionId::Camera {
                    self.camera
                        .set_mode(CamMode::from_preset(self.settings.camera));
                    self.camera_cut_needed = true;
                }
                self.settings_dirty = true;
                self.sync_settings_to_subsystems();
            }
            UiCommand::ResetOptions(tab) => {
                self.play_ui(UiSound::Select);
                let defaults = UserSettings::default();
                for &id in tab.options() {
                    id.reset(&mut self.settings, &defaults);
                }
                self.apply_command(if tab == OptionsTab::Camera {
                    UiCommand::OptionChanged(OptionId::Camera)
                } else {
                    UiCommand::SaveSettings
                });
                self.show_banner(format!("{} defaults restored", tab.label()), 1.5);
            }
            UiCommand::RetryLoad => {
                self.play_ui(UiSound::Select);
                self.loader = None;
                self.set_screen(Screen::Loading {
                    next: PostLoadTarget::Title,
                });
            }
        }
    }
}
