//! What a session was like, in numbers only. The columns of each row are in
//! the order the receiver checks, see `reports/report.ts` in firn-pair.
use crate::{
    game::{GameSession, Screen},
    settings::{FrameRate, TEST_HILL},
    ui::prompts::PadStyle,
};
use firn_sim::{
    skier::{Grab, Landed},
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use std::fmt::Write as _;

/// Room for the rows that close a report, under the 64 KiB and the 4096
/// lines that the receiver takes.
const MOST_BYTES: usize = 60 << 10;
const MOST_ROWS: usize = 4000;
/// The receiver takes no session longer than a day.
const LONGEST: u64 = 86_400_000;

/// How a run ended. One is added to tell that the skier was down.
#[derive(Clone, Copy)]
enum Ending {
    Restarted = 0,
    Left = 2,
    Finished = 4,
    Closed = 6,
}

/// What the picture is drawn with. Does not change within a session.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Device {
    /// 1 Metal, 2 Vulkan, 3 Direct3D 12, 0 anything else.
    pub(crate) backend: u8,
    /// 1 shares memory with the processor, 2 has its own, 0 anything else.
    pub(crate) hardware: u8,
    pub(crate) size: [u32; 2],
}

impl Device {
    pub(crate) fn of(adapter: &wgpu::Adapter, size: [u32; 2]) -> Self {
        let info = adapter.get_info();
        Self {
            backend: match info.backend {
                wgpu::Backend::Metal => 1,
                wgpu::Backend::Vulkan => 2,
                wgpu::Backend::Dx12 => 3,
                _ => 0,
            },
            hardware: match info.device_type {
                wgpu::DeviceType::IntegratedGpu => 1,
                wgpu::DeviceType::DiscreteGpu => 2,
                _ => 0,
            },
            size,
        }
    }
}

#[derive(Clone)]
struct Run {
    start: u64,
    place: i32,
    drop: usize,
    weather: usize,
    metres: f64,
    seconds: f64,
    down: bool,
    finished: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Stats {
    rows: String,
    count: usize,
    last: u64,
    /// Milliseconds of skiing, Afterglow, replays and skiing with others.
    spent: [f64; 4],
    /// All frames, and those over 33 and 50 ms.
    frames: [u32; 3],
    run: Option<Run>,
    seen: bool,
    /// The run that was under way when the player began to share.
    under_way: Option<u64>,
    tick: Option<(u64, u64)>,
    tricks: u32,
    pad: i32,
    device: Device,
    controls: String,
    picture: String,
}

/// The place's number in this build. The build is in the report's header.
pub(crate) fn place(id: &str) -> i32 {
    match id {
        TEST_HILL => -2,
        firn_world::HOME => 0,
        _ => -1,
    }
}

fn whole(v: f64) -> i32 {
    // Saturates, and a number that is none becomes 0.
    v.round() as i32
}

impl Stats {
    pub(crate) fn new(device: Device) -> Self {
        Self {
            device,
            ..Default::default()
        }
    }

    fn row(&mut self, ms: u64, row: std::fmt::Arguments<'_>) {
        if self.count >= MOST_ROWS || self.rows.len() >= MOST_BYTES {
            return;
        }
        self.last = ms.clamp(self.last, LONGEST);
        let _ = writeln!(self.rows, "{} {row}", self.last);
        self.count += 1;
    }

    /// A fault of the program, by the number of its kind.
    pub(crate) fn fault(&mut self, ms: u64, category: u8, reason: u8) {
        self.row(ms, format_args!("fault {category} {reason}"));
    }

    /// Follows one frame of `real` seconds.
    pub(crate) fn frame(&mut self, ms: u64, real: f64, game: &GameSession, pad: bool, ridge: bool) {
        let real = real.clamp(0., 1.) * 1e3;
        let skiing = game.screen == Screen::Skiing;
        for (spent, on) in self.spent.iter_mut().zip([
            skiing && !ridge,
            skiing && ridge,
            game.screen == Screen::Replay,
            skiing && game.company.is_some(),
        ]) {
            *spent += if on { real } else { 0. };
        }
        if skiing {
            for (count, over) in self.frames.iter_mut().zip([0., 33.4, 50.]) {
                *count += u32::from(real > over);
            }
        }
        if pad {
            self.pad = match game.pad_style() {
                PadStyle::Xbox => 1,
                PadStyle::PlayStation => 2,
            };
        }
        self.settings(game, pad);
        // A run played back, or skied by a friend, is not the player's.
        if ridge || game.ride.began_with_playback() {
            return;
        }
        let start = game.ride.start().0;
        if self.run.as_ref().is_some_and(|run| run.start != start) {
            self.end(ms, Ending::Restarted);
        }
        if game.screen == Screen::Title || game.screen == Screen::Overview {
            self.end(ms, Ending::Left);
        }
        if !std::mem::replace(&mut self.seen, true) && game.segment.stats.time > 0. {
            self.under_way = Some(start);
        }
        if !skiing {
            return;
        }
        let run = self.run.get_or_insert_with(|| Run {
            start,
            place: place(game.ride.place()),
            drop: game.settings.run.drop_index,
            weather: game.settings.run.weather_index,
            metres: 0.,
            seconds: 0.,
            down: false,
            finished: false,
        });
        let snap = &game.last_snapshot;
        run.metres = game.segment.stats.distance;
        run.seconds = game.segment.stats.time;
        run.down = snap.mode == SkierMode::Crashed;
        run.finished |= game.reached_finish();
        if self.tick.replace((start, snap.tick)) != Some((start, snap.tick)) {
            self.events(ms, snap);
        }
    }

    fn events(&mut self, ms: u64, snap: &Snapshot) {
        let Some((place, drop)) = self.run.as_ref().map(|run| (run.place, run.drop)) else {
            return;
        };
        let has = |what: fn(&SimEvent) -> bool| snap.events.iter().any(what);
        for event in &snap.events {
            match event {
                SimEvent::Crash { .. } => {
                    let reason = if has(|e| matches!(e, SimEvent::ObstacleHit { .. })) {
                        3
                    } else if has(|e| matches!(e, SimEvent::RailOff { .. })) {
                        2
                    } else {
                        u8::from(has(|e| matches!(e, SimEvent::Landing { .. })))
                    };
                    let detached = snap.skis.iter().filter(|ski| !ski.attached).count();
                    let [x, y, z] = snap.com.to_array().map(whole);
                    let speed = whole(snap.velocity.length());
                    self.row(
                        ms,
                        format_args!("fall {place} {drop} {x} {y} {z} {speed} {reason} {detached}"),
                    );
                }
                SimEvent::Trick { trick, landed } => {
                    self.tricks += 1;
                    let attempt = self.tricks;
                    let landed = match landed {
                        Landed::Bail => 0,
                        Landed::Clean => 1,
                        Landed::Sketchy => 2,
                    };
                    let grab = match trick.grab {
                        None => 0,
                        Some(Grab::Safety) => 1,
                        Some(Grab::Mute) => 2,
                        Some(Grab::Tail) => 3,
                        Some(Grab::TruckDriver) => 4,
                    };
                    let spin = i32::from(trick.spins) * 180;
                    let flip = trick.flips;
                    self.row(
                        ms,
                        format_args!("trick {attempt} {landed} {spin} {flip} {grab}"),
                    );
                }
                _ => {}
            }
        }
    }

    fn end(&mut self, ms: u64, how: Ending) {
        let Some(run) = self.run.take() else { return };
        if self.under_way == Some(run.start) {
            // Its distance and time began before the yes.
            return;
        }
        let how = if run.finished { Ending::Finished } else { how };
        self.row(
            ms,
            format_args!(
                "run {} {} {} {} {} {}",
                run.place,
                run.drop,
                run.weather,
                how as u8 + u8::from(run.down),
                whole(run.metres),
                whole(run.seconds * 1e3)
            ),
        );
    }

    fn settings(&mut self, game: &GameSession, pad: bool) {
        let s = &game.settings;
        let [w, h] = self.device.size;
        let scale = whole(f64::from(game.render_cfg.scale) * 100.);
        let cap = match s.window.frame_rate {
            FrameRate::Display => 0,
            FrameRate::Fps(n) => n,
        };
        self.picture.clear();
        let _ = write!(
            self.picture,
            "{w} {h} {scale} {cap} {} {}",
            u8::from(s.window.vsync != Some(false)),
            u8::from(s.ui.reduced_motion)
        );
        self.controls.clear();
        let _ = write!(
            self.controls,
            "controls {} {} {}",
            s.controls.ski_controls as u8,
            u8::from(pad),
            self.pad
        );
    }

    /// The rows so far, as the log of a note.
    pub(super) fn log(&self) -> String {
        self.rows.clone()
    }

    /// The numbers that go with a note: how the session stands and `mark`.
    pub(super) fn note(&self, ms: u64, mark: [i32; 7], missing: u8) -> String {
        let mut so_far = self.clone();
        so_far.run = None;
        so_far.rows.clear();
        let mut out = so_far.finish(ms);
        let mark = mark.map(|v| v.to_string()).join(" ");
        let _ = writeln!(
            out,
            "{} mark {mark} {missing}",
            ms.clamp(self.last, LONGEST)
        );
        out
    }

    /// Closes the session and gives the whole report.
    pub(crate) fn finish(mut self, ms: u64) -> String {
        self.end(ms, Ending::Closed);
        let ms = ms.clamp(self.last, LONGEST);
        let cores = std::thread::available_parallelism().map_or(0, usize::from);
        let Device {
            backend, hardware, ..
        } = self.device;
        let [skiing, ridge, replay, online] = self.spent.map(whole);
        let [frames, over33, over50] = self.frames;
        let mut out = format!("0 device {backend} {hardware} {cores} {}\n", self.picture);
        out.push_str(&self.rows);
        let _ = writeln!(out, "{ms} {}", self.controls);
        let _ = writeln!(
            out,
            "{ms} time {ms} {skiing} {ridge} {replay} {online} {frames} {over33} {over50}"
        );
        out
    }
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod tests;
