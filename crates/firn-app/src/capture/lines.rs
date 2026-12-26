//! What a player sees on the way down a drop: `firn-app --capture line-3 --out DIR`
//! puts a skier on the marked line every 200 m, lets them ski for a moment and
//! takes the picture from their own camera. `line-3 --frames 40` also times
//! that many frames at each place. `STEP=metres` moves the places closer,
//! `ONLY=metres` takes one of them, `SPEED=m/s` sets the pace, `LIGHT=0..4` the
//! time of day, `WEATHER=0..` the conditions and `WHEN=s` a moment of them, at which
//! the weather then stands still.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{game::loader::load_or_build, settings::TimeOfDay};
use firn_sim::{
    sim::{Setup, Spawn},
    ski::SkiPreset,
    weather::{Now, Outlook, presets},
};
use glam::DVec3;
use std::{fmt::Write, path::Path, time::Instant};

const DT: f64 = 1. / 60.;
/// Skied before the picture, frames.
const LEAD: usize = 75;

fn number(name: &str, default: f64) -> f64 {
    let set = std::env::var(name).ok();
    set.and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn middle(mut values: Vec<f64>, part: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * part) as usize]
}

pub(super) fn run(
    place: &std::sync::Arc<firn_world::Mountain>,
    line: usize,
    out: &Path,
    frames: usize,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let light = TimeOfDay::ALL
        .get(number("LIGHT", 0.) as usize)
        .ok_or("LIGHT is 0 to 5")?;
    light.apply(&mut renderer.cfg);
    let weathers = presets();
    let preset = weathers
        .get(number("WEATHER", 0.) as usize)
        .ok_or("no such weather")?;
    let snow = Default::default();
    let world = load_or_build(place, preset, &snow)?;
    let start = world.drop_points().get(line).ok_or("unknown drop")?;
    let route: Vec<_> = std::iter::once((start.position.x, start.position.z))
        .chain(place.route(line))
        .collect();
    let mut setup = Setup::in_weather(SkiPreset::Powder, preset);
    if std::env::var("WHEN").is_ok() {
        let when = number("WHEN", 0.);
        let Now {
            murk,
            snow,
            cloud,
            sea,
        } = setup.weather(when);
        setup.wind = setup.air().steady(when);
        setup.sky = Outlook {
            murk,
            snow,
            cloud,
            sea,
            change: 0.,
        };
    }
    let spawn = crate::ride::drop_spawn(&world, line)?;
    let mut ride = Ride::real_mountain(world, spawn, setup, Default::default(), snow);
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let wait = || {
        let done = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        done.map(|_| ()).map_err(|e| e.to_string())
    };
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut csv = String::from("drop,metres,gpu_ms,gpu_p95_ms,frame_ms,frame_p95_ms\n");
    let step = number("STEP", 200.).max(1.) as usize;
    let only = number("ONLY", -1.);
    let pace = number("SPEED", 17.);
    // Leave room for the skier to go on before the end of the line.
    for at in (0..route.len().saturating_sub(60)).step_by(step) {
        if only >= 0. && at != only as usize {
            continue;
        }
        let (a, b) = (route[at], route[at + 12]);
        let heading = DVec3::new(b.0 - a.0, 0., b.1 - a.1).normalize_or(DVec3::Z);
        let speed = if at == 0 { spawn.speed } else { pace };
        ride.restart(Some(Spawn {
            x: a.0,
            z: a.1,
            heading,
            speed,
        }));
        let mut camera = Camera::default();
        crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
        renderer.camera_cut();
        let mut next = |ride: &mut Ride, renderer: &mut Renderer| {
            let s = ride.advance(DT, Default::default());
            let still = Default::default();
            let view = camera.update(&s, &*ride.hill, DT, still, Default::default());
            renderer.draw(gpu, &target, size, ride, &s, view);
        };
        for _ in 0..LEAD {
            next(&mut ride, &mut renderer);
            wait()?;
        }
        let name = format!("drop{}-{at:04}", line + 1);
        let pixels = read_pixels(gpu, texture, extent);
        save(&out.join(format!("{name}.png")), extent, &pixels)?;
        let (mut gpu_ms, mut frame_ms) = (Vec::new(), Vec::new());
        for _ in 0..frames {
            renderer.timer = crate::timing::Timer::new(&gpu.device);
            let begun = Instant::now();
            next(&mut ride, &mut renderer);
            wait()?;
            frame_ms.push(begun.elapsed().as_secs_f64() * 1e3);
            let mut timer = renderer.timer.take().ok_or("GPU timestamps unavailable")?;
            timer.resolve_ready(gpu);
            wait()?;
            gpu_ms.extend(timer.span_ms().map(f64::from));
        }
        if !gpu_ms.is_empty() {
            let _ = writeln!(
                csv,
                "{},{at},{:.2},{:.2},{:.2},{:.2}",
                line + 1,
                middle(gpu_ms.clone(), 0.5),
                middle(gpu_ms, 0.95),
                middle(frame_ms.clone(), 0.5),
                middle(frame_ms, 0.95),
            );
        }
    }
    if frames > 0 {
        let name = format!("line-{}-{}x{}.csv", line + 1, size[0], size[1]);
        std::fs::write(out.join(name), csv).map_err(|e| e.to_string())?;
    }
    Ok(())
}
