//! Commands shared by pointer, keyboard and gamepad controls. Each is carried out beside
//! the thing it belongs to. This is who gets it.

use super::*;

impl ReturnTo {
    fn screen(self) -> Screen {
        match self {
            Self::Title => Screen::Title,
            Self::Overview => Screen::Overview,
            Self::Pause => Screen::Pause,
        }
    }
}

impl GameSession {
    /// Where a menu opened now goes back to.
    pub(super) fn return_to(&self) -> ReturnTo {
        match self.screen {
            Screen::Title => ReturnTo::Title,
            Screen::Overview => ReturnTo::Overview,
            _ => ReturnTo::Pause,
        }
    }

    /// Hands the command to what is in front of the menus, if anything is. It drops the
    /// commands it does not know.
    fn taken_in_front(&mut self, cmd: &UiCommand) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.archive.is_some() {
                if *cmd == UiCommand::Back {
                    self.archive = None;
                }
                return true;
            }
            if self.asks_to_share() {
                self.answer_sharing(cmd);
                return true;
            }
        }
        if self.photo.is_some() {
            self.photo_command(cmd);
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.screen == Screen::Replay
            && self.replay.playback.exporting()
            && *cmd != UiCommand::ReplayNote
        {
            self.export_command(cmd);
            return true;
        }
        if self.map.ascent.is_some() {
            self.lift_command(cmd);
            return true;
        }
        // The pending job owns the world and its selected conditions.
        matches!(self.screen, Screen::Loading { .. })
    }

    /// Executes a UI command produced by pointer clicks or keyboard/gamepad menus.
    pub fn apply_command(&mut self, cmd: UiCommand) {
        if cmd != UiCommand::Quit && self.taken_in_front(&cmd) {
            return;
        }
        match cmd {
            UiCommand::None => {}
            UiCommand::Back => self.go_back(),
            UiCommand::Quit => self.quit_requested = true,
            UiCommand::QuitToTitle => self.quit_to_title(),
            UiCommand::LeaveGroup => {
                if self.lobby.invited() && matches!(self.screen, Screen::Pause | Screen::Together) {
                    if self.screen == Screen::Pause {
                        self.quit_to_title();
                    }
                    self.disconnect();
                    self.company = None;
                    self.lobby.focus = 0;
                }
            }
            UiCommand::Ask(confirm) => self.ask(confirm),
            UiCommand::ChooseConfirm(index) => self.answer(index),
            UiCommand::RetryLoad => self.retry_load(),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::OpenDownloadPage => self.request_download_page(),

            UiCommand::OpenAfterglow => self.open_afterglow(),
            UiCommand::Encore(encore) => self.ask_encore(encore),
            UiCommand::NewExpedition => self.new_expedition(),
            UiCommand::ExpeditionChoice(choice) => self.choose_expedition(choice),

            UiCommand::RideOnline => self.ride_online(),
            UiCommand::OpenTogether => self.open_together(),
            UiCommand::Together(action) => self.together(action),

            UiCommand::BigAir => self.drop_into_big_air(),
            UiCommand::Visit(id) => self.visit(id),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::DropTestHill => self.drop_on_test_hill(),
            UiCommand::GoOverview => self.go_overview(),
            #[cfg(any(test, not(target_arch = "wasm32")))]
            UiCommand::SelectDrop(index) => self.select_drop(index),
            UiCommand::SelectOverviewTab(tab) => self.select_overview_tab(tab),
            UiCommand::SelectWeather(index) => self.select_weather(index),
            UiCommand::SelectSki(ski) => self.select_ski(ski),
            UiCommand::SelectPoles(index) => self.select_poles(index),
            UiCommand::PreviewPoles => self.preview_poles(),
            UiCommand::SelectTimeOfDay(time) => self.select_time_of_day(time),
            UiCommand::DropIn => self.begin_drop_in(),
            UiCommand::ScoutDrop => self.enter_scout_from_overview(),
            UiCommand::ScoutFlyover => {
                if self.screen == Screen::Skiing && self.scout_from_overview {
                    self.camera.toggle_flyover();
                }
            }

            UiCommand::Pause => {
                self.pause();
            }
            // There is no song left to go back to.
            UiCommand::Resume if self.results.is_some() => self.quit_to_title(),
            UiCommand::Resume => {
                self.play_ui(UiSound::Select);
                self.set_screen(Screen::Skiing);
            }
            UiCommand::GetUp => {
                self.get_up_requested =
                    self.screen == Screen::Skiing && self.last_snapshot.mode == SkierMode::Crashed;
            }
            UiCommand::RestartRun => self.restart_run(),
            UiCommand::ClearTracks => self.clear_tracks(),
            UiCommand::ClearPin => self.remove_pin(),
            UiCommand::UndoClearPin => self.undo_remove_pin(),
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
            UiCommand::CycleOverlay => {
                self.overlay = self.overlay.cycle();
                self.play_ui(UiSound::Move);
            }

            UiCommand::Photo(action) => self.frame_photo(action),
            UiCommand::ChooseReplay => self.choose_replay(),
            UiCommand::PreviousRide(i) => self.previous_ride(i),
            UiCommand::EnterReplay => self.enter_replay(),
            UiCommand::ExitReplay => self.apply_command(UiCommand::Back),
            UiCommand::ReplayTogglePause => self.replay_pause(),
            UiCommand::ReplayToggleSlowMo => self.replay_slow_motion(),
            UiCommand::ReplayNextShot => self.replay_shot(next_shot),
            UiCommand::ReplayPrevShot => self.replay_shot(prev_shot),
            UiCommand::ReplayToggleOrbit => self.replay_orbit(),
            UiCommand::ReplayRecenter => self.replay_recenter(),
            UiCommand::ReplayNextView => {
                self.next_replay_view();
                self.refresh_replay();
                self.play_ui(UiSound::Move);
            }
            UiCommand::ReplayScrub(time) => self.replay_scrub(time),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplayShowClip => self.show_clip(),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplayTrim => self.mark_trim(),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplaySaveClip => self.save_clip(),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplaySaveFullReplay => self.request_full_replay(),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplayNote => {
                if self.screen == Screen::Replay && self.replay.frame.is_some() {
                    self.replay.playback.note_requested = true;
                }
            }
            // A running export was cancelled above. There is none here.
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ReplayCancelClip => {}

            UiCommand::OpenWardrobe => self.enter_wardrobe(),
            UiCommand::Dress(dress) => self.dress(dress),
            UiCommand::ConfirmWardrobe => self.wardrobe_input(MenuActions {
                confirm: true,
                ..Default::default()
            }),

            UiCommand::OpenSettings => self.open_settings(),
            UiCommand::SaveSettings => self.save_settings(),
            UiCommand::SelectOptionsTab(tab) => self.select_options_tab(tab),
            UiCommand::StepSetting { down } => self.move_setting(down),
            UiCommand::ToggleSettingsPreview => self.toggle_settings_preview(),
            UiCommand::OptionChanged(id) => self.option_changed(id),
            UiCommand::ResetOptions(tab) => self.reset_options(tab),
            UiCommand::OpenControls => self.open_controls(),
            UiCommand::SelectGuide(page) => self.select_guide(page),
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::OpenReports => self.open_reports(),
            // Only the question itself is answered this way, above.
            #[cfg(not(target_arch = "wasm32"))]
            UiCommand::ShareReports(_) => {}
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            UiCommand::DebugTools => self.toggle_debug_tools(),
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            UiCommand::CopyFeel => self.copy_feel(),
        }
    }

    fn go_back(&mut self) {
        if self.afterglow_open {
            self.afterglow_open = false;
            self.play_ui(UiSound::Back);
            return;
        }
        if matches!(self.screen, Screen::Wardrobe { .. }) && self.close_wardrobe_page() {
            return;
        }
        match self.screen {
            Screen::Together => self.leave_lobby(),
            Screen::Skiing if self.scout_from_overview => {
                self.scout_from_overview = false;
                self.camera
                    .set_mode(CamMode::from_preset(self.settings.view.camera));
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
            Screen::Controls { return_to } => {
                self.play_ui(UiSound::Back);
                let from_settings = std::mem::take(&mut self.controls_from_settings);
                self.set_screen(if from_settings {
                    Screen::Settings { return_to }
                } else {
                    return_to.screen()
                });
            }
            #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
            Screen::Settings { .. } if self.debug_tools => self.toggle_debug_tools(),
            Screen::Settings { .. } if self.settings_preview => self.toggle_settings_preview(),
            Screen::Settings { return_to } | Screen::Wardrobe { return_to } => {
                self.play_ui(UiSound::Back);
                self.set_screen(return_to.screen());
            }
            Screen::Pause if self.choosing_replay() => {
                self.menus.pause_focus = self.menus.replay_parent.take().unwrap();
                self.play_ui(UiSound::Back);
            }
            Screen::Pause if self.results.is_some() => self.quit_to_title(),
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
        }
    }
}
