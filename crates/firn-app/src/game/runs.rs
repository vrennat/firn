//! Mountain loading, drop selection, run setup and input tapes.

use super::*;

impl GameSession {
    fn prepare_test_hill(&mut self, setup: Setup) {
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
            self.prepare_test_hill(setup);
            self.finish_enter_skiing();
            return;
        }

        let desired_key = WeatherKey {
            weather_index: self.settings.weather_index,
            custom: self.settings.custom_weather,
            snow_tune: self.snow_tune.clone(),
        };

        self.restore_world_if_needed();

        // A failed load leaves a playable Test Hill, never a substitute mountain.
        if self.ride.hill.world().is_none() {
            self.loader = None;
            self.set_screen(Screen::Loading {
                next: PostLoadTarget::DropIn,
            });
            return;
        }

        // If weather changed, bake asynchronously without freezing the window.
        if self.weather_key.as_ref() != Some(&desired_key) {
            let placeholder = Ride::real_test_hill(
                Lane::Groomed,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            );
            let old = std::mem::replace(&mut self.ride, placeholder);
            if let Some(world) = old.into_world() {
                self.loader.get_or_insert_default().start_weather_bake(
                    world,
                    preset,
                    self.snow_tune.clone(),
                );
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
            self.prepare_test_hill(setup);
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
        if self.ride.hill.world().is_none() {
            return Err("Mountain unavailable".into());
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

    pub(super) fn restore_pin(&mut self) {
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_recording(&mut self) {
        self.end_input_session();
        // The panel can start a recording before the first drop-in.
        self.restore_pin();
        self.ride.start_recording(self.recorded_mountain());
        self.finish_enter_skiing();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_playback(
        &mut self,
        tape: crate::ride::RecordedRun,
    ) -> Result<(), &'static str> {
        if tape.mountain != self.recorded_mountain() {
            return Err("Select the recorded mountain and conditions first");
        }
        self.ride.start_playback(tape)?;
        if let Some(sim) = self.ride.sim() {
            self.skier_tune = sim.skier.tune.clone();
            self.snow_tune = sim.snow.clone();
        }
        self.finish_enter_skiing();
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn end_input_session(&mut self) {
        let playback = self.ride.is_playing_back();
        self.ride.end_input_session();
        if playback {
            self.restore_pin();
        }
        self.sync_settings_to_subsystems();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn restart_with_tuning(
        &mut self,
        (seed, spawn): (Option<u64>, firn_sim::sim::Spawn),
    ) {
        // Both slots share a start, but mountain and fixture coordinates are unrelated.
        let spawn = if seed == self.ride.hill.world().map(World::seed)
            && self.ride.hill.bounds().contains(spawn.x, spawn.z)
        {
            spawn
        } else {
            self.ride.spawn()
        };
        let setup = self.ride.sim().map(|s| s.setup).unwrap_or_default();
        self.ride.stop_recording();
        self.ride.reset_sim(
            spawn,
            setup,
            self.skier_tune.clone(),
            self.snow_tune.clone(),
        );
        self.finish_enter_skiing();
    }

    fn finish_enter_skiing(&mut self) {
        if !self.ride.is_playing_back() {
            self.restore_pin();
        }
        self.scout_from_overview = false;
        self.camera_cut_needed = true;
        self.pin_toast_timer = 0.0;
        self.sync_settings_to_subsystems();
        self.replay_buffer.clear();
        self.replay_player = None;
        self.last_replay_frame = None;
        self.replay_spray_cursor = None;
        self.pending_spray.clear();
        self.clear_spray_needed = true;
        self.trail.clear();
        self.restart_hold_progress = 0.0;
        self.crash_timer = 0.0;
        self.camera
            .set_mode(CamMode::from_preset(self.settings.camera));
        self.camera.reset_cut();
        self.last_snapshot = self.ride.snapshot().clone();
        self.last_view = self.camera.update(
            &self.last_snapshot,
            &*self.ride.hill,
            0.0,
            InputFrame::default(),
            DVec2::ZERO,
        );
        self.trail.record(&self.last_snapshot);
        self.stats = RunStats::default();
        self.stats.record(&self.last_snapshot);
        self.replay_buffer.record(&self.last_snapshot, &[], &[]);
        self.set_screen(Screen::Skiing);
    }

    /// Enters Scout free-flight camera above the currently selected drop point.
    pub fn enter_scout_from_overview(&mut self) {
        if self.settings.drop_index == 6 {
            self.prepare_test_hill(build_setup(&self.settings, &self.active_weather()));
        } else if self.ride.hill.world().is_none() {
            self.set_screen(Screen::Title);
            return;
        }
        self.last_snapshot = self.ride.snapshot().clone();
        self.last_snapshot.events.clear();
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

    pub(super) fn restore_world_if_needed(&mut self) {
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

    pub(super) fn install_world(&mut self, world: World) -> Result<(), String> {
        let spawn = drop_spawn(&world, self.settings.drop_index.min(5))?;
        let drop_infos = build_drop_infos(&world);
        self.ride = Ride::real_mountain(
            world,
            spawn,
            build_setup(&self.settings, &self.active_weather()),
            self.skier_tune.clone(),
            self.snow_tune.clone(),
        )?;
        self.drop_infos = drop_infos;
        self.load_error = None;
        self.weather_key = Some(WeatherKey {
            weather_index: self.settings.weather_index,
            custom: self.settings.custom_weather,
            snow_tune: self.snow_tune.clone(),
        });
        self.last_snapshot = self.ride.snapshot().clone();
        Ok(())
    }

    pub(super) fn step_loading(&mut self, next: PostLoadTarget) {
        let Some(loader) = self.loader.as_mut() else {
            // Start a retry only on the loading screen. Quitting beforehand
            // must not launch another background generation.
            if !self.quit_requested {
                let mut loader = WorldLoader::new();
                loader.start_initial_load(self.active_weather(), self.snow_tune.clone());
                self.loader = Some(loader);
            }
            return;
        };
        if let Some(res) = loader.poll() {
            self.loader = None;
            match res.and_then(|world| self.install_world(world)) {
                Ok(()) => match next {
                    PostLoadTarget::Title => {
                        self.camera.set_mode(CamMode::Chase);
                        self.camera.reset_cut();
                        self.set_screen(Screen::Title);
                    }
                    PostLoadTarget::DropIn => self.finish_enter_skiing(),
                },
                Err(err) => {
                    log::error!("world load error: {err}");
                    self.load_error = Some(err);
                    self.set_screen(Screen::Title);
                }
            }
        }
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

pub(super) fn fallback_drop_infos() -> Vec<DropInfo> {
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
