//! Windowed application loop and headless scripted scenario runner.

use crate::{
    audio::{AudioConfig, AudioEngine, SoundState},
    controls::{Controls, InputDevice, InputOptions, MenuActions},
    game::{GameSession, Screen},
    haptics::{HapticsConfig, HapticsController, HapticsSink},
    pace::{Budget, Clock},
    render::{Gpu, Renderer},
    settings::{Reload, Storage, UserSettings, default_storage},
    ui::{UiOverlay, prompts::PadStyle},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{pace::Goal, settings::FrameRate};
use firn_sim::input::InputFrame;
use glam::DVec2;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use wgpu::CurrentSurfaceTexture as Frame;
use winit::{
    application::ApplicationHandler,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};

pub fn now() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        BASE.get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64()
    }
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window().unwrap().performance().unwrap().now() * 0.001
    }
}

trait CursorWindow {
    fn grab(&self, mode: CursorGrabMode) -> bool;
    fn visible(&self, visible: bool);
}

impl CursorWindow for Window {
    fn grab(&self, mode: CursorGrabMode) -> bool {
        (mode == CursorGrabMode::None || self.has_focus()) && self.set_cursor_grab(mode).is_ok()
    }

    fn visible(&self, visible: bool) {
        self.set_cursor_visible(visible);
    }
}

/// The OS can stop reporting cursor positions while grabbed. Use one motion
/// source per drag so the same movement never turns the camera twice.
#[derive(Default)]
struct SkiCursor {
    hidden: bool,
    inside: bool,
    occluded: bool,
    suspended: bool,
    grab: Option<CursorGrabMode>,
    dragging: bool,
    last: Option<(f64, f64)>,
}

impl SkiCursor {
    fn wanted(&self, session: &GameSession, focused: bool, tuning: bool) -> bool {
        focused
            && !self.occluded
            && !self.suspended
            && !tuning
            && !session.quit_requested
            && session.screen == Screen::Skiing
            && session.camera.mode != crate::camera::Mode::Scout
            && !session.holds_skiers()
            && session.confirm.is_none()
            && session.last_snapshot.mode != firn_sim::snapshot::SkierMode::Crashed
            && !session
                .expedition
                .as_ref()
                .is_some_and(|e| e.outcome.is_some())
            && !(session.settings.button_hints
                && matches!(session.hints.cue, Some(crate::game::hints::Cue::Lift(_))))
    }

    fn sync(&mut self, window: &impl CursorWindow, hide: bool) {
        if self.hidden != hide {
            self.drag(false);
            self.hidden = hide;
            window.visible(!hide);
        }
        // Browser pointer lock requires a user gesture. Only hide over the canvas.
        if hide && self.inside && !cfg!(target_arch = "wasm32") {
            use CursorGrabMode::{Confined, Locked};
            // Do not keep requesting an unsupported grab every frame.
            self.grab.get_or_insert_with(|| {
                [Locked, Confined]
                    .into_iter()
                    .find(|&mode| window.grab(mode))
                    .unwrap_or(CursorGrabMode::None)
            });
        } else if let Some(mode) = self.grab
            && (mode == CursorGrabMode::None || window.grab(CursorGrabMode::None))
        {
            self.grab = None;
        }
    }

    fn apply_icon(&self, ctx: &egui::Context) {
        // egui-winit can restore its own cursor on re-entry or after a hover.
        if self.hidden {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
    }

    fn release(&mut self, window: &impl CursorWindow) {
        self.drag(false);
        self.sync(window, false);
    }

    fn on_window_event(&mut self, window: &impl CursorWindow, event: &WindowEvent) {
        // A hidden or minimised window may not get another redraw.
        match event {
            WindowEvent::Focused(false) => self.release(window),
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => {
                self.release(window);
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = *occluded;
                if *occluded {
                    self.release(window);
                }
            }
            WindowEvent::CursorEntered { .. } => self.inside = true,
            WindowEvent::CursorLeft { .. } => {
                self.inside = false;
                self.last = None;
            }
            _ => {}
        }
    }

    fn drag(&mut self, pressed: bool) {
        self.dragging = pressed;
        self.last = None;
    }

    fn relative(&self) -> bool {
        // Windows also pins a confined cursor to the centre while hidden.
        self.hidden
            && (self.grab == Some(CursorGrabMode::Locked)
                || cfg!(windows) && self.grab == Some(CursorGrabMode::Confined))
    }

    fn moved(&mut self, at: (f64, f64)) -> Option<(f64, f64)> {
        if !self.dragging || self.relative() {
            return None;
        }
        let (x, y) = self.last.replace(at)?;
        Some((at.0 - x, at.1 - y))
    }
}

struct Game {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    cfg: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    renderer: Renderer,
    photos: crate::photos::Photos,
    #[cfg(not(target_arch = "wasm32"))]
    clips: crate::clips::Clips,
    ui: UiOverlay,
    session: GameSession,
    storage: Box<dyn Storage>,
    #[cfg(not(target_arch = "wasm32"))]
    runs: crate::runlog::RunLog,
    #[cfg(not(target_arch = "wasm32"))]
    logbook: crate::logbook::Logbook,
    #[cfg(not(target_arch = "wasm32"))]
    net: Option<crate::net::Net>,
    locals: crate::net::local::Locals,
    audio: Option<AudioEngine>,
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    rhythm: crate::rhythm::Rhythm,
    haptics: HapticsController<crate::haptics::PlatformSink>,
    input: Controls,
    cursor: SkiCursor,
    #[cfg(not(target_arch = "wasm32"))]
    tuning: crate::panel::TuningPanel,
    #[cfg(not(target_arch = "wasm32"))]
    tuning_open: bool,
    focused: bool,
    previous: f64,
    start: f64,
    reload: [Reload; 4],
    check: f64,
    settings_retry_at: f64,
    budget: Budget,
    clock: Clock,
    #[cfg(not(target_arch = "wasm32"))]
    pace: crate::pace::Pace,
    #[cfg(not(target_arch = "wasm32"))]
    blame: crate::pace::Blame,
    /// Seconds between two refreshes of the screen.
    #[cfg(not(target_arch = "wasm32"))]
    refresh: f64,
    /// Best low-latency non-vsync present mode supported by this surface.
    #[cfg(not(target_arch = "wasm32"))]
    no_vsync_mode: wgpu::PresentMode,
    /// What the processor and the graphics chip worked on the last frame, s.
    #[cfg(not(target_arch = "wasm32"))]
    work: [f64; 2],
    /// Fullscreen state last requested or observed.
    #[cfg(not(target_arch = "wasm32"))]
    fullscreen: bool,
}

impl Game {
    async fn new(window: Arc<Window>, choice: crate::Choice) -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| crate::render::no_card(format!("failed to create WebGPU surface: {e}")))?;
        let gpu = Gpu::try_new(&instance, Some(&surface)).await?;
        let max_dim = gpu.device.limits().max_texture_dimension_2d.max(1);
        let size = window.inner_size();
        let width = size.width.clamp(1, max_dim);
        let height = size.height.clamp(1, max_dim);
        let mut cfg = surface
            .get_default_config(&gpu.adapter, width, height)
            .ok_or_else(|| "surface incompatible with WebGPU adapter".to_string())?;
        let caps = surface.get_capabilities(&gpu.adapter);
        if let Some(fmt) = caps.formats.iter().copied().find(|f| f.is_srgb()) {
            cfg.format = fmt;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let no_vsync_mode = [
            wgpu::PresentMode::Immediate,
            wgpu::PresentMode::Mailbox,
            wgpu::PresentMode::AutoNoVsync,
        ]
        .into_iter()
        .find(|m| caps.present_modes.contains(m))
        .unwrap_or(wgpu::PresentMode::AutoNoVsync);
        let storage = default_storage();
        let mut user_settings = UserSettings::load(&*storage);
        choice.apply(&mut user_settings);
        #[cfg(not(target_arch = "wasm32"))]
        if user_settings.vsync == Some(false) {
            cfg.present_mode = no_vsync_mode;
        }
        surface.configure(&gpu.device, &cfg);
        let mut renderer = Renderer::new(&gpu, cfg.format);
        renderer.in_play();
        renderer
            .skiers
            .start(&gpu, &user_settings.look, user_settings.ski);
        // The size of the picture goes by what the graphics chip needs for it.
        #[cfg(not(target_arch = "wasm32"))]
        {
            renderer.timer = crate::timing::Timer::new(&gpu.device);
        }
        let ui = UiOverlay::new_windowed(&gpu, &window, cfg.format);

        let mut session = GameSession::new_async(user_settings);
        session.lobby.guest = choice.way.as_ref().is_some_and(crate::net::Way::guest);

        let haptics_cfg =
            HapticsConfig::from_ron(crate::haptics::DEFAULT_HAPTICS_RON).unwrap_or_default();
        let mut haptics = HapticsController::new(crate::haptics::default_sink(), haptics_cfg);
        haptics.set_strength(session.settings.rumble);
        haptics.set_paused(true);

        #[cfg(not(target_arch = "wasm32"))]
        let refresh = window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz())
            .filter(|hz| *hz > 0)
            .map_or(1.0 / 120.0, |hz| 1e3 / f64::from(hz));
        #[cfg(not(target_arch = "wasm32"))]
        let file_storage = crate::settings::FileStorage::platform_default();
        #[cfg(not(target_arch = "wasm32"))]
        let logbook = crate::logbook::Logbook::open_windowed(
            &file_storage,
            &window,
            &gpu.adapter,
            &cfg,
            &session,
            refresh,
        );
        window.request_redraw();
        Ok(Self {
            window,
            surface,
            cfg,
            gpu,
            renderer,
            photos: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            clips: Default::default(),
            ui,
            session,
            storage,
            #[cfg(not(target_arch = "wasm32"))]
            runs: crate::runlog::RunLog::new(file_storage.runs()),
            #[cfg(not(target_arch = "wasm32"))]
            logbook,
            #[cfg(not(target_arch = "wasm32"))]
            net: None,
            locals: Default::default(),
            audio: None,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            rhythm: crate::rhythm::Rhythm::windowed(),
            haptics,
            input: Controls::new(),
            cursor: SkiCursor::default(),
            #[cfg(not(target_arch = "wasm32"))]
            tuning: crate::panel::TuningPanel::default(),
            #[cfg(not(target_arch = "wasm32"))]
            tuning_open: false,
            focused: true,
            previous: now(),
            start: now(),
            reload: Default::default(),
            check: 0.,
            settings_retry_at: 0.0,
            budget: Budget::default(),
            clock: Clock::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pace: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            blame: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            refresh,
            #[cfg(not(target_arch = "wasm32"))]
            no_vsync_mode,
            #[cfg(not(target_arch = "wasm32"))]
            work: [0.0; 2],
            #[cfg(not(target_arch = "wasm32"))]
            fullscreen: false,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn toggle_panel(&mut self) {
        self.tuning_open = !self.tuning_open;
    }

    fn sync_cursor(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        let tuning = self.tuning_open;
        #[cfg(target_arch = "wasm32")]
        let tuning = false;
        let hide = self.cursor.wanted(&self.session, self.focused, tuning);
        self.cursor.sync(&*self.window, hide);
    }

    fn mouse_look(&mut self, (dx, dy): (f64, f64)) {
        if dx != 0. || dy != 0. {
            self.input.add_mouse_look(dx * 0.012, -dy * 0.012);
        }
    }

    fn unlock_audio(&mut self) {
        if let Some(engine) = &mut self.audio {
            engine.unlock();
        } else {
            let mut engine = AudioEngine::new(
                AudioConfig::from_ron(crate::audio::config::DEFAULT_AUDIO_RON).unwrap_or_default(),
            );
            engine.unlock();
            let paused = !self.focused || self.session.wants_paused_audio();
            engine.set_volumes(self.session.settings.volumes.to_mix(paused));
            self.audio = Some(engine);
        }
    }

    fn shutdown(&mut self) {
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        self.rhythm.suspend();
        self.cursor.release(&*self.window);
        self.haptics.set_paused(true);
        self.haptics.sink_mut().stop();
        self.session.flush_settings(&*self.storage);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.runs.flush();
            self.ui
                .finish_feedback(&mut self.logbook, &mut self.session);
            self.logbook.shutdown();
        }
    }

    /// Whether there is nothing to draw on. A window that Windows has minimised has no size.
    #[cfg(not(target_arch = "wasm32"))]
    fn gone(&self) -> bool {
        let size = self.window.inner_size();
        size.width == 0 || size.height == 0
    }

    fn resize(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.gone() {
            return;
        }
        let max_dim = self.gpu.device.limits().max_texture_dimension_2d.max(1);
        let size = self.window.inner_size();
        self.cfg.width = size.width.clamp(1, max_dim);
        self.cfg.height = size.height.clamp(1, max_dim);
        self.surface.configure(&self.gpu.device, &self.cfg);
    }

    /// Applies window options that changed since the last frame.
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_window(&mut self) {
        let wanted = self.session.settings.fullscreen;
        if wanted != self.fullscreen {
            self.fullscreen = wanted;
            self.window
                .set_fullscreen(wanted.then_some(winit::window::Fullscreen::Borderless(None)));
        }
        let mode = if self.pace.now(self.goal()).sync {
            wgpu::PresentMode::AutoVsync
        } else {
            self.no_vsync_mode
        };
        if self.cfg.present_mode != mode {
            self.cfg.present_mode = mode;
            self.surface.configure(&self.gpu.device, &self.cfg);
        }
    }

    /// What the player asked for. In the background the screen sets the pace.
    #[cfg(not(target_arch = "wasm32"))]
    fn goal(&self) -> Goal {
        let s = &self.session.settings;
        Goal {
            refresh: self.refresh,
            sync: !self.focused || s.vsync != Some(false),
            limit: s.frame_rate,
        }
    }

    /// Whether frames follow each other without waiting for the screen or a clock.
    #[cfg(not(target_arch = "wasm32"))]
    fn unlimited(&self) -> bool {
        let goal = self.goal();
        !goal.sync && goal.limit == FrameRate::Unlimited
    }

    /// Follows a change made with the system's own window controls.
    #[cfg(not(target_arch = "wasm32"))]
    fn adopt_fullscreen(&mut self) {
        let actual = self.window.fullscreen().is_some();
        if actual != self.fullscreen {
            self.fullscreen = actual;
            self.session.settings.fullscreen = actual;
            self.session.settings_dirty = true;
        }
    }

    fn draw(&mut self, el: &ActiveEventLoop) {
        #[cfg(not(target_arch = "wasm32"))]
        let unlimited = self.unlimited();
        #[cfg(target_arch = "wasm32")]
        let unlimited = false;
        if !unlimited {
            self.window.request_redraw();
        }
        // Out of sight nothing waits for the screen: do not run in circles.
        #[cfg(not(target_arch = "wasm32"))]
        if self.gone() {
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            self.rhythm.suspend();
            self.cursor.release(&*self.window);
            std::thread::sleep(std::time::Duration::from_millis(16));
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let asked = now();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.sync_window();
            // Before reading the controls, so that waiting adds no delay.
            let work = self.work.iter().sum();
            let wait = self.pace.wait(asked, self.goal(), work);
            if wait > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(wait));
            }
            self.logbook.before_drawable(wait.max(0.));
        }
        #[cfg(not(target_arch = "wasm32"))]
        let slept = now();
        let surface_tex = self.surface.get_current_texture();
        #[cfg(not(target_arch = "wasm32"))]
        self.logbook.note_surface(&surface_tex);
        let frame = match surface_tex {
            Frame::Success(f) | Frame::Suboptimal(f) => f,
            Frame::Lost | Frame::Outdated => {
                self.resize();
                return;
            }
            // The same, as a Mac says it.
            #[cfg(not(target_arch = "wasm32"))]
            Frame::Occluded => {
                #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                self.rhythm.suspend();
                self.cursor.release(&*self.window);
                std::thread::sleep(std::time::Duration::from_millis(16));
                return;
            }
            _ => return,
        };
        let time = now();
        let was_framing = self.session.photo.is_some();
        let held_detail = self.session.holds_detail() || self.session.playback.exporting();
        if time >= self.check && !held_detail {
            self.check = time + 1.;
            self.reload[0].update("render.ron", &mut self.session.render_cfg);
            self.reload[3].update("spray.ron", &mut self.renderer.particles.looks);
            self.reload[1].update("camera.ron", &mut self.session.camera.cfg);
            self.reload[2].update("ui.ron", &mut self.ui.theme);
            self.session.sync_settings_to_subsystems();
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(hz) = (self.window.current_monitor())
                .and_then(|m| m.refresh_rate_millihertz())
                .filter(|hz| *hz > 0)
            {
                self.refresh = 1e3 / f64::from(hz);
            }
            // To save power macOS shows 60 pictures a second, and means it.
            #[cfg(target_os = "macos")]
            {
                self.pace.sticky = self.focused && !crate::logbook::saves_power();
            }
        }
        let real = time - self.previous;
        let dt = real.clamp(0.0, 0.1);
        self.previous = time;
        // Changing the frame budget changes flake and spray counts. Hold
        // the selected picture steady, and keep stills out of the budget.
        #[cfg(target_arch = "wasm32")]
        if !held_detail {
            self.budget
                .adapt_blind(dt, 0.0185, &mut self.session.render_cfg);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !held_detail {
            let wanted = self.goal();
            let goal = self.pace.now(wanted);
            let room = self.pace.room(goal);
            let waited = time - slept;
            let frame = crate::pace::Frame {
                dt: real,
                work: real - waited - (slept - asked),
                waited,
            };
            let cfg = &mut self.session.render_cfg;
            let clock = self.renderer.timer.as_ref().filter(|t| !t.silent());
            if let Some(timer) = clock {
                // The clock answers every few frames.
                let ms = timer.take_span_ms();
                self.budget.adapt(frame, ms, goal, room, cfg);
                if let Some(ms) = ms {
                    self.work[1] = f64::from(ms) * 1e-3;
                }
            } else {
                self.budget.adapt_silent(frame, goal, room, cfg);
            }
            let gpu = clock.map(|_| self.work[1]);
            self.pace.observe(time, frame, wanted, &self.budget);
            self.session.pacing = Some(crate::pace::Report {
                goal,
                frame: real,
                work: [self.work[0], gpu.unwrap_or(0.0)],
                waited,
                room,
                size: cfg.scale,
                held_by: self.blame.see(frame, gpu, goal, cfg.scale),
            });
        }
        if dt > 0.0 {
            let fps = &mut self.session.fps;
            let sample = 1.0 / dt as f32;
            let alpha = 1.0 - (-dt * 5.0).exp() as f32;
            *fps = if *fps <= 0.0 {
                sample
            } else {
                *fps + (sample - *fps) * alpha
            };
        }

        let dt = self.clock.step(dt);
        #[cfg(not(target_arch = "wasm32"))]
        let preparing_drop = matches!(
            self.session.screen,
            Screen::Overview | Screen::Loading { .. }
        );

        // The other systems tell when it changes, see `window_event`.
        #[cfg(target_os = "macos")]
        if !crate::controls::macos::shift_held() {
            self.input.release_lost_shift();
        }
        let had_pad =
            self.input.last_device() == InputDevice::Gamepad && self.input.gamepad_connected();
        let backwards = self
            .session
            .ride
            .sim()
            .is_some_and(|s| s.skier.tricks.in_switch());
        let (aloft, soaring) = (self.session.aloft(), self.session.soaring());
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let (backwards, aloft, soaring) = self
            .rhythm
            .stage(&self.session)
            .map_or((backwards, aloft, soaring), |stage| stage.controls());
        let (mut sim_input, mut look, mut actions) = self.input.poll_frame(
            dt,
            InputOptions {
                invert_look_x: self.session.settings.invert_look_x,
                invert_look_y: self.session.settings.invert_look_y,
                look_sensitivity: f64::from(self.session.settings.look_sensitivity),
                deadzone: f64::from(self.session.settings.stick_deadzone),
                layout: self.session.settings.ski_controls,
                riding: self.session.wants_active_haptics(),
                framing: was_framing
                    || (self.session.screen == Screen::Replay
                        && self
                            .session
                            .replay_player
                            .as_ref()
                            .is_some_and(|p| p.is_free_orbit())),
                aloft,
                backwards,
                soaring,
            },
        );
        if had_pad && !self.input.gamepad_connected() {
            self.session.controller_lost();
        }
        if sim_input != InputFrame::default() || look != DVec2::ZERO {
            self.unlock_audio();
        }

        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let was_picker = self.session.afterglow_open;
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        if was_picker && !self.session.note_open {
            // Route the whole frame, including Back and simultaneous button
            // edges, before Notes, travel, tuning and title can consume it.
            let picker_actions = std::mem::take(&mut actions);
            look = DVec2::ZERO;
            sim_input = InputFrame::default();
            if self.focused
                && !self.cursor.occluded
                && !self.cursor.suspended
                && !self.tuning_open
                && self.net.is_none()
                && (!self.ui.wants_keyboard_input()
                    || self.input.last_device() == InputDevice::Gamepad)
            {
                self.rhythm.picker_input(&mut self.session, picker_actions);
            }
        }

        // Prevent held keys from driving the sim when an egui text field has keyboard focus.
        if !self.focused || (self.ui.wants_keyboard_input() && !self.session.note_open) {
            look = DVec2::ZERO;
            sim_input = InputFrame::default();
            actions = MenuActions::default();
        }
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let subject = actions
            .feedback
            .then(|| self.rhythm.subject(&self.session))
            .flatten();
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let ridge = subject.as_ref().map(|(snapshot, time)| (snapshot, *time));
        #[cfg(all(not(feature = "rhythm"), not(target_arch = "wasm32")))]
        let ridge = None;
        #[cfg(not(target_arch = "wasm32"))]
        let note_pad_actions = if self.session.playback.exporting() {
            if actions.back {
                self.session
                    .apply_command(crate::game::UiCommand::ReplayCancelClip);
            }
            actions = MenuActions::default();
            look = DVec2::ZERO;
            sim_input = InputFrame::default();
            MenuActions::default()
        } else {
            // Defer failed note saves while a private link is being edited.
            #[cfg(feature = "rhythm")]
            let defer_notes = was_picker && !self.session.note_open;
            #[cfg(not(feature = "rhythm"))]
            let defer_notes = false;
            if defer_notes {
                MenuActions::default()
            } else {
                self.logbook.input(
                    &mut self.session,
                    &self.input,
                    &mut actions,
                    [self.cfg.width, self.cfg.height],
                    ridge,
                )
            }
        };
        let note_frozen = self.session.note_open;
        #[cfg(not(target_arch = "wasm32"))]
        if !note_frozen && !was_framing && actions.tuning_toggle {
            self.toggle_panel();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !note_frozen
            && !was_framing
            && actions.ab_swap
            && !matches!(self.session.screen, Screen::Loading { .. })
        {
            self.perform_ab_swap();
        }

        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let music_visible =
            self.focused && !self.cursor.occluded && !self.cursor.suspended && !note_frozen;
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        if music_visible && !self.tuning_open {
            self.rhythm.soundtrack_input(&self.session, actions);
        }

        let sim_t0 = now();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.logbook.input_ms = ((sim_t0 - time) * 1000.) as f32;
        }
        let advance_session = !note_frozen && !self.session.playback.exporting();
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let advance_session = advance_session
            && !self
                .rhythm
                .drive(&mut self.session, sim_input, actions.pause, dt);
        if advance_session {
            // Movie playback keeps the aspect it started with across window resizes.
            self.session
                .set_replay_viewport([self.cfg.width, self.cfg.height]);
            self.session.step_frame(dt, sim_input, look, actions);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.clips.advance(
            &self.gpu,
            &mut self.session,
            self.cfg.format,
            [self.cfg.width, self.cfg.height],
        );
        // Release for keyboard and controller transitions before rendering the UI.
        self.sync_cursor();
        let framing = self.session.photo.is_some();
        let hold_skiers = self.session.holds_skiers();
        #[cfg(not(target_arch = "wasm32"))]
        let offline = {
            if self
                .session
                .lobby
                .update(&mut self.net, crate::net::Net::open_lobby)
            {
                self.session.ride.part();
                self.session.company = None;
                self.locals = Default::default();
            }
            self.net.is_none()
        };
        #[cfg(target_arch = "wasm32")]
        let offline = true;
        if offline && !hold_skiers {
            self.renderer.others = self
                .locals
                .frame(&mut self.session, |i| self.renderer.skiers.fitting(i));
        }
        let sim_ms = (now() - sim_t0) * 1000.0;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(net) = &mut self.net {
            self.session.company =
                Some(net.frame_with(&self.session, time, |i| self.renderer.skiers.fitting(i)));
            self.session.shared_arrival(net);
            let can_drop = self.focused
                && !self.cursor.occluded
                && !self.cursor.suspended
                && !self.tuning_open;
            self.session.group_arrival(net, can_drop);
            if self.session.lobby.invitation.as_deref() != net.invitation() {
                self.session.lobby.invitation = net.invitation().map(str::to_owned);
                self.session.lobby.copied = false;
            }
            // Keep the connection alive, but hold the displayed partner and
            // defer incoming tracks until the scene starts moving again.
            if !hold_skiers {
                net.refresh_outfits(|i| self.renderer.skiers.clear_visitor(i));
                self.renderer.others = net.shown(&self.session);
                net.follow(&mut self.session.ride);
                if self.session.lobby.shared {
                    self.locals.shared(
                        &mut self.session,
                        net.seat(),
                        &mut self.renderer.others,
                        |i| self.renderer.skiers.fitting(i),
                    );
                }
            }
        }
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        self.rhythm.frame(&mut self.session, music_visible, offline);
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        self.rhythm
            .light(&self.session, &mut self.renderer.afterglow);
        self.renderer.cfg = self.session.render_cfg;
        if self.session.take_camera_cut() {
            self.renderer.camera_cut();
        }

        // Sync haptics: strictly silent outside active skiing or when unfocused.
        let haptics_active = self.focused && !note_frozen && self.session.wants_active_haptics();
        #[cfg(target_arch = "wasm32")]
        self.haptics.sink_mut().select(self.input.web_pad.as_ref());
        self.haptics.set_strength(self.session.settings.rumble);
        self.haptics.set_triggers(
            self.session.settings.ski_controls,
            backwards,
            self.session.settings.adaptive_triggers,
        );
        self.haptics.set_focused(self.focused);
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let stage = self.rhythm.stage(&self.session);
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let haptics_active = haptics_active
            && (stage.is_none()
                || (!self.cursor.occluded
                    && !self.cursor.suspended
                    && self.session.photo.is_none()));
        self.haptics.set_paused(!haptics_active);
        if haptics_active {
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            if let Some(stage) = stage {
                self.haptics.update_with(|_, _, gain| stage.feedback(gain));
            } else {
                self.haptics.update(&self.session.last_snapshot, dt as f32);
            }
            #[cfg(any(not(feature = "rhythm"), target_arch = "wasm32"))]
            self.haptics.update(&self.session.last_snapshot, dt as f32);
        } else {
            self.haptics.sink_mut().poll();
        }

        // Feed controller status and prompt glyph style into the session.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let name = (self.input.pad_name())
                .or_else(|| self.haptics.sink().device_name().map(str::to_owned))
                .filter(|_| self.input.gamepad_connected());
            let style = name
                .as_deref()
                .map_or(PadStyle::Xbox, PadStyle::from_controller_name);
            self.session.set_controller(name.as_deref(), style);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let name = self.input.web_pad.as_ref().map(|p| p.id());
            let style = name
                .as_deref()
                .map_or(PadStyle::Xbox, PadStyle::from_controller_name);
            self.session.set_controller(name.as_deref(), style);
        }

        // Sync audio: volumes, pause state, UI cues, and live skiing ambience.
        let ui_sounds = self.session.drain_ui_sounds();
        let finish_chime = self.session.take_finish_chime();
        let knocks = self.session.race.take_knocks();
        let audio_paused = !self.focused
            || note_frozen
            || self.session.playback.exporting()
            || self.session.wants_paused_audio();
        if let Some(engine) = &mut self.audio {
            engine.set_volumes(self.session.settings.volumes.to_mix(audio_paused));
            for snd in ui_sounds {
                engine.play_ui(snd);
            }
            if !audio_paused && finish_chime {
                engine.push_event(crate::audio::SoundEvent::Finish);
            }
            if !audio_paused {
                let (s, ride, sluff, view) = (
                    &self.session.last_snapshot,
                    &self.session.ride,
                    self.session.audible_sluff(),
                    self.session.last_view,
                );
                #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                let (s, ride, sluff, view) = self
                    .rhythm
                    .stage(&self.session)
                    .map_or((s, ride, sluff, view), |stage| {
                        (&stage.snap, &stage.ride, None, stage.view)
                    });
                let mut state = SoundState::on_hill(s, ride, sluff, view, self.renderer.cfg.storm);
                for knock in knocks {
                    engine.push_event(crate::audio::SoundEvent::gate(knock, s, state.head_yaw));
                }
                let others = self.locals.nearby();
                #[cfg(not(target_arch = "wasm32"))]
                let others = others.chain(self.net.iter().flat_map(|net| net.nearby()));
                state.hear_skiers(s, others);
                engine.update(s, state);
            }
        }

        let surface_target = frame.texture.create_view(&Default::default());
        #[cfg(not(target_arch = "wasm32"))]
        let capture = self.logbook.target(&self.gpu, &self.cfg);
        #[cfg(not(target_arch = "wasm32"))]
        let target = capture.clone().unwrap_or_else(|| surface_target.clone());
        #[cfg(target_arch = "wasm32")]
        let target = surface_target;
        #[cfg(target_arch = "wasm32")]
        let draw_t0 = now();
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let custom = self.rhythm.draw(
            &mut self.session,
            &mut self.renderer,
            &self.gpu,
            &target,
            [self.cfg.width, self.cfg.height],
        );
        #[cfg(not(all(feature = "rhythm", not(target_arch = "wasm32"))))]
        let custom = false;
        if matches!(
            self.session.screen,
            Screen::Loading { .. } | Screen::Places | Screen::MountainMap
        ) {
            #[cfg(not(target_arch = "wasm32"))]
            if self.session.preparing {
                let (goal, size) = (self.goal(), [self.cfg.width, self.cfg.height]);
                (self.budget).first_picture(goal, size, &mut self.renderer.cfg);
                (self.renderer).prepare_place(&self.gpu, &mut self.session.ride, size);
            }
            let mut enc = self.gpu.device.create_command_encoder(&Default::default());
            {
                let clear = wgpu::Color {
                    r: 0.002,
                    g: 0.005,
                    b: 0.016,
                    a: 1.0,
                };
                let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[crate::render::attachment(
                        &target,
                        None,
                        wgpu::LoadOp::Clear(clear),
                    )],
                    ..Default::default()
                });
            }
            self.gpu.queue.submit([enc.finish()]);
        } else if !custom {
            let snap = self.session.last_snapshot.clone();
            let view = self.session.view();
            let (clear_spray, mut spray) = self.session.take_pending_spray();
            if !hold_skiers {
                self.locals.spray(&self.session, &mut spray);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let spray = match &mut self.net {
                Some(net) if !hold_skiers => [spray, net.spray(&self.session)].concat(),
                _ => spray,
            };
            if clear_spray || !spray.is_empty() {
                self.renderer
                    .emit_spray(&self.gpu, &*self.session.ride.hill, clear_spray, &spray);
            }
            let marks = self.session.take_pending_marks();
            let override_marks =
                (framing || self.session.screen == Screen::Replay).then_some(marks);
            let (distance, aperture) = self.session.focus();
            self.renderer.set_dof(distance, aperture);
            self.renderer.wear(&self.session.settings.look);
            self.renderer.model = self.session.model(self.renderer.skiers.fitting(0));
            self.renderer.stand(&self.session.race.poles.all);
            let leg = self.session.expedition.as_ref();
            let leg = leg.filter(|e| e.phase == crate::game::expedition::Phase::Riding);
            let (flags, passed) = leg.map_or((&[][..], 0), |e| (&e.flags[..], e.next));
            self.renderer.route_flags(flags, passed);
            let exp_finish = leg.and_then(|e| e.finish_goal());
            let exp_crossed =
                leg.is_some_and(|e| e.outcome == Some(crate::game::expedition::Outcome::Clear));
            self.renderer.set_finishes(
                exp_finish,
                exp_crossed,
                self.session.finishes.crossed_ids(),
            );
            let replay_tiles = self.session.replay_tiles.as_mut();
            let glass = self.renderer.cfg.glass;
            if framing {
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
                .draw(&self.gpu, &mut self.renderer, &target, size, scene);
            #[cfg(target_arch = "wasm32")]
            scene(&mut self.renderer, &target, size);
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
        #[cfg(target_arch = "wasm32")]
        let draw_ms = (now() - draw_t0) * 1000.0;

        // Draw console UI + optional native tuning panel in one unified egui pass.
        #[cfg(not(target_arch = "wasm32"))]
        let mut panel_actions = crate::panel::PanelActions::default();
        #[cfg(not(target_arch = "wasm32"))]
        let mut note_closed = false;
        let device = self.input.last_device();
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        {
            self.ui.replace_hud =
                custom && self.session.screen == Screen::Skiing && self.session.confirm.is_none();
        }
        let ui_cmd = {
            #[cfg(not(target_arch = "wasm32"))]
            let tuning_open = self.tuning_open && !framing;
            #[cfg(not(target_arch = "wasm32"))]
            let tuning = &mut self.tuning;
            #[cfg(not(target_arch = "wasm32"))]
            let renderer = &mut self.renderer;
            #[cfg(not(target_arch = "wasm32"))]
            let logbook = &mut self.logbook;
            let session = &mut self.session;
            #[cfg(not(target_arch = "wasm32"))]
            let ui_theme = self.ui.theme;
            self.ui.draw_windowed(
                &self.gpu,
                &self.window,
                &target,
                session,
                device,
                note_frozen,
                |ctx, session| {
                    #[cfg(not(target_arch = "wasm32"))]
                    if tuning_open
                        && !note_frozen
                        && !matches!(session.screen, Screen::Loading { .. })
                    {
                        let snap = session.last_snapshot.clone();
                        let view = session.last_view;
                        panel_actions = tuning.show(
                            ctx,
                            renderer,
                            &mut session.camera.cfg,
                            &mut session.skier_tune,
                            &mut session.snow_tune,
                            session.lobby.locks_snow_tuning(),
                            &session.ride,
                            dt,
                            &snap,
                            view,
                        );
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if capture.is_none() && note_frozen {
                        note_closed =
                            logbook.show(ctx, &ui_theme, session, device, note_pad_actions, None);
                    }
                    #[cfg(target_arch = "wasm32")]
                    let _ = session;
                    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                    if !tuning_open && !note_frozen {
                        self.rhythm.paint_windowed(
                            ctx,
                            &ui_theme,
                            session,
                            device,
                            music_visible,
                            offline,
                        );
                    }
                    self.cursor.apply_icon(ctx);
                },
            )
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(view) = capture {
            let id = self.ui.register_texture(&self.gpu, &view);
            let theme = self.ui.theme;
            self.ui.draw_windowed(
                &self.gpu,
                &self.window,
                &surface_target,
                &mut self.session,
                device,
                true,
                |ctx, game| {
                    note_closed =
                        self.logbook
                            .show(ctx, &theme, game, device, note_pad_actions, Some(id))
                },
            );
            self.ui.free_texture(id);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if note_closed {
            self.input.disarm_after_modal();
            self.session.ride.clear_pending_buttons();
        }
        self.session.render_cfg = self.renderer.cfg;
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let ui_cmd = if was_picker || self.session.afterglow_open {
            crate::game::UiCommand::None
        } else {
            ui_cmd
        };
        if !note_frozen {
            self.session.apply_command(ui_cmd);
        }
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        if was_picker && !self.session.afterglow_open {
            self.input.disarm_after_modal();
            self.session.ride.clear_pending_buttons();
        }
        // Pointer commands can toggle music or open Photo mode on this frame.
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        self.rhythm
            .sync_soundtrack(&mut self.session, music_visible);
        // Clicks and closing Notes can change screens in this same frame.
        self.sync_cursor();
        // Controller and pointer commands can each start a run this frame.
        #[cfg(not(target_arch = "wasm32"))]
        if preparing_drop && self.session.screen == Screen::Skiing {
            self.pace.begin_run();
        }
        if was_framing && self.session.photo.is_none() {
            self.input.disarm_after_photo(sim_input, look);
        }
        self.photos.update(
            &self.gpu,
            &mut self.renderer,
            &mut self.session,
            self.cfg.format,
            [self.cfg.width, self.cfg.height],
        );
        // Pointer actions arrive after the frame's audio and haptic update.
        // Silence the device here even if loading delays the next redraw.
        if haptics_active && !self.session.wants_active_haptics() {
            self.haptics.set_paused(true);
        }
        if !audio_paused
            && self.session.wants_paused_audio()
            && let Some(engine) = &mut self.audio
        {
            engine.set_paused(true);
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.apply_panel_actions(panel_actions);

        if self.session.settings_dirty && time >= self.settings_retry_at {
            self.session.flush_settings(&*self.storage);
            if self.session.settings_dirty {
                // Avoid disk access and a warning every redraw during an outage.
                self.settings_retry_at = time + 1.0;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let screen_name = match self.session.screen {
                Screen::Loading { .. } => "Loading",
                Screen::Title => "Title",
                Screen::Together => "Ski together",
                Screen::Expedition => "Expedition",
                Screen::Places => "Places",
                Screen::Overview => "Overview",
                Screen::Skiing => "Skiing",
                Screen::MountainMap => "MountainMap",
                Screen::Replay => "Replay",
                Screen::Pause => "Pause",
                Screen::Settings { .. } => "Settings",
                Screen::Controls { .. } => "Controls",
                Screen::Wardrobe { .. } => "Wardrobe",
            };
            let prog = self.session.load_progress();
            crate::web_runtime::notify_progress(prog.fraction, &prog.stage, screen_name);
            let audio_active = self.audio.as_ref().is_some_and(AudioEngine::is_active);
            crate::web_runtime::record_frame(
                screen_name,
                sim_ms,
                draw_ms,
                dt * 1000.0,
                &self.session.last_snapshot,
                audio_active,
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.logbook.before_present();
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.work[0] = now() - time;
            self.logbook.watch_run(&self.session, &self.runs);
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

    #[cfg(not(target_arch = "wasm32"))]
    fn perform_ab_swap(&mut self) {
        // F2 works even with the tuning panel closed. A saved slot can
        // replace the public snow with an offline experiment.
        if self.session.lobby.locks_snow_tuning() {
            return;
        }
        if let Some(spawn) = self.tuning.swap_ab(
            &mut self.session.skier_tune,
            &mut self.session.snow_tune,
            &mut self.session.render_cfg,
            &mut self.session.camera.cfg,
        ) {
            self.session.restart_with_tuning(spawn);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_panel_actions(&mut self, actions: crate::panel::PanelActions) {
        if actions.skier_edited || actions.snow_edited || actions.rebake_snow {
            self.session.end_input_session();
        }
        if actions.skier_edited
            && let Some(sim) = self.session.ride.sim_mut()
        {
            sim.skier.tune = self.session.skier_tune.clone();
        }
        if actions.snow_edited
            && let Some(sim) = self.session.ride.sim_mut()
        {
            sim.snow = self.session.snow_tune.clone();
        }
        if actions.rebake_snow && self.session.ride.hill.world().is_some() {
            self.session.rebake();
            self.tuning.status = "Re-baked snowpack with edited SnowTuning".into();
        }
        if actions.swap_ab {
            self.perform_ab_swap();
        }
        if let Some(idx) = actions.apply_slot
            && !self.session.lobby.locks_snow_tuning()
            && let Some(spawn) = self.tuning.apply_slot(
                idx,
                &mut self.session.skier_tune,
                &mut self.session.snow_tune,
                &mut self.session.render_cfg,
                &mut self.session.camera.cfg,
            )
        {
            self.session.restart_with_tuning(spawn);
        }
        if actions.start_record {
            self.tuning.status = match self.session.start_recording() {
                Ok(()) => "Recording inputs...".into(),
                Err(err) => err.into(),
            };
        }
        if actions.stop_record
            && let Some(rec) = self.session.ride.stop_recording()
        {
            let count = rec.recording.ticks().count();
            self.tuning.status = format!("Recorded {count} ticks");
        }
        if actions.save_record
            && let Some(rec) = self.session.ride.last_recording().cloned()
        {
            self.tuning.save_recording_to_file(&rec);
        }
        if actions.load_and_play
            && let Some(rec) = self.tuning.load_recording_from_file()
            && let Err(err) = self.session.start_playback(rec)
        {
            self.tuning.status = err.into();
        }
        if actions.stop_playback {
            self.session.end_input_session();
            self.tuning.status = "Playback stopped".into();
        }
    }
}

struct App {
    choice: crate::Choice,
    game: Rc<RefCell<Option<Game>>>,
    smoke: Option<f64>,
    /// Of a smoke test, s: every frame of skiing, and when the last one was.
    #[cfg(not(target_arch = "wasm32"))]
    frames: (Vec<f64>, f64),
    started: bool,
    #[cfg(not(target_arch = "wasm32"))]
    net: Option<crate::net::Net>,
    /// Why there is no game to play.
    #[cfg(not(target_arch = "wasm32"))]
    trouble: Option<String>,
}

impl App {
    fn draw_and_check_smoke(&mut self, el: &ActiveEventLoop) {
        let mut guard = self.game.borrow_mut();
        let Some(g) = guard.as_mut() else { return };
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        if g.session.screen == Screen::Title
            && let Some(path) = self.choice.track.take()
        {
            g.rhythm.start(&mut g.session, path);
        }
        g.draw(el);
        let smoke_drop = self.smoke.is_some() && self.choice != Default::default();
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let smoke_drop = smoke_drop && !g.rhythm.starting();
        // A smoke test of a drop has nobody to press the button.
        if smoke_drop && g.session.screen == Screen::Title {
            g.session.begin_drop_in();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.smoke.is_some() {
            let last = std::mem::replace(&mut self.frames.1, now());
            if g.session.screen == Screen::Skiing {
                self.frames.0.push(self.frames.1 - last);
            }
        }
        if self.smoke.is_some_and(|s| now() - g.start >= s) {
            #[cfg(not(target_arch = "wasm32"))]
            report(&self.frames.0);
            g.shutdown();
            el.exit();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn accepts_paste(session: &GameSession) -> bool {
    #[cfg(feature = "rhythm")]
    if session.afterglow_open {
        return true;
    }
    // The address keypad draws its own field. It accepts a paste shortcut
    // without taking navigation keys away from the game.
    session.note_open || (session.screen == Screen::Together && session.lobby.entering)
}

impl ApplicationHandler for App {
    // macOS Quit can end the loop without sending CloseRequested.
    #[cfg(not(target_arch = "wasm32"))]
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(game) = self.game.borrow_mut().as_mut() {
            game.shutdown();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        if let Some(g) = self.game.borrow_mut().as_mut() {
            g.cursor.suspended = true;
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            g.rhythm.suspend();
            g.cursor.release(&*g.window);
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.started {
            if let Some(g) = self.game.borrow_mut().as_mut() {
                g.cursor.suspended = false;
            }
            return;
        }
        self.started = true;
        let attrs = Window::default_attributes().with_title("Firn");
        #[cfg(not(target_arch = "wasm32"))]
        let attrs = attrs.with_inner_size(winit::dpi::LogicalSize::new(1280, 720));
        // The program itself has the picture, if `packaging/windows` built it.
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            let icon = || winit::window::Icon::from_resource(1, None).ok();
            (attrs.with_window_icon(icon())).with_taskbar_icon(icon())
        };
        // By this name a desktop finds `firn.desktop`, and the picture in it.
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::x11::WindowAttributesExtX11;
            attrs.with_name("firn", "firn")
        };
        #[cfg(target_arch = "wasm32")]
        let attrs = {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let canvas = web_sys::window()
                .unwrap()
                .document()
                .unwrap()
                .query_selector("canvas")
                .unwrap()
                .map(|e| e.dyn_into().unwrap());
            attrs
                .with_append(canvas.is_none())
                .with_canvas(canvas)
                .with_prevent_default(false)
        };
        #[cfg(target_arch = "wasm32")]
        let window = el.create_window(attrs).unwrap();
        #[cfg(not(target_arch = "wasm32"))]
        let window = match el.create_window(attrs) {
            Ok(window) => window,
            Err(why) => {
                self.trouble = Some(format!("It could not open a window.\n\n{why}"));
                el.exit();
                return;
            }
        };
        let window = Arc::new(window);
        let slot = self.game.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let smoke = self.smoke.is_some();
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let smoke = smoke && self.choice.track.is_none();
        #[cfg(not(target_arch = "wasm32"))]
        let net = self.net.take();
        let choice = self.choice.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let trouble = &mut self.trouble;
        let init = async move {
            match Game::new(window, choice).await {
                Ok(game) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let game = {
                        let mut game = game;
                        game.net = net;
                        if smoke {
                            game.toggle_panel();
                        } else {
                            // In play an error of the graphics chip is only written down.
                            crate::logbook::attach_wgpu(&game.gpu.device);
                        }
                        game
                    };
                    *slot.borrow_mut() = Some(game);
                }
                Err(err) => {
                    #[cfg(target_arch = "wasm32")]
                    crate::web_runtime::report_error(&err);
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        *trouble = Some(err);
                        el.exit();
                    }
                }
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        pollster::block_on(init);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(init);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn device_event(
        &mut self,
        _: &ActiveEventLoop,
        _: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        if let winit::event::DeviceEvent::MouseMotion { delta } = event
            && let Some(g) = self.game.borrow_mut().as_mut()
            && g.cursor.dragging
            && g.cursor.relative()
        {
            g.mouse_look(delta);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            if let Some(g) = self.game.borrow_mut().as_mut() {
                g.shutdown();
            }
            el.exit();
            return;
        }
        // On Linux a key that is down when the window gets the focus comes as pressed anew.
        if matches!(&event, WindowEvent::KeyboardInput { event, is_synthetic: true, .. } if event.state.is_pressed())
        {
            return;
        }
        let mut guard = self.game.borrow_mut();
        let Some(g) = guard.as_mut() else { return };
        g.cursor.on_window_event(&*g.window, &event);
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        match &event {
            // Keep local paths out of UI state and the feedback recorder.
            WindowEvent::DroppedFile(file) => {
                if g.net.is_none() && !g.tuning_open {
                    g.rhythm.drop_file(&mut g.session, file.clone());
                }
                return;
            }
            WindowEvent::HoveredFile(_) | WindowEvent::HoveredFileCancelled => return,
            WindowEvent::Focused(false) | WindowEvent::Occluded(true) => g.rhythm.suspend(),
            _ => {}
        }

        if matches!(
            &event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } | WindowEvent::Touch(_)
        ) || matches!(&event, WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed())
        {
            g.unlock_audio();
            g.input.note_keyboard_or_mouse();
        }

        #[cfg(not(target_arch = "wasm32"))]
        let paste_target = accepts_paste(&g.session);
        #[cfg(target_arch = "wasm32")]
        let paste_target = false;
        let consumed = g.ui.on_window_event(&g.window, &event, paste_target);
        #[cfg(not(target_arch = "wasm32"))]
        g.logbook.window_event(&event);

        match event {
            WindowEvent::RedrawRequested => {
                drop(guard);
                self.draw_and_check_smoke(el);
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                g.resize();
                #[cfg(not(target_arch = "wasm32"))]
                g.adopt_fullscreen();
            }
            WindowEvent::MouseInput {
                state,
                button: winit::event::MouseButton::Right,
                ..
            } => {
                g.cursor
                    .drag(g.focused && state == ElementState::Pressed && !consumed);
            }
            WindowEvent::CursorMoved { position, .. } => {
                g.cursor.inside = position.x >= 0.
                    && position.y >= 0.
                    && position.x < f64::from(g.cfg.width)
                    && position.y < f64::from(g.cfg.height);
                if let Some(delta) = g.cursor.moved((position.x, position.y)) {
                    g.mouse_look(delta);
                }
            }
            WindowEvent::Focused(focused) => {
                g.focused = focused;
                g.haptics.set_focused(focused);
                if focused {
                    g.window.request_redraw();
                }
                // Also discard buttons pressed while this window was inactive.
                g.input.clear_on_focus_loss();
                if !focused {
                    g.session.ride.clear_pending_buttons();
                    g.session.focus_lost();
                    // A hidden window may not redraw again until focus returns.
                    if let Some(engine) = &mut g.audio {
                        engine.set_paused(true);
                    }
                }
            }
            #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
            WindowEvent::ModifiersChanged(held) if !held.state().shift_key() => {
                g.input.release_lost_shift();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    #[cfg(not(target_arch = "wasm32"))]
                    let block_keys = g.session.note_open || g.ui.wants_keyboard_input();
                    #[cfg(target_arch = "wasm32")]
                    let block_keys = false;
                    if event.state.is_pressed() {
                        if g.focused && !event.repeat && !block_keys && !consumed {
                            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
                            if !g.tuning_open {
                                g.rhythm.key(&mut g.session, key);
                            }
                            g.input.key_event(key, true);
                        }
                    } else {
                        g.input.key_event(key, false);
                    }
                    // Audio volume quick keys work globally except inside text inputs.
                    if event.state.is_pressed()
                        && !event.repeat
                        && matches!(key, KeyCode::Minus | KeyCode::Equal)
                        && !block_keys
                    {
                        let delta = if key == KeyCode::Minus { -0.05 } else { 0.05 };
                        g.session.nudge_master_volume(delta);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if event.state.is_pressed()
                        && !event.repeat
                        && key == KeyCode::F11
                        && !block_keys
                    {
                        g.session.settings.fullscreen ^= true;
                        g.session.settings_dirty = true;
                    }
                }
            }
            _ => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        use winit::event_loop::ControlFlow;
        let unlimited = (self.game.borrow().as_ref())
            .is_some_and(|g| g.unlimited() && !g.session.quit_requested);
        if unlimited {
            el.set_control_flow(ControlFlow::Poll);
            self.draw_and_check_smoke(el);
        } else if el.control_flow() != ControlFlow::Wait {
            el.set_control_flow(ControlFlow::Wait);
            if let Some(g) = self.game.borrow().as_ref() {
                g.window.request_redraw();
            }
        }
    }
}

/// Prints how even the frames of a smoke test were, without its first two seconds.
#[cfg(not(target_arch = "wasm32"))]
fn report(frames: &[f64]) {
    let mut past = 0.0;
    let settled = |dt: &&f64| {
        past += **dt;
        past > 2.0
    };
    let mut ms: Vec<f64> = frames.iter().filter(settled).map(|dt| dt * 1e3).collect();
    if ms.is_empty() {
        return;
    }
    let rate = 1e3 * ms.len() as f64 / ms.iter().sum::<f64>();
    ms.sort_unstable_by(f64::total_cmp);
    let at = |share: f64| ms[(ms.len() as f64 * share) as usize];
    println!(
        "{} frames, {rate:.0} a second, ms: half under {:.1}, 95 of 100 under {:.1}, 99 under {:.1}",
        ms.len(),
        at(0.5),
        at(0.95),
        at(0.99)
    );
}

pub fn run(smoke: Option<f64>, choice: crate::Choice) -> Result<(), String> {
    // Before there is a window, so that what goes wrong can be read.
    #[cfg(not(target_arch = "wasm32"))]
    let net = choice.way.as_ref().map(crate::net::Net::open).transpose()?;
    let el = EventLoop::new().map_err(|e| {
        if cfg!(target_os = "linux") {
            format!("It found no desktop. It needs X11, or Wayland with XWayland.\n\n{e}")
        } else {
            e.to_string()
        }
    })?;
    let app = App {
        #[cfg(not(target_arch = "wasm32"))]
        net,
        choice,
        game: Default::default(),
        smoke,
        #[cfg(not(target_arch = "wasm32"))]
        frames: Default::default(),
        started: false,
        #[cfg(not(target_arch = "wasm32"))]
        trouble: None,
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        el.run_app(&mut app).map_err(|e| e.to_string())?;
        app.trouble.map_or(Ok(()), Err)
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        el.spawn_app(app);
        Ok(())
    }
}

/// Headless scripted scenario runner (`cargo xtask scenario shell`, SPEC Stage 11).
///
/// Drives real input through: title -> overview -> conditions -> drop -> ski ->
/// crash -> restart -> pin -> return -> replay -> map -> pause -> settings -> quit,
/// saving a rendered PNG (3D scene + console UI) at each step to `out_dir`.
#[cfg(not(target_arch = "wasm32"))]
pub async fn run_scenario_shell(args: &[String]) -> Result<(), String> {
    use crate::game::UiCommand;
    use firn_sim::{
        input::Buttons,
        snapshot::{SimEvent, SkierMode},
    };
    use wgpu::*;

    let mut out = std::path::PathBuf::from("evidence/11");
    let mut movie = false;
    let mut overview_only = false;
    let mut map_place = None;
    let mut menus = false;
    let mut hints = false;
    let mut options = false;
    let mut large = false;
    let mut feedback_large = false;
    let mut size = [1280u32, 720u32];
    let mut pixels_per_point = 1.0f32;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--clip" => {
                movie = true;
                i += 1;
            }
            "--settings" => {
                options = true;
                i += 1;
            }
            "--hints" => {
                hints = true;
                i += 1;
            }
            "--menus" => {
                menus = true;
                i += 1;
            }
            "--large" => {
                large = true;
                i += 1;
            }
            "--map" if i + 1 < args.len() => {
                map_place = Some(args[i + 1].as_str());
                i += 2;
            }
            "--overview" => {
                overview_only = true;
                i += 1;
            }
            "--feedback-large" => {
                feedback_large = true;
                i += 1;
            }
            "--out" if i + 1 < args.len() => {
                out = std::path::PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--size" if i + 1 < args.len() => {
                let (w, h) = args[i + 1].split_once('x').ok_or("expected WxH")?;
                size = [
                    w.parse::<u32>().map_err(|_| "bad width")?,
                    h.parse::<u32>().map_err(|_| "bad height")?,
                ];
                i += 2;
            }
            "--scale" if i + 1 < args.len() => {
                pixels_per_point = args[i + 1]
                    .parse::<f32>()
                    .map_err(|_| "bad scale")?
                    .clamp(0.5, 4.0);
                i += 2;
            }
            other => return Err(format!("unknown scenario option: {other}")),
        }
    }

    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let [width, height] = size;
    let gpu = Gpu::new(&Instance::default(), None).await;
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(&gpu, format);
    let mut ui = UiOverlay::new_headless(&gpu, format);

    let extent = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("scenario_shell"),
        size: extent,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());

    // Match the starter kit and earned gear rules of a first launch.
    let mut settings = UserSettings::from_ron_recover(crate::settings::DEFAULT_SETTINGS_RON);
    if let Some(id) = map_place {
        if id != crate::settings::TEST_HILL {
            crate::find_mountain(id)?;
        }
        settings.choose_place(id);
    }
    let mut session =
        GameSession::new_sync(settings, map_place != Some(crate::settings::TEST_HILL))?;
    if large {
        session.settings.ui_size = crate::settings::UiSize::Large;
    }
    let dt = 1.0 / 60.0;

    let capture = |name: &str,
                   session: &mut GameSession,
                   renderer: &mut Renderer,
                   ui: &mut UiOverlay,
                   device: InputDevice|
     -> Result<(), String> {
        renderer.cfg = session.render_cfg;
        if session.take_camera_cut() {
            renderer.camera_cut();
        }
        let (clear_spray, spray) = session.take_pending_spray();
        if clear_spray || !spray.is_empty() {
            renderer.emit_spray(&gpu, &*session.ride.hill, clear_spray, &spray);
        }
        let snap = session.last_snapshot.clone();
        let view = session.view();
        renderer.wear(&session.settings.look);
        renderer.model = session.model(renderer.skiers.fitting(0));
        if matches!(
            session.screen,
            Screen::Loading { .. } | Screen::Places | Screen::MountainMap
        ) {
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            {
                let clear = Color {
                    r: 0.002,
                    g: 0.005,
                    b: 0.016,
                    a: 1.0,
                };
                let _ = enc.begin_render_pass(&RenderPassDescriptor {
                    color_attachments: &[crate::render::attachment(
                        &target,
                        None,
                        LoadOp::Clear(clear),
                    )],
                    ..Default::default()
                });
            }
            gpu.queue.submit([enc.finish()]);
        } else {
            renderer.draw(&gpu, &target, size, &mut session.ride, &snap, view);
            if let Some(room) = &mut session.wardrobe {
                room.worn = renderer.skiers.worn();
            }
        }
        ui.draw_headless(&gpu, &target, size, pixels_per_point, session, device);
        gpu.device.poll(PollType::wait_indefinitely()).unwrap();
        let pixels = crate::capture::read_pixels(&gpu, &texture, extent);
        let path = out.join(format!("{name}.png"));
        crate::capture::save(&path, extent, &pixels)?;
        println!("captured {}", path.display());
        Ok(())
    };

    // The scenario skips draws between captures. Drain at display cadence
    // so old spray isn't born all at once on the next screenshot.
    let emit = |renderer: &mut Renderer, session: &mut GameSession| {
        let (clear_spray, spray) = session.take_pending_spray();
        if clear_spray || !spray.is_empty() {
            renderer.emit_spray(&gpu, &*session.ride.hill, clear_spray, &spray);
        }
        let (hill, _, spray) = session.ride.snow();
        renderer
            .particles
            .emit(&gpu.queue, &**hill, spray, session.last_snapshot.time);
    };

    if map_place.is_some() {
        return crate::capture::menus::map(&mut session, |name, game, device| {
            capture(name, game, &mut renderer, &mut ui, device)
        });
    }
    if options || hints {
        let mut draw = |name: Option<&str>, game: &mut GameSession, device| {
            if let Some(name) = name {
                capture(name, game, &mut renderer, &mut ui, device)
            } else {
                emit(&mut renderer, game);
                Ok(())
            }
        };
        return if options {
            crate::capture::options::run(&mut session, &mut draw)
        } else {
            crate::capture::hints::run(&mut session, &mut draw)
        };
    }
    if menus {
        return crate::capture::menus::run(&mut session, |name, game, device| {
            capture(name, game, &mut renderer, &mut ui, device)
        });
    }
    if overview_only {
        use crate::{game::OverviewTab, settings::TimeOfDay};
        use firn_sim::ski::SkiPreset;
        session.set_controller(
            Some("DualSense Wireless Controller"),
            PadStyle::from_controller_name("DualSense Wireless Controller"),
        );
        session.apply_command(UiCommand::GoOverview);
        for (label, drop, tab, time, device, frames) in [
            (
                "comb",
                2,
                OverviewTab::GearAndLight,
                TimeOfDay::Alpenglow,
                InputDevice::KeyboardMouse,
                90,
            ),
            (
                "moving",
                4,
                OverviewTab::DropPoint,
                TimeOfDay::LowSun,
                InputDevice::KeyboardMouse,
                6,
            ),
            (
                "flute",
                4,
                OverviewTab::DropPoint,
                TimeOfDay::LowSun,
                InputDevice::KeyboardMouse,
                90,
            ),
            (
                "weather",
                4,
                OverviewTab::Conditions,
                TimeOfDay::Midday,
                InputDevice::Gamepad,
                60,
            ),
            (
                "freight-yard",
                7,
                OverviewTab::DropPoint,
                TimeOfDay::Midday,
                InputDevice::KeyboardMouse,
                90,
            ),
            (
                "top-to-town",
                11,
                OverviewTab::DropPoint,
                TimeOfDay::Midday,
                InputDevice::Gamepad,
                90,
            ),
            (
                "late",
                2,
                OverviewTab::GearAndLight,
                *TimeOfDay::ALL.last().unwrap(),
                InputDevice::Gamepad,
                90,
            ),
        ] {
            session.apply_command(UiCommand::SelectDrop(drop));
            session.apply_command(UiCommand::SelectOverviewTab(tab));
            session.apply_command(UiCommand::SelectTimeOfDay(time));
            // Show focus on skis here and on light in the evening shot.
            if tab == OverviewTab::GearAndLight && device == InputDevice::KeyboardMouse {
                session.apply_command(UiCommand::SelectSki(SkiPreset::Powder));
            }
            for i in 0..frames {
                session.step_frame(
                    dt,
                    InputFrame::default(),
                    DVec2::ZERO,
                    MenuActions::default(),
                );
                if i + 2 >= frames {
                    capture(label, &mut session, &mut renderer, &mut ui, device)?;
                }
            }
            assert_eq!(session.screen, Screen::Overview);
        }
        return Ok(());
    }

    // 1. Title screen over live attract skiing (exercise PlayStation controller display).
    session.set_controller(
        Some("DualSense Wireless Controller"),
        PadStyle::from_controller_name("DualSense Wireless Controller"),
    );
    for _ in 0..75 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    assert_eq!(session.screen, Screen::Title);
    capture(
        "01-title",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // 2. Start from the player-facing park shortcut and check that both
    // the list and the general run picker stay on the same mountain.
    session.apply_command(UiCommand::GoParks);
    crate::capture::menus::wait_for_place(&mut session)?;
    assert_eq!(session.screen, Screen::Overview);
    assert!(session.parks_only && session.lists_drop(session.settings.drop_index));
    assert_eq!(session.ride.place(), firn_world::HOME);
    for _ in 0..24 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    capture(
        "02-parks",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Title);
    session.apply_command(UiCommand::GoOverview);
    crate::capture::menus::wait_for_place(&mut session)?;
    assert!(!session.parks_only);
    assert_eq!(session.screen, Screen::Overview);
    for _ in 0..24 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    capture(
        "02-overview",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // 3. Conditions tab (switch to Custom weather with sliders visible).
    session.step_frame(
        dt,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            tab_next: true,
            ..Default::default()
        },
    );
    session.apply_command(UiCommand::SelectWeather(firn_sim::weather::PRESETS));
    for _ in 0..12 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    capture(
        "03-conditions",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::KeyboardMouse,
    )?;

    // Switch back to Bluebird powder on White Pines and drop in.
    session.apply_command(UiCommand::SelectWeather(0));
    session.apply_command(UiCommand::SelectDrop(3));
    session.drop_in_sync()?;
    assert_eq!(session.screen, Screen::Skiing);
    for _ in 0..10 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    capture(
        "04-drop",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // 5. Ski: link smooth carving turns downhill on real Sim so tracks, spray and trail build up.
    let mut log =
        crate::capture::feedback::Scenario::new(&out, &session, size, &gpu, &mut renderer);
    for f in 0..95 {
        let start = std::time::Instant::now();
        let phase = f as f64 / 35.0;
        let steer = (phase * 1.15).sin() * 0.28;
        let inp = InputFrame::from_axes(steer, 0.05, 0.2, 0.0, Buttons::default());
        session.step_frame(dt, inp, DVec2::ZERO, MenuActions::default());
        emit(&mut renderer, &mut session);
        log.frame(start, &gpu, &target, size, &mut session, &mut renderer);
        if session.last_snapshot.mode == SkierMode::Crashed {
            // Keep 05-ski showing clean upright skiing if the steep roll catches an edge.
            session.apply_command(UiCommand::RestartRun);
        }
    }
    capture(
        "05-ski",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    if feedback_large {
        session.settings.ui_size = crate::settings::UiSize::Large;
    }
    log.feedback(
        &out,
        &gpu,
        &target,
        &texture,
        size,
        pixels_per_point,
        &mut session,
        &mut renderer,
        &mut ui,
    )?;
    if feedback_large {
        return Ok(());
    }
    // The frame counter as on a MacBook that has to shrink the picture.
    session.settings.show_fps = true;
    session.fps = 118.0;
    session.pacing = Some(crate::pace::Report {
        goal: Goal {
            refresh: 1.0 / 120.0,
            sync: true,
            limit: FrameRate::Display,
        },
        frame: 1.0 / 120.0,
        work: [0.004, 0.0075],
        waited: 0.001,
        room: 1.0 / 120.0,
        size: 0.82,
        held_by: Some("graphics chip"),
    });
    capture(
        "05a-frame-rate",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    session.settings.show_fps = false;

    // 6. Crash: take the skier's balance and steadying hand away and pull hard on the stick.
    if let Some(sim) = session.ride.sim_mut() {
        sim.skier.tune.balance = [0.0; 2];
        sim.skier.tune.steady.side[1] = 0.0;
        sim.skier.tune.steady.fore[1] = 0.0;
        sim.skier.tune.steady.body = 0.0;
        sim.skier.tune.steady.skis[2] = 0.0;
        sim.skier.tune.steady.step[2] = 0.0;
        sim.skier.tune.steady.hold[1] = 0.0;
        sim.skier.tune.steady.brake = [0.0; 3];
        sim.skier.tune.steady.catch = [0.0; 4];
    }
    let mut crashed = session.last_snapshot.mode == SkierMode::Crashed;
    for f in 0..360 {
        if session.last_snapshot.mode == SkierMode::Crashed {
            crashed = true;
            break;
        }
        let inp = InputFrame::from_axes(
            if f % 40 < 20 { 1.0 } else { -1.0 },
            1.0,
            1.0,
            0.0,
            Buttons::default(),
        );
        session.step_frame(dt, inp, DVec2::ZERO, MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    if !crashed {
        return Err("scripted crash step did not trigger a crash".into());
    }
    // Let the ragdoll tumble and settle, until the banner is up.
    for _ in 0..100 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    let crash_clip = session
        .replay_buffer
        .freeze_through(session.ride.snapshot());
    if !crash_clip
        .snapshots
        .iter()
        .any(|s| s.snapshot.mode != SkierMode::Crashed)
        || !crash_clip
            .snapshots
            .iter()
            .any(|s| s.snapshot.mode == SkierMode::Crashed)
        || !crash_clip
            .events
            .iter()
            .any(|e| matches!(e.event, SimEvent::Crash { .. }))
    {
        return Err("crash replay lost the approach, fall or impact event".into());
    }
    let balance = session.skier_tune.balance;
    let steady = session.skier_tune.steady;
    if let Some(sim) = session.ride.sim_mut() {
        sim.skier.tune.balance = balance;
        sim.skier.tune.steady = steady;
    }
    capture(
        "06-crash",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    crate::capture::menus::replay_lead_in(&mut session, |e| matches!(e, SimEvent::Crash { .. }))?;
    capture(
        "10e-fall",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    session.apply_command(UiCommand::ExitReplay);

    // 7. Restart via InputFrame hold (must trigger SimEvent::Restart).
    let hold_restart = InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::RESTART);
    let mut restarted = false;
    for _ in 0..36 {
        session.step_frame(dt, hold_restart, DVec2::ZERO, MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
        if session
            .last_snapshot
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::Restart))
        {
            restarted = true;
            break;
        }
    }
    if !restarted {
        return Err("holding RESTART did not restart from crash".into());
    }
    assert_ne!(session.last_snapshot.mode, SkierMode::Crashed);
    for _ in 0..12 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    capture(
        "07-restart",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // 8. Pin: press SET_PIN through InputFrame, ski briefly, and capture beacon + toast.
    session.step_frame(
        dt,
        InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::SET_PIN),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let pin = session
        .ride
        .pin()
        .ok_or("pressing SET_PIN did not set pin")?;
    for _ in 0..24 {
        let inp = InputFrame::from_axes(0.2, 0.05, 0.15, 0.0, Buttons::default());
        session.step_frame(dt, inp, DVec2::new(0.0, 0.0), MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    capture(
        "08-pin",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::KeyboardMouse,
    )?;

    // 9. Return to pin: ski further downhill, hold RESTART to fill ring, then complete return.
    for _ in 0..60 {
        let inp = InputFrame::from_axes(-0.25, 0.1, 0.2, 0.0, Buttons::default());
        session.step_frame(dt, inp, DVec2::ZERO, MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    // Hold halfway to verify ring fills cleanly, then complete return.
    for _ in 0..14 {
        session.step_frame(dt, hold_restart, DVec2::ZERO, MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    assert!(session.restart_hold_progress > 0.4);
    capture(
        "09a-hold-ring",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    let mut returned = false;
    for _ in 0..30 {
        session.step_frame(dt, hold_restart, DVec2::ZERO, MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
        if session
            .last_snapshot
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::Restart))
        {
            returned = true;
            break;
        }
    }
    if !returned {
        return Err("holding RESTART did not return to pin".into());
    }
    let dist_to_pin =
        (session.last_snapshot.com.x - pin.x).hypot(session.last_snapshot.com.z - pin.z);
    if dist_to_pin > 2.5 {
        return Err(format!("return landed {dist_to_pin:.2} m away from pin"));
    }
    for _ in 0..8 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    capture(
        "09-return",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // 10. Replay: build a carving segment after returning to the pin so replay
    // captures multi-second motion and fresh recorded spray.
    for f in 0..95 {
        let phase = f as f64 / 28.0;
        let steer = (phase * 1.25).sin() * 0.42;
        let inp = InputFrame::from_axes(steer, 0.08, 0.28, 0.0, Buttons::default());
        session.step_frame(dt, inp, DVec2::ZERO, MenuActions::default());
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    session.apply_command(UiCommand::EnterReplay);
    assert_eq!(session.screen, Screen::Replay);
    for _ in 0..55 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    capture(
        "10-replay",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    if movie {
        crate::clips::smoke::save(&gpu, &mut renderer, &mut session, format, &out)?;
    }
    session.apply_command(UiCommand::ExitReplay);
    assert_eq!(session.screen, Screen::Skiing);

    // 11. Mountain map, opened from the pause menu.
    let pause = MenuActions {
        pause: true,
        ..Default::default()
    };
    session.step_frame(dt, InputFrame::default(), DVec2::ZERO, pause);
    assert_eq!(session.screen, Screen::Pause);
    session.apply_command(UiCommand::EnterMountainMap);
    assert_eq!(session.screen, Screen::MountainMap);
    for _ in 0..10 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }
    capture(
        "11-map",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // 12. Pause & Settings + Quit (show disconnected "No controller" status on Pause).
    session.set_controller(None, PadStyle::Xbox);
    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Pause);
    session.apply_command(UiCommand::Resume);
    for _ in 0..4 {
        session.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        renderer.animate(&session.last_snapshot, &*session.ride.hill);
        emit(&mut renderer, &mut session);
    }
    session.step_frame(
        dt,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            pause: true,
            ..Default::default()
        },
    );
    assert_eq!(session.screen, Screen::Pause);
    session.transition_t = 1.0;
    capture(
        "12-pause",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;

    // The pin shortcut must leave the skier, the menu and the focus in place.
    let pin = session.ride.pin().expect("the restart pin is still set");
    let tick = session.ride.snapshot().tick;
    let banner = session.status_banner.take();
    for (name, device, expected) in [
        ("12c-pin-removed", InputDevice::Gamepad, None),
        ("12d-pin-restored", InputDevice::KeyboardMouse, Some(pin)),
    ] {
        let actions = MenuActions {
            action_y: true,
            ..Default::default()
        };
        session.step_frame(dt, InputFrame::default(), DVec2::ZERO, actions);
        assert_eq!((session.screen, session.pause_focus), (Screen::Pause, 0));
        assert_eq!(session.ride.snapshot().tick, tick);
        assert_eq!(session.ride.pin(), expected);
        capture(name, &mut session, &mut renderer, &mut ui, device)?;
    }
    session.status_banner = banner;

    session.apply_command(UiCommand::OpenSettings);
    session.transition_t = 1.0;
    for tab in crate::options::OptionsTab::ALL {
        session.apply_command(UiCommand::SelectOptionsTab(tab));
        capture(
            &format!("13-settings-{}", tab.label().to_lowercase()),
            &mut session,
            &mut renderer,
            &mut ui,
            InputDevice::KeyboardMouse,
        )?;
    }
    session.apply_command(UiCommand::Back);
    session.apply_command(UiCommand::OpenControls);
    session.transition_t = 1.0;
    capture(
        "13a-controls",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    session.apply_command(UiCommand::Back);
    {
        use crate::character::look::Part;
        use crate::game::wardrobe::{Dress, Row, Tab};
        session.apply_command(UiCommand::OpenWardrobe);
        let dress = |d| UiCommand::Dress(d);
        for (preset, tab, device) in [
            (
                crate::character::look::presets()
                    .iter()
                    .position(|p| p.name == "First Chair")
                    .ok_or("Missing First Chair")?,
                Tab::Looks,
                InputDevice::KeyboardMouse,
            ),
            (8, Tab::Body, InputDevice::Gamepad),
            (3, Tab::Part(Part::Headwear), InputDevice::Gamepad),
            (7, Tab::Part(Part::Jacket), InputDevice::KeyboardMouse),
            (9, Tab::Part(Part::Skis), InputDevice::KeyboardMouse),
        ] {
            session.apply_command(dress(Dress::Tab(Tab::Looks)));
            session.apply_command(dress(Dress::Set(Row::Preset(preset), 0)));
            session.apply_command(dress(Dress::Tab(tab)));
            for _ in 0..90 {
                let none = MenuActions::default();
                session.step_frame(dt, InputFrame::default(), DVec2::ZERO, none);
            }
            let name = format!("13b-skier-{}", tab.label().to_lowercase());
            // The first picture finds out where the free part of the window is.
            for _ in 0..2 {
                capture(&name, &mut session, &mut renderer, &mut ui, device)?;
                let none = MenuActions::default();
                session.step_frame(0., InputFrame::default(), DVec2::ZERO, none);
            }
            if tab == Tab::Looks {
                session.apply_command(dress(Dress::Tab(Tab::Share)));
                capture("13j-share", &mut session, &mut renderer, &mut ui, device)?;
                session.apply_command(UiCommand::Back);
                assert_eq!(session.wardrobe.as_ref().unwrap().tab, Tab::Looks);
            }
        }
        let current = session.settings.look;
        session.apply_command(dress(Dress::Random));
        let roll = session.settings.look;
        session.apply_command(dress(Dress::Random));
        session.apply_command(dress(Dress::Previous));
        assert_eq!(session.settings.look, roll);
        session.apply_command(dress(Dress::Previous));
        assert_eq!(session.settings.look, current);
        session.apply_command(dress(Dress::Tab(Tab::Looks)));
        for _ in 0..60 {
            session.step_frame(
                dt,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
        }
        for _ in 0..2 {
            capture(
                "13c-history",
                &mut session,
                &mut renderer,
                &mut ui,
                InputDevice::Gamepad,
            )?;
        }
        session.apply_command(UiCommand::Back);
        assert_eq!(session.screen, Screen::Pause);
    }
    verify_mountain_recording(&mut session)?;
    // Navigate to Quit using the same edge actions as the keyboard and pad.
    for actions in [
        MenuActions {
            pause: true,
            ..Default::default()
        },
        MenuActions {
            up: true,
            ..Default::default()
        },
        MenuActions {
            confirm: true,
            ..Default::default()
        },
        // The dialog opens on Cancel.
        MenuActions {
            right: true,
            ..Default::default()
        },
    ] {
        session.step_frame(dt, InputFrame::default(), DVec2::ZERO, actions);
    }
    capture(
        "14-quit",
        &mut session,
        &mut renderer,
        &mut ui,
        InputDevice::Gamepad,
    )?;
    session.step_frame(
        dt,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    if !session.quit_requested {
        return Err("quit command did not set quit_requested".into());
    }
    println!("scenario shell completed cleanly");
    Ok(())
}

/// Exercise the same native recorder and playback entry points as the panel.
/// Compare the full serialized tick, including signs of zero and discrete events.
#[cfg(not(target_arch = "wasm32"))]
fn verify_mountain_recording(session: &mut GameSession) -> Result<(), String> {
    use firn_sim::{input::Buttons, sim::TICK, snapshot::SimEvent};
    session.start_recording()?;
    let mut ticks = Vec::new();
    let mut restarts = 0;
    for i in 0..1000 {
        let buttons = match i {
            10 => Buttons::POLE_PUSH,
            125 => Buttons::SET_PIN,
            250..850 => Buttons::RESTART,
            _ => Buttons::default(),
        };
        let steer = if i < 500 { 0.23 } else { -0.14 };
        let input = InputFrame::from_axes(steer, 0.1, 0.2, 0.0, buttons);
        session.step_frame(TICK, input, DVec2::ZERO, MenuActions::default());
        let tick = session.ride.snapshot();
        restarts += usize::from(tick.events.contains(&SimEvent::Restart));
        ticks.push(tick.clone());
    }
    if restarts != 1 {
        return Err(format!("expected one recorded restart, got {restarts}"));
    }
    let tape = session
        .ride
        .stop_recording()
        .ok_or("recording stopped early")?;
    let text = ron::to_string(&tape).map_err(|e| e.to_string())?;
    session.start_playback(ron::from_str(&text).map_err(|e| e.to_string())?)?;
    for expected in &ticks {
        if expected.tick % 100 == 0 {
            session.sync_settings_to_subsystems();
        }
        session.step_frame(
            TICK,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        let actual = session.ride.snapshot();
        if ron::to_string(actual).map_err(|e| e.to_string())?
            != ron::to_string(expected).map_err(|e| e.to_string())?
        {
            return Err(format!(
                "mountain recording diverged at tick {}",
                expected.tick
            ));
        }
    }
    if session.ride.is_playing_back() {
        return Err("playback outlasted recorded ticks".into());
    }
    println!(
        "matched {} complete mountain snapshots after input RON round trip",
        ticks.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[derive(Default)]
    struct CursorProbe {
        supports: Option<CursorGrabMode>,
        grabs: RefCell<Vec<CursorGrabMode>>,
        visible: RefCell<Vec<bool>>,
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl CursorWindow for CursorProbe {
        fn grab(&self, mode: CursorGrabMode) -> bool {
            self.grabs.borrow_mut().push(mode);
            mode == CursorGrabMode::None || Some(mode) == self.supports
        }
        fn visible(&self, visible: bool) {
            self.visible.borrow_mut().push(visible);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn skiing_hides_the_system_pointer_until_pause() {
        use crate::{
            game::UiCommand,
            ui::{screens::draw_screen, theme::UiTheme},
        };
        use CursorGrabMode::{Locked, None as Free};
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let ctx = egui::Context::default();
        let theme = UiTheme::load_embedded();
        let window = CursorProbe {
            supports: Some(Locked),
            ..Default::default()
        };
        let mut pointer = SkiCursor {
            inside: true,
            ..Default::default()
        };
        let mut cursor = |game: &mut GameSession, device| {
            pointer.sync(&window, pointer.wanted(game, true, false));
            let mut frame = ctx.run_pass(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    events: vec![egui::Event::PointerMoved(egui::pos2(640., 360.))],
                    ..Default::default()
                },
                |ctx| {
                    draw_screen(ctx, &theme, game, device, 1.);
                    pointer.apply_icon(ctx);
                },
            );
            frame.textures_delta.clear();
            frame.platform_output.cursor_icon
        };
        game.apply_command(UiCommand::DropTestHill);
        assert_eq!(game.screen, Screen::Skiing);
        for device in [InputDevice::Gamepad, InputDevice::KeyboardMouse] {
            assert_eq!(cursor(&mut game, device), egui::CursorIcon::None);
        }
        game.apply_command(UiCommand::Pause);
        assert_ne!(
            cursor(&mut game, InputDevice::KeyboardMouse),
            egui::CursorIcon::None
        );
        assert_eq!(*window.grabs.borrow(), [Locked, Free]);
        assert_eq!(*window.visible.borrow(), [false, true]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cursor_follows_active_skiing_and_clickable_overlays() {
        use crate::game::{Confirm, UiCommand, hints::Cue, photo};
        use firn_sim::snapshot::SkierMode;
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let cursor = SkiCursor::default();
        let skiing = |game: &GameSession| cursor.wanted(game, true, false);
        assert!(!skiing(&game));
        game.apply_command(UiCommand::DropTestHill);
        assert!(skiing(&game));
        assert!(!cursor.wanted(&game, false, false));
        assert!(!cursor.wanted(&game, true, true));
        game.status_banner = Some(("Helmet".into(), 1.));
        game.last_snapshot.mode = SkierMode::Airborne;
        game.hints.cue = Some(Cue::Air);
        assert!(skiing(&game));
        game.last_snapshot.mode = SkierMode::Crashed;
        assert!(!skiing(&game));
        game.last_snapshot.mode = SkierMode::Skiing;
        game.settings.button_hints = true;
        game.hints.cue = Some(Cue::Lift(0));
        assert!(!skiing(&game));
        game.settings.button_hints = false;
        assert!(skiing(&game));
        game.note_open = true;
        assert!(!skiing(&game));
        game.note_open = false;
        game.confirm = Some(Confirm::Leave);
        assert!(!skiing(&game));
        game.confirm = None;
        game.apply_command(UiCommand::EnterMountainMap);
        assert!(!skiing(&game));
        game.apply_command(UiCommand::Back);
        assert!(skiing(&game));
        game.controller_lost();
        assert!(!skiing(&game));
        game.apply_command(UiCommand::Photo(photo::Command::Open));
        assert!(game.photo.is_some() && !skiing(&game));
        game.apply_command(UiCommand::Back);
        game.apply_command(UiCommand::Resume);
        assert!(skiing(&game));
        game.camera.mode = crate::camera::Mode::Scout;
        assert!(!skiing(&game));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn window_interruptions_release_the_mouse_without_a_redraw() {
        use CursorGrabMode::{Locked, None as Free};
        use winit::dpi::PhysicalSize;
        for event in [
            WindowEvent::Focused(false),
            WindowEvent::Occluded(true),
            WindowEvent::Resized(PhysicalSize::new(0, 720)),
            WindowEvent::Resized(PhysicalSize::new(1280, 0)),
        ] {
            let window = CursorProbe {
                supports: Some(Locked),
                ..Default::default()
            };
            let mut cursor = SkiCursor {
                inside: true,
                ..Default::default()
            };
            cursor.sync(&window, true);
            cursor.drag(true);
            cursor.on_window_event(&window, &WindowEvent::Resized(PhysicalSize::new(960, 540)));
            assert!(cursor.relative() && cursor.dragging);
            cursor.on_window_event(&window, &event);
            assert!(!cursor.hidden && !cursor.dragging);
            assert_eq!(*window.grabs.borrow(), [Locked, Free]);
            assert_eq!(*window.visible.borrow(), [false, true]);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn mouse_look_uses_one_source_and_releases_without_a_stale_drag() {
        use CursorGrabMode::{Confined, Locked, None as Free};
        for supports in [Some(Locked), Some(Confined), None] {
            let window = CursorProbe {
                supports,
                ..Default::default()
            };
            let mut cursor = SkiCursor::default();
            cursor.sync(&window, true);
            assert!(window.grabs.borrow().is_empty(), "outside the game");
            cursor.inside = true;
            cursor.sync(&window, true);
            cursor.sync(&window, true);
            assert_eq!(cursor.moved((1., 2.)), None);
            cursor.drag(true);
            assert_eq!(cursor.moved((1., 2.)), None);
            let raw = supports == Some(Locked) || cfg!(windows) && supports == Some(Confined);
            assert_eq!(cursor.relative(), raw);
            assert_eq!(cursor.moved((4., 1.)), (!raw).then_some((3., -1.)));
            cursor.sync(&window, false);
            cursor.sync(&window, false);
            assert!(!cursor.dragging && !cursor.relative());
            assert_eq!(
                *window.grabs.borrow(),
                match supports {
                    Some(Locked) => vec![Locked, Free],
                    Some(Confined) => vec![Locked, Confined, Free],
                    _ => vec![Locked, Confined],
                }
            );
            cursor.drag(true);
            assert_eq!(cursor.moved((450., 200.)), None);
            assert_eq!(cursor.moved((455., 201.)), Some((5., 1.)));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn address_keypad_accepts_native_paste_only_while_open() {
        use crate::game::{UiCommand, lobby::Action};
        let mut session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        assert!(!accepts_paste(&session));
        session.apply_command(UiCommand::OpenTogether);
        assert!(!accepts_paste(&session));
        session.apply_command(UiCommand::Together(Action::Address));
        assert!(accepts_paste(&session));
        session.apply_command(UiCommand::Back);
        assert!(!accepts_paste(&session));
        session.note_open = true;
        assert!(accepts_paste(&session));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn focus_loss_discards_a_press_queued_for_the_next_tick() {
        use crate::game::UiCommand;
        let mut session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        session.apply_command(UiCommand::DropTestHill);
        session.step_frame(
            0.0005,
            InputFrame {
                buttons: firn_sim::input::Buttons::SET_PIN,
                ..Default::default()
            },
            DVec2::ZERO,
            MenuActions::default(),
        );
        assert!(session.ride.pin().is_none());
        session.ride.clear_pending_buttons();
        session.step_frame(
            0.0005,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        assert!(session.ride.pin().is_none());
    }
}
