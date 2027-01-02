//! Native session diagnostics. The shell supplies the same Report as the run log.
mod format;
mod hitch;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::host;
#[cfg(target_os = "macos")]
pub use macos::saves_power;
mod note;
#[cfg(test)]
mod tests;
mod writer;

use crate::{
    game::{GameSession, Screen},
    render::Renderer,
    settings::FileStorage,
};
use format::{Changes, screen_name};
use hitch::Frame;
use std::{
    path::PathBuf,
    sync::{
        Arc, Once,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::Instant,
};
pub(crate) use writer::unix_ms;
use writer::{Msg, Sink};

static TILES: AtomicU32 = AtomicU32::new(0);
static SHADERS: AtomicU32 = AtomicU32::new(0);
static RESIZED: AtomicBool = AtomicBool::new(false);

pub fn note_snow_tile() {
    TILES.fetch_add(1, Relaxed);
}
pub fn note_shader_made() {
    SHADERS.fetch_add(1, Relaxed);
}
pub fn note_texture_resized() {
    RESIZED.store(true, Relaxed);
}

// Vendor error strings can include device names, paths and peers. Log only our category.
pub fn error(source: &str) {
    crate::reports::note_fault(source);
    writer::event(&format!("error source={source}"), false);
}

pub fn prepared(ms: f64) {
    writer::event(&format!("place_upload ms={ms:.2}"), false);
}

/// Another hour was shown once the ground was ready for it, this long after it was chosen.
pub fn relit(ms: f64, frames: u32) {
    writer::event(&format!("relit ms={ms:.2} frames={frames}"), false);
}

/// A stream plays at `rate` samples a second. It opens again when the device changes.
pub fn audio_open(elapsed: std::time::Duration, retries: u32, rate: u32) {
    let ms = elapsed.as_secs_f64() * 1e3;
    writer::event(
        &format!("audio_open ms={ms:.2} retries={retries} rate={rate}"),
        false,
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub fn audio_started(channel: &'static str, retries: u32, rate: u32) {
    writer::event(
        &format!("audio_started channel={channel} retries={retries} rate={rate}"),
        false,
    );
}

/// A landing or a fall in Afterglow, in numbers only.
#[cfg(not(target_arch = "wasm32"))]
pub fn afterglow(line: &str) {
    writer::event(line, false);
}

/// Which computer this is, as far as the standard library knows.
#[cfg(not(target_os = "macos"))]
pub fn host() -> String {
    format!(
        " commit={} os={} arch={} threads={}",
        option_env!("FIRN_COMMIT").unwrap_or("unbundled"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, usize::from)
    )
}

/// The graphics card and its driver. A Mac has the one of its chip, which `host` names.
pub fn graphics(adapter: &wgpu::Adapter) -> String {
    if cfg!(target_os = "macos") {
        return String::new();
    }
    let i = adapter.get_info();
    let word = |text: String| text.replace(' ', "_");
    format!("gpu={} driver={} ", word(i.name), word(i.driver_info))
}

/// An outfit that the skier cannot have, each once in a session, or that nobody comes to
/// make any.
pub fn no_outfit(outfit: &str) {
    writer::event(&format!("error source=outfit {outfit}"), false);
}

pub fn attach_wgpu(device: &wgpu::Device) {
    let seen = std::sync::Mutex::new(std::collections::HashSet::new());
    device.on_uncaptured_error(Arc::new(move |e| {
        let source = match &e {
            wgpu::Error::OutOfMemory { .. } => "wgpu_oom",
            wgpu::Error::Validation { .. } => "wgpu_validation",
            wgpu::Error::Internal { .. } => "wgpu_internal",
        };
        let text = e.to_string();
        if seen.lock().unwrap().insert(text.clone()) {
            log::error!("{text}");
            let detail = format::private_text(&text);
            writer::event(&format!("error source={source} text={detail:?}"), false);
            crate::reports::note_fault(source);
        }
    }));
    device.set_device_lost_callback(|_, _| error("wgpu_device_lost"));
}

pub fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let frames = stack(&std::backtrace::Backtrace::force_capture());
            let at = info.location().map(|l| {
                let path = l.file().replace('\\', "/");
                let file = path.rsplit_once("/src/").map_or_else(
                    || path.rsplit('/').next().unwrap_or(""),
                    |(_, source)| source,
                );
                format!("{file}:{}", l.line())
            });
            let line = format!("panic at={at:?} stack={frames:?}");
            if !writer::event(&line, true) {
                #[cfg(not(target_os = "macos"))]
                crate::trouble::keep(&line);
            }
            prev(info);
        }));
    });
}

/// The functions of the game that were at work, the last one first. A game packed for
/// Windows does not know their names. There it is how far each is from `firn_app::run`,
/// and `packaging/windows/names.ps1` finds the names.
fn stack(trace: &std::backtrace::Backtrace) -> Vec<String> {
    let short = trace.to_string();
    let names = (short.lines())
        .filter_map(|l| Some(l.trim().split_once(": ")?.1))
        .filter(|name| name.starts_with("firn_"));
    let names: Vec<_> = names.take(16).map(str::to_owned).collect();
    if !cfg!(windows) || !names.is_empty() {
        return names;
    }
    let run = crate::run as fn() -> Result<(), String> as usize;
    let long = format!("{trace:#}");
    (long.lines())
        .filter_map(|l| l.trim().split_once(": ")?.1.trim().strip_prefix("0x"))
        .filter_map(|l| usize::from_str_radix(l.split(' ').next()?, 16).ok())
        .map(|at| at.wrapping_sub(run) as isize)
        // Libraries of the system are much further away.
        .filter(|far| far.unsigned_abs() < 1 << 28)
        .map(|far| {
            format!(
                "{}{:#x}",
                if far < 0 { '-' } else { '+' },
                far.unsigned_abs()
            )
        })
        .take(48)
        .collect()
}

pub struct Logbook {
    sink: Arc<Sink>,
    writer: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_os = "macos")]
    poll: Option<macos::Poll>,
    pub note: Option<Box<note::Note>>,
    saved: std::collections::VecDeque<(Box<note::Note>, std::sync::mpsc::Receiver<bool>)>,
    /// Whether a saved note is also sent.
    pub(crate) sends: bool,
    /// Notes that are saved, for the reporter to take.
    pub(crate) noted: Vec<crate::reports::Noted>,
    changes: Changes,
    recording: (u64, Option<u128>),
    ground: u64,
    loading: Option<u64>,
    previous: Frame,
    acquired: Option<u64>,
    clock: Instant,
    sleep: f32,
    wait: f32,
    pub input_ms: f32,
}

impl Logbook {
    pub(crate) fn session_stamp(&self) -> u64 {
        self.sink.unix
    }

    pub fn open_windowed(
        storage: &FileStorage,
        window: &winit::window::Window,
        adapter: &wgpu::Adapter,
        cfg: &wgpu::SurfaceConfiguration,
        session: &GameSession,
        refresh: f64,
    ) -> Self {
        let screen = window
            .current_monitor()
            .map(|m| m.size())
            .unwrap_or_default();
        let header = format!(
            "{}screen={}x{} refresh_hz={:.2} window={}x{} scale={} present={:?} latency={}",
            graphics(adapter),
            screen.width,
            screen.height,
            refresh.recip(),
            cfg.width,
            cfg.height,
            window.scale_factor(),
            cfg.present_mode,
            cfg.desired_maximum_frame_latency
        );
        Self::open(storage.root().to_owned(), session, header)
    }

    pub(crate) fn open(root: PathBuf, game: &GameSession, header: String) -> Self {
        install_panic_hook();
        let shaders = SHADERS.swap(0, Relaxed);
        let header = format!("{header}{} startup_shaders={shaders}", host());
        let (sink, writer) = Sink::start(root, header);
        let mut book = Self {
            #[cfg(target_os = "macos")]
            poll: Some(macos::Poll::start(sink.clone())),
            sink,
            writer: Some(writer),
            note: None,
            saved: Default::default(),
            noted: Vec::new(),
            sends: false,
            changes: Changes::default(),
            recording: (0, None),
            ground: 0,
            loading: None,
            previous: Frame::default(),
            acquired: None,
            clock: Instant::now(),
            wait: 0.,
            input_ms: 0.,
            sleep: 0.,
        };
        book.watch(game, false);
        book
    }

    fn watch(&mut self, game: &GameSession, pad: bool) {
        let ms = self.sink.ms();
        let s = &game.settings;
        let table = &mut self.changes;
        macro_rules! watch {
            ($($key:ident = $value:expr),* $(,)?) => {
                $(table.set(ms,stringify!($key),format_args!("{:?}",$value));)*
            };
        }
        table.set(ms, "screen", format_args!("{}", screen_name(game.screen)));
        watch!(
            camera = game.camera.mode,
            controller = pad,
            tier = s.picture.tier,
            graphics = s.picture.graphics,
            resolution = s.picture.resolution,
            frame_rate = s.window.frame_rate,
            vsync = s.window.vsync,
            fullscreen = s.window.fullscreen,
            show_fps = s.ui.show_fps,
            preset = s.view.camera,
            fov = s.view.fov,
            motion_blur = s.view.motion_blur,
            camera_shake = s.view.camera_shake,
            lens_curve = s.view.lens_curve,
            lens_snow = s.view.lens_snow,
            reduced_motion = s.ui.reduced_motion,
            hud = s.ui.hud,
            ui_size = s.ui.ui_size,
            units = s.ui.units,
            button_hints = s.ui.button_hints,
            rumble = s.haptics.rumble,
            look_sensitivity = s.controls.look_sensitivity,
            invert_x = s.controls.invert_look_x,
            invert_y = s.controls.invert_look_y,
            stick_deadzone = s.controls.stick_deadzone,
            ski_controls = s.controls.ski_controls,
            adaptive_triggers = s.haptics.adaptive_triggers,
            ski = s.ski,
            sun = s.run.time_of_day,
            weather = s.run.weather_index,
            master = s.volumes.master,
            snow = s.volumes.snow,
            wind = s.volumes.wind,
            ambience = s.volumes.ambience,
            ui = s.volumes.ui,
        );
        if let Some(p) = game.pacing {
            table.set(ms, "scale", format_args!("{:.3}", p.size));
            table.set(ms, "room_ms", format_args!("{:.2}", p.room * 1e3));
            table.set(
                ms,
                "refresh_hz",
                format_args!("{:.2}", p.goal.refresh.recip()),
            );
            table.set(ms, "waits_for_screen", format_args!("{}", p.goal.sync));
        }
        table.send(&self.sink);
        if matches!(game.screen, Screen::Loading { .. }) {
            self.loading.get_or_insert(ms);
        } else if self.loading.is_some() || self.ground != game.ride.ground() {
            self.ground = game.ride.ground();
            let elapsed = ms - self.loading.take().unwrap_or(ms);
            let [_, upload, encode, submit] = self.previous.stages;
            self.sink.send(Msg::Line(format!(
                "{ms} place id={} drop={} load_ms={elapsed} upload_ms={upload:.2} encode_ms={encode:.2} submit_ms={submit:.2}\n",
                game.ride.place(),
                s.run.drop_index
            )));
        }
    }

    /// A late menu action can change the ride after this frame's run log
    /// was written. Never infer a file from the time of that transition.
    pub fn watch_run(&mut self, game: &GameSession, runs: &crate::runlog::RunLog) {
        // Stop Play can happen on Pause, before another skiing frame.
        let tape = game.ride.began_with_playback();
        if game.screen != Screen::Skiing && !tape {
            return;
        }
        let (start, _, again) = game.ride.start();
        let stamp = if tape { None } else { runs.recording(start) };
        if self.recording == (start, stamp) {
            return;
        }
        let (_, previous) = std::mem::replace(&mut self.recording, (start, stamp));
        if stamp.is_none() && previous.is_none() {
            return;
        }
        self.sink.send(Msg::Run(
            self.sink.ms(),
            stamp,
            format!(
                "place={} drop={} again={again} tick={}",
                game.ride.place(),
                game.settings.run.drop_index,
                game.last_snapshot.tick
            ),
        ));
    }

    pub fn before_drawable(&mut self, sleep: f64) {
        self.clock = Instant::now();
        self.sleep = (sleep * 1e3) as f32;
    }
    pub fn note_surface(&mut self, res: &wgpu::CurrentSurfaceTexture) {
        use wgpu::CurrentSurfaceTexture::*;
        self.wait = self.clock.elapsed().as_secs_f32() * 1e3;
        self.acquired = Some(self.sink.ms());
        error(match res {
            Success(_) | Occluded => return,
            Suboptimal(_) => "surface_suboptimal",
            Lost => "surface_lost",
            Outdated => "surface_outdated",
            Timeout => "surface_timeout",
            Validation => "surface_validation",
        });
    }
    pub fn before_present(&mut self) {
        self.clock = Instant::now();
    }

    pub fn after_frame(&mut self, game: &GameSession, pad: bool, renderer: &Renderer, sim: f32) {
        let present = self
            .acquired
            .map_or(0., |_| self.clock.elapsed().as_secs_f32() * 1e3);
        let (stages, ground) = if game.covers_run() {
            ([0.; 4], [0.; 2])
        } else {
            (renderer.stage_ms, renderer.ground_ms)
        };
        let passes = renderer
            .timer
            .as_ref()
            .and_then(|t| t.sample())
            .map(|p| (crate::timing::NAMES.as_slice(), p));
        self.record(
            game,
            pad,
            Frame {
                sim,
                input: self.input_ms,
                present,
                stages,
                ground,
                passes,
                ..Default::default()
            },
        );
    }

    // Report spans the previous CPU frame and this acquisition. Keep their clocks aligned.
    fn record(&mut self, game: &GameSession, pad: bool, mut next: Frame) {
        let acquired = self.acquired.take();
        let ms = acquired.unwrap_or_else(|| self.sink.ms());
        next.tick = game.last_snapshot.tick;
        next.ticks = next.tick.saturating_sub(self.previous.tick);
        next.tiles = TILES.swap(0, Relaxed);
        next.resized = RESIZED.swap(false, Relaxed);
        if let Some(p) = game.pacing
            && p.frame > 0.
            && p.work[0] > 0.
        {
            let f = Frame {
                ms,
                real: (p.frame * 1e3) as f32,
                refresh: (p.goal.refresh * 1e3) as f32,
                wait: self.wait,
                sleep: self.sleep,
                work: p.work.map(|v| (v * 1e3) as f32),
                ..if acquired.is_some() {
                    self.previous
                } else {
                    next
                }
            };
            self.sink.send(Msg::Frame(f));
        }
        self.previous = next;
        self.watch(game, pad);
    }

    pub fn window_event(&self, event: &winit::event::WindowEvent) {
        use winit::event::WindowEvent::*;
        let state = match event {
            Focused(v) => format!("focused:{v}"),
            Occluded(v) => format!("hidden:{v}"),
            Resized(s) => format!("{}x{}", s.width, s.height),
            ScaleFactorChanged { scale_factor, .. } => format!("scale:{scale_factor}"),
            _ => return,
        };
        self.sink.send(Msg::Line(format!(
            "{} window state={state}\n",
            self.sink.ms()
        )));
    }

    pub fn shutdown(&mut self) {
        if let Some(worker) = self.writer.take() {
            #[cfg(target_os = "macos")]
            self.poll.take();
            // A failed append may still be waiting for the next input pass.
            while let Some((note, rx)) = self.saved.pop_front() {
                match rx.recv_timeout(std::time::Duration::from_secs(2)) {
                    Ok(true) => self.noted.push(note.shared()),
                    Ok(false) => self.sink.send(Msg::Save(note, None)),
                    _ => {}
                }
            }
            self.save_note(true);
            self.sink.send(Msg::End(self.sink.ms()));
            let _ = worker.join();
        }
    }
}
