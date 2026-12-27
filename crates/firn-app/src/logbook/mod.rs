//! Native session diagnostics. The shell supplies the same Report as the run log.
mod format;
mod hitch;
#[cfg(target_os = "macos")]
mod macos;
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
    writer::event(format!("error source={source}"), false);
}

/// Passes of the graphics chip that came back without a clock, each once in a session.
pub fn no_clock(passes: &str) {
    writer::event(format!("gpu_no_clock passes={passes}"), false);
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
            writer::event(format!("error source={source} text={detail:?}"), false);
        }
    }));
    device.set_device_lost_callback(|_, _| error("wgpu_device_lost"));
}

pub fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let trace = std::backtrace::Backtrace::force_capture().to_string();
            let frames = trace
                .lines()
                .map(str::trim)
                .filter_map(|l| l.split_once(": ").map(|(_, f)| f))
                .filter(|f| f.starts_with("firn_"))
                .take(16)
                .collect::<Vec<_>>();
            let at = info.location().map(|l| {
                let path = l.file().replace('\\', "/");
                let file = path.rsplit_once("/src/").map_or_else(
                    || path.rsplit('/').next().unwrap_or(""),
                    |(_, source)| source,
                );
                format!("{file}:{}", l.line())
            });
            writer::event(format!("panic at={at:?} stack={frames:?}"), true);
            prev(info);
        }));
    });
}

pub struct Logbook {
    sink: Arc<Sink>,
    writer: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_os = "macos")]
    poll: Option<macos::Poll>,
    pub note: Option<Box<note::Note>>,
    saved: std::collections::VecDeque<(Box<note::Note>, std::sync::mpsc::Receiver<bool>)>,
    changes: Changes,
    start: u64,
    ground: u64,
    loading: Option<u64>,
    previous: Frame,
    acquired: Option<u64>,
    clock: Instant,
    sleep: f32,
    wait: f32,
}

impl Logbook {
    pub fn open_windowed(
        storage: &FileStorage,
        window: &winit::window::Window,
        cfg: &wgpu::SurfaceConfiguration,
        session: &GameSession,
        refresh: f64,
    ) -> Self {
        let screen = window
            .current_monitor()
            .map(|m| m.size())
            .unwrap_or_default();
        let header = format!(
            "screen={}x{} refresh_hz={:.2} window={}x{} scale={} present={:?} latency={}",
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
        #[cfg(target_os = "macos")]
        let header = header + &macos::host();
        let header = format!("{header} startup_shaders={}", SHADERS.swap(0, Relaxed));
        let (sink, writer) = Sink::start(root, header);
        let mut book = Self {
            #[cfg(target_os = "macos")]
            poll: Some(macos::Poll::start(sink.clone())),
            sink,
            writer: Some(writer),
            note: None,
            saved: Default::default(),
            changes: Changes::default(),
            start: 0,
            ground: 0,
            loading: None,
            previous: Frame::default(),
            acquired: None,
            clock: Instant::now(),
            wait: 0.,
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
            tier = s.tier,
            resolution = s.resolution,
            frame_rate = s.frame_rate,
            vsync = s.vsync,
            fullscreen = s.fullscreen,
            show_fps = s.show_fps,
            preset = s.camera,
            fov = s.fov,
            motion_blur = s.motion_blur,
            camera_shake = s.camera_shake,
            lens_curve = s.lens_curve,
            reduced_motion = s.reduced_motion,
            hud = s.hud,
            ui_size = s.ui_size,
            units = s.units,
            button_hints = s.button_hints,
            rumble = s.rumble,
            look_sensitivity = s.look_sensitivity,
            invert_x = s.invert_look_x,
            invert_y = s.invert_look_y,
            stick_deadzone = s.stick_deadzone,
            ski = s.ski,
            skier_size = s.skier_size,
            sun = s.time_of_day,
            weather = s.weather_index,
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
        }
        table.send(&self.sink);
        if matches!(game.screen, Screen::Loading { .. }) {
            self.loading.get_or_insert(ms);
        } else if self.loading.is_some() || self.ground != game.ride.ground() {
            self.ground = game.ride.ground();
            let elapsed = ms - self.loading.take().unwrap_or(ms);
            self.sink.send(Msg::Line(format!(
                "{ms} place id={} drop={} load_ms={elapsed}\n",
                game.ride.place(),
                s.drop_index
            )));
        }
        let (start, _, again) = game.ride.start();
        if game.pacing.is_some()
            && game.screen == Screen::Skiing
            && !game.ride.is_playing_back()
            && self.start != start
        {
            self.start = start;
            self.sink.send(Msg::Run(
                ms,
                format!(
                    "place={} drop={} again={again} tick={}",
                    game.ride.place(),
                    s.drop_index,
                    game.last_snapshot.tick
                ),
            ));
        }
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
        let stages = if matches!(game.screen, Screen::Loading { .. } | Screen::Places) {
            [0.; 4]
        } else {
            renderer.stage_ms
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
                present,
                stages,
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
                if rx.recv_timeout(std::time::Duration::from_secs(2)) == Ok(false) {
                    self.sink.send(Msg::Save(note, None));
                }
            }
            self.save_note(true);
            self.sink.send(Msg::End(self.sink.ms()));
            let _ = worker.join();
        }
    }
}
