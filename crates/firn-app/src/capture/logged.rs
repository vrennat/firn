//! Moments of a run from its log, drawn with today's renderer:
//! `RUN=run.csv AT=36.9 EYE=0.5,-3.5,1.5 firn --capture run --out dir`.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `AT` | One or more moments, s, with commas between them |
//! | `EYE` | Where the camera stands from the skis, m: along them, down the hill, and up. Or a camera view of the game by name, as `EYE=chase`. Or `beside:5,0,0.4`: to the right of the way he travels, ahead and up, looking at him, and `head:0,-2,0.5` looking at the head. `back:1.5,2,4` looks at the tracks: at where he was 1.5 s before, from 2 m to the right of it and 4 m up |
//! | `PIN` | The pin the run began with, `x,z` and the heading `x,z`, as in `settings.ron`. The log does not tell, and a restart goes there |
//! | `SUN` | `dawn`, `morning`, `midday`, `lowsun`, `alpenglow` or `night` |
//! | `WEATHER` | The sky of another weather, by its number. The skier's run stays the same |
//! | `STRIP` | Pictures of this many frames in a row at each moment |
//! | `NOW` | Set: with the gains of this build in place of those of the day |
//! | `LOOK` | Who skis, as for `--capture skier` |
//! | `TIMES` | A file for what every drawn frame cost, in place of pictures |
//! | `HZ` | `recorded` uses the actual ticks per frame in the log for pictures or timings. With `TIMES`, a number paces frames at that rate instead |
//! | `SCALE` | Size of the picture before it is enlarged, 0.4 to 1. Several take turns every half second, to see what a change costs |
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{runlog::Run, settings::TimeOfDay};
use firn_sim::{
    sim::{Spawn, TICK},
    snapshot::{SkierMode, Snapshot},
    snow::CELL,
};
use glam::DVec3;
use std::{
    fmt::Write,
    path::Path,
    time::{Duration, Instant},
};

/// Drawn before the picture, s, so that the snow and the powder clouds hold
/// everything they would in play.
const LEAD: f64 = 8.;
/// Ticks in a drawn frame at 60 frames a second.
const TICKS: usize = 16;
/// Frames skipped before the first is timed, while pipelines and buffers settle.
const SETTLE: usize = 60;

enum Eye {
    /// Along the skis, down the hill and up, m.
    Fixed([f64; 3]),
    /// To the right of the way he travels, ahead and up, m.
    Beside([f64; 3]),
    /// The same from the head.
    Head([f64; 3]),
    /// Seconds back along the way he came, then to the right of it and up, m. And
    /// where he was in each frame so far.
    Back([f64; 3], Vec<DVec3>),
    Game(Box<Camera>),
}

impl Eye {
    fn parse(text: &str) -> Result<Self, String> {
        let (kind, at) = text.split_once(':').unwrap_or(("", text));
        let at: Vec<f64> = at.split(',').filter_map(|v| v.parse().ok()).collect();
        if let Ok(at) = <[f64; 3]>::try_from(at) {
            return Ok(match kind {
                "beside" => Self::Beside(at),
                "head" => Self::Head(at),
                "back" => Self::Back(at, vec![]),
                _ => Self::Fixed(at),
            });
        }
        let mut camera = Camera::default();
        crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
        let mode = crate::camera::Mode::named(text)
            .ok_or("EYE is along,down,up or the name of a camera view")?;
        camera.set_mode(mode);
        Ok(Self::Game(Box::new(camera)))
    }

    fn view(&mut self, s: &Snapshot, ride: &Ride, dt: f64) -> crate::camera::View {
        match self {
            Self::Game(camera) => {
                camera.update(s, &*ride.hill, dt, Default::default(), Default::default())
            }
            Self::Beside([right, ahead, up]) => {
                let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
                let offset = way.cross(DVec3::Y) * *right + way * *ahead + DVec3::Y * *up;
                crate::camera::View {
                    eye: s.com + offset,
                    direction: (DVec3::Y * -0.25 - offset).normalize(),
                    fov: 27.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            Self::Back([back, right, up], path) => {
                path.push((s.skis[0].pose.p + s.skis[1].pose.p) * 0.5);
                let i = path.len().saturating_sub(1 + (*back / dt) as usize);
                let way = path[path.len().min(i + 2) - 1] - path[i.saturating_sub(1)];
                let way = way.with_y(0.).normalize_or(DVec3::Z);
                let offset = way.cross(DVec3::Y) * *right + DVec3::Y * *up;
                crate::camera::View {
                    eye: path[i] + offset,
                    direction: -offset.normalize(),
                    fov: 50.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            Self::Head([right, ahead, up]) => {
                let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
                let offset = way.cross(DVec3::Y) * *right + way * *ahead + DVec3::Y * *up;
                crate::camera::View {
                    eye: s.upper.p + (s.upper.q * DVec3::Y) * 0.33 + offset,
                    direction: -offset.normalize(),
                    fov: 24.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            Self::Fixed([along, down, up]) => {
                let mid = if s.mode == SkierMode::Crashed {
                    s.com
                } else {
                    (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5
                };
                let n = ride.hill.surface(mid.x, mid.z).normal();
                let fall = (n * n.y - DVec3::Y).normalize_or(DVec3::Z);
                let front = (s.skis[0].pose.q * DVec3::Z).normalize_or(DVec3::Z);
                let offset = front * *along + fall * *down + n * *up;
                crate::camera::View {
                    eye: mid + offset,
                    direction: (n * 0.45 - offset).normalize(),
                    fov: 50.,
                    roll: 0.,
                    ..Default::default()
                }
            }
        }
    }
}

pub(super) fn daylight(renderer: &mut Renderer, name: &str) -> Result<(), String> {
    let time = TimeOfDay::ALL
        .into_iter()
        .find(|t| t.label().replace(' ', "").eq_ignore_ascii_case(name))
        .ok_or("unknown time of day")?;
    time.apply(&mut renderer.cfg);
    Ok(())
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let set = |name: &str| std::env::var(name).ok();
    let env = |name: &str| set(name).ok_or(format!("set {name}"));
    let text = std::fs::read_to_string(env("RUN")?).map_err(|e| e.to_string())?;
    let mut moments = (env("AT")?.split(','))
        .map(|v| v.parse().map(|at: f64| (at / TICK) as usize))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "AT is in seconds")?;
    moments.sort_unstable();
    let mut eye = Eye::parse(&set("EYE").unwrap_or("0.8,-3.6,1.9".into()))?;
    crate::settings::Reload::default().update("render.ron", &mut renderer.cfg);
    if let Some(name) = set("LOOK") {
        let looks = super::skier::look(&name)?;
        renderer.wear(looks.first().ok_or("LOOK names nobody")?);
    }
    if let Some(name) = set("SUN") {
        daylight(&mut renderer, &name)?;
    }
    let scales = set("SCALE").unwrap_or(renderer.cfg.scale.to_string());
    let scales = (scales.split(',').map(str::parse::<f32>)).collect::<Result<Vec<_>, _>>();
    let scales = scales.map_err(|_| "SCALE is a number, or several")?;
    let cadence = set("HZ");
    let recorded = cadence.as_deref() == Some("recorded");
    let hz = match cadence.as_deref() {
        None | Some("recorded") => None,
        Some(rate) => Some(
            rate.parse::<f64>()
                .ok()
                .filter(|hz| (1. ..=1. / TICK).contains(hz))
                .ok_or("HZ must be recorded or a rate between 1 and the simulation frequency")?,
        ),
    };
    let ticks = hz.map_or(TICKS, |hz| (1. / hz / TICK).round() as usize);
    let turn = ((0.5 / TICK) as usize / ticks).max(1);
    let strip = set("STRIP").map_or(Ok(1), |n| n.parse::<usize>());
    let strip = strip.map_err(|_| "STRIP is a count")?.max(1);
    let times = set("TIMES");
    let mut frames = Vec::new();
    let mut run = if recorded {
        Run::parse_with_frames(&text, |end| frames.push(end))?
    } else {
        Run::parse(&text)?
    };
    if let Some(number) = set("WEATHER") {
        let number = number.parse::<usize>().ok();
        let weather = number.and_then(|n| firn_sim::weather::presets().into_iter().nth(n));
        run.header.setup.sky = weather.ok_or("no such weather")?.sky;
    }
    let mut ride = run.ride(&super::gains(&run))?;
    if let Some(pin) = set("PIN") {
        let pin: Vec<f64> = pin.split(',').filter_map(|v| v.parse().ok()).collect();
        let [x, z, east, south] = pin[..] else {
            return Err("PIN is x,z,x,z".into());
        };
        let heading = DVec3::new(east, 0., south);
        let pin = Spawn {
            x,
            z,
            heading,
            speed: 0.,
        };
        ride.sim_mut().ok_or("no run")?.set_pin(Some(pin));
    }
    let tape = run.tape();
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let at = *moments.last().ok_or("AT is empty")?;
    let mut first = moments[0].saturating_sub((LEAD / TICK) as usize);
    let limit = tape.inputs.len();
    let last = if recorded {
        let range = recorded_window(&frames, first, at, strip);
        first = range.start;
        range.end
    } else {
        at.saturating_add(strip.saturating_mul(ticks))
    }
    .min(limit);
    if first >= last || moments[0] > limit {
        return Err("AT is after the end of the run".into());
    }
    for tick in 0..first {
        tape.step(&mut ride, tick);
    }
    let wait = || {
        (gpu.device.poll(wgpu::PollType::wait_indefinitely()))
            .map(drop)
            .map_err(|e| e.to_string())
    };
    let mut table = format!(
        "time,speed_mps,sim_ms,clip_ms,cpu_ms,gpu_ms,frame_ms,{},size\n",
        crate::timing::NAMES.join(",")
    );
    let mut tick = first;
    let (mut due, mut shown) = (Instant::now(), Instant::now());
    let mut sent = [None, None];
    let mut ends = frames.iter().copied().skip_while(|&end| end <= first);
    for n in 0.. {
        if tick >= last {
            break;
        }
        let next = ends.next().unwrap_or(tick + ticks);
        let frame = tick..next.min(last);
        let timed = times.is_some() && n >= SETTLE;
        if timed && (hz.is_none() || renderer.timer.is_none()) {
            renderer.timer = crate::timing::Timer::new(&gpu.device);
        }
        if let Some(hz) = hz {
            due = (due + Duration::from_secs_f64(1. / hz)).max(Instant::now());
            std::thread::sleep(due - Instant::now());
        }
        let began = Instant::now();
        let ms = || began.elapsed().as_secs_f64() * 1e3;
        let mut events = Vec::new();
        for tick in frame.clone() {
            tape.step(&mut ride, tick);
            events.extend(ride.snapshot().events.iter().cloned());
        }
        tick = frame.end;
        let phase = if recorded {
            (frame.start - first) / ((0.5 / TICK) as usize)
        } else {
            n / turn
        };
        let scale = scales[phase % scales.len()];
        renderer.cfg.scale = scale;
        // The game hands over all that happened since the last frame as well.
        let mut s = ride.snapshot().clone();
        s.events = events;
        let sim = ms();
        let view = eye.view(&s, &ride, TICK * frame.len() as f64);
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        let cpu = ms();
        let mut row = |ms: [f64; 5], passes: &[f32]| {
            let all = ms
                .iter()
                .copied()
                .chain(passes.iter().map(|&v| f64::from(v)));
            let all: String = all.map(|v| format!(",{v:.4}")).collect();
            let (time, speed) = (s.time, s.velocity.length());
            _ = writeln!(table, "{time:.3},{speed:.2}{all},{}", scale);
        };
        if hz.is_some() {
            // Two frames on their way, as with a screen.
            let [oldest, last] = &mut sent;
            let before = std::mem::replace(oldest, last.take());
            *last = Some(gpu.queue.submit([]));
            if let Some(index) = &before {
                gpu.device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(index.clone()),
                        timeout: None,
                    })
                    .map_err(|e| e.to_string())?;
            }
            let whole = shown.elapsed().as_secs_f64() * 1e3;
            shown = Instant::now();
            if let Some(timer) = &renderer.timer
                && let Some(span) = timer.take_span_ms()
                && let Some(passes) = timer.sample()
            {
                row(
                    [sim, renderer.fill_ms, cpu, f64::from(span), whole],
                    &passes,
                );
            }
            continue;
        }
        wait()?;
        let whole = ms();
        if timed {
            let mut timer = renderer.timer.take().ok_or("GPU timestamps unavailable")?;
            timer.resolve_ready(gpu);
            wait()?;
            // A frame now and then comes back without its clock. Leave it out.
            let (Some(span), Some(passes)) = (timer.span_ms(), timer.sample()) else {
                continue;
            };
            row(
                [sim, renderer.fill_ms, cpu, f64::from(span), whole],
                &passes,
            );
        }
        let Some(&at) = moments.iter().rfind(|&&at| at <= tick) else {
            continue;
        };
        let k = if recorded {
            frames.partition_point(|&end| end < tick) - frames.partition_point(|&end| end < at)
        } else {
            (tick - at) / ticks
        };
        if times.is_some() || k >= strip {
            continue;
        }
        let digits = if recorded { 3 } else { 2 };
        let seconds = at as f64 * TICK;
        let name = match (moments.len(), strip) {
            (1, 1) => "run.png".into(),
            (_, 1) => format!("run-{seconds:.digits$}.png"),
            _ => format!("run-{seconds:.digits$}-{k:02}.png"),
        };
        eprintln!(
            "{name}: {:.3} s {:?} at {:.1} {:.1}, {:.2} m/s",
            s.time,
            s.mode,
            s.com.x,
            s.com.z,
            s.velocity.length()
        );
        pressed(&mut ride, &s);
        save(&out.join(name), extent, &read_pixels(gpu, texture, extent))?;
    }
    match times {
        Some(name) => std::fs::write(out.join(name), table).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// Start on a complete frame, then include the frame containing the last
/// request and exactly the requested number of pictures, even at uneven rates.
fn recorded_window(ends: &[usize], lead: usize, at: usize, strip: usize) -> std::ops::Range<usize> {
    let before = ends.partition_point(|&end| end <= lead);
    let target = ends.partition_point(|&end| end < at);
    let first = ends[..before].last().copied().unwrap_or(0);
    let count = target.saturating_add(strip).min(ends.len());
    first..ends[..count].last().copied().unwrap_or(0)
}

#[test]
fn recorded_captures_keep_the_real_frames_around_a_mark() {
    let frames = [7, 16, 22, 30, 43, 48];
    assert_eq!(recorded_window(&frames, 10, 22, 1), 7..22);
    assert_eq!(recorded_window(&frames, 7, 21, 3), 7..43);
    assert_eq!(recorded_window(&frames, 0, 0, 2), 0..16);
    assert_eq!(recorded_window(&frames, 19, 47, 20), 16..48);
    assert_eq!(recorded_window(&[], 0, 4, 1), 0..0);
}

/// Tells how far the snow around the skier is pressed in, and how deep it is
/// covered with what they threw up.
fn pressed(ride: &mut Ride, s: &Snapshot) {
    let (_, tiles, ..) = ride.snow();
    let [mut packed, mut loose] = [0_f32; 2];
    for i in 0..80 * 80 {
        let [x, z] = [i % 80, i / 80].map(|v| f64::from(v - 40) * CELL);
        let cell = tiles.cell(s.com.x + x, s.com.z + z);
        (packed, loose) = (packed.max(cell.packed), loose.max(cell.loose));
    }
    eprintln!(
        "within 2 m: pressed {:.1} mm, thrown up {:.1} mm",
        packed * 1000.,
        loose * 1000.
    );
}
