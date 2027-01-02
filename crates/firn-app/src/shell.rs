//! The window: what it owns, how it starts and which events it passes on. One frame of it
//! is in `frame`.

mod cursor;
mod frame;
#[cfg(not(target_arch = "wasm32"))]
mod saves;

#[cfg(not(target_arch = "wasm32"))]
use crate::pace::{FrameRate, Goal};
use crate::{
    audio::{AudioConfig, AudioEngine},
    controls::Controls,
    game::{GameSession, Screen},
    haptics::{HapticsConfig, HapticsController, HapticsSink},
    pace::Pacing,
    render::{Gpu, Renderer},
    settings::{Reload, UserSettings},
    ui::UiOverlay,
};
use cursor::SkiCursor;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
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

// Keep playback on the wall clock while another window is in front.
// Export work and online updates still need their normal cadence.
#[cfg(not(target_arch = "wasm32"))]
fn window_limit(session: &GameSession, focused: bool, alone: bool) -> FrameRate {
    let limit = session.settings.window.frame_rate;
    if !focused && alone && session.screen == Screen::Replay && !session.replay.playback.exporting()
    {
        match limit {
            FrameRate::Fps(n) if n < 30 => limit,
            _ => FrameRate::Fps(30),
        }
    } else {
        limit
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn only_unfocused_solo_replay_slows_down_and_never_during_export() {
    use crate::game::playback::ClipState;
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.settings.window.frame_rate = FrameRate::Display;
    let period = |g: &GameSession, focused, alone| {
        Goal {
            refresh: 1. / 240.,
            sync: true,
            limit: window_limit(g, focused, alone),
        }
        .period()
    };
    g.screen = Screen::Skiing;
    assert_eq!(period(&g, false, true), 1. / 240.);
    g.screen = Screen::Replay;
    assert_eq!(period(&g, false, true), 1. / 30.);
    assert_eq!(period(&g, true, true), 1. / 240.);
    assert_eq!(period(&g, false, false), 1. / 240.);
    g.replay.playback.clip = ClipState::Saving(0.5);
    assert_eq!(period(&g, false, true), 1. / 240.);
    g.replay.playback.clip = ClipState::Idle;
    g.settings.window.frame_rate = FrameRate::Fps(24);
    assert_eq!(period(&g, false, true), 1. / 24.);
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
    #[cfg(target_arch = "wasm32")]
    storage: Box<dyn crate::settings::Storage>,
    #[cfg(not(target_arch = "wasm32"))]
    storage: Box<crate::settings::FileStorage>,
    #[cfg(not(target_arch = "wasm32"))]
    runs: crate::runlog::RunLog,
    #[cfg(not(target_arch = "wasm32"))]
    logbook: crate::logbook::Logbook,
    #[cfg(not(target_arch = "wasm32"))]
    reporter: crate::reports::Reporter,
    #[cfg(not(target_arch = "wasm32"))]
    net: Option<crate::net::Net>,
    locals: crate::net::local::Locals,
    audio: Option<AudioEngine>,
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
    reload: [Reload; 6],
    check: f64,
    #[cfg(target_arch = "wasm32")]
    settings_retry_at: f64,
    #[cfg(not(target_arch = "wasm32"))]
    saves: saves::Saves,
    pacing: Pacing,
    /// Best low-latency non-vsync present mode supported by this surface.
    #[cfg(not(target_arch = "wasm32"))]
    no_vsync_mode: wgpu::PresentMode,
    /// Fullscreen state last requested or observed.
    #[cfg(not(target_arch = "wasm32"))]
    fullscreen: bool,
}

/// Seconds between two refreshes of the screen the window is on.
#[cfg(not(target_arch = "wasm32"))]
fn refresh(window: &Window) -> Option<f64> {
    let monitor = window.current_monitor()?;
    let hz = monitor.refresh_rate_millihertz().filter(|hz| *hz > 0)?;
    Some(1e3 / f64::from(hz))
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
        let storage = crate::settings::default_storage();
        let mut user_settings = UserSettings::load_with_tier(&*storage, gpu.initial_tier());
        choice.apply(&mut user_settings);
        #[cfg(not(target_arch = "wasm32"))]
        if user_settings.window.vsync == Some(false) {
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
        haptics.set_strength(session.settings.haptics.rumble);
        haptics.set_paused(true);

        #[cfg(not(target_arch = "wasm32"))]
        let pacing = Pacing::new(refresh(&window).unwrap_or(1.0 / 120.0));
        #[cfg(target_arch = "wasm32")]
        let pacing = Pacing::default();
        #[cfg(not(target_arch = "wasm32"))]
        let logbook = crate::logbook::Logbook::open_windowed(
            &storage,
            &window,
            &gpu.adapter,
            &cfg,
            &session,
            pacing.refresh,
        );
        #[cfg(not(target_arch = "wasm32"))]
        let reporter = crate::reports::Reporter::start(
            storage.root(),
            crate::reports::Device::of(&gpu.adapter, [cfg.width, cfg.height]),
        );
        #[cfg(not(target_arch = "wasm32"))]
        {
            session.settings.reports = reporter.prefs();
        }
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
            #[cfg(not(target_arch = "wasm32"))]
            runs: crate::runlog::RunLog::new(storage.runs()),
            storage,
            #[cfg(not(target_arch = "wasm32"))]
            logbook,
            #[cfg(not(target_arch = "wasm32"))]
            reporter,
            #[cfg(not(target_arch = "wasm32"))]
            net: None,
            locals: Default::default(),
            audio: None,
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
            #[cfg(target_arch = "wasm32")]
            settings_retry_at: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
            saves: Default::default(),
            pacing,
            #[cfg(not(target_arch = "wasm32"))]
            no_vsync_mode,
            #[cfg(not(target_arch = "wasm32"))]
            fullscreen: false,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn toggle_panel(&mut self) {
        self.tuning_open = !self.tuning_open;
    }

    fn sync_cursor(&mut self) {
        let tools = self.tools_open();
        let hide = self.cursor.wanted(&self.session, self.focused, tools);
        self.cursor.sync(&*self.window, hide);
    }

    /// Whether the tuning panel is up. A browser has none.
    fn tools_open(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.tuning_open;
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// Whether nobody else is connected. A browser cannot connect.
    fn alone(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.net.is_none();
        #[cfg(target_arch = "wasm32")]
        true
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
        self.rhythm.suspend();
        self.cursor.release(&*self.window);
        self.haptics.set_paused(true);
        self.haptics.sink_mut().stop();
        #[cfg(target_arch = "wasm32")]
        self.session.flush_settings(&*self.storage);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.saves.shutdown(&mut self.session, &*self.storage);
            self.runs.flush();
            self.ui
                .finish_feedback(&mut self.logbook, &mut self.session);
            self.logbook.shutdown();
            let noted = std::mem::take(&mut self.logbook.noted);
            self.reporter.close(&self.session, noted);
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
        let wanted = self.session.settings.window.fullscreen;
        if wanted != self.fullscreen {
            self.fullscreen = wanted;
            self.window
                .set_fullscreen(wanted.then_some(winit::window::Fullscreen::Borderless(None)));
        }
        let mode = if self.pacing.pace.now(self.goal()).sync {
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
            refresh: self.pacing.refresh,
            sync: !self.focused || s.window.vsync != Some(false),
            limit: window_limit(&self.session, self.focused, self.alone()),
        }
    }

    /// Follows a change made with the system's own window controls.
    #[cfg(not(target_arch = "wasm32"))]
    fn adopt_fullscreen(&mut self) {
        let actual = self.window.fullscreen().is_some();
        if actual != self.fullscreen {
            self.fullscreen = actual;
            self.session.settings.window.fullscreen = actual;
            self.session.settings_dirty = true;
        }
    }

    /// Hands edited numbers to the skier on the hill.
    #[cfg(not(target_arch = "wasm32"))]
    fn retune_skier(&mut self) {
        if let Some(sim) = self.session.ride.sim_mut() {
            sim.skier.tune = self.session.skier_tune.clone();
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
            self.renderer.character_tuning(),
        ) {
            self.session.restart_with_tuning(spawn);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_panel_actions(&mut self, actions: crate::panel::PanelActions) {
        if actions.skier_edited || actions.snow_edited || actions.rebake_snow {
            self.session.end_input_session();
        }
        if actions.skier_edited {
            self.retune_skier();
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
                self.renderer.character_tuning(),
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
        if g.session.screen == Screen::Title
            && let Some(path) = self.choice.track.take()
        {
            g.rhythm.start(&mut g.session, path);
        }
        g.draw(el);
        let smoke_drop =
            self.smoke.is_some() && self.choice != Default::default() && !g.rhythm.starting();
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
    if session.afterglow_open {
        return true;
    }
    // The address keypad draws its own field. It accepts a paste shortcut
    // without taking navigation keys away from the game.
    session.note_open
        || session.name_editor.is_some()
        || (session.screen == Screen::Together && session.lobby.entering)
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
        let check_updates = self.smoke.is_none() && self.choice.track.is_none();
        #[cfg(not(target_arch = "wasm32"))]
        let smoke = self.smoke.is_some() && self.choice.track.is_none();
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
                        game.session.menus.updates = crate::updates::Check::launch(
                            check_updates && game.session.settings.ui.check_updates,
                        );
                        if smoke {
                            game.toggle_panel();
                        } else {
                            // In play an error of the graphics chip is only written down.
                            crate::logbook::attach_wgpu(&game.gpu.device);
                            let share = game.session.settings.reports.share_reports;
                            game.session.question = (crate::reports::offered() && share.is_none())
                                .then(Default::default);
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
        #[cfg(not(target_arch = "wasm32"))]
        match &event {
            // Keep local paths out of UI state and the feedback recorder.
            WindowEvent::DroppedFile(file) => {
                if g.net.is_none() && !g.tuning_open {
                    g.rhythm.drop_file(file.clone());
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
                    let block_keys = block_keys || g.session.name_editor.is_some();
                    if event.state.is_pressed() {
                        if g.focused && !event.repeat && !block_keys && !consumed {
                            if !g.tools_open() {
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
                        #[cfg(not(target_arch = "wasm32"))]
                        g.saves.volume_key();
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if event.state.is_pressed()
                        && !event.repeat
                        && key == KeyCode::F11
                        && !block_keys
                    {
                        g.session.settings.window.fullscreen ^= true;
                        g.session.settings_dirty = true;
                    }
                }
            }
            _ => {}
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::controls::MenuActions;
    use firn_sim::input::InputFrame;
    use glam::DVec2;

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
