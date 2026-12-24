//! Moments of a run from its log, drawn with today's renderer:
//! `RUN=run.csv AT=36.9 EYE=0.5,-3.5,1.5 firn --capture run --out dir`.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `AT` | One or more moments of the log, s, with commas between them |
//! | `EYE` | Where the camera stands from the skis, m: along them, down the hill, and up. Or a camera view of the game by name, as `EYE=chase` |
//! | `SUN` | `dawn`, `morning`, `midday`, `lowsun` or `alpenglow` |
//! | `MURK` | How thick the weather is, 0 to 1. The skier's run stays the same |
//! | `OLD` | `1` for the classic picture and chase view, to compare |
//! | `STRIP` | Pictures of this many frames in a row at each moment |
//! | `TIMES` | A file for what every drawn frame cost, in place of pictures |
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{game::loader::load_or_build, runlog::Run, settings::TimeOfDay};
use firn_sim::{
    sim::TICK,
    snapshot::{SkierMode, Snapshot},
    snow::CELL,
    test_hill::Lane,
};
use glam::DVec3;
use std::{collections::VecDeque, fmt::Write, path::Path, time::Instant};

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
    Game(Box<Camera>),
}

impl Eye {
    fn parse(text: &str) -> Result<Self, String> {
        let at: Vec<f64> = text.split(',').filter_map(|v| v.parse().ok()).collect();
        if let [along, down, up] = at[..] {
            return Ok(Self::Fixed([along, down, up]));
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

fn daylight(renderer: &mut Renderer, name: &str) -> Result<(), String> {
    let time = TimeOfDay::ALL
        .into_iter()
        .find(|t| t.label().replace(' ', "").eq_ignore_ascii_case(name))
        .ok_or("unknown time of day")?;
    let c = &mut renderer.cfg;
    (c.sun, c.direct, c.ambient, c.exposure) = time.lighting();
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
    if set("OLD").is_some() {
        renderer.cfg.old = true;
        if let Eye::Game(camera) = &mut eye {
            camera.old = true;
        }
    }
    if let Some(name) = set("SUN") {
        daylight(&mut renderer, &name)?;
    }
    if let Some(murk) = set("MURK") {
        renderer.cfg.storm = murk.parse().map_err(|_| "MURK is a number")?;
        renderer.cfg.snowfall = renderer.cfg.storm;
    }
    let strip = set("STRIP").map_or(Ok(1), |n| n.parse::<usize>());
    let strip = strip.map_err(|_| "STRIP is a count")?.max(1);
    let times = set("TIMES");
    let run = Run::parse(&text)?;
    let h = run.header;
    let start = run.legs.first().ok_or("the run is empty")?.0;
    // Every start after the first, by the tick it comes before.
    let mut starts = VecDeque::new();
    let mut inputs = Vec::new();
    for (start, ticks) in run.legs {
        starts.push_back((inputs.len(), start));
        inputs.extend(ticks);
    }
    starts.pop_front();
    let mut ride = match h.mountain()? {
        Some((place, key)) => {
            let world = load_or_build(place, &key.preset(), &h.snow)?;
            Ride::real_mountain(world, start.spawn, h.setup, h.skier.clone(), h.snow.clone())
        }
        None => Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone()),
    };
    let anew = |ride: &mut Ride, spawn| {
        ride.reset_sim(spawn, h.setup, h.skier.clone(), h.snow.clone());
    };
    anew(&mut ride, start.spawn);
    let mut tick = 0;
    let mut advance = |ride: &mut Ride, input| {
        if let Some((_, start)) = starts.pop_front_if(|(at, _)| *at == tick) {
            if start.again {
                ride.restart(Some(start.spawn));
            } else {
                anew(ride, start.spawn);
            }
        }
        ride.advance(TICK, input);
        tick += 1;
    };
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let last = *moments.last().ok_or("AT is empty")? + strip * TICKS;
    let last = last.min(inputs.len());
    let first = moments[0].saturating_sub((LEAD / TICK) as usize);
    for input in &inputs[..first] {
        advance(&mut ride, *input);
    }
    let wait = || {
        (gpu.device.poll(wgpu::PollType::wait_indefinitely()))
            .map(drop)
            .map_err(|e| e.to_string())
    };
    let mut table = format!(
        "time,speed_mps,sim_ms,clip_ms,cpu_ms,gpu_ms,frame_ms,{}\n",
        crate::timing::NAMES.join(",")
    );
    let mut tick = first;
    for (n, frame) in inputs[first..last].chunks(TICKS).enumerate() {
        let timed = times.is_some() && n >= SETTLE;
        if timed {
            renderer.timer = crate::timing::Timer::new(&gpu.device);
        }
        let began = Instant::now();
        let ms = || began.elapsed().as_secs_f64() * 1e3;
        for input in frame {
            advance(&mut ride, *input);
        }
        let s = ride.snapshot().clone();
        let sim = ms();
        let view = eye.view(&s, &ride, TICK * frame.len() as f64);
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        let cpu = ms();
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
            writeln!(
                table,
                "{:.3},{:.2},{sim:.4},{:.4},{cpu:.4},{span:.4},{whole:.4},{}",
                s.time,
                s.velocity.length(),
                renderer.fill_ms,
                passes.map(|x| format!("{x:.4}")).join(",")
            )
            .map_err(|e| e.to_string())?;
        }
        tick += frame.len();
        let Some(&at) = moments.iter().rfind(|&&at| at <= tick) else {
            continue;
        };
        let k = (tick - at) / TICKS;
        if times.is_some() || k >= strip {
            continue;
        }
        let name = match (moments.len(), strip) {
            (1, 1) => "run.png".into(),
            (_, 1) => format!("run-{:.2}.png", at as f64 * TICK),
            _ => format!("run-{:.2}-{k:02}.png", at as f64 * TICK),
        };
        eprintln!(
            "{name}: {:.2} s {:?} at {:.1} {:.1}, {:.2} m/s",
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
