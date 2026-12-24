//! Commands shared by pointer, keyboard and gamepad controls.

use super::*;

impl GameSession {
    /// Executes a UI command produced by pointer clicks or keyboard/gamepad menus.
    pub fn apply_command(&mut self, cmd: UiCommand) {
        // The pending job owns the world and its selected conditions.
        if matches!(self.screen, Screen::Loading { .. }) && cmd != UiCommand::Quit {
            return;
        }
        match cmd {
            UiCommand::None => {}
            UiCommand::GoOverview => {
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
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
                Screen::LookBack | Screen::Replay => {
                    self.play_ui(UiSound::Back);
                    self.last_view = self.live_view;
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
                self.custom_focus = 0;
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
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
                self.ride.restart(self.ride.pin());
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
                self.trail.record(&self.last_snapshot);
                self.sync_settings_to_subsystems();
                self.crash_timer = 0.0;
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
            UiCommand::EnterLookBack => self.enter_look_back(),
            UiCommand::EnterReplay => self.enter_replay(),
            UiCommand::ClearTracks => {
                self.play_ui(UiSound::Select);
                #[cfg(not(target_arch = "wasm32"))]
                self.end_input_session();
                self.ride.clear_tracks();
                self.trail.clear();
                self.pending_spray.clear();
                self.clear_spray_needed = true;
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
