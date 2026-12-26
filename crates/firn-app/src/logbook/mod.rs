//! Native session logbook: records one human- and `xtask logs`-readable file per
//! launch in `Firn/sessions/` via a bounded queue and background writer thread,
//! plus instant `F` / gamepad `select` feedback notes (`Firn/notes.log`, `Firn/marks/`).

pub mod format;
pub mod macos;
pub mod note;
pub mod writer;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::camera::Mode as CamMode;
use crate::controls::{Controls, InputDevice, MenuActions};
use crate::game::{GameSession, Screen};
use crate::pace::Pace;
use crate::render::Gpu;
use crate::settings::FileStorage;
use crate::ui::prompts::PadStyle;
use crate::ui::theme::UiTheme;
use format::{SettingsSnap, format_utc_ms, push_kv, screen_name, scrub_privacy};
use macos::HostInfo;
use note::{CapturedMoment, CapturedPicture, NoteBox, NoteOutcome};
use writer::{DirectFile, Msg, QUEUE_CAPACITY, SinkHandle, prune_storage, writer_loop};

static GLOBAL_SINK: Mutex<Option<Arc<SinkHandle>>> = Mutex::new(None);
static PANIC_HOOK_ONCE: OnceLock<()> = OnceLock::new();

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

/// Main-thread state tracker for one game session. Zero per-frame allocations on steady frames.
pub struct Logbook {
    session_file: String,
    sink: Arc<SinkHandle>,
    worker: Option<std::thread::JoinHandle<()>>,
    note: NoteBox,
    closed: bool,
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
        push_kv(
            &mut head,
            "window_fullscreen",
            &ctx.fullscreen.to_string(),
        );
        push_kv(&mut head, "present", &format!("{:?}", ctx.present_mode));
        push_kv(
            &mut head,
            "render_scale",
            &format!("{:.3}", session.render_cfg.scale),
        );
        push_kv(
            &mut head,
            "dynamic",
            &session.render_cfg.dynamic.to_string(),
        );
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

        let scale = session.render_cfg.scale.clamp(0.4, 1.0);
        let render_px = ctx.window_px.map(|n| ((n as f32 * scale) as u32).max(1));
        let load_started_ms = matches!(session.screen, Screen::Loading { .. }).then_some(0);
        let init_room_s = if ctx.refresh_hz > 0.0 {
            1.0 / ctx.refresh_hz
        } else {
            1.0 / 120.0
        };

        Self {
            session_file,
            sink,
            worker,
            note: NoteBox::default(),
            closed: false,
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

    /// Captures the exact game state when `F` or gamepad `select` is pressed and opens
    /// the modal feedback text box.
    pub fn begin_note(&mut self, game: &GameSession, window_px: [u32; 2], refresh_s: f64) {
        if self.note.is_open() {
            return;
        }
        let ms = self.elapsed_ms();
        let unix_ms = self.sink.now_unix_ms();
        let slow_10s = String::from("slow=0/0");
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
        let moment = CapturedMoment::capture(
            ms,
            unix_ms,
            &self.session_file,
            game,
            window_px,
            refresh_s,
            String::from("slow=0/0"),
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

    /// Records a wgpu surface acquisition error (`lost`, `outdated`, `timeout`, `validation`, `suboptimal`).
    pub fn note_surface(&mut self, res: &wgpu::CurrentSurfaceTexture) {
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

    /// Single per-frame hook called from `shell.rs`. Zero allocations when no state changed.
    pub fn after_frame(
        &mut self,
        win_px: [u32; 2],
        present_mode: wgpu::PresentMode,
        session: &GameSession,
        controls: &Controls,
        pace: &Pace,
        refresh_s: f64,
        work_s: [f64; 2],
    ) {
        self.prev_surface_issue = None;
        let ms = self.elapsed_ms();

        // 1. Screen transitions, loading start/completion, and replay start/end.
        if session.screen != self.prev_screen {
            let from = self.prev_screen;
            let to = session.screen;
            if matches!(to, Screen::Loading { .. }) && !matches!(from, Screen::Loading { .. }) {
                self.load_started_ms = Some(ms);
            }
            if matches!(from, Screen::Loading { .. }) && !matches!(to, Screen::Loading { .. }) {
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
            crate::settings::FrameRate::Unlimited => 0.0,
            crate::settings::FrameRate::Sixty => (1.0 / 60.0_f64).max(refresh_s),
            crate::settings::FrameRate::Display => pace.room(refresh_s),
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
    }

    /// Cleanly flushes the session log, removes `Firn/sessions/running`, and joins the writer thread.
    pub fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let ms = self.elapsed_ms();
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self
            .sink
            .tx
            .send(Msg::Shutdown {
                ms,
                omitted_hitches: 0,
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

/// Convenience helper for `shell.rs` so the windowed draw hook stays compact.
pub fn handle_note_input(
    logbook: &mut Logbook,
    session: &mut GameSession,
    controls: &mut Controls,
    actions: &mut MenuActions,
    window_px: [u32; 2],
    refresh_s: f64,
) -> Option<MenuActions> {
    if logbook.is_note_open() {
        let pad_actions = (controls.last_device() == InputDevice::Gamepad).then_some(*actions);
        *actions = MenuActions::default();
        session.note_open = true;
        return pad_actions;
    }
    if actions.feedback {
        actions.feedback = false;
        logbook.begin_note(session, window_px, refresh_s);
        session.note_open = true;
        *actions = MenuActions::default();
    }
    None
}

/// Scripted feedback-note check executed inside `--scenario shell`: opens the box,
/// types a sentence with hazardous game letters, accents, and emoji while checking
/// the ride stands still, renders the open box and "Noted" HUD toast to `out`, and
/// verifies `notes.log`, `sessions/session-*.log`, and `marks/mark-*.png`.
pub fn verify_note_in_scenario(
    out: &std::path::Path,
    gpu: &Gpu,
    target: &wgpu::TextureView,
    texture: &wgpu::Texture,
    size: [u32; 2],
    pixels_per_point: f32,
    session: &mut GameSession,
    renderer: &mut crate::render::Renderer,
    ui: &mut crate::ui::UiOverlay,
    read_rgba: impl Fn(&Gpu, &wgpu::Texture, wgpu::Extent3d) -> Vec<u8>,
) -> Result<(), String> {
    use winit::keyboard::KeyCode;
    let [width, height] = size;
    let extent = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let save_png = |path: &std::path::Path, pixels: &[u8]| -> Result<(), String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
        enc.set_color(png::ColorType::Rgba);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(pixels).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())
    };

    let log_dir = out.join("logbook");
    let _ = fs::remove_dir_all(&log_dir);
    fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;

    let ctx = StartContext {
        screen_px: Some(size),
        refresh_hz: 120.0,
        window_px: size,
        scale_factor: f64::from(pixels_per_point),
        fullscreen: false,
        present_mode: wgpu::PresentMode::Immediate,
        gpu_backend: "Metal",
    };
    let mut lb = Logbook::open_in(log_dir.clone(), HostInfo::read(), ctx, session);
    let mut controls = Controls::new();

    let before_tick = session.ride.snapshot().tick;
    let before_com = session.ride.snapshot().com;
    let before_mode = session.last_snapshot.mode;

    // 1. Moment F is pressed: grab the game picture BEFORE the feedback box appears.
    let clean_rgba = read_rgba(gpu, texture, extent);
    controls.key_event(KeyCode::KeyF, true);
    let (_, _, actions) = controls.poll_frame(1.0 / 60.0, Default::default());
    if !actions.feedback {
        return Err("pressing KeyF did not trigger MenuActions::feedback".into());
    }
    lb.begin_note_headless(
        session,
        size,
        1.0 / 120.0,
        Some(CapturedPicture {
            width,
            height,
            rgba: clean_rgba,
        }),
    );
    session.note_open = true;

    // Opening frame strips any buffered 'f' keystroke.
    let theme = ui.theme;
    ui.draw_headless_with(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
        vec![egui::Event::Text("f".into())],
        |ectx, s| {
            let _ = lb.show_note_overlay(ectx, &theme, s, None, None);
        },
    );

    // 2. Type sentence containing S, D, R, P, C, V, O, F, Space, Esc-free text, accents & emoji.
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
    ] {
        controls.key_event(k, true);
    }
    let sentence = "Snow lip felt catchy on drop 4 — élan (S D R P C V O F)";
    let snap = session.last_snapshot.clone();
    let view = session.view();
    renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
    ui.draw_headless_with(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
        vec![egui::Event::Text(sentence.into())],
        |ectx, s| {
            let _ = lb.show_note_overlay(ectx, &theme, s, None, None);
        },
    );
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let box_pixels = read_rgba(gpu, texture, extent);
    let box_path = out.join("05a-feedback-box.png");
    save_png(&box_path, &box_pixels)?;
    println!("captured {}", box_path.display());

    if !lb.is_note_open() {
        return Err("feedback box closed before Enter".into());
    }
    if session.ride.snapshot().tick != before_tick || session.ride.snapshot().com != before_com {
        return Err("ride moved while feedback box was open".into());
    }

    // 3. Press Enter to save, disarm held keys, and capture "NOTED" toast.
    controls.key_event(KeyCode::Enter, true);
    renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
    let mut closed = false;
    ui.draw_headless_with(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
        |ectx, s| {
            closed = lb.show_note_overlay(ectx, &theme, s, None, None);
        },
    );
    if !closed || lb.is_note_open() || session.note_open {
        return Err("Enter did not save and close feedback box".into());
    }
    controls.disarm_after_modal();
    let (leaked_frame, _, leaked_actions) = controls.poll_frame(1.0 / 60.0, Default::default());
    if leaked_frame != firn_sim::input::InputFrame::default()
        || leaked_actions != MenuActions::default()
    {
        return Err("typed keys leaked into game controls after feedback box closed".into());
    }

    // Draw one frame after saving so the "NOTED" toast paints cleanly without the box.
    renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
    ui.draw_headless(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
    );
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let noted_pixels = read_rgba(gpu, texture, extent);
    let noted_path = out.join("05b-feedback-noted.png");
    save_png(&noted_path, &noted_pixels)?;
    println!("captured {}", noted_path.display());

    lb.flush_sync();
    lb.shutdown();

    if session.ride.snapshot().tick != before_tick
        || session.ride.snapshot().com != before_com
        || session.last_snapshot.mode != before_mode
    {
        return Err("ride state changed across feedback note".into());
    }
    let notes_text = fs::read_to_string(log_dir.join("notes.log"))
        .map_err(|e| format!("missing notes.log: {e}"))?;
    if !notes_text.contains(sentence) {
        return Err(format!("notes.log missing saved text: {notes_text}"));
    }
    let session_text = fs::read_to_string(log_dir.join("sessions").join(lb.session_file()))
        .map_err(|e| format!("missing session log: {e}"))?;
    if !session_text.contains(" note ") || !session_text.contains(sentence) {
        return Err("session log missing saved note event".into());
    }
    let mark_rel = format::extract_kv(&notes_text, "picture")
        .ok_or("notes.log missing picture= field")?;
    let mark_path = log_dir.join(&mark_rel);
    let mark_file = File::open(&mark_path)
        .map_err(|e| format!("missing mark PNG {}: {e}", mark_path.display()))?;
    let info = png::Decoder::new(std::io::BufReader::new(mark_file))
        .read_info()
        .map_err(|e| format!("invalid mark PNG: {e}"))?;
    if info.info().width != width || info.info().height != height {
        return Err("mark PNG dimensions did not match frame".into());
    }

    // Clear the transient "Noted" banner so subsequent scenario steps render their normal UI.
    session.status_banner = None;
    Ok(())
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

        // Press F to open the note, with a 4x4 picture captured at the moment F was pressed.
        controls.key_event(KeyCode::KeyF, true);
        let (_, _, mut actions) = controls.poll_frame(0.016, Default::default());
        assert!(actions.feedback);
        let _ = handle_note_input(&mut lb, &mut session, &mut controls, &mut actions, [1280, 720], 1.0 / 120.0);
        assert!(lb.is_note_open() && session.note_open);
        // Supply captured RGBA pixels onto the moment.
        if let Ok(mut g) = lb.note_moment_picture_for_test().lock() {
            *g = Some(CapturedPicture {
                width: 4,
                height: 4,
                rgba: vec![220; 64],
            });
        }

        // Frame 0: buffered opening 'f' must be discarded, not inserted into the box.
        let raw_open = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0))),
            events: vec![egui::Event::Text("f".into())],
            ..Default::default()
        };
        let _ = ctx.run_pass(raw_open, |c| {
            assert!(!lb.show_note_overlay(c, &theme, &mut session, None, None));
        });
        assert_eq!(lb.note.draft_text(), Some(""));

        // Frame 1: player types hazardous game keys (S, D, R, P, C, V, O, F, Space) + accents & emoji.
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
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0))),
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
        assert_eq!(session.status_banner.as_ref().map(|(m, _)| m.as_str()), Some("Noted"));
        controls.disarm_after_modal();

        // While keys are still physically held after closing, polling controls must yield zero steering/buttons/actions!
        for k in [KeyCode::Enter, KeyCode::Space, KeyCode::KeyR, KeyCode::KeyS, KeyCode::KeyD] {
            controls.key_event(k, true); // OS key-repeat while finger lifts
        }
        let (post_frame, _, post_actions) = controls.poll_frame(0.016, Default::default());
        assert_eq!(post_frame, InputFrame::default());
        assert_eq!(post_actions, MenuActions::default());

        // Ride never moved while typing.
        assert_eq!(session.ride.snapshot().tick, frozen_tick);
        assert_eq!(session.ride.snapshot().com, frozen_com);

        // Flush note, then simulate an unclean crash (drop without `shutdown()`).
        lb.flush_sync();
        drop(lb);

        let notes_log = fs::read_to_string(root.join("notes.log")).unwrap();
        assert!(notes_log.contains(note_msg), "{notes_log}");
        assert!(notes_log.contains(&format!("tick={frozen_tick}")), "{notes_log}");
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
        assert!(first_text.contains("panic ") && !first_text.contains("tester") && !first_text.contains("192.168.0.15"));
        let second_text = fs::read_to_string(&second_path).unwrap();
        assert!(second_text.contains(&format!("0 prev_session status=unclean file={first_name}")));
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
impl Logbook {
    fn note_moment_picture_for_test(&self) -> Arc<Mutex<Option<CapturedPicture>>> {
        // Expose moment picture slot in tests without adding public surface.
        Arc::clone(&self.note.moment_picture_for_test())
    }
}
