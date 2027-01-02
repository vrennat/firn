//! Mountain loading, drop selection, run setup and input tapes.

use super::{
    loader::{Loaded, Outlook},
    *,
};

#[cfg(not(target_arch = "wasm32"))]
impl WeatherKey {
    /// The snow baked into the terrain may differ from the live F1 tuning.
    pub(crate) fn recorded_world(&self, place: &Arc<Mountain>) -> Result<World, String> {
        if !self.snow_tune.sound() {
            return Err("Invalid recorded snowpack".into());
        }
        loader::load_or_build(place, &self.preset(), &self.snow_tune)
    }
}

impl GameSession {
    /// Keep the two sets of skis distinct when both players arrive at
    /// the bell together. The regular starting gate stays on the centreline.
    pub(super) fn departure(
        &self,
        world: &World,
        drop: usize,
    ) -> Result<firn_sim::sim::Spawn, String> {
        let mut spawn = drop_spawn(world, drop)?;
        if world.mountain().id == firn_world::HOME && drop == 0 {
            // Fan out in four rows, starting with the ordinary pair of gates.
            // Only the public relay assigns a numbered seat.
            let (across, down) = if let Some(seat) = self.lobby.seat {
                let i = usize::from(seat - 1);
                ([0., 3.5, -3.5, 7.][i % 4], (i / 4) as f64 * 3.5)
            } else if self.lobby.guest {
                (3.5, 0.)
            } else {
                return Ok(spawn);
            };
            spawn.x += across * spawn.heading.z + down * spawn.heading.x;
            spawn.z += down * spawn.heading.z - across * spawn.heading.x;
        }
        Ok(spawn)
    }

    /// Lifts and direct map travel keep the same mountain, tracks and
    /// waypoint. Start at the gate, then use this run's pin for restarts.
    pub(super) fn start_at_drop(&mut self, index: usize) -> bool {
        let Some(spawn) = self
            .ride
            .hill
            .world()
            .and_then(|w| self.departure(w, index).ok())
        else {
            return false;
        };
        self.play_ui(UiSound::Drop);
        self.settings.run.drop_index = index;
        self.settings_dirty = true;
        self.ride.restart_at_drop(spawn);
        self.restore_pin();
        self.finish_restart();
        true
    }

    /// The weather worker and the Test Hill cache both hand this mountain
    /// back to a live run.
    fn take_live_mountain(&mut self, setup: Setup) -> Option<Loaded> {
        let mut old = std::mem::replace(
            &mut self.ride,
            Ride::real_test_hill(
                Lane::Groomed,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            ),
        );
        let groundwork = old.groundwork.take();
        let world = old.into_world()?;
        Some(Loaded { world, groundwork })
    }

    fn prepare_test_hill(&mut self, setup: Setup) {
        if let Some(loaded) = self.take_live_mountain(setup) {
            self.cached_world = Some(loaded);
        }
        self.drop_infos = vec![test_hill_info()];
    }

    /// Puts the skier at the chosen place if its ground is at hand. A mountain that
    /// was left for the Test Hill is.
    fn stand_on_place(&mut self) -> bool {
        let Some(mountain) = self.settings.mountain() else {
            if self.ride.hill.world().is_some() {
                self.prepare_test_hill(self.live_setup(&self.active_weather()));
            }
            self.drop_infos = vec![test_hill_info()];
            return true;
        };
        self.restore_world_if_needed();
        self.ride.place() == mountain.id
    }

    /// Goes to the chosen place, over the loading screen if it is another one than
    /// the last.
    pub(super) fn enter_place(&mut self, next: PostLoadTarget) {
        if !self.stand_on_place() {
            self.load_place(next);
            return;
        }
        self.camera_cut_needed = true;
        match next {
            PostLoadTarget::Title => self.set_screen(Screen::Title),
            PostLoadTarget::Overview => self.set_screen(Screen::Overview),
            PostLoadTarget::DropIn => self.begin_drop_in(),
        }
    }

    /// Lets go of the last mountain, so that there is only ever one in memory.
    pub(super) fn load_place(&mut self, next: PostLoadTarget) {
        self.prepare_test_hill(self.live_setup(&self.active_weather()));
        self.cached_world = None;
        self.weather_key = None;
        self.loader = None;
        self.drop_infos = fallback_drop_infos(self.settings.mountain());
        self.set_screen(Screen::Loading { next });
    }

    /// Re-applies current `UserSettings` weather/drop/ski and enters `Skiing`.
    /// If the world needs a fresh weather bake, runs asynchronously via `Loading`.
    pub fn begin_drop_in(&mut self) {
        self.begin_drop_in_near(None);
    }

    // Never carry a pose through a loading screen. Only a ready mountain
    // can use it to choose a one-off start beside the host.
    pub(super) fn begin_drop_in_near(&mut self, host: Option<DVec3>) {
        if matches!(self.screen, Screen::Loading { .. }) {
            return;
        }
        if std::mem::take(&mut self.overview_return).run.is_some() {
            #[cfg(not(target_arch = "wasm32"))]
            self.end_input_session();
            self.settings_dirty = true;
        }
        self.play_ui(UiSound::Drop);
        self.scout_from_overview = false;
        let preset = self.active_weather();
        let setup = self.live_setup(&preset);

        if self.settings.mountain().is_none() {
            self.prepare_test_hill(setup);
            self.finish_enter_skiing();
            return;
        }

        let desired_key = WeatherKey {
            weather_index: self.settings.run.weather_index,
            custom: self.settings.run.custom_weather,
            snow_tune: self.snow_tune.clone(),
        };

        // A failed load leaves a playable Test Hill, never a substitute mountain.
        if !self.stand_on_place() {
            self.load_place(PostLoadTarget::DropIn);
            return;
        }

        // If weather changed, bake asynchronously without freezing the window.
        if self.weather_key.as_ref() != Some(&desired_key) {
            let outlook = self.outlook(self.ride.place());
            if let Some(Loaded { world, .. }) = self.take_live_mountain(setup) {
                self.loader.get_or_insert_default().start_weather_bake(
                    world,
                    preset,
                    self.snow_tune.clone(),
                    outlook,
                );
                self.set_screen(Screen::Loading {
                    next: PostLoadTarget::DropIn,
                });
                return;
            }
        }

        // Same weather: simply reset skier to the chosen drop point.
        if let Some(world) = self.ride.hill.world()
            && let Ok(spawn) = self.departure(world, self.settings.run.drop_index)
        {
            self.ride.reset_sim(
                spawn,
                setup,
                self.skier_tune.clone(),
                self.snow_tune.clone(),
            );
            // Keep the regular gate if it's already within the search radius.
            // A nearby start must not replace the gate or the saved pin.
            if let Some(at) = host
                && (spawn.x - at.x).hypot(spawn.z - at.z) > 15.
                && let Some(near) = map::nearby::search(&*self.ride.hill, at, &[at], 0.)
            {
                self.ride.restart(Some(near));
            }
        }
        self.finish_enter_skiing();
    }

    /// Synchronous drop-in helper used by headless scenarios (`cargo xtask scenario shell`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drop_in_sync(&mut self) -> Result<(), String> {
        let preset = self.active_weather();
        let setup = self.live_setup(&preset);
        let desired_key = WeatherKey {
            weather_index: self.settings.run.weather_index,
            custom: self.settings.run.custom_weather,
            snow_tune: self.snow_tune.clone(),
        };
        let Some(mountain) = self.settings.mountain() else {
            self.prepare_test_hill(setup);
            self.finish_enter_skiing();
            return Ok(());
        };
        if !self.stand_on_place() {
            self.cached_world = None;
            let world = loader::load_or_build(mountain, &preset, &self.snow_tune)?;
            self.install_world(world);
        }
        if self.weather_key.as_ref() != Some(&desired_key)
            && let Some(world) = self.ride.world_mut()
        {
            world.apply_conditions(&preset, &self.snow_tune);
            self.drop_infos = build_drop_infos(world);
            self.weather_key = Some(desired_key);
        }
        if let Some(world) = self.ride.hill.world() {
            let spawn = self.departure(world, self.settings.run.drop_index)?;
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
        if self.expedition.is_some() {
            return;
        }
        let pin = self.settings.run_pin(self.ride.place());
        let valid = pin.filter(|p| {
            self.ride.hill.bounds().contains(p.x, p.z)
                && p.speed == 0.0
                && p.heading.is_finite()
                && (p.heading.length_squared() - 1.0).abs() < 1e-6
        });
        let dry = valid.map(|p| self.ride.hill.world().map_or(p, |w| w.dry_start(p)));
        if dry != valid {
            self.settings.set_run_pin(self.ride.place(), dry);
            self.settings_dirty = true;
        }
        if let Some(sim) = self.ride.sim_mut() {
            sim.set_pin(dry);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check_tape_start(&self) -> Result<(), &'static str> {
        // Both tape actions switch screens. Admission has to finish on
        // Ski together, even when the request is still queued this frame.
        if self.lobby.mountain_requested() && self.lobby.seat.is_none() {
            return Err("Wait until you join Alderhorn");
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_recording(&mut self) -> Result<(), &'static str> {
        self.check_tape_start()?;
        // Recording resets the sim at the current pose. A tape's last
        // position must stay private until the player drops in again.
        if self.lobby.shared && self.ride.began_with_playback() {
            return Err("Choose a run and drop in before recording");
        }
        self.end_input_session();
        // The panel can start a recording before the first drop-in.
        self.restore_pin();
        self.ride.start_recording(self.recorded_mountain());
        self.finish_enter_skiing();
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_playback(
        &mut self,
        tape: crate::ride::RecordedRun,
    ) -> Result<(), &'static str> {
        self.check_tape_start()?;
        if tape.place != self.ride.place() || tape.mountain != self.recorded_mountain() {
            return Err("Select the recorded mountain and conditions first");
        }
        // The tape owns its sim, including restarts on the same tracks.
        // A fresh drop must still use the player's live F1 tunings.
        self.ride.start_playback(tape)?;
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
    pub(crate) fn restart_with_tuning(&mut self, (place, spawn): (String, firn_sim::sim::Spawn)) {
        // Both slots share a start, but positions mean nothing in another place.
        let spawn =
            if place == self.ride.place() && self.ride.hill.bounds().contains(spawn.x, spawn.z) {
                self.ride.hill.world().map_or(spawn, |w| w.dry_start(spawn))
            } else {
                self.ride.spawn()
            };
        self.ride.stop_recording();
        self.ride
            .reset_on_current_run(spawn, self.skier_tune.clone(), self.snow_tune.clone());
        self.finish_enter_skiing();
    }

    pub(super) fn finish_enter_skiing(&mut self) {
        self.segment = Default::default();
        self.finishes.place(&self.ride);
        self.finishes.reset();
        if !self.ride.is_playing_back() {
            self.restore_pin();
        }
        self.scout_from_overview = false;
        self.camera_cut_needed = true;
        self.sync_settings_to_subsystems();
        self.history = history::History::new(self.settings.run.drop_index);
        self.replay_buffer.clear();
        #[cfg(not(target_arch = "wasm32"))]
        self.friend_track.clear();
        self.replay = Default::default();
        self.queued.start_over();
        self.trail.clear();
        self.map = Default::default();
        self.camera
            .set_mode(CamMode::from_preset(self.settings.view.camera));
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
        self.segment.stats.record(&self.last_snapshot);
        self.replay_buffer.record(&self.last_snapshot, &[], &[]);
        self.set_screen(Screen::Skiing);
        self.hints = hints::Hints::at_drop(self.nearby_lift().map(|l| l.drop));
        #[cfg(not(target_arch = "wasm32"))]
        if std::mem::take(&mut self.lobby.pause_on_drop) {
            self.pause();
        }
    }

    /// Enters Scout free-flight camera above the currently selected drop point.
    pub fn enter_scout_from_overview(&mut self) {
        if !self.stand_on_place() {
            self.set_screen(Screen::Title);
            return;
        }
        self.last_snapshot = self.ride.snapshot().clone();
        self.last_snapshot.events.clear();
        self.play_ui(UiSound::Select);
        self.scout_from_overview = true;
        let idx = self.settings.run.drop_index;
        if let Some(world) = self.ride.hill.world()
            && let Some(dp) = world.drop_points().get(idx)
        {
            self.camera.snap_scout_to(dp.position, dp.facing);
            self.camera.scout_run(world, idx);
        } else {
            let pos = self.last_snapshot.com;
            self.camera.snap_scout_to(pos, DVec3::Z);
        }
        self.last_view = self.camera.update(
            &self.last_snapshot,
            &*self.ride.hill,
            0.,
            Default::default(),
            Default::default(),
        );
        self.set_screen(Screen::Skiing);
    }

    pub(super) fn restore_world_if_needed(&mut self) {
        if self.ride.hill.world().is_none()
            && let Some(Loaded { world, groundwork }) = self.cached_world.take()
        {
            self.put_on(world);
            self.ride.groundwork = groundwork;
        }
    }

    /// Puts the skier on `world`, at the chosen drop if it is the chosen place.
    fn put_on(&mut self, world: World) {
        let drop = self.settings.run.drop_index;
        let drop = drop.min(world.drop_points().len() - 1);
        // There is a drop by that number, so this cannot fail.
        let Ok(spawn) = self.departure(&world, drop) else {
            return;
        };
        self.attract = AttractPilot::default();
        self.drop_infos = build_drop_infos(&world);
        self.ride = Ride::real_mountain(
            world,
            spawn,
            self.live_setup(&self.active_weather()),
            self.skier_tune.clone(),
            self.snow_tune.clone(),
        );
    }

    pub(super) fn install_world(&mut self, world: World) {
        self.put_on(world);
        self.camera.leave_overview();
        self.load_error = None;
        self.weather_key = Some(WeatherKey {
            weather_index: self.settings.run.weather_index,
            custom: self.settings.run.custom_weather,
            snow_tune: self.snow_tune.clone(),
        });
        self.last_snapshot = self.ride.snapshot().clone();
    }

    fn outlook(&self, place: &str) -> Outlook {
        Outlook {
            sun: if self.lobby.shared {
                TimeOfDay::Midday.lighting().0
            } else {
                self.render_cfg.sun
            },
            drop: self.settings.run.drop_index,
            pin: self.settings.run_pin(place).map(|p| (p.x, p.z)),
        }
    }

    /// Loads the chosen mountain in the background. The menus need one behind them,
    /// so on the Test Hill that is the first.
    pub(super) fn start_loading(&mut self) {
        let mountain = match &self.expedition {
            Some(_) => expedition::mountain().clone(),
            None => self.settings.mountain().unwrap_or(home()).clone(),
        };
        let mut loader = WorldLoader::new();
        let outlook = self.outlook(&mountain.id);
        let snow = self.snow_tune.clone();
        loader.start_initial_load(mountain, self.active_weather(), snow, outlook);
        self.loader = Some(loader);
    }

    pub(super) fn step_loading(&mut self, next: PostLoadTarget) {
        if std::mem::take(&mut self.preparing) {
            self.loader = None;
            self.show_place(next);
            return;
        }
        let Some(loader) = self.loader.as_mut() else {
            // Start a retry only on the loading screen. Quitting beforehand
            // must not launch another background generation.
            if !self.quit_requested {
                self.start_loading();
            }
            return;
        };
        if let Some(res) = loader.poll() {
            match res {
                Ok(Loaded { world, groundwork }) => {
                    self.install_world(world);
                    self.ride.groundwork = groundwork;
                    if cfg!(target_arch = "wasm32") {
                        self.loader = None;
                        self.show_place(next);
                    } else {
                        self.preparing = true;
                    }
                }
                Err(err) => {
                    self.loader = None;
                    #[cfg(not(target_arch = "wasm32"))]
                    crate::logbook::error("loader");
                    log::error!("world load error: {err}");
                    self.expedition = None;
                    self.load_error = Some(err);
                    self.set_screen(Screen::Title);
                }
            }
        }
    }

    fn show_place(&mut self, next: PostLoadTarget) {
        match next {
            PostLoadTarget::Title => {
                self.camera.set_mode(CamMode::Chase);
                self.camera.reset_cut();
                self.last_view = self.camera.update(
                    &self.last_snapshot,
                    &*self.ride.hill,
                    0.,
                    InputFrame::default(),
                    DVec2::ZERO,
                );
                self.set_screen(if self.expedition.is_some() {
                    Screen::Expedition
                } else {
                    Screen::Title
                });
            }
            PostLoadTarget::Overview => {
                self.set_screen(Screen::Overview);
                // This frame shows the new mountain already, so not from where
                // the view was on the last one.
                self.step_overview(0., DVec2::ZERO, MenuActions::default());
            }
            PostLoadTarget::DropIn => self.finish_enter_skiing(),
        }
    }
}

pub(crate) fn build_drop_infos(world: &World) -> Vec<DropInfo> {
    let mountain = world.mountain();
    let about = |(i, dp): (usize, &firn_world::DropPoint)| {
        // A course ends at its finish, any other drop where its line ends.
        let course = mountain.courses.iter().find(|c| c.plan.drop == i);
        let start = (dp.position.x, dp.position.z);
        // Pistes can curve away from the authored waypoints. Measure the
        // route that is actually drawn, and stop races at the finish gate.
        let mut route = vec![(0., start)];
        let mut length_m = 0.;
        if let Some(course) = course {
            length_m = course.finish;
        } else {
            let mut prev = start;
            for point in mountain.route(i) {
                length_m += (point.0 - prev.0).hypot(point.1 - prev.1);
                route.push((length_m, point));
                prev = point;
            }
        }
        let heights = std::array::from_fn(|k| {
            let d = length_m * k as f64 / 64.;
            let (x, z) = if let Some(c) = course {
                c.way.at(d, 0.)
            } else {
                // Route samples are at most a metre apart.
                route[route
                    .partition_point(|&(at, _)| at < d)
                    .min(route.len() - 1)]
                .1
            };
            world.height(x, z) as f32
        });
        let low = f64::from(heights[64]);
        let s = world.surface(dp.position.x, dp.position.z);
        let pitch = s.dhdx.hypot(s.dhdz).atan().to_degrees().round() as i32;
        DropInfo {
            name: dp.name.clone(),
            elevation_m: dp.position.y.round() as i32,
            vertical_m: (dp.position.y - low).max(0.0).round() as i32,
            pitch_deg: pitch,
            tagline: mountain.drops[i].note.clone(),
            is_test_hill: false,
            profile: Some(RunProfile { length_m, heights }),
        }
    };
    world.drop_points().iter().enumerate().map(about).collect()
}

/// What is shown until the mountain is loaded.
pub(super) fn fallback_drop_infos(mountain: Option<&'static Arc<Mountain>>) -> Vec<DropInfo> {
    let Some(mountain) = mountain else {
        return vec![test_hill_info()];
    };
    let (low, high) = mountain.heights;
    let about = |drop: &firn_world::Descent| DropInfo {
        name: drop.name.clone(),
        elevation_m: high as i32,
        vertical_m: (high - low) as i32,
        pitch_deg: 30,
        tagline: drop.note.clone(),
        is_test_hill: false,
        profile: None,
    };
    mountain.drops.iter().map(about).collect()
}

fn test_hill_info() -> DropInfo {
    DropInfo {
        name: "Test Hill".into(),
        elevation_m: 220,
        vertical_m: 205,
        pitch_deg: 25,
        tagline: "Calibration lanes: groomed, powder, ice, crust, moguls, gully".into(),
        is_test_hill: true,
        profile: None,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn the_groomer_follows_the_tape_until_the_next_live_run() {
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.run.time_of_day = TimeOfDay::Night;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.apply_command(UiCommand::DropIn);
    let active = |game: &GameSession| game.ride.hill.world().unwrap().night_shift();
    assert!(active(&game));
    game.start_recording().unwrap();
    game.ride.advance(0.032, InputFrame::default());
    let tape = game.ride.stop_recording().unwrap();
    game.settings.run.time_of_day = TimeOfDay::Midday;
    game.sync_settings_to_subsystems();
    assert!(!active(&game));
    game.start_playback(tape).unwrap();
    assert!(active(&game));
    game.end_input_session();
    assert!(!active(&game));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_glide_off_big_air_lands_in_a_storm_after_a_tape() {
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.run.weather_index = 2;
    settings.run.drop_index = 13;
    settings.ski = SkiPreset::AllMountain;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.apply_command(UiCommand::DropIn);
    let gate = game.ride.spawn();
    game.start_recording().unwrap();
    game.ride.advance(0.032, InputFrame::default());
    let tape = game.ride.stop_recording().unwrap();
    game.start_playback(tape).unwrap();
    game.ride.advance(0.032, InputFrame::default());
    game.apply_command(UiCommand::RestartRun);
    game.apply_command(UiCommand::DropIn);

    // DropIn supplies the starting push. A manual tape starts from rest.
    assert_eq!(game.ride.spawn(), gate);
    let mut landed = false;
    for _ in 0..208 {
        let s = game.ride.advance(0.05, InputFrame::default());
        landed |= s
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::Landing { .. }));
        assert_ne!(s.mode, SkierMode::Crashed, "glide at {:.3} s", s.time);
    }
    assert!(landed);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_cached_mountain_keeps_its_groundwork() {
    use crate::groundwork::Groundwork;

    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.install_world(World::build(firn_world::mountain(firn_world::HOME).unwrap()).unwrap());
    let live = game.ride.sim().unwrap().setup;
    let sun = crate::render::sun_over(game.render_cfg.sun, game.ride.hill.world());
    let work = Groundwork::new(&game.ride.hill, sun, &[]);
    let rings = work.rings.clone();
    game.ride.groundwork = Some(Box::new(work));
    game.prepare_test_hill(live);
    assert!(game.cached_world.is_some());
    game.restore_world_if_needed();
    let restored = game.ride.groundwork.as_ref().unwrap();
    assert!(Arc::ptr_eq(&restored.rings, &rings));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn one_loading_picture_has_the_new_hill_before_skiing() {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    let mut loader = WorldLoader::new();
    loader.spawn_for_test(|| World::build(&loader::tests::dummy("Dummy", "new hill")));
    game.loader = Some(loader);
    let next = PostLoadTarget::DropIn;
    game.set_screen(Screen::Loading { next });
    let start = std::time::Instant::now();
    while !game.preparing {
        game.step_loading(next);
        assert!(start.elapsed().as_secs() < 5);
        std::thread::yield_now();
    }
    assert_eq!(game.screen, Screen::Loading { next });
    assert_eq!(game.ride.place(), "dummy");
    game.step_loading(next);
    assert_eq!(game.screen, Screen::Skiing);
    assert!(!game.preparing && game.loader.is_none());
    assert_eq!(game.last_snapshot.tick, 0);
}
