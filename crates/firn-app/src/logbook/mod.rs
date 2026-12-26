//! Native session logbook: writes one file per launch in `Firn/sessions/` via a
//! bounded queue and background writer thread, polls Mac audio/power/memory state
//! (`macos`), tracks unclamped 240-frame hitches (`hitch`), and saves `F` / gamepad
//! `select` feedback notes with offscreen pictures (`note`).

pub mod format;
pub mod hitch;
pub mod macos;
pub mod note;
pub mod writer;

pub use note::handle_note_input;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::controls::{Controls, MenuActions};
use crate::game::{GameSession, Screen};
use crate::pace::Pace;
use crate::render::{Gpu, Renderer};
use crate::settings::{FileStorage, FrameRate};
use crate::ui::prompts::PadStyle;
use crate::ui::theme::UiTheme;
use format::{Watched, format_utc_ms, push_kv, screen_name, scrub_privacy};
use hitch::{
    EV_PLACE_LOADED, EV_SCREEN_CHANGED, EV_SHADER_MADE, EV_TEXTURE_RESIZED, FrameSample,
    HitchTracker,
};
use macos::{HostInfo, MacPoller};
use note::{CapturedMoment, NoteBox, NoteOutcome};
use writer::{Msg, QUEUE_CAPACITY, SinkHandle, prune_storage, writer_loop};

static GLOBAL_SINK: Mutex<Option<Arc<SinkHandle>>> = Mutex::new(None);
static PANIC_HOOK_ONCE: OnceLock<()> = OnceLock::new();
static SNOW_TILES_THIS_FRAME: AtomicU32 = AtomicU32::new(0);
static SHADERS_THIS_FRAME: AtomicU32 = AtomicU32::new(0);
static TEXTURE_RESIZED_THIS_FRAME: AtomicBool = AtomicBool::new(false);

pub fn note_snow_tile() {
    SNOW_TILES_THIS_FRAME.fetch_add(1, Ordering::Relaxed);
}

pub fn note_shader_made() {
    SHADERS_THIS_FRAME.fetch_add(1, Ordering::Relaxed);
}

pub fn note_texture_resized() {
    TEXTURE_RESIZED_THIS_FRAME.store(true, Ordering::Relaxed);
}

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

/// Flushes a subsystem error (audio, loader, wgpu) straight into the active session log.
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
    let mut line = format!("{ms} error");
    push_kv(&mut line, "source", source);
    push_kv(&mut line, "detail", &scrub_privacy(detail, sink.home.as_deref()));
    line.push('\n');
    sink.send_critical(ms, line);
}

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
        error("wgpu_device_lost", &format!("{reason:?}: {msg}"));
    });
}

#[derive(Clone, Copy)]
struct FrameTimestamps {
    enter: Instant,
    before_drawable: Instant,
    after_drawable: Instant,
    before_present: Instant,
    sim_ms: f32,
}

impl FrameTimestamps {
    fn at(now: Instant) -> Self {
        Self {
            enter: now,
            before_drawable: now,
            after_drawable: now,
            before_present: now,
            sim_ms: 0.0,
        }
    }
}

/// Allocation-free scalar key for watched session, rendering, pace, and settings fields.
type WatchedKey = (&'static str, &'static str, [u32; 2], [i32; 24]);

fn watched_key(
    session: &GameSession,
    win_px: [u32; 2],
    present: wgpu::PresentMode,
    pace_qms: i32,
    pad: bool,
) -> WatchedKey {
    let s = &session.settings;
    let p = |v: f32| (v * 100.0).round() as i32;
    let scale_pct = (session.render_cfg.scale.clamp(0.4, 1.0) * 100.0).round() as i32;
    let vals = [
        i32::from(pad),
        session.pad_style() as i32,
        scale_pct,
        pace_qms,
        present as i32,
        s.camera as i32,
        (s.fov * 10.0).round() as i32,
        s.tier as i32,
        s.frame_rate as i32,
        i32::from(s.fullscreen),
        i32::from(s.show_fps),
        s.hud as i32,
        s.ui_size as i32,
        i32::from(s.reduced_motion),
        p(s.motion_blur),
        p(s.camera_shake),
        p(s.lens_curve),
        p(s.rumble),
        p(s.look_sensitivity),
        p(s.stick_deadzone),
        s.ski as i32,
        s.skier_size as i32,
        s.weather_index as i32,
        (s.time_of_day as i32) * 1000 + p(s.volumes.master),
    ];
    (screen_name(session.screen), session.camera.mode.label(), win_px, vals)
}

fn build_watched_entries(
    session: &GameSession,
    win_px: [u32; 2],
    present: wgpu::PresentMode,
    pace_qms: i32,
    pad_connected: bool,
) -> Vec<(&'static str, &'static str, String)> {
    let s = &session.settings;
    let pct = |v: f32| format!("{:.2}", (v * 100.0).round() / 100.0);
    let scale = (session.render_cfg.scale.clamp(0.4, 1.0) * 100.0).round() / 100.0;
    let rpx = win_px.map(|n| ((n as f32 * scale) as u32).max(1));
    let pad = if !pad_connected {
        "none"
    } else if session.pad_style() == PadStyle::PlayStation {
        "PlayStation"
    } else {
        "Gamepad"
    };
    vec![
        ("screen", "to", screen_name(session.screen).into()),
        ("camera", "mode", session.camera.mode.label().into()),
        ("controller", "pad", pad.into()),
        ("picture_size", "render", format!("{}x{}@{scale:.2}", rpx[0], rpx[1])),
        ("pace", "mode", format!("{:.2}ms/{present:?}", f64::from(pace_qms) * 0.25)),
        ("setting", "tier", format!("{:?}", s.tier)),
        ("setting", "frame_rate", format!("{:?}", s.frame_rate)),
        ("setting", "fullscreen", s.fullscreen.to_string()),
        ("setting", "show_fps", s.show_fps.to_string()),
        ("setting", "camera", format!("{:?}", s.camera)),
        ("setting", "fov", format!("{:.1}", s.fov)),
        ("setting", "motion_blur", pct(s.motion_blur)),
        ("setting", "camera_shake", pct(s.camera_shake)),
        ("setting", "lens_curve", pct(s.lens_curve)),
        ("setting", "reduced_motion", s.reduced_motion.to_string()),
        ("setting", "hud", format!("{:?}", s.hud)),
        ("setting", "ui_size", format!("{:?}", s.ui_size)),
        ("setting", "rumble", pct(s.rumble)),
        ("setting", "look_sensitivity", pct(s.look_sensitivity)),
        ("setting", "stick_deadzone", pct(s.stick_deadzone)),
        ("setting", "ski", format!("{:?}", s.ski)),
        ("setting", "skier_size", format!("{:?}", s.skier_size)),
        ("setting", "time_of_day", format!("{:?}", s.time_of_day)),
        ("setting", "weather_index", s.weather_index.to_string()),
        ("setting", "vol_master", pct(s.volumes.master)),
    ]
}

fn pace_quarter_ms(frame_rate: FrameRate, pace: &Pace, refresh_s: f64) -> i32 {
    let room_s = match frame_rate {
        FrameRate::Unlimited => 0.0,
        FrameRate::Sixty => (1.0 / 60.0_f64).max(refresh_s),
        FrameRate::Display => pace.room(refresh_s),
    };
    (room_s * 4000.0).round() as i32
}

/// Main-thread state tracker for one game session. Zero per-frame allocations on steady frames.
pub struct Logbook {
    session_file: String,
    sink: Arc<SinkHandle>,
    worker: Option<std::thread::JoinHandle<()>>,
    poller: Option<MacPoller>,
    hitches: HitchTracker,
    watched: Watched,
    prev_key: WatchedKey,
    pub note: NoteBox,
    frame_no: u64,
    prev_frame_end: Option<Instant>,
    stamps: FrameTimestamps,
    pending_events: u8,
    prev_sim_tick: u64,
    prev_screen: Screen,
    prev_ground: u64,
    load_started_ms: u64,
    prev_ride_start: u64,
    prev_ride_frame: u64,
    prev_window_px: [u32; 2],
    prev_surface_issue: Option<&'static str>,
}

impl Logbook {
    pub fn open_windowed(
        storage: &FileStorage,
        window: &winit::window::Window,
        cfg: &wgpu::SurfaceConfiguration,
        gpu: &Gpu,
        session: &GameSession,
        refresh_s: f64,
    ) -> Self {
        let screen_px = window.current_monitor().map(|m| [m.size().width, m.size().height]);
        let hz = if refresh_s > 0.0 { 1.0 / refresh_s } else { 0.0 };
        let fs = window.fullscreen().is_some() || session.settings.fullscreen;
        Self::open_in(
            storage.root().to_path_buf(),
            session,
            [cfg.width, cfg.height],
            screen_px,
            hz,
            window.scale_factor(),
            fs,
            cfg.present_mode,
            &format!("{:?}", gpu.adapter.get_info().backend),
        )
    }

    pub fn open_in(
        root: PathBuf,
        session: &GameSession,
        window_px: [u32; 2],
        screen_px: Option<[u32; 2]>,
        refresh_hz: f64,
        scale_factor: f64,
        fullscreen: bool,
        present_mode: wgpu::PresentMode,
        gpu_backend: &str,
    ) -> Self {
        install_panic_hook();
        let host = HostInfo::read();
        let start = Instant::now();
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let home = std::env::var("HOME").ok();

        let sessions_dir = root.join("sessions");
        let _ = fs::create_dir_all(&sessions_dir);
        let _ = fs::create_dir_all(root.join("marks"));

        let running_path = sessions_dir.join("running");
        let prev_unclean = fs::read_to_string(&running_path)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        prune_storage(&root, true);

        let mut session_file = format!("session-{unix_ms}.log");
        let mut session_path = sessions_dir.join(&session_file);
        for suffix in 1..1000u32 {
            if !session_path.exists() {
                break;
            }
            session_file = format!("session-{unix_ms}-{suffix}.log");
            session_path = sessions_dir.join(&session_file);
        }
        let _ = fs::write(&running_path, format!("{session_file}\n"));

        let init_room_s = if refresh_hz > 0.0 { 1.0 / refresh_hz } else { 1.0 / 120.0 };
        let init_qms = pace_quarter_ms(session.settings.frame_rate, &Pace::default(), init_room_s);
        let watched = Watched::new(build_watched_entries(session, window_px, present_mode, init_qms, false));
        let prev_key = watched_key(session, window_px, present_mode, init_qms, false);

        let mut head = format!(
            "0 session wall={} unix_ms={unix_ms} file={session_file} version={} ram_mb={} window={}x{} window_scale={scale_factor:.2} window_fullscreen={fullscreen} present={present_mode:?} render_scale={:.3} dynamic={} drop={}",
            format_utc_ms(unix_ms),
            env!("CARGO_PKG_VERSION"),
            host.ram_mb,
            window_px[0],
            window_px[1],
            session.render_cfg.scale,
            session.render_cfg.dynamic,
            session.settings.drop_index,
        );
        if let Some([sw, sh]) = screen_px {
            let _ = write!(head, " screen={sw}x{sh}");
        }
        if refresh_hz > 0.0 {
            let _ = write!(head, " refresh_hz={refresh_hz:.1}");
        }
        for (k, v) in [
            ("bundle_version", host.bundle_version.as_str()),
            ("commit", host.bundle_commit.as_str()),
            ("os", host.os_version.as_str()),
            ("model", host.model.as_str()),
            ("chip", host.chip.as_str()),
            ("gpu_backend", gpu_backend),
            ("place", session.settings.place.as_str()),
        ] {
            push_kv(&mut head, k, v);
        }
        watched.write_kind("setting", &mut head);
        head.push('\n');
        if let Some(prev) = prev_unclean {
            let _ = write!(head, "0 prev_session status=unclean");
            push_kv(&mut head, "file", &scrub_privacy(&prev, home.as_deref()));
            head.push('\n');
        }
        let _ = writeln!(head, "0 screen key=to value={}", screen_name(session.screen));

        let mut file = File::create(&session_path).ok().map(|f| BufWriter::with_capacity(32 * 1024, f));
        let mut init_bytes = 0usize;
        if let Some(out) = file.as_mut()
            && out.write_all(head.as_bytes()).is_ok()
        {
            init_bytes = head.len();
            let _ = out.flush();
        }

        let (tx, rx) = mpsc::sync_channel::<Msg>(QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_home = home.clone();
        let sink = Arc::new(SinkHandle {
            start,
            unix_start_ms: unix_ms,
            session_path,
            home,
            tx,
            dropped: Arc::clone(&dropped),
            last_audio_err_ms: AtomicU64::new(0),
        });
        if let Ok(mut g) = GLOBAL_SINK.lock() {
            *g = Some(Arc::clone(&sink));
        }

        let worker_dropped = Arc::clone(&dropped);
        let worker = std::thread::Builder::new()
            .name("firn-logbook".into())
            .spawn(move || writer_loop(rx, root, running_path, file, init_bytes, worker_dropped, worker_home))
            .ok();

        let (poller_sink, clock_sink) = (Arc::clone(&sink), Arc::clone(&sink));
        let poller = Some(MacPoller::spawn(
            move |ms, line| poller_sink.send_normal(ms, line),
            move || clock_sink.elapsed_ms(),
        ));

        let mut lb = Self {
            session_file,
            sink,
            worker,
            poller,
            hitches: HitchTracker::new((init_room_s * 1e3) as f32),
            watched,
            prev_key,
            note: NoteBox::default(),
            frame_no: 0,
            prev_frame_end: None,
            stamps: FrameTimestamps::at(start),
            pending_events: 0,
            prev_sim_tick: session.last_snapshot.tick,
            prev_screen: session.screen,
            prev_ground: session.ride.ground(),
            load_started_ms: 0,
            prev_ride_start: 0,
            prev_ride_frame: 0,
            prev_window_px: window_px,
            prev_surface_issue: None,
        };
        lb.begin_frame();
        lb
    }

    pub fn session_file(&self) -> &str {
        &self.session_file
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.sink.elapsed_ms()
    }

    pub fn begin_frame(&mut self) {
        self.stamps = FrameTimestamps::at(Instant::now());
        SNOW_TILES_THIS_FRAME.store(0, Ordering::Relaxed);
        SHADERS_THIS_FRAME.store(0, Ordering::Relaxed);
        TEXTURE_RESIZED_THIS_FRAME.store(false, Ordering::Relaxed);
    }

    pub fn before_drawable(&mut self) {
        let now = Instant::now();
        self.stamps.before_drawable = now;
        self.stamps.after_drawable = now;
    }

    pub fn note_sim_ms(&mut self, sim_ms: f32) {
        self.stamps.sim_ms = sim_ms.max(0.0);
    }

    pub fn before_present(&mut self) {
        self.stamps.before_present = Instant::now();
    }

    pub fn begin_note(&mut self, game: &GameSession, window_px: [u32; 2], refresh_s: f64) {
        if self.note.is_open() {
            return;
        }
        let ms = self.elapsed_ms();
        let moment = CapturedMoment::capture(
            ms,
            self.sink.now_unix_ms(),
            &self.session_file,
            game,
            window_px,
            refresh_s,
            self.hitches.slow_10s_summary(ms),
        );
        self.note.open(moment);
    }

    pub fn show_note_overlay(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        gpu: Option<&Gpu>,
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
                let picture = self.note.take_picture(gpu);
                let _ = self.sink.tx.send(Msg::SaveNote { moment, picture, text });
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

    pub fn flush_sync(&self) {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self.sink.tx.send(Msg::Flush { ack: ack_tx }).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(3));
        }
    }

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
        if self.prev_surface_issue != Some(issue) {
            self.prev_surface_issue = Some(issue);
            let ms = self.elapsed_ms();
            self.sink.send_critical(ms, format!("{ms} error source=surface detail={issue}\n"));
        }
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
            WindowEvent::Focused(f) => self.sink.send_normal(
                ms,
                format!("{ms} window state={}\n", if *f { "focused" } else { "unfocused" }),
            ),
            WindowEvent::Occluded(occ) => self.sink.send_normal(
                ms,
                format!("{ms} window state={}\n", if *occ { "hidden" } else { "visible" }),
            ),
            WindowEvent::Resized(size) => {
                let px = [size.width.max(1), size.height.max(1)];
                if px != self.prev_window_px {
                    self.prev_window_px = px;
                    self.pending_events |= EV_TEXTURE_RESIZED;
                    let fs = window.fullscreen().is_some() || fullscreen;
                    self.sink.send_normal(
                        ms,
                        format!(
                            "{ms} window state=resized size={}x{} scale={:.2} fullscreen={fs}\n",
                            px[0], px[1], window.scale_factor()
                        ),
                    );
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let s = window.inner_size();
                self.pending_events |= EV_TEXTURE_RESIZED;
                self.sink.send_normal(
                    ms,
                    format!("{ms} window state=scale_changed size={}x{} scale={scale_factor:.2}\n", s.width, s.height),
                );
            }
            _ => {}
        }
    }

    /// Single per-frame hook called from `shell.rs`. Zero heap allocations on steady frames.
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

        let mut frame_events = std::mem::take(&mut self.pending_events);
        if SHADERS_THIS_FRAME.swap(0, Ordering::Relaxed) > 0 {
            frame_events |= EV_SHADER_MADE;
        }
        if TEXTURE_RESIZED_THIS_FRAME.swap(false, Ordering::Relaxed) {
            frame_events |= EV_TEXTURE_RESIZED;
        }
        let snow_tiles = SNOW_TILES_THIS_FRAME.swap(0, Ordering::Relaxed).min(u32::from(u16::MAX)) as u16;

        let (from, to) = (self.prev_screen, session.screen);
        if to != from {
            frame_events |= EV_SCREEN_CHANGED;
            if matches!(to, Screen::Loading { .. }) && !matches!(from, Screen::Loading { .. }) {
                self.load_started_ms = ms;
            }
            if matches!(from, Screen::Loading { .. }) && !matches!(to, Screen::Loading { .. }) {
                frame_events |= EV_PLACE_LOADED;
                if session.load_error().is_none() {
                    self.emit_place(ms, session, ms.saturating_sub(self.load_started_ms));
                }
                self.prev_ground = session.ride.ground();
            }
            self.prev_screen = to;
        } else if session.ride.ground() != self.prev_ground && !matches!(to, Screen::Loading { .. }) {
            self.prev_ground = session.ride.ground();
            frame_events |= EV_PLACE_LOADED;
            self.emit_place(ms, session, 0);
        }

        let pad = controls.gamepad_connected() || session.controller_name().is_some();
        let qms = pace_quarter_ms(session.settings.frame_rate, pace, refresh_s);
        let key = watched_key(session, win_px, present_mode, qms, pad);
        if key != self.prev_key {
            self.prev_key = key;
            let mut diff_out = String::new();
            self.watched.diff(
                ms,
                build_watched_entries(session, win_px, present_mode, qms, pad),
                &mut diff_out,
            );
            if !diff_out.is_empty() {
                self.sink.send_normal(ms, diff_out);
            }
        }

        if session.screen == Screen::Skiing && !session.ride.is_playing_back() {
            let (start, _, again) = session.ride.start();
            let advanced = std::mem::replace(&mut self.prev_ride_frame, session.ride.frame())
                != session.ride.frame();
            if start != self.prev_ride_start && advanced {
                self.prev_ride_start = start;
                let mut tail = format!(
                    "start={start} again={again} clean={} drop={} tick={}",
                    session.ride.clean(),
                    session.settings.drop_index,
                    session.last_snapshot.tick,
                );
                push_kv(&mut tail, "place", session.ride.place());
                let _ = self.sink.tx.try_send(Msg::RunStarted { ms, again, tail });
            }
        }

        let tick = session.last_snapshot.tick;
        let sim_ticks = if tick >= self.prev_sim_tick && tick - self.prev_sim_tick <= 250 {
            (tick - self.prev_sim_tick) as u16
        } else {
            0
        };
        self.prev_sim_tick = tick;

        if let Some(prev_end) = self.prev_frame_end.replace(t_end) {
            self.frame_no += 1;
            let span = |a: Instant, b: Instant| {
                b.checked_duration_since(a).map_or(0.0, |d| d.as_secs_f32() * 1e3)
            };
            let pre_draw = span(prev_end, self.stamps.enter);
            let pre_tex = span(self.stamps.enter, self.stamps.before_drawable);
            let (event_loop_ms, pace_sleep_ms) = if session.settings.frame_rate == FrameRate::Unlimited {
                (pre_draw + pre_tex, 0.0)
            } else {
                (pre_draw, pre_tex)
            };
            let [skier_ms, upload_ms, encode_ms, submit_ms] =
                if matches!(session.screen, Screen::Loading { .. } | Screen::Places) {
                    [0.0; 4]
                } else {
                    renderer.stage_ms
                };
            let draw_cpu = span(self.stamps.after_drawable, self.stamps.before_present);
            let sim_ms = self.stamps.sim_ms;
            let other_cpu_ms = (draw_cpu - (sim_ms + skier_ms + upload_ms + encode_ms + submit_ms)).max(0.0);
            let passes = renderer.timer.as_ref().and_then(|t| t.sample());
            let scale_milli = (session.render_cfg.scale.clamp(0.4, 1.0) * 1000.0).round() as u16;

            if let Some(line) = self.hitches.observe(FrameSample {
                frame_no: self.frame_no,
                at_ms: ms,
                run_tick: tick,
                real_ms: span(prev_end, t_end),
                event_loop_ms,
                pace_sleep_ms,
                drawable_wait_ms: span(self.stamps.before_drawable, self.stamps.after_drawable),
                sim_ticks,
                sim_ms,
                skier_ms,
                upload_ms,
                encode_ms,
                submit_ms,
                other_cpu_ms,
                present_ms: span(self.stamps.before_present, t_end),
                gpu_ms: (work_s[1] * 1e3) as f32,
                has_passes: passes.is_some(),
                passes_ms: passes.unwrap_or([0.0; 20]),
                scale_milli,
                snow_tiles,
                events: frame_events,
            }) {
                self.sink.send_normal(ms, line);
            }
        }
    }

    fn emit_place(&self, ms: u64, session: &GameSession, load_ms: u64) {
        let mut line = format!("{ms} place drop={} load_ms={load_ms}", session.settings.drop_index);
        push_kv(&mut line, "id", session.ride.place());
        push_kv(&mut line, "weather", &session.active_weather().name);
        line.push('\n');
        self.sink.send_normal(ms, line);
    }

    pub fn shutdown(&mut self) {
        let Some(w) = self.worker.take() else { return };
        if let Some(mut p) = self.poller.take() {
            p.stop();
        }
        let ms = self.elapsed_ms();
        if let Some(line) = self.hitches.finish(ms) {
            self.sink.send_normal(ms, line);
        }
        let omitted_hitches = self.hitches.omitted_total();
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self.sink.tx.send(Msg::Shutdown { ms, omitted_hitches, ack: ack_tx }).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
        let _ = w.join();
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

    fn open_test_logbook(tag: &str, session: &GameSession) -> (PathBuf, Logbook) {
        let dir = std::env::temp_dir().join(format!(
            "firn-logbook-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let lb = Logbook::open_in(
            dir.clone(),
            session,
            [1280, 720],
            Some([3024, 1964]),
            120.0,
            2.0,
            true,
            wgpu::PresentMode::Immediate,
            "Metal",
        );
        (dir, lb)
    }

    #[test]
    fn note_box_keeps_moment_blocks_key_leaks_and_survives_crash() {
        let mut session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        session.apply_command(crate::game::UiCommand::DropTestHill);
        session.step_frame(
            0.02,
            InputFrame::from_axes(0.3, 0.0, 0.4, 0.0, Buttons::default()),
            DVec2::ZERO,
            MenuActions::default(),
        );
        let (frozen_tick, frozen_com) = (session.ride.snapshot().tick, session.ride.snapshot().com);
        let (root, mut lb) = open_test_logbook("note", &session);
        let mut controls = Controls::new();
        let theme = UiTheme::default();
        let ctx = egui::Context::default();

        // Measure steady-frame main-thread cost across 3 paired runs of 20,000 frames (< 0.05 ms).
        let mut runs_us = [0.0f64; 3];
        let mut guard = 0i32;
        for slot in &mut runs_us {
            let t0 = Instant::now();
            for i in 0..20_000u32 {
                lb.begin_frame();
                lb.before_drawable();
                lb.note_sim_ms(0.8);
                lb.before_present();
                guard ^= watched_key(&session, [1280, 720], wgpu::PresentMode::Immediate, 0, false).3[0];
                let _ = lb.hitches.observe(FrameSample {
                    frame_no: u64::from(i + 1),
                    at_ms: u64::from(i) * 8,
                    real_ms: 8.33,
                    sim_ms: 0.8,
                    gpu_ms: 6.8,
                    ..Default::default()
                });
            }
            *slot = t0.elapsed().as_secs_f64() * 1e6 / 20_000.0;
        }
        let mean_ms = (runs_us.iter().sum::<f64>() / 3.0) * 1e-3;
        println!(
            "steady main-thread cost (3 x 20000 frames, guard={guard}): {:.4}, {:.4}, {:.4} us (mean {:.5} ms)",
            runs_us[0], runs_us[1], runs_us[2], mean_ms
        );
        assert!(mean_ms < 0.05, "steady frame cost {mean_ms:.5} ms >= 0.05 ms");

        controls.key_event(KeyCode::KeyF, true);
        let (_, _, mut actions) = controls.poll_frame(0.016, Default::default());
        assert!(actions.feedback);
        let _ = handle_note_input(&mut lb, &mut session, &mut controls, &mut actions, [1280, 720], 1.0 / 120.0);
        assert!(lb.note.is_open() && session.note_open);

        let rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0)));
        let _ = ctx.run_pass(
            egui::RawInput { screen_rect: rect, events: vec![egui::Event::Text("f".into())], ..Default::default() },
            |c| assert!(!lb.show_note_overlay(c, &theme, None, &mut session, None, None)),
        );

        let keys = [
            KeyCode::KeyS, KeyCode::KeyD, KeyCode::KeyR, KeyCode::KeyP, KeyCode::KeyC,
            KeyCode::KeyV, KeyCode::KeyO, KeyCode::KeyF, KeyCode::Space, KeyCode::Enter,
        ];
        for k in keys {
            controls.key_event(k, true);
        }
        let note_msg = "sdrpcvof tip caught — élan 🎿";
        let mut closed = false;
        let _ = ctx.run_pass(
            egui::RawInput {
                screen_rect: rect,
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
            },
            |c| closed = lb.show_note_overlay(c, &theme, None, &mut session, None, None),
        );
        assert!(closed && !lb.note.is_open() && !session.note_open);
        controls.disarm_after_modal();

        for k in [KeyCode::Enter, KeyCode::Space, KeyCode::KeyR, KeyCode::KeyS, KeyCode::KeyD] {
            controls.key_event(k, true);
        }
        let (post_frame, _, post_actions) = controls.poll_frame(0.016, Default::default());
        assert_eq!(post_frame, InputFrame::default());
        assert_eq!(post_actions, MenuActions::default());
        assert_eq!(session.ride.snapshot().tick, frozen_tick);
        assert_eq!(session.ride.snapshot().com, frozen_com);

        lb.flush_sync();
        let noted_session = lb.session_file().to_owned();
        drop(lb);

        let notes_log = fs::read_to_string(root.join("notes.log")).unwrap();
        assert!(
            notes_log.contains(note_msg)
                && !notes_log.contains("fsdrpcvof")
                && notes_log.contains(&format!("tick={frozen_tick}")),
            "{notes_log}"
        );
        assert!(format::protected_by_notes(&notes_log, format::KEEP_MARKS).0.contains(&noted_session));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn privacy_scrubs_user_paths_and_marks_unclean_crash() {
        let session = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let (root, lb1) = open_test_logbook("privacy", &session);
        let first_name = lb1.session_file().to_owned();
        lb1.sink.record_panic(
            Some(("/Users/tester/.worktrees/firn/src/shell.rs", 42, 9)),
            "failed reading /home/alice/Firn/world.bin",
            "0: firn_app::shell::draw at /Users/tester/.worktrees/firn/src/shell.rs:42",
        );
        lb1.flush_sync();
        drop(lb1);

        let mut lb2 = Logbook::open_in(
            root.clone(),
            &session,
            [1280, 720],
            None,
            120.0,
            1.0,
            false,
            wgpu::PresentMode::Immediate,
            "Metal",
        );
        let second_path = root.join("sessions").join(lb2.session_file());
        lb2.shutdown();

        let first_text = fs::read_to_string(root.join("sessions").join(&first_name)).unwrap();
        assert!(
            first_text.contains("panic ")
                && first_text.contains("~/.worktrees/firn/src/shell.rs:42:9")
                && !first_text.contains("tester")
                && !first_text.contains("alice"),
            "{first_text}"
        );
        let second_text = fs::read_to_string(&second_path).unwrap();
        assert!(second_text.contains(&format!("0 prev_session status=unclean file={first_name}")));
        let _ = fs::remove_dir_all(&root);
    }
}
