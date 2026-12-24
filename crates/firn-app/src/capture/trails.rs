//! What a slope looks like after several runs from the same start, from near
//! and far: `RUNS=5 SECONDS=40 DROP=3 firn --capture trails --out dir`.
//! `STRIP=40` adds frames of one more run, as the player sees it, and `COST=300`
//! prints what a frame of it costs, without pictures.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{camera::View, game::loader::load_or_build};
use firn_sim::{
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    ski::SkiPreset,
    snapshot::SkierMode,
    weather::presets,
};
use glam::{DVec3, Vec3Swizzles as _};
use std::path::Path;

const DT: f64 = 1. / 60.;
const FAR: [f64; 6] = [10., 30., 80., 200., 500., 1500.];
/// How high the player's camera is over the snow, m. `EYE` changes it.
const EYE: f64 = 2.6;

pub(super) fn env(name: &str, or: f64) -> f64 {
    let value = std::env::var(name).ok().and_then(|v| v.parse().ok());
    value.unwrap_or(or)
}

/// The line of run `k`: linked turns, each run a little wider or tighter, and
/// every fifth one straight down.
fn line(k: usize) -> Pilot {
    let plan = match k % 5 {
        4 => Plan::Glide,
        n => Plan::Links {
            stick: 0.32 + 0.12 * n as f64,
            across: 0.45 + 0.17 * n as f64,
        },
    };
    Pilot::new(plan, k as u64)
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let runs = env("RUNS", 5.) as usize;
    let seconds = env("SECONDS", 40.);
    let preset = &presets()[env("WEATHER", 0.) as usize];
    let world = load_or_build(&firn_world::mountains()[0], preset, &Default::default())?;
    let drop = &world.drop_points()[env("DROP", 3.) as usize];
    let (x, z) = (env("X", drop.position.x), env("Z", drop.position.z));
    let start = Spawn {
        x,
        z,
        heading: drop.facing,
        speed: 6.,
    };
    let setup = Setup {
        ski: SkiPreset::Powder,
        wind: crate::ride::wind_from_preset(preset),
        seed: preset.seed,
    };
    let mut ride = Ride::real_mountain(world, start, setup, Default::default(), Default::default());
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let small = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 64,
            height: 40,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        format: texture.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
    });
    let small = small.create_view(&Default::default());
    let finish = || gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    let mut path: Vec<DVec3> = Vec::new();
    for k in 0..runs {
        ride.restart(Some(start));
        camera.reset_cut();
        let mut pilot = line(k);
        let mut down = 0;
        for frame in 0..(seconds / DT) as usize {
            let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            let view = camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
            if frame % 2 == 0 {
                renderer.draw(gpu, &small, [64, 40], &mut ride, &s, view);
                finish().map_err(|e| e.to_string())?;
            }
            if k == 0 && frame % 4 == 0 {
                path.push(s.com);
            }
            down += usize::from(s.mode == SkierMode::Crashed);
            if down > 30 {
                break;
            }
        }
        let s = ride.snapshot().clone();
        eprintln!(
            "run {k}: {:?} at {:.0} {:.0}, {} tiles",
            s.mode,
            s.com.x,
            s.com.z,
            ride.snow().1.len(),
        );
    }
    let cost = env("COST", 0.) as usize;
    if cost > 0 {
        ride.restart(Some(start));
        camera.reset_cut();
        let mut pilot = line(1);
        let from = (env("FROM", 6.) / DT) as usize;
        let mut times: [Vec<f64>; 3] = Default::default();
        let mut first = 0.;
        for frame in 0..from + cost {
            let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            let view = camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
            renderer.timer = crate::timing::Timer::new(&gpu.device);
            let clock = std::time::Instant::now();
            renderer.draw(gpu, &target, size, &mut ride, &s, view);
            let cpu = clock.elapsed().as_secs_f64() * 1000.;
            finish().map_err(|e| e.to_string())?;
            if frame == 0 {
                first = cpu;
            }
            if frame >= from {
                let mut timer = renderer.timer.take().ok_or("GPU timestamps unavailable")?;
                timer.resolve_ready(gpu);
                finish().map_err(|e| e.to_string())?;
                let gpu_ms = timer.span_ms().ok_or("missing GPU interval")?;
                times[0].push(gpu_ms.into());
                times[1].push(renderer.fill_ms);
                times[2].push(cpu);
            }
        }
        let show = times.map(|mut t| {
            t.sort_by(f64::total_cmp);
            format!("{:.3} (p95 {:.3})", t[t.len() / 2], t[t.len() * 19 / 20])
        });
        println!(
            "after {runs} runs: GPU {} ms, snow maps {} ms, draw call {} ms, first frame {first:.1} ms",
            show[0], show[1], show[2],
        );
        return Ok(());
    }
    // Stand on the first line, at its top and at its foot, and look along it.
    let foot = path.len() - path.len() / 12 - 1;
    for (name, stand) in [("down", path.len() / 40), ("up", foot)] {
        let at = path[stand];
        for far in FAR {
            let away = |p: &&DVec3| (p.xz().distance(at.xz()) - far).abs();
            let near = path.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
            let aim = near.unwrap();
            if away(&aim) > far * 0.3 {
                continue;
            }
            let look = DVec3::new(aim.x - at.x, 0., aim.z - at.z).normalize_or(DVec3::Z);
            let eye = at.with_y(ride.hill.height(at.x, at.z) + env("EYE", EYE));
            let direction = (aim.with_y(ride.hill.height(aim.x, aim.z)) - eye).normalize();
            // The skier stands behind the camera.
            let behind = at - look * 4.;
            ride.restart(Some(Spawn {
                x: behind.x,
                z: behind.z,
                heading: look,
                speed: 0.,
            }));
            let view = View {
                eye,
                direction,
                fov: env("FOV", camera.cfg.chase.lens.fov),
                ..View::default()
            };
            renderer.camera_cut();
            // Old tiles come in over a few frames.
            for _ in 0..12 {
                let s = ride.snapshot().clone();
                renderer.draw(gpu, &target, size, &mut ride, &s, view);
                finish().map_err(|e| e.to_string())?;
            }
            let file = out.join(format!("{name}-{far:04.0}.png"));
            save(&file, extent, &read_pixels(gpu, texture, extent))?;
        }
    }
    let strip = env("STRIP", 0.) as usize;
    if strip == 0 {
        return Ok(());
    }
    ride.restart(Some(start));
    camera.reset_cut();
    let mut pilot = line(1);
    let from = (env("FROM", 6.) / DT) as usize;
    for frame in 0..from + strip {
        let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
        let view = camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        finish().map_err(|e| e.to_string())?;
        if frame >= from {
            let file = out.join(format!("strip-{:03}.png", frame - from));
            save(&file, extent, &read_pixels(gpu, texture, extent))?;
        }
    }
    Ok(())
}
