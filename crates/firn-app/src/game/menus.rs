//! Keyboard and controller navigation for the menus.

use super::*;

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

impl GameSession {
    fn step_conditions(&mut self, actions: MenuActions) {
        if actions.up || actions.down {
            let current = self.settings.weather_index + self.custom_focus;
            let row = if actions.down {
                (current + 1) % 12
            } else if current == 0 {
                4
            } else {
                current - 1
            };
            self.settings.weather_index = row.min(4);
            self.custom_focus = row.saturating_sub(4);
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
    pub(super) fn step_title(&mut self, dt_clamped: f64, actions: MenuActions) {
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
        if self.load_error.is_some() && actions.action_y {
            self.apply_command(UiCommand::RetryLoad);
            return;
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

    pub(super) fn step_overview(&mut self, dt_clamped: f64, look: DVec2, actions: MenuActions) {
        // Frame the selected drop point live on the 3D mountain.
        if let Some(world) = self.ride.hill.world() {
            self.last_view =
                self.camera
                    .overview_view(world, self.settings.drop_index.min(5), look, dt_clamped);
        } else {
            self.last_view = self.camera.update(
                &self.last_snapshot,
                &*self.ride.hill,
                dt_clamped,
                InputFrame::default(),
                look,
            );
        }

        self.scroll_overview |= actions.tab_prev || actions.tab_next || actions.up || actions.down;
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
                OverviewTab::Conditions => self.step_conditions(actions),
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

    pub(super) fn step_pause(&mut self, actions: MenuActions) {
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

    pub(super) fn step_settings(
        &mut self,
        return_to: SettingsReturn,
        dt_clamped: f64,
        actions: MenuActions,
    ) {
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
