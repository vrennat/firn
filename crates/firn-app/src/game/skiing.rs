//! Live skiing, the mountain map and cinematic playback.

use super::ashore::ASHORE;
use super::*;
use crate::settings::TRICKS_LEARNT;

/// Over forward or back by less than this, rad, a skier only leans. A flip is further
/// round by the time it matters.
pub const TURNED_OVER: f64 = 1.;
/// How long the name of a trick stays, s.
const TRICK_SECS: f32 = 1.8;

impl GameSession {
    fn earn_gear(&mut self) {
        if self.settings.progress.next().is_some() {
            self.settings_dirty = true;
            if let Some(item) = self.settings.progress.earn() {
                self.show_banner(format!("Unlocked {item}"), 2.6);
            }
        }
    }

    pub(super) fn end_glance(&mut self) {
        if let Some(forward) = self.forward_view.take() {
            self.last_view = forward;
        }
    }

    fn remember_live_view(&mut self) {
        self.end_glance();
        // Switching from the map to a replay is part of the same visit.
        if !matches!(self.screen, Screen::Replay | Screen::MountainMap) {
            self.live_view = self.last_view;
            self.playback_from_pause = self.screen == Screen::Pause;
        }
    }

    /// Plan new shots for this viewport. A resize only adjusts the current
    /// composition, leaving the edit, playback clock and camera spring intact.
    pub(crate) fn set_replay_viewport(&mut self, [width, height]: [u32; 2]) {
        if width == 0 || height == 0 {
            return;
        }
        let aspect = f64::from(width) / f64::from(height);
        self.replay_cfg.director.default_aspect = aspect;
        if let Some(player) = &mut self.replay.player {
            player.set_aspect(aspect);
        }
    }

    /// Freezes the current replay clip (preserving the skiing approach before a
    /// crash so crash replays show the full lead-in) and enters `Screen::Replay`.
    pub fn enter_replay(&mut self) {
        self.begin_ridge_capture();
        let clip = self.replay_buffer.freeze_through(self.ride.snapshot());
        self.watch_clip(clip, false);
    }

    pub(super) fn watch_clip(&mut self, clip: crate::replay::buffer::ReplayClip, previous: bool) {
        if clip.is_empty() {
            self.end_ridge_capture();
            self.show_banner("No run recorded yet", 2.0);
            return;
        }
        self.remember_live_view();
        self.replay.previous = previous;
        self.replay.playback = playback::Playback::new(&clip.events);
        let mut player = ReplayPlayer::with_air(
            clip,
            &*self.ride.hill,
            self.replay_cfg.clone(),
            self.ride.air(),
            matches!(self.ride.hill, crate::ride::Hill::Descent(_)),
        );
        if let Some(world) = self.ride.hill.world() {
            player.set_lip_flags(world);
        }
        player.set_reduced_motion(self.settings.ui.reduced_motion);
        self.replay.forget_snow();
        self.queued.start_over();
        let first_frame = player.step_on(0.0, |t| self.ride.hill.replay_surface(t));
        self.replay.player = Some(player);
        if let Some(frame) = first_frame {
            self.queue_replay_spray(&frame);
            self.queue_replay_marks(&frame);
            self.last_view = View::from_replay(&frame);
            self.last_snapshot = frame.snapshot.clone();
            self.replay.frame = Some(frame);
        }
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::Replay);
    }

    pub(super) fn enter_map(&mut self) {
        if self.on_ridge()
            || !matches!(self.screen, Screen::Title | Screen::Skiing | Screen::Pause)
            || self.scout_from_overview
        {
            return;
        }
        self.remember_live_view();
        self.map.from_title = self.screen == Screen::Title;
        self.open_map();
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::MountainMap);
    }

    pub(super) fn step_skiing(
        &mut self,
        dt_clamped: f64,
        input: InputFrame,
        look: DVec2,
        actions: MenuActions,
        camera_confirm: bool,
        mut locals: Option<&mut crate::net::local::Locals>,
    ) {
        // Scout launched from overview: Back returns to overview, Confirm drops in!
        if self.scout_from_overview && self.camera.mode == CamMode::Scout {
            if actions.back {
                self.apply_command(UiCommand::Back);
                return;
            }
            if camera_confirm {
                self.begin_drop_in();
                return;
            }
            if actions.action_y {
                self.apply_command(UiCommand::ScoutFlyover);
            }
            self.last_view = self.camera.update(
                &self.last_snapshot,
                &*self.ride.hill,
                dt_clamped,
                input,
                look,
            );
            return;
        }

        if actions.pause {
            self.pause();
            return;
        }
        if actions.mountain_map {
            self.enter_map();
            self.map.release_first(input, look);
            return;
        }
        if actions.lift && self.board() {
            return;
        }
        let ending = self
            .expedition
            .as_ref()
            .is_some_and(|e| e.outcome.is_some());
        if (actions.confirm || actions.back || actions.action_x || actions.action_y)
            && let Some(e) = &mut self.expedition
        {
            e.go_on();
        }
        if actions.camera_cycle {
            self.camera.cycle_ski_mode();
            self.camera_cut_needed = true;
            self.play_ui(UiSound::Move);
            self.show_banner(self.camera.mode.label(), 1.);
        }

        // After a crash has settled, Y/North launches instant Replay!
        if !ending
            && self.last_snapshot.mode == SkierMode::Crashed
            && self.segment.crash_timer > 0.6
            && actions.action_y
        {
            self.enter_replay();
            return;
        }

        let in_scout = self.camera.mode == CamMode::Scout;
        let mut sim_input = if in_scout {
            InputFrame::default()
        } else {
            InputFrame {
                buttons: Buttons(input.buttons.0 & !self.menu_buttons.0),
                body: if self.menu_space { 0 } else { input.body },
                ..input
            }
        };

        if dt_clamped > 0.
            && std::mem::take(&mut self.get_up_requested)
            && self.last_snapshot.mode == SkierMode::Crashed
        {
            sim_input.buttons = sim_input.buttons.with(Buttons::POLE_PUSH);
        }
        if self.expedition.is_some() {
            sim_input.buttons.0 &= !(Buttons::RESTART.0 | Buttons::SET_PIN.0);
            if ending {
                sim_input.buttons.0 &= !Buttons::POLE_PUSH.0;
            }
        }
        if sim_input.buttons.has(Buttons::RESTART) {
            // Keep the destination choice on the tape, including after a fall.
            sim_input.buttons = sim_input.buttons.with(Buttons::RUN_START);
        }
        if !self.settings.look.has_poles() {
            sim_input.buttons = sim_input.buttons.with(Buttons::NO_POLES);
        }
        let old_pin = self.ride.pin();
        if !self.ride.is_playing_back()
            && let Some(sim) = self.ride.sim_mut()
        {
            sim.heap = self.expedition.as_ref().and_then(|e| e.heap());
        }
        let playback = self.ride.is_playing_back();
        let active_drop = self.settings.run.drop_index;
        self.race.place(&self.ride);
        self.finishes.place(&self.ride);
        let hill = self.ride.hill.clone();
        let mut completed = false;
        self.segment.ashore = (self.segment.ashore - dt_clamped).max(0.);
        let in_water = self.ride.sim().is_some_and(|s| s.ashore_in().is_some());
        // The water setting the skier ashore is a cut in the replay and not its end.
        let by_hand = !in_water || sim_input.buttons.has(Buttons::RESTART);
        if let Some(group) = locals.as_deref_mut() {
            group.begin_glide(&self.ride, dt_clamped);
        }
        let snap = self.ride.advance_observed(dt_clamped, sim_input, |tick| {
            if by_hand && tick.events.contains(&SimEvent::Restart) {
                self.history
                    .restart(&mut self.replay_buffer, &self.replay_cfg, active_drop);
                #[cfg(not(target_arch = "wasm32"))]
                self.friend_track.clear();
            }
            Slide::tick(&mut self.segment.slide, tick);
            let was_complete = completed;
            if !playback && !ending {
                self.segment.score.tick_on(tick, hill.world());
            }
            self.replay_buffer.record(tick, &[], &[]);
            if !playback && let Some(e) = &mut self.expedition {
                let before = e.outcome;
                e.observe(tick);
                let clear = Some(expedition::Outcome::Clear);
                if before != clear && e.outcome == clear {
                    completed = true;
                }
            }
            let bests = &mut self.settings.bests;
            let awaiting_finish = self.race.result().is_none();
            self.settings_dirty |= self.race.look(tick, !playback, bests);
            if !playback && self.expedition.is_none() {
                completed |=
                    awaiting_finish && self.race.result().is_some_and(|race| race.missed == 0);
                let racing = self.race.on().is_some();
                if self
                    .finishes
                    .observe(active_drop, tick, &self.segment.stats, racing)
                {
                    // Crossing a sibling finish on the way down is not a
                    // completion of the selected run.
                    completed |= self.finishes.arrival().is_some_and(|a| a.is_target);
                }
            }
            if completed && !was_complete {
                self.segment.score.bank();
            }
        });
        if let Some(group) = locals {
            group.end_glide();
        }
        if let Some(slide) = &mut self.segment.slide
            && slide.rail.is_none()
        {
            slide.rail = self.ride.sim().map(|s| s.skier.grind.rail);
        }
        self.race.follow(&self.last_snapshot, &snap);
        let restarted = snap.events.iter().any(|e| matches!(e, SimEvent::Restart));
        if restarted {
            self.segment.travel = Default::default();
            self.queued.start_over();
            self.last_mark_record_time = self.replay_buffer.record_time();
        }
        if self.settings.ui.minimap && !in_scout && !self.on_ridge() {
            self.segment.travel.update(&snap, dt_clamped);
        }
        let now = self.ride.snapshot().time;
        let start = self.queued.spray.len();
        self.queued
            .spray
            .extend(self.ride.snow().2.drain_timed(now));
        self.replay_buffer.record_spray(&self.queued.spray[start..]);
        if self.queued.spray.len() > 768 {
            let drop = self.queued.spray.len() - 768;
            self.queued.spray.drain(..drop);
        }
        if !playback
            && let Some(pin) = self.ride.pin()
            && Some(pin) != old_pin
        {
            self.settings.set_run_pin(self.ride.place(), Some(pin));
            self.settings_dirty = true;
            self.hints.pin_set();
            self.play_ui(UiSound::Select);
        }
        self.segment.restart_hold_progress = self.ride.restart_progress();
        if playback && !self.ride.is_playing_back() {
            self.restore_pin();
            self.sync_settings_to_subsystems();
        }
        if snap.events.iter().any(|e| matches!(e, SimEvent::Restart)) {
            self.segment.crash_timer = 0.0;
            self.segment.restart_hold_progress = 0.0;
            self.segment.ashore = if in_water { ASHORE } else { 0. };
            self.camera.reset_cut();
            self.camera_cut_needed = true;
        }
        if snap.mode == SkierMode::Crashed {
            self.segment.crash_timer += dt_clamped;
        } else {
            self.segment.crash_timer = 0.0;
        }

        // Keep the landing and its matching control on the same run clock.
        if let Some((.., t)) = &mut self.segment.trick_note {
            *t -= dt_clamped as f32;
            if *t <= 0.0 {
                self.segment.trick_note = None;
            }
        }
        for e in &snap.events {
            if let SimEvent::Trick { trick, landed } = *e {
                self.segment.trick_note = Some((trick, landed, TRICK_SECS));
                let known = if trick.flips != 0 {
                    Some(&mut self.settings.ui.flips_landed)
                } else if trick.spins.abs() > 1 {
                    Some(&mut self.settings.ui.spins_landed)
                } else {
                    None
                };
                if let Some(known) = known.filter(|n| **n < TRICKS_LEARNT)
                    && landed != Landed::Bail
                {
                    *known += 1;
                    self.settings_dirty = true;
                }
                if landed == Landed::Clean {
                    if !playback {
                        self.earn_gear();
                    }
                    self.play_ui(UiSound::Drop);
                }
            }
        }
        if completed {
            self.earn_gear();
        }
        if restarted {
            self.hints.restart();
        }
        // One frame can contain both the last landing and a fresh takeoff.
        // Keep the score, but do not show that landing again on the next bump.
        if restarted || snap.mode == SkierMode::Airborne {
            self.segment.trick_note = None;
        }

        self.trail.record(&snap);
        self.segment.stats.record(&snap);
        self.finishes.tick_ui(dt_clamped as f32);
        self.last_snapshot = snap;
        self.check_expedition();
        self.step_hints(dt_clamped as f32);

        let forward = self.camera.update(
            &self.last_snapshot,
            &*self.ride.hill,
            dt_clamped,
            input,
            look,
        );
        // Cut both ways, never pan through 180 degrees or smear two opposite
        // views together. Keep last_view in sync with world-space HUD markers.
        let was_looking = self.forward_view.is_some();
        let behind = !in_scout
            && !restarted
            && self.screen == Screen::Skiing
            && self.last_snapshot.mode != SkierMode::Crashed
            && (actions.look_behind || (was_looking && actions.look_behind_held));
        self.camera_cut_needed |= behind != was_looking;
        self.forward_view = behind.then_some(forward);
        self.last_view = if behind {
            self.camera
                .look_behind(&self.last_snapshot, &*self.ride.hill, forward)
        } else {
            forward
        };
    }

    /// In a turn or a grab with the stick still held, and now is the time to let go.
    pub fn lets_go_now(&self) -> bool {
        let trick = &self.last_snapshot.trick;
        // A stick that is not quite over tucks a spin up by a quarter.
        self.settings.ui.button_hints && trick.tuck > 0.2 && trick.due
    }

    /// The same, for as long as the player is new to it.
    pub fn says_let_go(&self) -> bool {
        let [_, over] = self.last_snapshot.trick.turned;
        let landed = if over.abs() > TURNED_OVER {
            self.settings.ui.flips_landed
        } else {
            self.settings.ui.spins_landed
        };
        self.lets_go_now() && landed < TRICKS_LEARNT
    }

    pub(super) fn step_replay(
        &mut self,
        dt_clamped: f64,
        input: InputFrame,
        look: DVec2,
        actions: MenuActions,
        camera_confirm: bool,
    ) {
        // Back wins over a clip asked for on the same frame.
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.replay.playback.age_notice(dt_clamped as f32);
            self.step_clip_shortcuts(actions);
        }
        // Hold the exact frame that was on screen for the exporter.
        if self.replay.playback.exporting() {
            if actions.back {
                self.apply_command(UiCommand::Back);
            }
            self.replay.playback.wake();
            return;
        }
        if actions.back {
            self.apply_command(UiCommand::ExitReplay);
            return;
        }
        if camera_confirm
            || (actions.confirm
                && !self
                    .replay
                    .player
                    .as_ref()
                    .is_some_and(ReplayPlayer::is_free_orbit))
        {
            self.apply_command(UiCommand::ReplayTogglePause);
        }
        if actions.slow_mo {
            self.apply_command(UiCommand::ReplayToggleSlowMo);
        }
        if actions.tab_next {
            self.apply_command(UiCommand::ReplayNextShot);
        }
        if actions.tab_prev {
            self.apply_command(UiCommand::ReplayPrevShot);
        }
        if actions.free_orbit {
            self.apply_command(UiCommand::ReplayToggleOrbit);
        }
        if actions.replay_view {
            self.apply_command(UiCommand::ReplayNextView);
        }
        if actions.photo.reset {
            self.apply_command(UiCommand::ReplayRecenter);
        }
        if let Some(player) = &mut self.replay.player {
            if player.is_paused() || actions != MenuActions::default() {
                self.replay.playback.wake();
            } else {
                self.replay.playback.advance(dt_clamped as f32);
            }
            if actions.frame_step != 0 {
                player.step_sample(actions.frame_step > 0);
            } else if player.is_free_orbit() {
                let pan = DVec2::new(input.steer(), input.stance());
                let zoom = input.slow() - input.go();
                if !actions.photo.reset && (look != DVec2::ZERO || pan != DVec2::ZERO || zoom != 0.)
                {
                    self.replay.playback.wake();
                    orbit_camera(player, look, pan, zoom, dt_clamped);
                }
            } else {
                if actions.left {
                    scrub_delta(player, -0.75);
                }
                if actions.right {
                    scrub_delta(player, 0.75);
                }
            }
            self.present_replay(dt_clamped);
        }
    }

    /// A pointer command arrives after drawing. A shutter press or another
    /// view change can arrive before the next playback step.
    pub(super) fn refresh_replay(&mut self) {
        self.present_replay(0.);
        self.replay.playback.wake();
    }

    pub(super) fn present_replay(&mut self, dt: f64) {
        if let Some(player) = &mut self.replay.player {
            let stepped = player.step_on(dt, |t| self.ride.hill.replay_surface(t));
            if let Some(frame) = stepped {
                if frame.cut {
                    self.camera_cut_needed = true;
                }
                // A cut between lenses on one pose is not a seek. Replaying
                // the spray ring would reshuffle snow in the frozen frame.
                if self
                    .replay
                    .frame
                    .as_ref()
                    .is_none_or(|last| last.replay_time != frame.replay_time)
                {
                    self.queue_replay_spray(&frame);
                    self.queue_replay_marks(&frame);
                }
                self.last_view = match &mut self.replay.camera {
                    Some(camera) if !frame.free_orbit => {
                        // The same cameras as in play, over the recorded run.
                        let step = frame.snapshot.time - self.last_snapshot.time;
                        let left_orbit = self.replay.frame.as_ref().is_some_and(|f| f.free_orbit);
                        if !(0.0..0.25).contains(&step) || (left_orbit && frame.cut) {
                            camera.reset_cut();
                        }
                        let still = Default::default();
                        camera.update(&frame.snapshot, &*self.ride.hill, step, still, DVec2::ZERO)
                    }
                    _ => View::from_replay(&frame),
                };
                if !self.replay.previous && !self.replay.playback.exporting() {
                    self.race.follow(&self.last_snapshot, &frame.snapshot);
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(follow) = &mut self.replay.playback.friend {
                    self.camera_cut_needed |= follow.step(
                        &self.friend_track,
                        frame.replay_time,
                        frame.free_orbit,
                        &*self.ride.hill,
                    );
                }
                self.last_snapshot = frame.snapshot.clone();
                self.replay.frame = Some(frame);
            }
        }
    }

    pub(crate) fn replay_view_action(&self) -> &'static str {
        #[cfg(not(target_arch = "wasm32"))]
        if self.offer_friend() {
            return "Friend";
        }
        "View"
    }

    /// From the director's shots to every view to ski with, and back.
    pub(super) fn next_replay_view(&mut self) {
        if let Some(player) = &mut self.replay.player
            && player.is_free_orbit()
        {
            exit_free_orbit(player);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.replay.playback.friend.take().is_none() && self.offer_friend() {
            self.replay.playback.friend = Some(Box::new(friend::Follow::new(
                self.camera.clone(),
                &self.friend_track,
            )));
            self.camera_cut_needed = true;
            return;
        }
        let views = CameraPreset::ALL;
        let next = match &self.replay.camera {
            None => Some(views[0]),
            Some(camera) => views
                .iter()
                .position(|&v| CamMode::from_preset(v) == camera.mode)
                .and_then(|i| views.get(i + 1))
                .copied(),
        };
        self.replay.camera = next.map(|view| {
            let mut camera = self.camera.clone();
            camera.set_mode(CamMode::from_preset(view));
            camera.reset_cut();
            camera
        });
        self.camera_cut_needed = true;
    }

    pub(super) fn shot_subject(&self) -> (View, &Snapshot) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(subject) = self.friend_picture() {
            return subject;
        }
        (self.last_view, &self.last_snapshot)
    }

    /// The view to draw, with the player's share of the motion blur.
    pub fn view(&self) -> View {
        if let Some(photo) = &self.photo {
            return photo.view();
        }
        let mut view = self.shot_subject().0;
        // The title pilot can demonstrate a camera in motion. In pause,
        // reframe the same snapshot without advancing the run or its camera.
        if self.settings_preview
            && self.menus.options_tab == OptionsTab::Camera
            && !matches!(
                self.screen,
                Screen::Settings {
                    return_to: ReturnTo::Title
                }
            )
        {
            let mut preview = self.camera.clone();
            preview.set_mode(CamMode::from_preset(self.settings.view.camera));
            view = preview.update(
                &self.last_snapshot,
                &*self.ride.hill,
                0.,
                InputFrame::default(),
                DVec2::ZERO,
            );
        }
        // The drop selector can pan hundreds of metres between two lines.
        // Keep the relief sharp even on the first frame after an active run.
        if self.screen == Screen::Overview {
            view.shot.shutter = 0.;
        } else {
            // Slow motion is a faster camera with a shorter shutter.
            let rate = match &self.replay.frame {
                Some(f) if self.screen == Screen::Replay => f.playback_speed.clamp(0., 1.),
                _ => 1.,
            };
            view.shot.shutter *= self.settings.blur() * rate;
        }
        view
    }

    /// Focus distance and f-stop of the shot in a replay, 0 for a deep focus.
    pub fn focus(&self) -> (f32, f32) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.friend_picture().is_some() {
            return (0., 0.);
        }
        match &self.replay.frame {
            Some(f)
                if self.screen == Screen::Replay
                    && self.photo.is_none()
                    && !self.settings.ui.reduced_motion
                    && (self.replay.camera.is_none() || f.free_orbit) =>
            {
                (f.focus_distance, f.aperture)
            }
            _ => (0.0, 0.0),
        }
    }

    pub(super) fn queue_replay_marks(&mut self, frame: &ReplayFrame) {
        let Some(player) = &self.replay.player else {
            return;
        };
        let clip = player.clip();
        let Some(sampled) = clip.sample_snapshot(frame.replay_time) else {
            return;
        };
        let seg = sampled.segment_id;
        let now_t = frame.replay_time;
        // Use the recorded weather up to the last mark, even if the
        // player changed presets earlier in this run.
        let rate = self.ride.sim().map_or(0., |sim| sim.setup.weather_rate());
        let end = clip.marks.partition_point(|m| m.record_time <= now_t);
        let weather = clip.marks[..end]
            .last()
            .filter(|m| m.segment_id == seg)
            .map_or(0., |m| {
                f64::from(m.mark.weather) + rate * (now_t - m.record_time)
            });
        let jumped = match self.replay.marks_cursor {
            None => true,
            Some((prev_seg, prev_t)) => {
                self.replay.tiles.is_none() || frame.cut || prev_seg != seg || now_t < prev_t - 1e-9
            }
        };
        // Keep the original age of a collapsing ski cut across cuts and seeks,
        // even in still weather where all marks have the same weather stamp.
        let start = if jumped {
            self.ride.replay_prints = Default::default();
            0
        } else {
            let prev = self.replay.marks_cursor.unwrap().1;
            clip.marks[..end].partition_point(|m| m.record_time <= prev)
        };
        for m in &clip.marks[start..end] {
            if m.segment_id == seg {
                self.ride
                    .replay_prints
                    .push(frame.snapshot.time - (now_t - m.record_time));
            }
        }
        if jumped {
            let mut tiles = firn_sim::snow::SnowTiles::new(1500);
            self.queued.marks = clip.marks_up_to(now_t, seg);
            for mark in &self.queued.marks {
                tiles.weather_by(f64::from(mark.weather) - tiles.weather());
                stamp_mark_into_tiles(&mut tiles, mark);
            }
            tiles.weather_to(weather);
            self.replay.tiles = Some(tiles);
            self.replay.marks_cursor = Some((seg, now_t));
            return;
        }
        let Some((_, prev_t)) = self.replay.marks_cursor else {
            return;
        };
        self.replay.marks_cursor = Some((seg, now_t));
        if now_t <= prev_t {
            return;
        }
        let added = clip.marks_in(prev_t, now_t, seg);

        if let Some(tiles) = &mut self.replay.tiles {
            tiles.weather_by(weather - tiles.weather());
            for mark in &added {
                stamp_mark_into_tiles(tiles, mark);
            }
        }
        self.queued.marks.extend(added);
    }

    pub(super) fn queue_replay_spray(&mut self, frame: &ReplayFrame) {
        const SPRAY_BACKFILL_S: f64 = 1.8;
        let Some(player) = &self.replay.player else {
            return;
        };
        let clip = player.clip();
        let Some(sampled) = clip.sample_snapshot(frame.replay_time) else {
            return;
        };
        let seg = sampled.segment_id;
        let now_t = frame.replay_time;
        let jumped = match self.replay.spray_cursor {
            None => true,
            Some((prev_seg, prev_t)) => {
                frame.cut || prev_seg != seg || now_t < prev_t - 1e-9 || now_t - prev_t > 0.5
            }
        };
        let t_start = if jumped {
            self.queued.clear_spray();
            now_t - SPRAY_BACKFILL_S
        } else {
            self.replay
                .spray_cursor
                .map_or(now_t - SPRAY_BACKFILL_S, |(_, t)| t)
        };
        self.replay.spray_cursor = Some((seg, now_t));
        if now_t <= t_start && !jumped {
            return;
        }
        let items = clip.spray_in(t_start, now_t, seg);
        for item in items {
            let sim_t = frame.snapshot.time - (now_t - item.record_time);
            self.queued.spray.push((sim_t, item.thrown));
        }
        if self.queued.spray.len() > 768 {
            let drop = self.queued.spray.len() - 768;
            self.queued.spray.drain(..drop);
        }
    }
}

/// Mirrors a recorded `SkiMark` into a replay-local `SnowTiles` instance so
/// a replay never shows tracks that are still to come.
fn stamp_mark_into_tiles(tiles: &mut firn_sim::snow::SnowTiles, mark: &firn_sim::snow::SkiMark) {
    let max_depth = mark.depth[0].max(mark.depth[1]);
    if mark.ski >= firn_sim::snow::SLUFF {
        return tiles.replay_sluff(mark);
    }
    if mark.ski >= firn_sim::snow::BODY {
        return firn_sim::crash::press(tiles, mark);
    }
    // Pole marks are too fine for the cells, in play as in a replay.
    if max_depth <= 0.0 || mark.ski >= crate::poles::FIRST {
        return;
    }
    let hw = f64::from(mark.half_width).max(0.01);
    let hl = f64::from(mark.length).max(0.01) * 0.5;
    let scraped = (0.45 + mark.pressure / 120_000.0 + mark.slip.abs() * 0.25).clamp(0.0, 1.0);
    // A skidding mark can span the entire running edge. Keep the pitch
    // below one cell even on the diagonal, including across the base.
    // A tail slice shorter than one pitch belongs to a single row.
    const STEP: f64 = firn_sim::snow::CELL * std::f64::consts::FRAC_1_SQRT_2;
    let along = if 2. * hl <= STEP {
        0
    } else {
        (2. * hl / STEP).ceil().min(64.) as i32
    };
    let across = (hw / STEP).ceil().clamp(1., 4.) as i32;
    for i in 0..=along {
        let ds = hl * f64::from(2 * i - along) / f64::from(along.max(1));
        for j in -across..=across {
            let fraction = f64::from(j) / f64::from(across);
            let du = hw * fraction;
            let left = (0.5 + 0.5 * fraction) as f32;
            let depth = (mark.depth[0] * left + mark.depth[1] * (1. - left)).max(0.);
            if depth <= 0.0 {
                continue;
            }
            let p = mark.position + mark.along * ds + mark.across * du;
            tiles.edit(p.x, p.z, |cell| {
                if depth > cell.packed {
                    cell.packed = depth;
                }
                if scraped > cell.scraped {
                    cell.scraped = scraped;
                }
            });
        }
    }
}

#[cfg(test)]
mod footprint_tests {
    use super::stamp_mark_into_tiles;
    use firn_sim::snow::{CELL, SkiMark, SnowTiles};
    use glam::DVec3;

    #[test]
    fn replay_presses_the_middle_of_a_sideslip_and_preserves_the_lifted_edge() {
        for forward in [DVec3::Z, DVec3::new(0.6, 0., -0.8)] {
            for direction in [-1., 1.] {
                let mut tiles = SnowTiles::new(8);
                let mark = SkiMark {
                    position: DVec3::new(-0.075, 0., 0.025),
                    along: forward,
                    across: DVec3::Y.cross(forward) * direction,
                    half_width: 0.065,
                    length: 1.36,
                    depth: [0.06, -0.03],
                    pressure: 3100.,
                    slip: 4.,
                    ..Default::default()
                };
                stamp_mark_into_tiles(&mut tiles, &mark);
                let packed = |ds: f64, du: f64| {
                    let p: DVec3 = mark.position + mark.along * ds + mark.across * du;
                    tiles.cell(p.x, p.z).packed
                };
                for i in -12..=12 {
                    let ds = f64::from(i) * CELL;
                    assert!(packed(ds, 0.035) > 0.01, "missed the loaded ski at {ds}");
                    assert_eq!(packed(ds, -0.065), 0., "pressed the lifted edge at {ds}");
                }
                assert_eq!(packed(0.8, 0.05), 0.);
            }
        }
    }

    #[test]
    fn replay_tail_press_covers_every_cell_between_the_edges() {
        let mut tiles = SnowTiles::new(8);
        let mark = SkiMark {
            position: DVec3::new(0.04, 0., 0.025),
            along: DVec3::Z,
            across: DVec3::X,
            half_width: 0.068,
            length: 0.02,
            depth: [0.03; 2],
            pressure: 2700.,
            ..Default::default()
        };
        stamp_mark_into_tiles(&mut tiles, &mark);
        for x in [-0.025, 0.025, 0.075, 0.125] {
            assert_eq!(tiles.cell(x, 0.025).packed, 0.03, "missed x={x}");
        }
        assert_eq!(tiles.cell(0.175, 0.025).packed, 0.);
    }
}
