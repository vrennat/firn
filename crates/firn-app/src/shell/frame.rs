//! One frame of the window, from the controls to the picture.
//!
//! [`Game::draw`] is the order in which the parts of the game take their turn. Each of
//! its steps is a function below.

use firn_sim::input::InputFrame;
use glam::DVec2;
use wgpu::CurrentSurfaceTexture as Frame;
use winit::event_loop::ActiveEventLoop;

#[cfg(target_arch = "wasm32")]
use super::AudioEngine;
#[cfg(not(target_arch = "wasm32"))]
use super::refresh;
use super::{Game, now};
use crate::{
    audio::SoundState,
    controls::{InputDevice, InputOptions, MenuActions},
    game::Screen,
    haptics::HapticsSink,
    render::Renderer,
    ui::prompts::PadStyle,
};

/// What the player did since the last frame.
struct Asked {
    ski: InputFrame,
    look: DVec2,
    actions: MenuActions,
    /// Edges for the note box while it is open.
    #[cfg(not(target_arch = "wasm32"))]
    note: MenuActions,
}

impl Asked {
    /// Takes the controls away from the skier, the camera and the menus.
    fn drop_all(&mut self) -> MenuActions {
        self.look = DVec2::ZERO;
        self.ski = InputFrame::default();
        std::mem::take(&mut self.actions)
    }
}

/// What stands still in this frame. Settled once, right after the game has moved, so that
/// a player who joins or a box that closes halfway through does not split the frame.
#[derive(Clone, Copy)]
struct Still {
    /// The note box is open.
    note: bool,
    /// Photo mode.
    framing: bool,
    skiers: bool,
}

/// What the menus and the tools above the hill answered.
struct Answers {
    command: crate::game::UiCommand,
    #[cfg(not(target_arch = "wasm32"))]
    panel: crate::panel::PanelActions,
    #[cfg(not(target_arch = "wasm32"))]
    note_closed: bool,
}

impl Game {
    pub(super) fn draw(&mut self, el: &ActiveEventLoop) {
        self.window.request_redraw();
        let Some(frame) = self.begin_frame() else {
            return;
        };
        let time = now();
        let was_framing = self.session.photo.is_some();
        let held_detail = self.session.holds_detail() || self.session.replay.playback.exporting();
        if time >= self.check && !held_detail {
            self.check = time + 1.;
            self.check_files_and_screen();
        }
        let real = time - self.previous;
        self.previous = time;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.session.pilot_wait = self.locals.take_wait();
        }
        // Changing the frame budget changes flake and spray counts. Hold
        // the selected picture steady, and keep stills out of the budget.
        if !held_detail {
            self.fit_picture(time, real);
        }
        let dt = real.clamp(0.0, 0.1);
        self.session.count_frame(dt);
        let dt = self.pacing.clock.step(dt);

        #[cfg(not(target_arch = "wasm32"))]
        let preparing_drop = matches!(
            self.session.screen,
            Screen::Overview | Screen::Loading { .. }
        );
        let mut asked = self.read_controls(dt, was_framing);
        let was_picker = self.session.afterglow_open;
        let was_naming = self.session.name_editor.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let was_reporting = self.session.archive.is_some() || self.session.asks_to_share();
        self.route_controls(&mut asked, was_picker);
        let note = self.session.note_open;
        #[cfg(not(target_arch = "wasm32"))]
        if !note && !was_framing {
            self.open_tools(asked.actions);
        }
        let window_visible = self.in_sight();
        let music_visible = window_visible && !note;
        if music_visible && !self.tools_open() {
            self.rhythm.soundtrack_input(&self.session, asked.actions);
        }

        let sim_t0 = now();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.logbook.input_ms = ((sim_t0 - time) * 1000.) as f32;
        }
        self.advance(dt, &asked, note);
        // Release for keyboard and controller transitions before rendering the UI.
        self.sync_cursor();
        let still = Still {
            note,
            framing: self.session.photo.is_some(),
            skiers: self.session.holds_skiers(),
        };
        let offline = self.meet_locals(still);
        let sim_ms = (now() - sim_t0) * 1000.0;
        #[cfg(not(target_arch = "wasm32"))]
        self.meet_players(time, still);
        if !still.skiers
            && self.session.screen == Screen::Skiing
            && !self.session.ride.is_playing_back()
            && !self.session.on_ridge()
        {
            let others = self.locals.nearby().enumerate();
            #[cfg(not(target_arch = "wasm32"))]
            let others = others.chain(
                self.net
                    .iter()
                    .flat_map(|net| net.numbered())
                    .map(|(seat, peer)| (usize::MAX - usize::from(seat), peer)),
            );
            self.session
                .segment
                .score
                .passing(self.session.ride.snapshot(), others);
        }
        let was_over = self.session.results.is_some();
        self.rhythm.turn(
            &mut self.session,
            &*self.storage,
            &mut self.renderer.afterglow,
            music_visible,
            offline,
        );
        if self.session.results.is_some() && !was_over {
            // A button held since the ride must not choose from the results.
            self.forget_presses();
        }
        self.renderer.cfg = self.session.render_cfg;
        if self.session.take_camera_cut() {
            self.renderer.camera_cut();
        }
        let haptics_active = self.feel(dt, still);
        self.name_controller();
        let audio_paused = self.hear(still);

        let surface = frame.texture.create_view(&Default::default());
        #[cfg(not(target_arch = "wasm32"))]
        let capture = self.logbook.target(&self.gpu, &self.cfg);
        #[cfg(target_arch = "wasm32")]
        let capture = None;
        #[cfg(target_arch = "wasm32")]
        let draw_t0 = now();
        #[cfg(not(target_arch = "wasm32"))]
        let replay_frame = self.session.screen == Screen::Replay;
        let custom = self.draw_scene(capture.as_ref().unwrap_or(&surface), still);
        if let Some(audio) = &mut self.audio {
            let shafts = if custom || audio_paused {
                None
            } else {
                self.renderer.pole_shafts
            };
            audio.hear_poles(
                shafts,
                &self.session.last_snapshot,
                &self.session.ride,
                self.session.screen == Screen::Replay,
            );
        }
        #[cfg(target_arch = "wasm32")]
        let draw_ms = (now() - draw_t0) * 1000.0;

        self.ui.replace_hud =
            custom && self.session.screen == Screen::Skiing && self.session.confirm.is_none();
        let music = (music_visible, offline);
        let answers = self.draw_menus(&surface, capture, &asked, dt, still, music);
        let command = answers.command;
        #[cfg(not(target_arch = "wasm32"))]
        if answers.note_closed {
            self.forget_presses();
        }
        self.session.render_cfg = self.renderer.cfg;
        let command = if was_picker || self.session.afterglow_open {
            crate::game::UiCommand::None
        } else {
            command
        };
        if !still.note {
            self.session.apply_command(command);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.session.update_frame();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(archive) = &mut self.session.archive {
            archive.poll(
                self.storage.root(),
                self.logbook.session_stamp(),
                &mut self.runs,
            );
        } else if was_reporting && !self.session.asks_to_share() {
            self.input.disarm_after_name();
            self.session.ride.clear_pending_buttons();
        }
        if was_naming && self.session.name_editor.is_none() {
            self.input.disarm_after_name();
            self.session.ride.clear_pending_buttons();
        }
        if was_picker && !self.session.afterglow_open {
            self.forget_presses();
        }
        // Pointer commands can toggle music or open Photo mode on this frame.
        self.rhythm
            .sync_soundtrack(&mut self.session, window_visible);
        // Clicks and closing Notes can change screens in this same frame.
        self.sync_cursor();
        // Controller and pointer commands can each start a run this frame.
        #[cfg(not(target_arch = "wasm32"))]
        if preparing_drop && self.session.screen == Screen::Skiing {
            self.pacing.pace.begin_run();
        }
        if was_framing && self.session.photo.is_none() {
            self.input.disarm_after_photo(asked.ski, asked.look);
        }
        self.photos.update(
            &self.gpu,
            &mut self.renderer,
            &mut self.session,
            self.cfg.format,
            [self.cfg.width, self.cfg.height],
        );
        // Keep the same friend in the viewfinder and the exposure. A menu
        // command can already have returned to Pause, so use the drawn frame.
        #[cfg(not(target_arch = "wasm32"))]
        if replay_frame {
            self.renderer.others.clear();
        }
        self.silence_after_menus(haptics_active, audio_paused);
        #[cfg(not(target_arch = "wasm32"))]
        self.apply_panel_actions(answers.panel);
        self.save_settings(time);

        #[cfg(target_arch = "wasm32")]
        crate::web_runtime::report_frame(
            &self.session,
            [sim_ms, draw_ms, dt * 1000.0],
            self.audio.as_ref().is_some_and(AudioEngine::is_active),
        );
        #[cfg(not(target_arch = "wasm32"))]
        self.logbook.before_present();
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pacing.work[0] = now() - time;
            self.logbook.watch_run(&self.session, &self.runs);
            {
                let ridge = self.rhythm.stage(&self.session).is_some();
                let noted = std::mem::take(&mut self.logbook.noted);
                if self.reporter.sharing() && !noted.is_empty() {
                    // The moment of the note may still be on its way to the disk.
                    self.runs.flush();
                }
                self.reporter.frame(
                    real,
                    &self.session,
                    [self.input.gamepad_connected(), ridge],
                    self.runs.current(),
                    noted,
                );
                self.logbook.sends = self.reporter.sharing();
                self.session.sharing_unsaved(self.reporter.unsaved());
            }
            self.logbook.after_frame(
                &self.session,
                self.input.gamepad_connected(),
                &self.renderer,
                sim_ms as f32,
            );
        }

        if self.session.quit_requested {
            self.shutdown();
            el.exit();
        }
    }

    /// Waits for the turn of this frame and gets the picture to draw on. `None` if there
    /// is nothing to draw on now.
    fn begin_frame(&mut self) -> Option<wgpu::SurfaceTexture> {
        // Out of sight nothing waits for the screen: do not run in circles.
        #[cfg(not(target_arch = "wasm32"))]
        if self.gone() {
            self.rest();
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let asked = now();
            self.sync_window();
            // Before reading the controls, so that waiting adds no delay.
            let wait = self.pacing.wait(asked, self.goal());
            self.logbook.before_drawable(wait.max(0.));
            self.pacing.slept = now();
        }
        let surface_tex = self.surface.get_current_texture();
        #[cfg(not(target_arch = "wasm32"))]
        self.logbook.note_surface(&surface_tex);
        match surface_tex {
            Frame::Success(f) | Frame::Suboptimal(f) => Some(f),
            Frame::Lost | Frame::Outdated => {
                self.resize();
                None
            }
            // The same, as a Mac says it.
            #[cfg(not(target_arch = "wasm32"))]
            Frame::Occluded => {
                self.rest();
                None
            }
            _ => None,
        }
    }

    /// Lets go of the music and the pointer while the window is out of sight.
    #[cfg(not(target_arch = "wasm32"))]
    fn rest(&mut self) {
        self.rhythm.suspend();
        self.cursor.release(&*self.window);
        std::thread::sleep(std::time::Duration::from_millis(16));
    }

    fn in_sight(&self) -> bool {
        self.focused && !self.cursor.occluded && !self.cursor.suspended
    }

    /// Once a second: edited data files, and what the screen can do now.
    fn check_files_and_screen(&mut self) {
        self.reload[0].update("render.ron", &mut self.session.render_cfg);
        self.reload[3].update("spray.ron", &mut self.renderer.particles.looks);
        self.reload[1].update("camera.ron", &mut self.session.camera.cfg);
        self.reload[2].update("ui.ron", &mut self.ui.theme);
        self.reload[4].update("character.ron", self.renderer.character_tuning());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let skier = self.session.skier_tune.clone();
            self.reload[5].update("skier.ron", &mut self.session.skier_tune);
            if self.session.skier_tune != skier {
                self.session.end_input_session();
                self.retune_skier();
            }
        }
        self.session.sync_settings_to_subsystems();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(refresh) = refresh(&self.window) {
            self.pacing.refresh = refresh;
        }
        // To save power macOS shows 60 pictures a second, and means it.
        #[cfg(target_os = "macos")]
        {
            self.pacing.pace.sticky = self.focused && !crate::logbook::saves_power();
        }
    }

    /// Makes the picture as large as there is time for. `real` is since the last frame.
    fn fit_picture(&mut self, time: f64, real: f64) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = time;
            self.pacing.budget.adapt_blind(
                real.clamp(0.0, 0.1),
                0.0185,
                &mut self.session.render_cfg,
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let wanted = self.goal();
            let timer = self.renderer.timer.as_ref();
            let cfg = &mut self.session.render_cfg;
            self.session.pacing = Some(self.pacing.fit(time, real, wanted, timer, cfg));
        }
    }

    fn read_controls(&mut self, dt: f64, framing: bool) -> Asked {
        // The other systems tell when it changes, see `window_event`.
        #[cfg(target_os = "macos")]
        if !crate::controls::macos::shift_held() {
            self.input.release_lost_shift();
        }
        let had_pad =
            self.input.last_device() == InputDevice::Gamepad && self.input.gamepad_connected();
        let session = &self.session;
        let backwards = session
            .ride
            .sim()
            .is_some_and(|s| s.skier.tricks.in_switch());
        let (aloft, soaring) = (session.aloft(), session.soaring());
        let ((backwards, aloft, soaring), snow) = self.rhythm.stage(session).map_or(
            ((backwards, aloft, soaring), &session.last_snapshot),
            |stage| (stage.controls(), stage.scene().0),
        );
        let orbiting = session.screen == Screen::Replay
            && (session.replay.player.as_ref()).is_some_and(|p| p.is_free_orbit());
        let (ski, look, actions) = self.input.poll_frame(
            dt,
            InputOptions {
                invert_look_x: session.settings.controls.invert_look_x,
                invert_look_y: session.settings.controls.invert_look_y,
                look_sensitivity: f64::from(session.settings.controls.look_sensitivity),
                deadzone: f64::from(session.settings.controls.stick_deadzone),
                layout: session.settings.controls.ski_controls,
                riding: session.wants_active_haptics(),
                crash_look: session.wants_active_haptics()
                    && snow.mode == firn_sim::snapshot::SkierMode::Crashed
                    && !session.camera.rig().worn,
                framing: framing || orbiting || session.scout_from_overview,
                aloft,
                surface: crate::controls::Surface::at(snow),
                grab_hand: snow.trick.hand,
                backwards,
                ski_edge: 0.5 * (snow.skis[0].edge_angle + snow.skis[1].edge_angle),
                soaring,
            },
        );
        if had_pad && !self.input.gamepad_connected() {
            self.session.controller_lost();
        }
        if ski != InputFrame::default() || look != DVec2::ZERO {
            self.unlock_audio();
        }
        Asked {
            ski,
            look,
            actions,
            #[cfg(not(target_arch = "wasm32"))]
            note: MenuActions::default(),
        }
    }

    /// Hands the controls to whatever is on top: the song picker, a text field, a clip
    /// being saved or the note box. What is left is for the game.
    fn route_controls(&mut self, asked: &mut Asked, was_picker: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(archive) = &mut self.session.archive {
            let actions = asked.drop_all();
            if self.focused {
                archive.input(actions);
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.session.asks_to_share() {
            let actions = asked.drop_all();
            if self.focused
                && let Some(question) = &mut self.session.question
            {
                question.input(actions);
            }
            return;
        }
        if self.session.name_editor.is_some() {
            let actions = asked.drop_all();
            if self.focused && !self.session.note_open {
                self.session.name_input(actions);
            }
            return;
        }
        if was_picker && !self.session.note_open {
            // Route the whole frame, including Back and simultaneous button
            // edges, before Notes, travel, tuning and title can consume it.
            let picker_actions = asked.drop_all();
            if self.in_sight()
                && !self.tools_open()
                && self.alone()
                && (!self.ui.wants_keyboard_input()
                    || self.input.last_device() == InputDevice::Gamepad)
            {
                self.rhythm.picker_input(&mut self.session, picker_actions);
            }
        }

        // Prevent held keys from driving the sim when an egui text field has keyboard focus.
        if !self.focused || (self.ui.wants_keyboard_input() && !self.session.note_open) {
            asked.drop_all();
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.route_notes(asked, was_picker);
    }

    /// Opens the note box and gives it the controls while it is open.
    #[cfg(not(target_arch = "wasm32"))]
    fn route_notes(&mut self, asked: &mut Asked, was_picker: bool) {
        // A clip that is being saved leaves only Cancel and the note box.
        let exporting = self.session.replay.playback.exporting();
        if exporting && !self.session.note_open {
            let pressed = asked.drop_all();
            if pressed.back {
                self.session
                    .apply_command(crate::game::UiCommand::ReplayCancelClip);
            } else {
                asked.actions.feedback = pressed.feedback;
            }
        }
        // Defer failed note saves while a private link is being edited.
        if was_picker && !self.session.note_open {
            return;
        }
        if std::mem::take(&mut self.session.replay.playback.note_requested)
            && self.session.screen == Screen::Replay
        {
            asked.actions.feedback = true;
        }
        let subject = asked
            .actions
            .feedback
            .then(|| self.rhythm.subject(&self.session))
            .flatten();
        let ridge = subject.as_ref().map(|(snapshot, time)| (snapshot, *time));
        asked.note = self.logbook.input(
            &mut self.session,
            &self.input,
            &mut asked.actions,
            [self.cfg.width, self.cfg.height],
            ridge,
        );
        if exporting {
            asked.drop_all();
        }
    }

    /// The tuning panel and its other set of numbers.
    #[cfg(not(target_arch = "wasm32"))]
    fn open_tools(&mut self, actions: MenuActions) {
        if actions.tuning_toggle {
            #[cfg(feature = "private-tuning")]
            self.session.debug_shortcut();
            #[cfg(not(feature = "private-tuning"))]
            self.toggle_panel();
        }
        if actions.ab_swap && !matches!(self.session.screen, Screen::Loading { .. }) {
            self.perform_ab_swap();
        }
    }

    fn advance(&mut self, dt: f64, asked: &Asked, note: bool) {
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        {
            self.session.ride.feel = if self.net.is_none()
                && !self.session.lobby.locks_snow_tuning()
                && self.session.screen == Screen::Skiing
            {
                self.session.settings.feel
            } else {
                Default::default()
            };
        }
        let going = !note && !self.session.replay.playback.exporting();
        let going = going
            && !self
                .rhythm
                .drive(&mut self.session, asked.ski, asked.actions.pause, dt);
        if going {
            // Movie playback keeps the aspect it started with across window resizes.
            self.session
                .set_replay_viewport([self.cfg.width, self.cfg.height]);
            self.session.step_with_skiers(
                dt,
                asked.ski,
                asked.look,
                asked.actions,
                Some(&mut self.locals),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.clips.advance(
            &self.gpu,
            &mut self.session,
            self.cfg.format,
            [self.cfg.width, self.cfg.height],
        );
    }

    /// Skiers of this computer. Says whether nobody is connected.
    fn meet_locals(&mut self, still: Still) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self
            .session
            .lobby
            .update(&mut self.net, crate::net::Net::open)
        {
            self.session.ride.part();
            self.session.company = None;
            self.locals = Default::default();
        }
        let offline = self.alone();
        if offline && !still.skiers {
            self.renderer.others = self
                .locals
                .frame(&mut self.session, |i| self.renderer.skiers.fitting(i));
            self.session.mark_skiers(&self.renderer.others, 0);
        }
        offline
    }

    /// Players on other computers.
    #[cfg(not(target_arch = "wasm32"))]
    fn meet_players(&mut self, time: f64, still: Still) {
        let Some(net) = &mut self.net else {
            return;
        };
        let can_drop =
            self.focused && !self.cursor.occluded && !self.cursor.suspended && !self.tuning_open;
        // Anchor the monotonic frame clock once. A short shared phase lets
        // two skiers compare their approaches without sending a date or
        // relying on a clock that can jump during a turn.
        static OFFSET: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
        let offset = OFFSET.get_or_init(|| {
            use std::time::{SystemTime, UNIX_EPOCH};
            let wall = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            wall.as_secs_f64() - now()
        });
        net.play_frame(
            &mut self.session,
            time + offset.rem_euclid(60.),
            can_drop,
            |i| self.renderer.skiers.fitting(i),
        );
        if self.session.lobby.shared && self.session.lobby.seat.is_some() {
            let ms = crate::ride::sky::cycle_ms(time + offset);
            self.session.lobby.sky_ms = Some(ms);
            if self.session.preparing || (self.session.screen == Screen::Skiing && !still.skiers) {
                self.session.ride.sync_sky(ms);
            }
        }
        // Keep the connection alive, but hold the displayed partner and
        // defer incoming tracks until the scene starts moving again.
        if !still.skiers {
            net.refresh_outfits(|i| self.renderer.skiers.clear_visitor(i));
            self.renderer.others = net.shown(&self.session);
            let visitors = self.renderer.others.len();
            net.follow(&mut self.session.ride);
            if self.session.lobby.shared {
                self.locals.shared(
                    &mut self.session,
                    net.seat(),
                    // Use the full clock locally. A lap can cross a minute
                    // boundary and players start their own runs at different times.
                    time + offset,
                    &mut self.renderer.others,
                    |i| self.renderer.skiers.fitting(i),
                );
            }
            self.session.mark_skiers(&self.renderer.others, visitors);
        }
    }

    /// Rumble and triggers, silent outside active skiing and without the focus. Says
    /// whether they are on.
    fn feel(&mut self, dt: f64, still: Still) -> bool {
        let active = self.focused && !still.note && self.session.wants_active_haptics();
        #[cfg(target_arch = "wasm32")]
        self.haptics.sink_mut().select(self.input.web_pad.as_ref());
        self.haptics
            .set_strength(self.session.settings.haptics.rumble);
        self.haptics
            .set_triggers(self.session.settings.haptics.adaptive_triggers);
        self.haptics.set_focused(self.focused);
        let stage = self.rhythm.stage(&self.session);
        let active = active
            && (stage.is_none()
                || (!self.cursor.occluded
                    && !self.cursor.suspended
                    && self.session.photo.is_none()));
        self.haptics.set_paused(!active);
        if !active {
            self.haptics.sink_mut().poll();
            return false;
        }
        if let Some(stage) = stage {
            self.haptics
                .update_with(|mix, cfg, gain| stage.pad_feedback(mix, cfg, gain, dt as f32));
            return true;
        }
        self.haptics.update(&self.session.last_snapshot, dt as f32);
        true
    }

    /// Tells the menus which controller to draw.
    fn name_controller(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        let name = (self.input.pad_name())
            .or_else(|| self.haptics.sink().device_name().map(str::to_owned))
            .filter(|_| self.input.gamepad_connected());
        #[cfg(target_arch = "wasm32")]
        let name = self.input.web_pad.as_ref().map(|p| p.id());
        let style = name
            .as_deref()
            .map_or(PadStyle::Xbox, PadStyle::from_controller_name);
        self.session.set_controller(name.as_deref(), style);
    }

    /// Volumes, sounds of the menus and everything heard on the hill. Says whether the
    /// hill is silent.
    fn hear(&mut self, still: Still) -> bool {
        let ui_sounds = self.session.drain_ui_sounds();
        let knocks = self.session.race.take_knocks();
        let paused = !self.focused
            || still.note
            || self.session.replay.playback.exporting()
            || self.session.wants_paused_audio();
        let Some(engine) = &mut self.audio else {
            return paused;
        };
        engine.set_volumes(self.session.settings.volumes.to_mix(paused));
        for snd in ui_sounds {
            engine.play_ui(snd);
        }
        if paused {
            return true;
        }
        let (s, ride, sluff, view) = (
            &self.session.last_snapshot,
            &self.session.ride,
            self.session.audible_sluff(),
            self.session.last_view,
        );
        let (s, ride, sluff, view) =
            self.rhythm
                .stage(&self.session)
                .map_or((s, ride, sluff, view), |stage| {
                    let (s, ride, view) = stage.scene();
                    (s, ride, None, view)
                });
        let mut state = SoundState::on_hill(s, ride, sluff, view, self.renderer.cfg.storm);
        for knock in knocks {
            engine.push_event(crate::audio::SoundEvent::gate(knock, s, state.head_yaw));
        }
        let others = self.locals.nearby();
        #[cfg(not(target_arch = "wasm32"))]
        let others = others.chain(self.net.iter().flat_map(|net| net.nearby()));
        state.hear_skiers(s, others);
        engine.update(s, state, &*ride.hill);
        false
    }

    /// Everything behind the menus. Says whether Afterglow drew it.
    fn draw_scene(&mut self, target: &wgpu::TextureView, still: Still) -> bool {
        let custom = self.rhythm.draw(
            &mut self.session,
            &mut self.renderer,
            &self.gpu,
            target,
            [self.cfg.width, self.cfg.height],
        );
        if self.session.covers_run() {
            #[cfg(not(target_arch = "wasm32"))]
            if self.session.preparing {
                let (goal, size) = (self.goal(), [self.cfg.width, self.cfg.height]);
                (self.pacing.budget).first_picture(goal, size, &mut self.renderer.cfg);
                (self.renderer).prepare_place(&self.gpu, &mut self.session.ride, size);
            }
            crate::render::blank(&self.gpu, target);
        } else if !custom {
            self.draw_hill(target, still);
        }
        custom
    }

    fn draw_hill(&mut self, target: &wgpu::TextureView, still: Still) {
        let snap = self.session.last_snapshot.clone();
        let view = self.session.view();
        let (clear_spray, mut spray) = self.session.take_pending_spray();
        if !still.skiers {
            self.locals.spray(&self.session, &mut spray);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let spray = match &mut self.net {
            Some(net) if !still.skiers => [spray, net.spray(&self.session)].concat(),
            _ => spray,
        };
        if clear_spray || !spray.is_empty() {
            self.renderer
                .emit_spray(&self.gpu, &*self.session.ride.hill, clear_spray, &spray);
        }
        let marks = self.session.take_pending_marks();
        let override_marks =
            (still.framing || self.session.screen == Screen::Replay).then_some(marks);
        let (distance, aperture) = self.session.focus();
        self.renderer.set_dof(distance, aperture);
        self.renderer.lift_passengers(
            self.session
                .settings
                .local_skiers
                .on_mountain(self.session.lobby.shared),
        );
        self.renderer.wear(&self.session.settings.look);
        self.renderer.busy(self.session.seconds_count());
        self.renderer.model = self.session.model(self.renderer.skiers.fitting(0));
        #[cfg(not(target_arch = "wasm32"))]
        if self.session.screen == Screen::Replay {
            self.renderer.others.clear();
            if let Some(friend) = self.session.replay_friend(self.renderer.skiers.fitting(1)) {
                self.renderer.others.push(friend);
            }
        }
        self.renderer.stand(&self.session.race.poles.all);
        self.mark_route();
        let replay_tiles = self.session.replay.tiles.as_mut();
        let glass = self.renderer.cfg.glass;
        if still.framing {
            self.renderer.cfg.glass = 0.;
        }
        let size = [self.cfg.width, self.cfg.height];
        let scene = |renderer: &mut Renderer, output: &wgpu::TextureView, size| {
            renderer.draw_with_snow(
                &self.gpu,
                output,
                size,
                &mut self.session.ride,
                &snap,
                view,
                override_marks,
                replay_tiles,
            );
        };
        #[cfg(not(target_arch = "wasm32"))]
        self.clips
            .draw(&self.gpu, &mut self.renderer, target, size, scene);
        #[cfg(target_arch = "wasm32")]
        scene(&mut self.renderer, target, size);
        self.renderer.cfg.glass = glass;
        if let Some(room) = &mut self.session.wardrobe {
            room.worn = self.renderer.skiers.worn();
            room.gave_up = self.renderer.skiers.gave_up();
        }
        let marks = self.session.ride.take_replay_marks();
        if self.session.screen == Screen::Skiing {
            self.session.record_live_marks(&marks);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.runs
            .frame(&self.session, |bone| self.renderer.part(bone));
    }

    /// Flags and finish of an expedition, and the finishes of the place.
    fn mark_route(&mut self) {
        use crate::game::expedition::{Outcome, Phase};
        let leg = self.session.expedition.as_ref();
        let leg = leg.filter(|e| e.phase == Phase::Riding);
        let (flags, passed) = leg.map_or((&[][..], 0), |e| (&e.flags[..], e.next));
        self.renderer.route_flags(flags, passed);
        self.renderer.set_finishes(
            leg.and_then(|e| e.finish_goal()),
            leg.is_some_and(|e| e.outcome == Some(Outcome::Clear)),
            self.session.finishes.crossed_ids(),
        );
    }

    /// The menus with the tuning panel, the note box and the music over them, in one
    /// pass. With a `capture` for a note that picture gets the menus, and the window gets
    /// the picture with the note box. `music` is whether it shows and whether nobody is
    /// connected.
    fn draw_menus(
        &mut self,
        surface: &wgpu::TextureView,
        capture: Option<wgpu::TextureView>,
        asked: &Asked,
        dt: f64,
        still: Still,
        music: (bool, bool),
    ) -> Answers {
        let device = self.input.last_device();
        let note_frozen = still.note;
        #[cfg(target_arch = "wasm32")]
        let _ = (asked, dt);
        #[cfg(not(target_arch = "wasm32"))]
        let mut panel = crate::panel::PanelActions::default();
        #[cfg(not(target_arch = "wasm32"))]
        let mut note_closed = false;
        let tuning_open = self.tools_open() && !still.framing;
        #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
        let tuning_open = tuning_open || self.session.debug_tools;
        let theme = self.ui.theme;
        let command = self.ui.draw_windowed(
            &self.gpu,
            &self.window,
            capture.as_ref().unwrap_or(surface),
            &mut self.session,
            device,
            note_frozen,
            |ctx, session| {
                #[cfg(all(feature = "private-tuning", not(target_arch = "wasm32")))]
                if session.screen == Screen::Skiing
                    && !note_frozen
                    && !still.framing
                    && !tuning_open
                {
                    self.tuning.record_sample(&session.last_snapshot);
                    self.tuning
                        .ski_overlay(ctx, &session.last_snapshot, session.last_view);
                }
                #[cfg(not(target_arch = "wasm32"))]
                if tuning_open && !note_frozen && !matches!(session.screen, Screen::Loading { .. })
                {
                    let snap = session.last_snapshot.clone();
                    let view = session.last_view;
                    panel = self.tuning.show(
                        ctx,
                        &mut self.renderer,
                        &mut session.camera.cfg,
                        &mut session.skier_tune,
                        &mut session.snow_tune,
                        session.lobby.locks_snow_tuning()
                            || (cfg!(feature = "private-tuning") && session.company.is_some()),
                        &session.ride,
                        dt,
                        &snap,
                        view,
                    );
                }
                #[cfg(not(target_arch = "wasm32"))]
                if capture.is_none() && note_frozen {
                    note_closed = self
                        .logbook
                        .show(ctx, &theme, session, device, asked.note, None);
                }
                if !tuning_open && !note_frozen {
                    let (visible, offline) = music;
                    self.rhythm
                        .paint_windowed(ctx, &theme, session, device, visible, offline);
                }
                self.cursor.apply_icon(ctx);
            },
        );
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(view) = &capture {
            let id = self.ui.register_texture(&self.gpu, view);
            self.ui.draw_windowed(
                &self.gpu,
                &self.window,
                surface,
                &mut self.session,
                device,
                true,
                |ctx, game| {
                    note_closed =
                        self.logbook
                            .show(ctx, &theme, game, device, asked.note, Some(id));
                },
            );
            self.ui.free_texture(id);
        }
        Answers {
            command,
            #[cfg(not(target_arch = "wasm32"))]
            panel,
            #[cfg(not(target_arch = "wasm32"))]
            note_closed,
        }
    }

    /// The buttons that closed a box do nothing on the hill.
    fn forget_presses(&mut self) {
        self.input.disarm_after_modal();
        self.session.ride.clear_pending_buttons();
    }

    /// Pointer actions arrive after the frame's audio and haptic update.
    /// Silence the device here even if loading delays the next redraw.
    fn silence_after_menus(&mut self, haptics_active: bool, audio_paused: bool) {
        if haptics_active && !self.session.wants_active_haptics() {
            self.haptics.set_paused(true);
        }
        if !audio_paused
            && self.session.wants_paused_audio()
            && let Some(engine) = &mut self.audio
        {
            engine.set_paused(true);
        }
    }

    fn save_settings(&mut self, time: f64) {
        #[cfg(not(target_arch = "wasm32"))]
        self.saves.frame(&mut self.session, &*self.storage, time);
        #[cfg(target_arch = "wasm32")]
        if self.session.settings_dirty && time >= self.settings_retry_at {
            self.session.flush_settings(&*self.storage);
            if self.session.settings_dirty {
                // Avoid disk access and a warning every redraw during an outage.
                self.settings_retry_at = time + 1.0;
            }
        }
    }
}
