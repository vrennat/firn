//! Native session logbook: records one human- and `xtask logs`-readable file per
//! launch in `Firn/sessions/` via a bounded queue and background writer thread,
//! with zero per-frame allocations on the main thread.

pub mod format;
pub mod macos;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::camera::Mode as CamMode;
use crate::controls::Controls;
use crate::game::{GameSession, Screen};
use crate::pace::Pace;
use crate::render::Gpu;
use crate::settings::FileStorage;
use crate::ui::prompts::PadStyle;
use format::{
    KEEP_MARKS, KEEP_SESSIONS, MAX_SESSION_BYTES, SettingsSnap, files_to_prune, format_utc_ms,
    protected_by_notes, push_kv, screen_name, scrub_privacy,
};
use macos::HostInfo;

/// Bounded writer queue depth. Non-critical events drop and increment `dropped` when full.
const QUEUE_CAPACITY: usize = 1024;

enum Msg {
    Line {
        ms: u64,
        text: String,
        flush: bool,
    },
    RunStarted {
        ms: u64,
        start: u64,
        again: bool,
        clean: bool,
        place: String,
        drop_index: usize,
        tick: u64,
    },
    Shutdown {
        ms: u64,
        ack: SyncSender<()>,
    },
}

struct DirectFile {
    out: Option<BufWriter<File>>,
    bytes: usize,
    capped: bool,
}

impl DirectFile {
    fn write_raw(&mut self, ms: u64, line: &str, force_even_if_capped: bool, flush: bool) {
        let Some(out) = self.out.as_mut() else {
            return;
        };
        if self.capped && !force_even_if_capped {
            return;
        }
        if !self.capped && self.bytes + line.len() > MAX_SESSION_BYTES && !force_even_if_capped {
            self.capped = true;
            let cap_line = format!("{ms} limit max_mb=20\n");
            let _ = out.write_all(cap_line.as_bytes());
            let _ = out.flush();
            self.bytes += cap_line.len();
            return;
        }
        if out.write_all(line.as_bytes()).is_ok() {
            self.bytes += line.len();
            if flush {
                let _ = out.flush();
            }
        }
    }

    fn flush(&mut self) {
        if let Some(out) = self.out.as_mut() {
            let _ = out.flush();
        }
    }
}

struct SinkHandle {
    start: Instant,
    home: Option<String>,
    tx: SyncSender<Msg>,
    dropped: Arc<AtomicU64>,
    direct: Arc<Mutex<DirectFile>>,
    last_audio_err_ms: AtomicU64,
}

impl SinkHandle {
    fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn send_normal(&self, ms: u64, text: String) {
        match self.tx.try_send(Msg::Line {
            ms,
            text,
            flush: false,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    fn send_critical(&self, ms: u64, text: String) {
        match self.tx.try_send(Msg::Line {
            ms,
            text,
            flush: true,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(Msg::Line { text, .. }))
            | Err(TrySendError::Disconnected(Msg::Line { text, .. })) => {
                if let Ok(mut d) = self.direct.lock() {
                    d.write_raw(ms, &text, true, true);
                }
            }
            Err(_) => {}
        }
    }

    fn record_panic(&self, location: Option<(&str, u32, u32)>, payload: &str, backtrace: &str) {
        let ms = self.elapsed_ms();
        let home = self.home.as_deref();
        let mut line = String::with_capacity(512);
        let _ = write!(line, "{ms} panic");
        if let Some((file, row, col)) = location {
            let clean_file = scrub_privacy(file, home);
            push_kv(&mut line, "at", &format!("{clean_file}:{row}:{col}"));
        }
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        push_kv(&mut line, "thread", &scrub_privacy(&thread, home));
        push_kv(&mut line, "message", &scrub_privacy(payload, home));
        let bt_clean = compact_backtrace(backtrace, home);
        if !bt_clean.is_empty() {
            push_kv(&mut line, "backtrace", &bt_clean);
        }
        line.push('\n');

        // Write directly so a panic unwind or abort never loses the crash line waiting on a thread.
        if let Ok(mut d) = self.direct.lock() {
            d.write_raw(ms, &line, true, true);
            if let Some(out) = d.out.as_mut() {
                let _ = out.get_ref().sync_data();
            }
        }
    }
}

fn compact_backtrace(bt: &str, home: Option<&str>) -> String {
    let mut frames = Vec::new();
    for raw in bt.lines() {
        let t = raw.trim();
        if t.is_empty() || t == "disabled backtrace" || t.starts_with("stack backtrace:") {
            continue;
        }
        let clean = scrub_privacy(t, home);
        frames.push(clean);
        if frames.len() >= 28 {
            break;
        }
    }
    frames.join(" | ")
}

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
    // Deduplicate rapid audio callback errors so a wedged audio device cannot flood the file.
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

/// Main-thread state tracker for one game session. Zero per-frame allocations on steady frames.
pub struct Logbook {
    root: PathBuf,
    session_file: String,
    sink: Arc<SinkHandle>,
    worker: Option<std::thread::JoinHandle<()>>,
    closed: bool,
    // Last-logged state for change-only events (all Copy or pre-owned, no per-frame allocs).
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

    /// Opens a session log in an explicit root directory (used directly by tests with temp dirs).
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

        // Check whether the previous session left a `running` marker behind.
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
        let sink = Arc::new(SinkHandle {
            start,
            home,
            tx,
            dropped: Arc::clone(&dropped),
            direct: Arc::clone(&direct),
            last_audio_err_ms: AtomicU64::new(0),
        });
        if let Ok(mut g) = GLOBAL_SINK.lock() {
            *g = Some(Arc::clone(&sink));
        }

        let worker_root = root.clone();
        let worker_running = running_path;
        let worker_direct = Arc::clone(&direct);
        let worker_dropped = Arc::clone(&dropped);
        let worker = std::thread::Builder::new()
            .name("firn-logbook".into())
            .spawn(move || {
                writer_loop(
                    rx,
                    worker_root,
                    worker_running,
                    worker_direct,
                    worker_dropped,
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
            root,
            session_file,
            sink,
            worker,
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

    /// Name of this session's log file inside `Firn/sessions/`.
    pub fn session_file(&self) -> &str {
        &self.session_file
    }

    /// Root `Firn/` folder this logbook writes into.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Milliseconds since this session started.
    pub fn elapsed_ms(&self) -> u64 {
        self.sink.elapsed_ms()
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

    /// Records a wgpu surface acquisition error or recovery (`lost`, `outdated`, `timeout`, `validation`).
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

    /// Records window focus, occlusion (hidden), and resize events.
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
            // Synchronous place/ground swap without a Loading screen (e.g. Test Hill).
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

        // 2. Run starts and restarts (resolved off-thread against `Firn/runs/`).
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

        // 4. Settings changes (fast stack struct comparison; allocates only when changed).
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

        // 7. Controller connected or disconnected (kind/style only, never Bluetooth device name!).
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
        if self.sink.tx.send(Msg::Shutdown { ms, ack: ack_tx }).is_ok() {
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

fn writer_loop(
    rx: Receiver<Msg>,
    root: PathBuf,
    running_path: PathBuf,
    direct: Arc<Mutex<DirectFile>>,
    dropped: Arc<AtomicU64>,
) {
    let mut current_run: Option<String> = None;
    let mut last_flush = Instant::now();
    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                drain_dropped(&direct, &dropped);
                if let Ok(mut d) = direct.lock() {
                    d.flush();
                }
                last_flush = Instant::now();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Ok(mut d) = direct.lock() {
                    d.flush();
                }
                break;
            }
        };
        drain_dropped(&direct, &dropped);
        match msg {
            Msg::Line { ms, text, flush } => {
                let do_flush = flush || last_flush.elapsed() >= Duration::from_millis(500);
                if let Ok(mut d) = direct.lock() {
                    d.write_raw(ms, &text, flush, do_flush);
                }
                if do_flush {
                    last_flush = Instant::now();
                }
            }
            Msg::RunStarted {
                ms,
                start,
                again,
                clean,
                place,
                drop_index,
                tick,
            } => {
                if !again || current_run.is_none() {
                    current_run = newest_run_file(&root.join("runs"));
                }
                let run_name = current_run.as_deref().unwrap_or("none");
                let mut line = String::with_capacity(112);
                let _ = write!(line, "{ms} run");
                push_kv(&mut line, "file", run_name);
                push_kv(&mut line, "start", &start.to_string());
                push_kv(&mut line, "again", &again.to_string());
                push_kv(&mut line, "clean", &clean.to_string());
                push_kv(&mut line, "place", &place);
                push_kv(&mut line, "drop", &drop_index.to_string());
                push_kv(&mut line, "tick", &tick.to_string());
                line.push('\n');
                if let Ok(mut d) = direct.lock() {
                    d.write_raw(ms, &line, false, true);
                }
                last_flush = Instant::now();
            }
            Msg::Shutdown { ms, ack } => {
                drain_dropped(&direct, &dropped);
                let end_line = format!("{ms} end reason=clean\n");
                if let Ok(mut d) = direct.lock() {
                    d.write_raw(ms, &end_line, true, true);
                }
                let _ = fs::remove_file(&running_path);
                let _ = ack.send(());
                break;
            }
        }
    }
}

fn drain_dropped(direct: &Arc<Mutex<DirectFile>>, dropped: &AtomicU64) {
    let n = dropped.swap(0, Ordering::Relaxed);
    if n > 0
        && let Ok(mut d) = direct.lock()
    {
        d.write_raw(0, &format!("0 dropped count={n}\n"), false, false);
    }
}

fn newest_run_file(runs_dir: &Path) -> Option<String> {
    let entries = fs::read_dir(runs_dir).ok()?;
    entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("run-") && n.ends_with(".csv"))
        .max()
}

fn prune_storage(root: &Path) {
    let notes_text = fs::read_to_string(root.join("notes.log")).unwrap_or_default();
    let (prot_sessions, prot_pics, prot_runs) = protected_by_notes(&notes_text, KEEP_MARKS);

    prune_dir(
        &root.join("sessions"),
        KEEP_SESSIONS.saturating_sub(1),
        &prot_sessions,
        |name| name.starts_with("session-") && name.ends_with(".log"),
    );
    prune_dir(&root.join("marks"), KEEP_MARKS, &prot_pics, |name| {
        name.starts_with("mark-") && name.ends_with(".png")
    });
    // Runs protected by the newest 200 notes are hard-linked into `marks/runs/` so
    // `runlog.rs` pruning past 40 runs never loses a noted run.
    let noted_runs_dir = root.join("marks").join("runs");
    if noted_runs_dir.exists() {
        prune_dir(&noted_runs_dir, KEEP_MARKS, &prot_runs, |name| {
            name.starts_with("run-") && name.ends_with(".csv")
        });
    }
}

fn prune_dir(
    dir: &Path,
    keep: usize,
    protected: &std::collections::BTreeSet<String>,
    accept: impl Fn(&str) -> bool,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| accept(n))
        .collect();
    names.sort();
    for old in files_to_prune(&names, keep, protected) {
        let _ = fs::remove_file(dir.join(old));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::UserSettings;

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

    fn dummy_surface() -> ([u32; 2], wgpu::PresentMode) {
        ([1280, 720], wgpu::PresentMode::Immediate)
    }

    #[test]
    fn unclean_previous_session_is_detected_and_clean_shutdown_removes_running_marker() {
        let root = temp_root("lifecycle");
        let mut session = GameSession::new_sync(UserSettings::default(), false).unwrap();

        // First session starts and crashes without calling `shutdown()`.
        let lb1 = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let first_name = lb1.session_file().to_owned();
        assert!(root.join("sessions/running").exists());
        drop(lb1);
        assert!(
            root.join("sessions/running").exists(),
            "dropping without clean shutdown must leave running marker"
        );

        // Second session detects the unclean exit, logs settings & error, and shuts down cleanly.
        let mut lb2 = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let second_path = root.join("sessions").join(lb2.session_file());
        let controls = Controls::new();
        let pace = Pace::default();
        let (win_px, present) = dummy_surface();

        session.settings.fov = 66.0;
        lb2.after_frame(
            win_px,
            present,
            &session,
            &controls,
            &pace,
            1.0 / 120.0,
            [0.002, 0.006],
        );
        lb2.surface_issue("outdated");
        error("loader", "failed to read /Users/tester/secret/world.bin");
        lb2.shutdown();

        assert!(
            !root.join("sessions/running").exists(),
            "clean shutdown must remove running marker"
        );
        let text = fs::read_to_string(&second_path).unwrap();
        assert!(text.contains("0 session "), "{text}");
        assert!(
            text.contains(&format!("0 prev_session status=unclean file={first_name}")),
            "{text}"
        );
        assert!(text.contains("setting key=fov old=57.0 new=66.0"), "{text}");
        assert!(
            text.contains("error source=surface detail=outdated"),
            "{text}"
        );
        assert!(
            text.contains("error source=loader") && !text.contains("tester"),
            "{text}"
        );
        assert!(text.contains("end reason=clean"), "{text}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn panic_record_flushes_location_and_scrubbed_backtrace_immediately() {
        let root = temp_root("panic");
        let session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let mut lb = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let path = root.join("sessions").join(lb.session_file());

        lb.sink.record_panic(
            Some(("/Users/tester/.worktrees/firn/src/shell.rs", 42, 9)),
            "GPU boom at 192.168.0.15:9000",
            "0: firn_app::shell::draw at /Users/tester/.worktrees/firn/src/shell.rs:42",
        );

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("panic "), "{text}");
        assert!(!text.contains("tester"), "{text}");
        assert!(!text.contains("192.168.0.15"), "{text}");
        assert!(
            text.contains("~/.worktrees/firn/src/shell.rs:42:9"),
            "{text}"
        );
        lb.shutdown();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn steady_frame_hook_stays_far_under_fifty_microseconds() {
        let root = temp_root("perf");
        let session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let mut lb = Logbook::open_in(root.clone(), HostInfo::read(), dummy_ctx(), &session);
        let controls = Controls::new();
        let pace = Pace::default();
        let (win_px, present) = dummy_surface();

        // Warm up once, then measure 10,000 steady frames.
        lb.after_frame(
            win_px,
            present,
            &session,
            &controls,
            &pace,
            1.0 / 120.0,
            [0.002, 0.006],
        );
        let t0 = Instant::now();
        let iters = 10_000u32;
        for _ in 0..iters {
            lb.after_frame(
                win_px,
                present,
                &session,
                &controls,
                &pace,
                1.0 / 120.0,
                [0.002, 0.006],
            );
        }
        let per_frame_ms = t0.elapsed().as_secs_f64() * 1e3 / f64::from(iters);
        lb.shutdown();
        let _ = fs::remove_dir_all(&root);
        assert!(
            per_frame_ms < 0.05,
            "expected < 0.05 ms/frame on main thread, measured {per_frame_ms:.5} ms/frame"
        );
    }
}
