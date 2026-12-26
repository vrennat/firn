//! Native session logbook: records one human- and `xtask logs`-readable file per
//! launch in `Firn/sessions/` via a bounded queue and background writer thread,
//! ~5.5 Hz Mac audio/power/memory polling (`macos`), unclamped 240-frame hitch
//! tracking (`hitch`), and instant `F` / gamepad `select` feedback notes (`note`).

pub mod format;
pub mod hitch;
pub mod macos;
pub mod note;
pub mod writer;

pub use note::{handle_note_input, verify_note_in_scenario};

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::camera::Mode as CamMode;
use crate::controls::{Controls, MenuActions};
use crate::game::{GameSession, Screen};
use crate::pace::Pace;
use crate::render::{Gpu, Renderer};
use crate::settings::{FileStorage, FrameRate};
use crate::ui::prompts::PadStyle;
use crate::ui::theme::UiTheme;
use format::{SettingsSnap, format_utc_ms, push_kv, screen_name, scrub_privacy};
use hitch::{FrameEvents, FrameSample, HitchTracker};
use macos::{HostInfo, MacPoller, NO_TIMESTAMP_MS};
use note::{CapturedMoment, CapturedPicture, NoteBox, NoteOutcome};
use writer::{DirectFile, Msg, QUEUE_CAPACITY, SinkHandle, prune_storage, writer_loop};

static GLOBAL_SINK: Mutex<Option<Arc<SinkHandle>>> = Mutex::new(None);
static PANIC_HOOK_ONCE: OnceLock<()> = OnceLock::new();
static SNOW_TILES_THIS_FRAME: AtomicU32 = AtomicU32::new(0);
static SHADERS_THIS_FRAME: AtomicU32 = AtomicU32::new(0);
static TEXTURE_RESIZED_THIS_FRAME: AtomicBool = AtomicBool::new(false);

/// Lock-free counter incremented each time `trails.rs` uploads a snow tile/patch to the GPU.
pub fn note_snow_tile() {
    SNOW_TILES_THIS_FRAME.fetch_add(1, Ordering::Relaxed);
}

/// Lock-free counter incremented each time `render::shader` compiles a WGSL shader module.
pub fn note_shader_made() {
    SHADERS_THIS_FRAME.fetch_add(1, Ordering::Relaxed);
}

/// Lock-free flag set when render targets are allocated or resized.
pub fn note_texture_resized() {
    TEXTURE_RESIZED_THIS_FRAME.store(true, Ordering::Relaxed);
}

/// Installs the global panic hook once, chaining to the default hook after flushing the session log.
pub fn install_panic_hook() {
    PANIC_HOOK_ONCE.get_or_init(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "panic".to_owned()
            };
            let loc = info.location().map(|l| (l.file(), l.line(), l.column()));
            let bt = std::backtrace::Backtrace::force_capture().to_string();
            if let Ok(guard) = GLOBAL_SINK.lock()
                && let Some(sink) = guard.as_ref()
            {
                sink.record_panic(loc, &payload, &bt);
            }
            prev(info);
        }));
    });
}

/// Logs an immediate-flushed subsystem error (audio, loader, wgpu) into the active session log.
pub fn error(source: &str, detail: &str) {
    let Some(sink) = GLOBAL_SINK.lock().ok().and_then(|g| g.clone()) else {
        return;
    };
    let ms = sink.elapsed_ms();
    if source.starts_with("audio") {
        let prev = sink.last_audio_err_ms.load(Ordering::Relaxed);
        if prev > 0 && ms.saturating_sub(prev) < 1000 {
            return;
        }
        sink.last_audio_err_ms.store(ms, Ordering::Relaxed);
    }
    let clean = scrub_privacy(detail, sink.home.as_deref());
    let mut line = String::with_capacity(128);
    let _ = write!(line, "{ms} error");
    push_kv(&mut line, "source", source);
    push_kv(&mut line, "detail", &clean);
    line.push('\n');
    sink.send_critical(ms, line);
}

/// Registers wgpu uncaptured-error and device-lost callbacks so GPU errors flush straight to disk.
pub fn attach_wgpu(device: &wgpu::Device) {
    device.on_uncaptured_error(Arc::new(|err: wgpu::Error| {
        let kind = match &err {
            wgpu::Error::OutOfMemory { .. } => "wgpu_oom",
            wgpu::Error::Validation { .. } => "wgpu_validation",
            wgpu::Error::Internal { .. } => "wgpu_internal",
        };
        error(kind, &err.to_string());
    }));
    device.set_device_lost_callback(|reason, msg| {
        let detail = format!("{reason:?}: {msg}");
        error("wgpu_device_lost", &detail);
    });
}

/// Initial window and graphics attributes recorded at session start.
pub struct StartContext<'a> {
    pub screen_px: Option<[u32; 2]>,
    pub refresh_hz: f64,
    pub window_px: [u32; 2],
    pub scale_factor: f64,
    pub fullscreen: bool,
    pub present_mode: wgpu::PresentMode,
    pub gpu_backend: &'a str,
}

#[derive(Clone, Copy)]
struct FrameTimestamps {
    enter: Instant,
    before_drawable: Instant,
    after_drawable: Instant,
    before_present: Instant,
    sim_ms: f32,
}

/// Main-thread state tracker for one game session. Zero per-frame allocations on steady frames.
pub struct Logbook {
    session_file: String,
    sink: Arc<SinkHandle>,
    worker: Option<std::thread::JoinHandle<()>>,
    poller: Option<MacPoller>,
    hitches: HitchTracker,
    last_volume_ms: Arc<AtomicU64>,
    last_anomaly_ms: Arc<AtomicU64>,
    note: NoteBox,
    closed: bool,
    frame_no: u64,
    prev_frame_end: Option<Instant>,
    stamps: FrameTimestamps,
    pending_events: FrameEvents,
    prev_sim_tick: u64,
    prev_screen: Screen,
    prev_ground: u64,
    load_started_ms: Option<u64>,
    prev_ride_start: u64,
    prev_ride_frame: u64,
    prev_camera: CamMode,
    prev_settings: SettingsSnap,
    prev_scale_milli: u32,
    prev_render_px: [u32; 2],
    prev_window_px: [u32; 2],
    prev_pace_room_us: u64,
    prev_present_mode: wgpu::PresentMode,
    prev_pad_connected: bool,
    prev_pad_style: PadStyle,
    prev_surface_issue: Option<&'static str>,
}

impl Logbook {
    /// Opens a new session log under `storage.root()` (`Firn/sessions/session-<unix_ms>.log`).
    pub fn open_windowed(
        storage: &FileStorage,
        window: &winit::window::Window,
        cfg: &wgpu::SurfaceConfiguration,
        gpu: &Gpu,
        session: &GameSession,
        refresh_s: f64,
    ) -> Self {
        let screen_px = window.current_monitor().map(|m| {
            let s = m.size();
            [s.width, s.height]
        });
        let info = gpu.adapter.get_info();
        let backend = match info.backend {
            wgpu::Backend::Metal => "Metal",
            wgpu::Backend::Vulkan => "Vulkan",
            wgpu::Backend::Dx12 => "Dx12",
            wgpu::Backend::Gl => "Gl",
            wgpu::Backend::BrowserWebGpu => "WebGpu",
            wgpu::Backend::Noop => "Noop",
        };
        let ctx = StartContext {
            screen_px,
            refresh_hz: if refresh_s > 0.0 {
                1.0 / refresh_s
            } else {
                0.0
            },
            window_px: [cfg.width, cfg.height],
            scale_factor: window.scale_factor(),
            fullscreen: window.fullscreen().is_some() || session.settings.fullscreen,
            present_mode: cfg.present_mode,
            gpu_backend: backend,
        };
        Self::open_in(storage.root().to_path_buf(), HostInfo::read(), ctx, session)
    }

    /// Opens a session log in an explicit root directory (used by tests and headless scenarios).
    pub fn open_in(
        root: PathBuf,
        host: HostInfo,
        ctx: StartContext<'_>,
        session: &GameSession,
    ) -> Self {
        install_panic_hook();
        let start = Instant::now();
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let home = std::env::var("HOME").ok();

        let sessions_dir = root.join("sessions");
        let marks_dir = root.join("marks");
        let _ = fs::create_dir_all(&sessions_dir);
        let _ = fs::create_dir_all(&marks_dir);

        let running_path = sessions_dir.join("running");
        let prev_unclean = fs::read_to_string(&running_path)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        prune_storage(&root);

        let mut session_file = format!("session-{unix_ms}.log");
        let mut session_path = sessions_dir.join(&session_file);
        if session_path.exists() {
            for suffix in 1..1000u32 {
                let candidate = format!("session-{unix_ms}-{suffix}.log");
                let p = sessions_dir.join(&candidate);
                if !p.exists() {
                    session_file = candidate;
                    session_path = p;
                    break;
                }
            }
        }
        let _ = fs::write(&running_path, format!("{session_file}\n"));

        let snap = SettingsSnap::of(&session.settings);
        let mut head = String::with_capacity(512);
        let _ = write!(head, "0 session");
        push_kv(&mut head, "wall", &format_utc_ms(unix_ms));
        push_kv(&mut head, "unix_ms", &unix_ms.to_string());
        push_kv(&mut head, "file", &session_file);
        push_kv(&mut head, "version", env!("CARGO_PKG_VERSION"));
        push_kv(&mut head, "bundle_version", &host.bundle_version);
        push_kv(&mut head, "commit", &host.bundle_commit);
        push_kv(
            &mut head,
            "game_mode_plist",
            &host.game_mode_plist.to_string(),
        );
        push_kv(&mut head, "os", &host.os_version);
        push_kv(&mut head, "model", &host.model);
        push_kv(&mut head, "chip", &host.chip);
        if let Some(cores) = host.gpu_cores {
            push_kv(&mut head, "gpu_cores", &cores.to_string());
        }
        push_kv(&mut head, "gpu_backend", ctx.gpu_backend);
        push_kv(&mut head, "ram_mb", &host.ram_mb.to_string());
        if let Some([sw, sh]) = ctx.screen_px {
            push_kv(&mut head, "screen", &format!("{sw}x{sh}"));
        }
        if ctx.refresh_hz > 0.0 {
            push_kv(&mut head, "refresh_hz", &format!("{:.1}", ctx.refresh_hz));
        }
        push_kv(
            &mut head,
            "window",
            &format!("{}x{}", ctx.window_px[0], ctx.window_px[1]),
        );
        push_kv(
            &mut head,
            "window_scale",
            &format!("{:.2}", ctx.scale_factor),
        );
        push_kv(&mut head, "window_fullscreen", &ctx.fullscreen.to_string());
        push_kv(&mut head, "present", &format!("{:?}", ctx.present_mode));
        push_kv(
            &mut head,
            "render_scale",
            &format!("{:.3}", session.render_cfg.scale),
        );
        push_kv(&mut head, "dynamic", &session.render_cfg.dynamic.to_string());
        push_kv(&mut head, "place", &session.settings.place);
        push_kv(&mut head, "drop", &session.settings.drop_index.to_string());
        snap.write_head(&mut head);
        head.push('\n');

        let file = File::create(&session_path).ok();
        let mut direct_file = DirectFile {
            out: file.map(|f| BufWriter::with_capacity(32 * 1024, f)),
            bytes: 0,
            capped: false,
        };
        direct_file.write_raw(0, &head, true, false);
        if let Some(prev) = prev_unclean {
            let prev_clean = scrub_privacy(&prev, home.as_deref());
            let mut unclean_line = String::with_capacity(96);
            let _ = write!(unclean_line, "0 prev_session");
            push_kv(&mut unclean_line, "status", "unclean");
            push_kv(&mut unclean_line, "file", &prev_clean);
            unclean_line.push('\n');
            direct_file.write_raw(0, &unclean_line, true, false);
        }
        let init_screen = format!("0 screen to={}\n", screen_name(session.screen));
        direct_file.write_raw(0, &init_screen, false, true);

        let direct = Arc::new(Mutex::new(direct_file));
        let (tx, rx) = mpsc::sync_channel::<Msg>(QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_home = home.clone();
        let sink = Arc::new(SinkHandle {
            start,
            unix_start_ms: unix_ms,
            home,
            tx,
            dropped: Arc::clone(&dropped),
            direct: Arc::clone(&direct),
            last_audio_err_ms: AtomicU64::new(0),
        });
        if let Ok(mut g) = GLOBAL_SINK.lock() {
            *g = Some(Arc::clone(&sink));
        }

        let worker_direct = Arc::clone(&direct);
        let worker_dropped = Arc::clone(&dropped);
        let worker = std::thread::Builder::new()
            .name("firn-logbook".into())
            .spawn(move || {
                writer_loop(
                    rx,
                    root,
                    running_path,
                    worker_direct,
                    worker_dropped,
                    worker_home,
                );
            })
            .ok();

        let last_volume_ms = Arc::new(AtomicU64::new(NO_TIMESTAMP_MS));
        let last_anomaly_ms = Arc::new(AtomicU64::new(NO_TIMESTAMP_MS));
        let poller_sink = Arc::clone(&sink);
        let clock_sink = Arc::clone(&sink);
        let poller = Some(MacPoller::spawn(
            ctx.refresh_hz,
            Arc::clone(&last_volume_ms),
            Arc::clone(&last_anomaly_ms),
            move |ms, line| poller_sink.send_normal(ms, line),
            move || clock_sink.elapsed_ms(),
        ));

        let scale = session.render_cfg.scale.clamp(0.4, 1.0);
        let render_px = ctx.window_px.map(|n| ((n as f32 * scale) as u32).max(1));
        let load_started_ms = matches!(session.screen, Screen::Loading { .. }).then_some(0);
        let init_room_s = if ctx.refresh_hz > 0.0 {
            1.0 / ctx.refresh_hz
        } else {
            1.0 / 120.0
        };

        SNOW_TILES_THIS_FRAME.store(0, Ordering::Relaxed);
        SHADERS_THIS_FRAME.store(0, Ordering::Relaxed);
        TEXTURE_RESIZED_THIS_FRAME.store(false, Ordering::Relaxed);

        Self {
            session_file,
            sink,
            worker,
            poller,
            hitches: HitchTracker::new((init_room_s * 1e3) as f32),
            last_volume_ms,
            last_anomaly_ms,
            note: NoteBox::default(),
            closed: false,
            frame_no: 0,
            prev_frame_end: None,
            stamps: FrameTimestamps {
                enter: start,
                before_drawable: start,
                after_drawable: start,
                before_present: start,
                sim_ms: 0.0,
            },
            pending_events: FrameEvents::default(),
            prev_sim_tick: session.last_snapshot.tick,
            prev_screen: session.screen,
            prev_ground: session.ride.ground(),
            load_started_ms,
            prev_ride_start: 0,
            prev_ride_frame: 0,
            prev_camera: session.camera.mode,
            prev_settings: snap,
            prev_scale_milli: (scale * 1000.0).round() as u32,
            prev_render_px: render_px,
            prev_window_px: ctx.window_px,
            prev_pace_room_us: (init_room_s * 1e6).round() as u64,
            prev_present_mode: ctx.present_mode,
            prev_pad_connected: false,
            prev_pad_style: session.pad_style(),
            prev_surface_issue: None,
        }
    }

    pub fn session_file(&self) -> &str {
        &self.session_file
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.sink.elapsed_ms()
    }

    pub fn is_note_open(&self) -> bool {
        self.note.is_open()
    }

    pub fn needs_note_capture(&self) -> bool {
        self.note.needs_capture()
    }

    /// Marks the start of `Game::draw` (before pacing sleep and surface drawable wait).
    pub fn begin_frame(&mut self) {
        let now = Instant::now();
        self.stamps = FrameTimestamps {
            enter: now,
            before_drawable: now,
            after_drawable: now,
            before_present: now,
            sim_ms: 0.0,
        };
        SNOW_TILES_THIS_FRAME.store(0, Ordering::Relaxed);
        SHADERS_THIS_FRAME.store(0, Ordering::Relaxed);
        TEXTURE_RESIZED_THIS_FRAME.store(false, Ordering::Relaxed);
    }

    /// Marks the instant right before `surface.get_current_texture()`.
    pub fn before_drawable(&mut self) {
        let now = Instant::now();
        self.stamps.before_drawable = now;
        self.stamps.after_drawable = now;
    }

    /// Records CPU time spent in `session.step_frame` for this frame.
    pub fn note_sim_ms(&mut self, sim_ms: f32) {
        self.stamps.sim_ms = sim_ms.max(0.0);
    }

    /// Marks the instant right before `pre_present_notify()` and `queue.present()`.
    pub fn before_present(&mut self) {
        self.stamps.before_present = Instant::now();
    }

    fn current_last_volume_ms(&self) -> Option<u64> {
        let raw = self.last_volume_ms.load(Ordering::Relaxed);
        (raw != NO_TIMESTAMP_MS).then_some(raw)
    }

    /// Captures the exact game state when `F` or gamepad `select` is pressed and opens
    /// the modal feedback text box.
    pub fn begin_note(&mut self, game: &GameSession, window_px: [u32; 2], refresh_s: f64) {
        if self.note.is_open() {
            return;
        }
        let ms = self.elapsed_ms();
        let unix_ms = self.sink.now_unix_ms();
        let slow_10s = self.hitches.slow_10s_summary(ms);
        let moment = CapturedMoment::capture(
            ms,
            unix_ms,
            &self.session_file,
            game,
            window_px,
            refresh_s,
            slow_10s,
        );
        self.note.open(moment, true);
    }

    /// Opens the feedback box in headless capture/test mode using an already-read RGBA frame.
    pub fn begin_note_headless(
        &mut self,
        game: &GameSession,
        window_px: [u32; 2],
        refresh_s: f64,
        picture: Option<CapturedPicture>,
    ) {
        if self.note.is_open() {
            return;
        }
        let ms = self.elapsed_ms();
        let unix_ms = self.sink.now_unix_ms();
        let slow_10s = self.hitches.slow_10s_summary(ms);
        let moment = CapturedMoment::capture(
            ms,
            unix_ms,
            &self.session_file,
            game,
            window_px,
            refresh_s,
            slow_10s,
        );
        if let Some(pic) = picture
            && let Ok(mut g) = moment.picture.lock()
        {
            *g = Some(pic);
        }
        self.note.open(moment, false);
    }

    pub fn prepare_note_capture_target(
        &mut self,
        gpu: &Gpu,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> &wgpu::TextureView {
        self.note.prepare_capture_target(gpu, size, format)
    }

    pub fn note_capture_view(&self) -> Option<&wgpu::TextureView> {
        self.note.capture_view()
    }

    pub fn finish_note_capture_async(&mut self, gpu: &Gpu) {
        self.note.schedule_async_readback(gpu);
    }

    pub fn poll_note_readback(&mut self, gpu: &Gpu) {
        self.note.poll_readback(gpu);
    }

    /// Renders the open feedback box in `ctx` and handles Enter / Esc / controller actions.
    /// Returns `true` on the frame the box closes (so `shell.rs` can disarm held keys).
    pub fn show_note_overlay(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        session: &mut GameSession,
        pad_actions: Option<MenuActions>,
        backdrop: Option<egui::TextureId>,
    ) -> bool {
        if !self.note.is_open() {
            return false;
        }
        let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
        match self.note.show(ctx, theme, scale, pad_actions, backdrop) {
            NoteOutcome::StillOpen => false,
            NoteOutcome::Saved { moment, text } => {
                let _ = self.sink.tx.send(Msg::SaveNote { moment, text });
                session.status_banner = Some(("Noted".into(), 1.2));
                session.note_open = false;
                true
            }
            NoteOutcome::Cancelled => {
                session.note_open = false;
                true
            }
        }
    }

    /// Synchronously flushes pending queued lines and saved notes to disk (used by tests/scenarios).
    pub fn flush_sync(&self) {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self.sink.tx.send(Msg::Flush { ack: ack_tx }).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(3));
        }
    }

    /// Records `after_drawable` timestamp and any wgpu surface acquisition error.
    pub fn note_surface(&mut self, res: &wgpu::CurrentSurfaceTexture) {
        self.stamps.after_drawable = Instant::now();
        let issue = match res {
            wgpu::CurrentSurfaceTexture::Success(_) => {
                self.prev_surface_issue = None;
                return;
            }
            wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Suboptimal(_) => "suboptimal",
            wgpu::CurrentSurfaceTexture::Lost => "lost",
            wgpu::CurrentSurfaceTexture::Outdated => "outdated",
            wgpu::CurrentSurfaceTexture::Timeout => "timeout",
            wgpu::CurrentSurfaceTexture::Validation => "validation",
        };
        self.surface_issue(issue);
    }

    pub fn surface_issue(&mut self, issue: &'static str) {
        if self.prev_surface_issue == Some(issue) {
            return;
        }
        self.prev_surface_issue = Some(issue);
        let ms = self.elapsed_ms();
        let mut line = String::with_capacity(64);
        let _ = write!(line, "{ms} error");
        push_kv(&mut line, "source", "surface");
        push_kv(&mut line, "detail", issue);
        line.push('\n');
        self.sink.send_critical(ms, line);
    }

    pub fn window_event(
        &mut self,
        window: &winit::window::Window,
        event: &winit::event::WindowEvent,
        fullscreen: bool,
    ) {
        use winit::event::WindowEvent;
        let ms = self.elapsed_ms();
        match event {
            WindowEvent::Focused(focused) => {
                let state = if *focused { "focused" } else { "unfocused" };
                self.sink
                    .send_normal(ms, format!("{ms} window state={state}\n"));
            }
            WindowEvent::Occluded(occluded) => {
                let state = if *occluded { "hidden" } else { "visible" };
                self.sink
                    .send_normal(ms, format!("{ms} window state={state}\n"));
            }
            WindowEvent::Resized(size) => {
                let px = [size.width.max(1), size.height.max(1)];
                if px != self.prev_window_px {
                    self.prev_window_px = px;
                    self.pending_events.add(FrameEvents::TEXTURE_RESIZED);
                    let scale = window.scale_factor();
                    let fs = window.fullscreen().is_some() || fullscreen;
                    self.sink.send_normal(
                        ms,
                        format!(
                            "{ms} window state=resized size={}x{} scale={scale:.2} fullscreen={fs}\n",
                            px[0], px[1]
                        ),
                    );
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let size = window.inner_size();
                self.pending_events.add(FrameEvents::TEXTURE_RESIZED);
                self.sink.send_normal(
                    ms,
                    format!(
                        "{ms} window state=scale_changed size={}x{} scale={scale_factor:.2}\n",
                        size.width, size.height
                    ),
                );
            }
            _ => {}
        }
    }

    /// Single per-frame hook called from `shell.rs`. Zero allocations when no state changed
    /// and no hitch or slow stretch triggered.
    pub fn after_frame(
        &mut self,
        win_px: [u32; 2],
        present_mode: wgpu::PresentMode,
        session: &GameSession,
        controls: &Controls,
        pace: &Pace,
        renderer: &Renderer,
        refresh_s: f64,
        work_s: [f64; 2],
    ) {
        let t_end = Instant::now();
        self.prev_surface_issue = None;
        let ms = self.elapsed_ms();
        if refresh_s > 0.0
            && let Some(poller) = &self.poller
        {
            poller.set_refresh_hz(1.0 / refresh_s);
        }

        let mut frame_events = std::mem::take(&mut self.pending_events);
        if SHADERS_THIS_FRAME.swap(0, Ordering::Relaxed) > 0 {
            frame_events.add(FrameEvents::SHADER_MADE);
        }
        if TEXTURE_RESIZED_THIS_FRAME.swap(false, Ordering::Relaxed) {
            frame_events.add(FrameEvents::TEXTURE_RESIZED);
        }
        let snow_tiles =
            SNOW_TILES_THIS_FRAME.swap(0, Ordering::Relaxed).min(u32::from(u16::MAX)) as u16;

        // 1. Screen transitions, loading start/completion, and replay start/end.
        if session.screen != self.prev_screen {
            frame_events.add(FrameEvents::SCREEN_CHANGED);
            let from = self.prev_screen;
            let to = session.screen;
            if matches!(to, Screen::Loading { .. }) && !matches!(from, Screen::Loading { .. }) {
                self.load_started_ms = Some(ms);
            }
            if matches!(from, Screen::Loading { .. }) && !matches!(to, Screen::Loading { .. }) {
                frame_events.add(FrameEvents::PLACE_LOADED);
                let load_ms = self
                    .load_started_ms
                    .take()
                    .map_or(0, |t0| ms.saturating_sub(t0));
                if session.load_error().is_none() {
                    let weather = session.active_weather();
                    let mut line = String::with_capacity(96);
                    let _ = write!(line, "{ms} place");
                    push_kv(&mut line, "id", session.ride.place());
                    push_kv(&mut line, "weather", &weather.name);
                    push_kv(&mut line, "drop", &session.settings.drop_index.to_string());
                    push_kv(&mut line, "load_ms", &load_ms.to_string());
                    line.push('\n');
                    self.sink.send_normal(ms, line);
                }
                self.prev_ground = session.ride.ground();
            }
            if to == Screen::Replay && from != Screen::Replay {
                let clip_s = session.replay_player.as_ref().map_or(0.0, |p| {
                    (p.clip().end_time() - p.clip().start_time()).max(0.0)
                });
                self.sink
                    .send_normal(ms, format!("{ms} replay state=start clip_s={clip_s:.2}\n"));
            } else if from == Screen::Replay && to != Screen::Replay {
                self.sink
                    .send_normal(ms, format!("{ms} replay state=end\n"));
            }
            self.sink.send_normal(
                ms,
                format!(
                    "{ms} screen from={} to={}\n",
                    screen_name(from),
                    screen_name(to)
                ),
            );
            self.prev_screen = to;
        } else {
            let ground = session.ride.ground();
            if ground != self.prev_ground && !matches!(session.screen, Screen::Loading { .. }) {
                self.prev_ground = ground;
                frame_events.add(FrameEvents::PLACE_LOADED);
                let weather = session.active_weather();
                let mut line = String::with_capacity(96);
                let _ = write!(line, "{ms} place");
                push_kv(&mut line, "id", session.ride.place());
                push_kv(&mut line, "weather", &weather.name);
                push_kv(&mut line, "drop", &session.settings.drop_index.to_string());
                push_kv(&mut line, "load_ms", "0");
                line.push('\n');
                self.sink.send_normal(ms, line);
            }
        }

        // 2. Run starts and restarts.
        if session.screen == Screen::Skiing && !session.ride.is_playing_back() {
            let (start, _, again) = session.ride.start();
            let frame = session.ride.frame();
            let advanced = frame != self.prev_ride_frame;
            self.prev_ride_frame = frame;
            if start != self.prev_ride_start && advanced {
                self.prev_ride_start = start;
                let _ = self.sink.tx.try_send(Msg::RunStarted {
                    ms,
                    start,
                    again,
                    clean: session.ride.clean(),
                    place: session.ride.place().to_owned(),
                    drop_index: session.settings.drop_index,
                    tick: session.last_snapshot.tick,
                });
            }
        }

        // 3. Camera mode changes.
        if session.camera.mode != self.prev_camera {
            self.prev_camera = session.camera.mode;
            let mut line = String::with_capacity(64);
            let _ = write!(line, "{ms} camera");
            push_kv(&mut line, "mode", session.camera.mode.label());
            push_kv(&mut line, "fov", &format!("{:.1}", session.settings.fov));
            line.push('\n');
            self.sink.send_normal(ms, line);
        }

        // 4. Settings changes.
        let snap = SettingsSnap::of(&session.settings);
        if snap != self.prev_settings {
            for (key, old, new) in self.prev_settings.diff(&snap) {
                let mut line = String::with_capacity(80);
                let _ = write!(line, "{ms} setting");
                push_kv(&mut line, "key", key);
                push_kv(&mut line, "old", &old);
                push_kv(&mut line, "new", &new);
                line.push('\n');
                self.sink.send_normal(ms, line);
            }
            self.prev_settings = snap;
        }

        // 5. Dynamic resolution / picture size changes with reason.
        let scale = session.render_cfg.scale.clamp(0.4, 1.0);
        let scale_milli = (scale * 1000.0).round() as u32;
        let render_px = win_px.map(|n| ((n as f32 * scale) as u32).max(1));
        if scale_milli.abs_diff(self.prev_scale_milli) >= 5 || render_px != self.prev_render_px {
            let reason = if win_px != self.prev_window_px && scale_milli == self.prev_scale_milli {
                "window_resized"
            } else if !session.render_cfg.dynamic {
                "fixed_scale"
            } else if scale_milli < self.prev_scale_milli {
                if work_s[1] > 0.0 {
                    "gpu_over_budget"
                } else {
                    "late_frames"
                }
            } else {
                "gpu_headroom"
            };
            let prev_scale = f64::from(self.prev_scale_milli) / 1000.0;
            self.prev_scale_milli = scale_milli;
            self.prev_render_px = render_px;
            self.prev_window_px = win_px;
            self.sink.send_normal(
                ms,
                format!(
                    "{ms} picture_size render={}x{} window={}x{} scale={scale:.3} prev_scale={prev_scale:.3} particles={:.2} gpu_ms={:.2} reason={reason}\n",
                    render_px[0],
                    render_px[1],
                    win_px[0],
                    win_px[1],
                    session.render_cfg.particles,
                    work_s[1] * 1e3,
                ),
            );
        }

        // 6. Frame pace / present mode steps with reason.
        let pace_room_s = match session.settings.frame_rate {
            FrameRate::Unlimited => 0.0,
            FrameRate::Sixty => (1.0 / 60.0_f64).max(refresh_s),
            FrameRate::Display => pace.room(refresh_s),
        };
        let pace_room_us = (pace_room_s * 1e6).round() as u64;
        if pace_room_us.abs_diff(self.prev_pace_room_us) >= 250
            || present_mode != self.prev_present_mode
        {
            let reason = if present_mode != self.prev_present_mode {
                "present_mode_changed"
            } else if pace_room_us > self.prev_pace_room_us {
                "late_frames_step_down"
            } else {
                "headroom_step_up"
            };
            let prev_ms = self.prev_pace_room_us as f64 * 1e-3;
            let room_ms = pace_room_us as f64 * 1e-3;
            self.prev_pace_room_us = pace_room_us;
            self.prev_present_mode = present_mode;
            let hz = if refresh_s > 0.0 {
                1.0 / refresh_s
            } else {
                0.0
            };
            self.sink.send_normal(
                ms,
                format!(
                    "{ms} pace room_ms={room_ms:.2} prev_room_ms={prev_ms:.2} refresh_hz={hz:.1} limit={:?} present={:?} reason={reason}\n",
                    session.settings.frame_rate, present_mode
                ),
            );
        }

        // 7. Controller connected or disconnected (kind only, never Bluetooth device name).
        let pad_connected = controls.gamepad_connected();
        let pad_style = session.pad_style();
        if pad_connected != self.prev_pad_connected
            || (pad_connected && pad_style != self.prev_pad_style)
        {
            self.prev_pad_connected = pad_connected;
            self.prev_pad_style = pad_style;
            let state = if pad_connected {
                "connected"
            } else {
                "disconnected"
            };
            let kind = match pad_style {
                PadStyle::PlayStation => "PlayStation",
                PadStyle::Xbox => "Gamepad",
            };
            self.sink
                .send_normal(ms, format!("{ms} controller state={state} kind={kind}\n"));
        }

        // 8. Real-time frame interval breakdown and hitch / slow-stretch detector.
        let tick = session.last_snapshot.tick;
        let sim_ticks = if tick >= self.prev_sim_tick && tick - self.prev_sim_tick <= 250 {
            (tick - self.prev_sim_tick) as u16
        } else {
            0
        };
        self.prev_sim_tick = tick;

        if let Some(prev_end) = self.prev_frame_end.replace(t_end) {
            self.frame_no += 1;
            let span_ms = |a: Instant, b: Instant| {
                b.checked_duration_since(a)
                    .map_or(0.0, |d| d.as_secs_f32() * 1e3)
            };
            let real_ms = span_ms(prev_end, t_end);
            let pre_draw_ms = span_ms(prev_end, self.stamps.enter);
            let pre_tex_ms = span_ms(self.stamps.enter, self.stamps.before_drawable);
            let (event_loop_ms, pace_sleep_ms) =
                if session.settings.frame_rate == FrameRate::Unlimited {
                    (pre_draw_ms + pre_tex_ms, 0.0)
                } else {
                    (pre_draw_ms, pre_tex_ms)
                };
            let drawable_wait_ms =
                span_ms(self.stamps.before_drawable, self.stamps.after_drawable);
            let draw_cpu_ms = span_ms(self.stamps.after_drawable, self.stamps.before_present);
            let present_ms = span_ms(self.stamps.before_present, t_end);

            let [skier_ms, upload_ms, encode_ms, submit_ms] =
                if matches!(session.screen, Screen::Loading { .. } | Screen::Places) {
                    [0.0; 4]
                } else {
                    renderer.stage_ms
                };
            let sim_ms = self.stamps.sim_ms;
            let accounted = sim_ms + skier_ms + upload_ms + encode_ms + submit_ms;
            let other_cpu_ms = (draw_cpu_ms - accounted).max(0.0);
            let passes_opt = renderer.timer.as_ref().and_then(|t| t.sample());

            let sample = FrameSample {
                frame_no: self.frame_no,
                at_ms: ms,
                run_tick: tick,
                real_ms,
                event_loop_ms,
                pace_sleep_ms,
                drawable_wait_ms,
                sim_ticks,
                sim_ms,
                skier_ms,
                upload_ms,
                encode_ms,
                submit_ms,
                other_cpu_ms,
                present_ms,
                gpu_ms: (work_s[1] * 1e3) as f32,
                has_passes: passes_opt.is_some(),
                passes_ms: passes_opt.unwrap_or([0.0; 20]),
                scale_milli: scale_milli as u16,
                snow_tiles,
                events: frame_events,
            };
            let last_vol = self.current_last_volume_ms();
            if let Some(lines) = self.hitches.observe(sample, last_vol) {
                self.sink.send_normal(ms, lines);
            }
            if let Some(anom) = self.hitches.last_anomaly_ms() {
                self.last_anomaly_ms.store(anom, Ordering::Relaxed);
            }
        }
    }

    /// Cleanly stops the Mac poller, flushes any open slow stretch and the session log,
    /// removes `Firn/sessions/running`, and joins the writer thread.
    pub fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(mut p) = self.poller.take() {
            p.stop();
        }
        let ms = self.elapsed_ms();
        let last_vol = self.current_last_volume_ms();
        if let Some(line) = self.hitches.finish(ms, last_vol) {
            self.sink.send_normal(ms, line);
        }
        let omitted_hitches = self.hitches.omitted_total();
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self
            .sink
            .tx
            .send(Msg::Shutdown {
                ms,
                omitted_hitches,
                ack: ack_tx,
            })
            .is_ok()
        {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        if let Ok(mut g) = GLOBAL_SINK.lock()
            && g.as_ref().is_some_and(|s| Arc::ptr_eq(s, &self.sink))
        {
            *g = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UserSettings;
    use firn_sim::input::{Buttons, InputFrame};
    use glam::DVec2;
    use winit::keyboard::KeyCode;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "firn-logbook-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dummy_ctx() -> StartContext<'static> {
        StartContext {
            screen_px: Some([3024, 1964]),
            refresh_hz: 120.0,
            window_px: [1280, 720],
            scale_factor: 2.0,
            fullscreen: true,
            present_mode: wgpu::PresentMode::Immediate,
            gpu_backend: "Metal",
        }
    }

    #[test]
    fn note_captures_moment_survives_unclean_crash_and_never_leaks_typed_keys() {
        let root = temp_root("note");
        let mut session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        session.apply_command(crate::game::UiCommand::DropTestHill);
        session.step_frame(
            0.02,
            InputFrame::from_axes(0.3, 0.0, 0.4, 0.0, Buttons::default()),
            DVec2::ZERO,
            MenuActions::default(),
        );
        let frozen_tick = session.ride.snapshot().tick;
        let frozen_com = session.ride.snapshot().com;

        let mut lb = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let mut controls = Controls::new();
        let theme = UiTheme::default();
        let ctx = egui::Context::default();

        controls.key_event(KeyCode::KeyF, true);
        let (_, _, mut actions) = controls.poll_frame(0.016, Default::default());
        assert!(actions.feedback);
        let _ = handle_note_input(
            &mut lb,
            &mut session,
            &mut controls,
            &mut actions,
            [1280, 720],
            1.0 / 120.0,
        );
        assert!(lb.is_note_open() && session.note_open);
        if let Ok(mut g) = lb.note.moment_picture_for_test().lock() {
            *g = Some(CapturedPicture {
                width: 4,
                height: 4,
                rgba: vec![220; 64],
            });
        }

        let raw_open = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events: vec![egui::Event::Text("f".into())],
            ..Default::default()
        };
        let _ = ctx.run_pass(raw_open, |c| {
            assert!(!lb.show_note_overlay(c, &theme, &mut session, None, None));
        });
        assert_eq!(lb.note.draft_text(), Some(""));

        for k in [
            KeyCode::KeyS,
            KeyCode::KeyD,
            KeyCode::KeyR,
            KeyCode::KeyP,
            KeyCode::KeyC,
            KeyCode::KeyV,
            KeyCode::KeyO,
            KeyCode::KeyF,
            KeyCode::Space,
            KeyCode::Enter,
        ] {
            controls.key_event(k, true);
        }
        let note_msg = "sdrpcvof tip caught — élan 🎿";
        let raw_type_and_save = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events: vec![
                egui::Event::Text(note_msg.into()),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: Some(egui::Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                },
            ],
            ..Default::default()
        };
        let mut closed = false;
        let _ = ctx.run_pass(raw_type_and_save, |c| {
            closed = lb.show_note_overlay(c, &theme, &mut session, None, None);
        });
        assert!(closed && !lb.is_note_open() && !session.note_open);
        assert_eq!(
            session.status_banner.as_ref().map(|(m, _)| m.as_str()),
            Some("Noted")
        );
        controls.disarm_after_modal();

        for k in [
            KeyCode::Enter,
            KeyCode::Space,
            KeyCode::KeyR,
            KeyCode::KeyS,
            KeyCode::KeyD,
        ] {
            controls.key_event(k, true);
        }
        let (post_frame, _, post_actions) = controls.poll_frame(0.016, Default::default());
        assert_eq!(post_frame, InputFrame::default());
        assert_eq!(post_actions, MenuActions::default());
        assert_eq!(session.ride.snapshot().tick, frozen_tick);
        assert_eq!(session.ride.snapshot().com, frozen_com);

        lb.flush_sync();
        drop(lb);

        let notes_log = fs::read_to_string(root.join("notes.log")).unwrap();
        assert!(notes_log.contains(note_msg), "{notes_log}");
        assert!(
            notes_log.contains(&format!("tick={frozen_tick}")),
            "{notes_log}"
        );
        let marks: Vec<_> = fs::read_dir(root.join("marks"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
            .collect();
        assert_eq!(marks.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unclean_previous_session_and_panic_scrub_privacy() {
        let root = temp_root("crash");
        let session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let lb1 = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let first_name = lb1.session_file().to_owned();
        lb1.sink.record_panic(
            Some(("/Users/tester/.worktrees/firn/src/shell.rs", 42, 9)),
            "boom at 192.168.0.15:9000",
            "0: firn_app::shell::draw at /Users/tester/.worktrees/firn/src/shell.rs:42",
        );
        drop(lb1);

        let mut lb2 = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let second_path = root.join("sessions").join(lb2.session_file());
        lb2.shutdown();

        let first_text = fs::read_to_string(root.join("sessions").join(&first_name)).unwrap();
        assert!(
            first_text.contains("panic ")
                && !first_text.contains("tester")
                && !first_text.contains("192.168.0.15")
        );
        let second_text = fs::read_to_string(&second_path).unwrap();
        assert!(
            second_text.contains(&format!("0 prev_session status=unclean file={first_name}"))
        );
        let _ = fs::remove_dir_all(&root);
    }
}
