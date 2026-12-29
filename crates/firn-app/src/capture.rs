mod cloth;
mod course;
mod falls;
pub mod feedback;
mod film;
mod finishes;
pub(crate) mod hints;
mod jolts;
mod limbs;
mod lines;
mod load;
mod locals;
mod logged;
pub(crate) mod menus;
mod models;
pub(crate) mod options;
mod park;
mod partner;
mod people;
mod rails;
mod robot;
mod skier;
mod snow;
mod speed;
mod spray;
mod trails;
mod trees;
mod tricks;
mod walls;
use crate::{
    camera::Camera,
    render::{Gpu, Renderer},
    ride::Ride,
    settings::{GraphicsTier, Settings, SnowLayers},
};
use firn_sim::test_hill::Lane;
use wgpu::*;

fn snow_layers(list: &str) -> Result<SnowLayers, String> {
    if list == "all" {
        return Ok(SnowLayers::default());
    }
    let mut layers = SnowLayers {
        settle: false,
        fill: false,
        transmission: false,
        powder: false,
        crystals: false,
    };
    if list != "none" {
        for name in list.split(',') {
            match name {
                "settle" => layers.settle = true,
                "fill" => layers.fill = true,
                "transmission" => layers.transmission = true,
                "powder" => layers.powder = true,
                "crystals" => layers.crystals = true,
                _ => return Err(format!("unknown snow layer {name:?}")),
            }
        }
    }
    Ok(layers)
}

/// Follow the session's light, weather and budget, keeping the snow layers
/// picked for this capture with --snow or render.ron across every frame.
fn follow_session(cfg: &mut Settings, session: Settings) {
    *cfg = Settings {
        snow_layers: cfg.snow_layers,
        ..session
    };
}

pub async fn run(name: &str, args: &[String]) -> Result<(), String> {
    let mut size = [1920, 1080];
    let mut out = None;
    let mut frames = 0usize;
    let mut tier = None;
    let mut snow = None;
    let mut place = &firn_world::mountains()[0];
    let mut drop_scene = String::from("drop-1");
    for pair in args.chunks(2) {
        match pair {
            [flag, n] if flag == "--frames" => {
                frames = n.parse().map_err(|_| "expected frame count")?
            }
            [flag, value] if flag == "--tier" => {
                tier = Some(match value.as_str() {
                    "high" => GraphicsTier::High,
                    "medium" => GraphicsTier::Medium,
                    "low" => GraphicsTier::Low,
                    _ => return Err("expected high, medium or low".into()),
                })
            }
            [flag, list] if flag == "--snow" => snow = Some(snow_layers(list)?),
            [flag, id] if flag == "--mountain" => place = crate::find_mountain(id)?,
            [flag, n] if flag == "--drop" => drop_scene = format!("drop-{n}"),
            [flag, value] if flag == "--out" => out = Some(std::path::Path::new(value)),
            [flag, value] if flag == "--size" => {
                let (w, h) = value.split_once('x').ok_or("expected WxH")?;
                size = [w, h].map(|s| s.parse::<u32>().unwrap_or_default());
            }
            _ => return Err("bad capture options".into()),
        }
    }
    let out = out.ok_or("missing --out")?;
    let name = if name == "drop" { &drop_scene } else { name };
    if size.iter().any(|n| !(1..=8192).contains(n)) {
        return Err("invalid size".into());
    }
    let [width, height] = size;
    let gpu = Gpu::new(&Instance::default(), None).await;
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(&gpu, format);
    crate::settings::Reload::default().update("render.ron", &mut renderer.cfg);
    crate::settings::Reload::default().update("spray.ron", &mut renderer.particles.looks);
    if let Some(tier) = tier {
        tier.apply(&mut renderer.cfg);
    }
    if let Some(layers) = snow {
        renderer.cfg.snow_layers = layers;
    }
    let extent = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: None,
        size: extent,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
    });
    if name == "models" {
        return models::run(out, &gpu, &texture, renderer);
    }
    if name == "partner" || name == "locals" {
        let drop = drop_scene
            .strip_prefix("drop-")
            .and_then(|n| n.parse().ok());
        let drop = drop.and_then(|n: usize| n.checked_sub(1)).unwrap_or(0);
        if name == "locals" {
            return locals::run(place, drop, out, frames, tier, &gpu, &texture, renderer);
        }
        return partner::run(place, drop, out, &gpu, &texture, renderer);
    }
    if name.starts_with("robot-") {
        return robot::run(name, out, frames, &gpu, &texture, renderer);
    }
    if let Some(drop) = name.strip_prefix("walls-") {
        let drop = drop.parse().map_err(|_| "expected walls-1")?;
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        return walls::run(place, drop, out, &gpu, &texture, renderer);
    }
    if let Some(number) = name.strip_prefix("line-") {
        let line = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let line = line.ok_or("lines count from 1")?;
        return lines::run(place, line, out, frames, &gpu, &texture, renderer);
    }
    if name.starts_with("park-") {
        return park::run(name, place, out, &gpu, &texture, renderer);
    }
    if name.starts_with("course-") {
        return course::run(name, place, out, &gpu, &texture, renderer);
    }
    if name.starts_with("rail-") {
        return rails::run(name, place, out, &gpu, &texture, renderer);
    }
    if let Some(study) = name.strip_prefix("snow-") {
        return snow::run(study, out, frames, &gpu, &texture, renderer);
    }
    if name.starts_with("spray-") {
        return spray::run(name, out, &gpu, &texture, renderer);
    }
    if name == "falls" {
        return falls::collect(out);
    }
    if name == "fall-score" {
        return falls::score();
    }
    if name == "fall" {
        return falls::run(out, &gpu, &texture, renderer);
    }
    if name == "jolts" {
        return jolts::run(out);
    }
    if name == "limbs" {
        return limbs::run(out);
    }
    if name == "load" {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        return load::run(out, &gpu, &texture, renderer);
    }
    if name == "run" {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        return logged::run(out, &gpu, &texture, renderer);
    }
    if name == "speed" {
        return speed::run(out, &gpu, &texture, renderer);
    }
    if name == "trails" {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        return trails::run(out, &gpu, &texture, renderer);
    }
    if name == "trees" {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        return trees::run(out, &gpu, &texture, renderer);
    }
    if name == "trick" {
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        return tricks::run(out, &gpu, &texture, renderer);
    }
    if name == "people" {
        return people::run(out, &gpu, renderer);
    }
    if name == "cloth" {
        return cloth::run(out, &gpu, &texture, renderer);
    }
    if name == "skier" {
        return skier::run(out, &gpu, &texture, renderer);
    }
    if name == "finish" {
        let drop = drop_scene
            .strip_prefix("drop-")
            .and_then(|n| n.parse().ok())
            .and_then(|n: usize| n.checked_sub(1))
            .unwrap_or(0);
        return finishes::run(place, drop, out, &gpu, &texture, renderer);
    }
    if let Some(leg) = name.strip_prefix("expedition-finish-") {
        let leg: usize = leg
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .filter(|&i| i < crate::game::expedition::LEGS)
            .ok_or("expected expedition-finish-1..expedition-finish-6")?;
        return finishes::run_expedition(leg, out, &gpu, &texture, renderer);
    }
    if let Some(leg) = name.strip_prefix("expedition-") {
        let leg: usize = leg
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .filter(|&i| i < crate::game::expedition::LEGS)
            .ok_or("expected expedition-1..expedition-6")?;
        return capture_expedition(leg, out, &gpu, &texture, renderer);
    }
    // A lip as a skier sees it from 35 m up the line, numbered down the list.
    let lip = match name.strip_prefix("jump-") {
        Some(number) => {
            let number = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let jump = number
                .and_then(|n| place.jumps().get(n))
                .ok_or("unknown jump")?;
            Some((jump.line, place.lip(jump)))
        }
        None => None,
    };
    // `over-south` shows the whole place from that side.
    let mut ride = match name {
        "over-north" | "over-east" | "over-south" | "over-west" => Ride::mountain(place, 0, None)?,
        _ if let Some((line, (at, _))) = lip => Ride::mountain(place, line, Some(at))?,
        "groomed-carve" | "sled" | "vista" | "hill-north" | "hill-south" | "hill-east"
        | "hill-west" => Ride::new(Lane::Groomed),
        "powder-trench" | "far-tracks" => Ride::new(Lane::Powder),
        "ice" => Ride::new(Lane::Ice),
        "couloir" => Ride::mountain(place, 1, Some((893., 530.)))?,
        "forest" => Ride::mountain(place, 0, Some((1831., 2301.)))?,
        "piste" => Ride::mountain(place, 5, Some((2850., 1080.)))?,
        "backlit-spray" => Ride::mountain(place, 3, Some((1505., 2990.)))?,
        "character" => Ride::mountain(place, 5, None)?,
        "powder" => Ride::mountain(place, 3, Some((1280., 1770.)))?,
        "summit-north" | "summit-east" | "summit-south" | "summit-west" => {
            Ride::mountain(place, 2, None)?
        }
        "valley" | "valley-north" | "valley-south" | "valley-east" | "valley-west" => {
            Ride::mountain(place, 3, Some((1580., 3020.)))?
        }
        _ => {
            let i = name
                .strip_prefix("drop-")
                .and_then(|d| d.parse::<usize>().ok())
                .filter(|i| (1..=place.drops.len()).contains(i))
                .ok_or_else(|| {
                    let last = place.drops.len();
                    format!("no scene {name}. {} has drop-1 to drop-{last}", place.name)
                })?;
            Ride::mountain(place, i - 1, None)?
        }
    };
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    let mut s = ride.advance(0., Default::default());
    let mut view = camera.update(&s, &*ride.hill, 0., Default::default(), Default::default());
    for _ in 0..if name == "far-tracks" {
        1536
    } else if name.starts_with("drop-") || lip.is_some() {
        60
    } else if name == "powder-trench" {
        165
    } else {
        192
    } {
        s = ride.advance(1. / 60., Default::default());
        renderer.animate(&s, &*ride.hill);
        let (hill, _, spray) = ride.snow();
        renderer.particles.emit(&gpu.queue, &**hill, spray, s.time);
        view = camera.update(
            &s,
            &*ride.hill,
            1. / 60.,
            Default::default(),
            Default::default(),
        );
    }
    let mut at = s.com;
    if name == "far-tracks" {
        at = glam::DVec3::new(60., ride.hill.height(60., 191.), 191.);
    }
    if name == "vista" {
        at = glam::DVec3::new(-7., ride.hill.height(-7., 138.) + 5., 138.);
    }
    use glam::DVec3;
    if let Some((location @ ("summit" | "valley" | "hill"), direction)) = name.split_once('-') {
        let (x, z, height, pitch) = if location == "summit" {
            (1140., 433., 28., -0.22)
        } else if location == "hill" {
            (52., 158., 4., -0.16)
        } else {
            (1580., 3020., 5., 0.064)
        };
        view.eye = DVec3::new(x, ride.hill.height(x, z) + height, z);
        let axis = match direction {
            "north" => -DVec3::Z,
            "east" => DVec3::X,
            "west" => -DVec3::X,
            _ => DVec3::Z,
        };
        view.direction = (axis + DVec3::Y * pitch).normalize();
        view.roll = 0.;
        view.fov = 62.;
    }
    if let Some(number) = name.strip_prefix("drop-") {
        let i = number.parse::<usize>().unwrap() - 1;
        let (x, z) = place.drops[i].at;
        let (u, v) = place.drops[i].line[0];
        view.eye = DVec3::new(x, ride.hill.height(x, z) + 4.8, z);
        let ahead = DVec3::new(u - x, 0., v - z).normalize();
        view.direction = (ahead - DVec3::Y * 0.39).normalize();
        view.fov = 60.;
        view.roll = 0.;
    }
    if let Some((_, ((x, z), (dx, dz)))) = lip {
        let (x, z) = (x - dx * 35., z - dz * 35.);
        view.eye = DVec3::new(x, ride.hill.height(x, z) + 3., z);
        view.direction = DVec3::new(dx, -0.42, dz).normalize();
        view.fov = 60.;
        view.roll = 0.;
    }
    if let Some(from) = name.strip_prefix("over-") {
        let (low, high) = place.heights;
        let half = 0.5 * place.size as f64;
        let (dx, dz) = match from {
            "north" => (0., -1.),
            "east" => (1., 0.),
            "west" => (-1., 0.),
            _ => (0., 1.),
        };
        let middle = DVec3::new(half, low + 0.35 * (high - low), half);
        view.eye = middle + DVec3::new(dx, 0.42, dz) * 2.3 * half;
        view.direction = (middle - view.eye).normalize();
        view.fov = 48.;
        view.roll = 0.;
    }
    let offset = match name {
        "character" => Some(DVec3::new(-1.49, 0.22, 2.06)),
        "powder" => Some(DVec3::new(1.5, 2.6, -4.4)),
        "valley" => Some(DVec3::new(0., 3., -32.)),
        "vista" => Some(glam::DVec3::new(-15., 8.5, -37.)),
        "far-tracks" => Some(glam::DVec3::new(-356., 351.5, 0.)),
        "backlit-spray" => {
            renderer.cfg.sun = [0.104, 0.253, 1.];
            Some(glam::DVec3::new(0.89, 0.40, -4.7))
        }
        "powder-trench" => Some(glam::DVec3::new(2.15, 2.18, -4.3)),
        _ => None,
    };
    if let Some(offset) = offset {
        view.eye = at + offset;
        view.direction = (-offset).normalize();
        view.roll = 0.;
        view.fov = if name == "character" {
            44.
        } else if name == "far-tracks" {
            27.
        } else if name == "vista" {
            61.
        } else {
            52.
        };
    }
    let target = texture.create_view(&Default::default());
    renderer.freeze(&gpu);
    let mut them = Vec::new();
    skier::crowd(&mut them, &mut renderer, view, &*ride.hill, &s);
    renderer.timer = crate::timing::Timer::new(&gpu.device);
    renderer.draw(&gpu, &target, size, &mut ride, &s, view);
    let cold = read_pixels(&gpu, &texture, extent);
    if let Some(t) = &mut renderer.timer {
        t.resolve_ready(&gpu);
        gpu.device.poll(PollType::wait_indefinitely()).unwrap();
    }
    if let Some(ms) = renderer.timer.take().and_then(|t| t.sample()) {
        eprintln!("GPU pass intervals can overlap, {name} at {width}x{height} (ms)");
        for (label, duration) in crate::timing::NAMES.iter().zip(ms) {
            eprintln!("  {label:16} {duration:.5}");
        }
    } else {
        eprintln!("GPU timestamps unavailable");
    }

    // Log exact repeatability as well as the one-code tolerance.
    renderer.camera_cut();
    renderer.draw(&gpu, &target, size, &mut ride, &s, view);
    let pixels = read_pixels(&gpu, &texture, extent);
    renderer.thaw();
    let mut worst = 0;
    let mut changed = 0;
    for (a, b) in pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cold.as_chunks::<4>().0)
    {
        let delta = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap();
        worst = worst.max(delta);
        changed += usize::from(delta > 1);
    }
    eprintln!("Frozen RGB maximum delta {worst}");
    if changed > 0 {
        eprintln!(
            "Frozen draws differed by more than one code value at {changed} pixels, maximum {worst}"
        );
    }
    drop(cold);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    save(&out.join(format!("{name}.png")), extent, &pixels)?;
    drop(pixels);
    if frames > 0 {
        use std::{fmt::Write, time::Instant};
        let mut csv = String::from("frame,sim_ms,clip_ms,frame_ms,ticks,worst_tick_us\n");
        let target = texture.create_view(&Default::default());
        // Collect raw timestamp samples separately from the wall-time
        // series. Resolving queries requires an extra GPU round trip.
        let mut passes = crate::timing::NAMES.join(",") + "\n";
        for i in 0..frames + 30 {
            if (6..30).contains(&i) {
                renderer.timer = crate::timing::Timer::new(&gpu.device);
            }
            let t = Instant::now();
            let mut last = t;
            let mut worst = 0.;
            let mut ticks = 0;
            let s = ride.advance_observed(1. / 60., Default::default(), |_| {
                let now = Instant::now();
                worst = f64::max(worst, (now - last).as_secs_f64() * 1e6);
                ticks += 1;
                last = now;
            });
            let sim = t.elapsed().as_secs_f64() * 1000.;
            let view = camera.update(
                &s,
                &*ride.hill,
                1. / 60.,
                Default::default(),
                Default::default(),
            );
            skier::crowd(&mut them, &mut renderer, view, &*ride.hill, &s);
            renderer.draw(&gpu, &target, size, &mut ride, &s, view);
            gpu.device.poll(PollType::wait_indefinitely()).unwrap();
            if let Some(mut timer) = renderer.timer.take() {
                timer.resolve_ready(&gpu);
                gpu.device.poll(PollType::wait_indefinitely()).unwrap();
                if let Some(ms) = timer.sample() {
                    passes += &ms.map(|v| format!("{v:.6}")).join(",");
                    passes.push('\n');
                }
            }
            if i >= 30 {
                writeln!(
                    csv,
                    "{},{sim:.5},{:.5},{:.5},{ticks},{worst:.4}",
                    i - 30,
                    renderer.fill_ms,
                    t.elapsed().as_secs_f64() * 1000.
                )
                .unwrap();
            }
        }
        std::fs::write(out.join(format!("{name}-{width}x{height}-gpu.csv")), passes)
            .map_err(|e| e.to_string())?;
        std::fs::write(out.join(format!("{name}-{width}x{height}.csv")), csv)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The gains a logged run is skied with again: its own, or with `NOW` set those of this
/// build for the same skier.
fn gains(run: &crate::runlog::Run) -> firn_sim::skier::SkierTuning {
    let then = &run.header.skier;
    if std::env::var_os("NOW").is_none() {
        return then.clone();
    }
    firn_sim::skier::SkierTuning {
        size: then.size,
        ..Default::default()
    }
}

/// Lights the scene for `TIME=Dawn` (what the player plays in, and the default) or
/// another time of day. `SHADE=1` puts the sun behind the mountain instead.
fn daylight(renderer: &mut Renderer) {
    let time = std::env::var("TIME").ok();
    let time = time.and_then(|name| ron::from_str(&name).ok());
    let time = time.unwrap_or(crate::settings::TimeOfDay::Dawn);
    let cfg = &mut renderer.cfg;
    time.apply(cfg);
    if std::env::var("SHADE").is_ok() {
        cfg.sun = [0.1, 0.17, -0.98];
    }
}

/// The approach to the second gate of a leg as one sees it in play, steered by a robot, at
/// 100, 60 and 25 m or `AWAY=80,40`. `SEED=` picks another trip, and `WEATHER="Storm day"`
/// another weather than that of the leg.
fn capture_expedition(
    leg: usize,
    out: &std::path::Path,
    gpu: &Gpu,
    texture: &Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    use crate::game::expedition::{Expedition, leg_weather, mountain};
    use firn_sim::pilot::{Pilot, Plan};
    use firn_sim::{sim::Setup, ski::SkiPreset, weather::presets};
    let var = |name| std::env::var(name).ok();
    let seed = var("SEED").and_then(|s| s.parse().ok());
    let seed = seed.unwrap_or(3_723_703_601);
    let away = var("AWAY").unwrap_or("100,60,25".into());
    let away: Vec<f64> = away.split(',').filter_map(|m| m.parse().ok()).collect();
    let weather = match var("WEATHER") {
        Some(name) => {
            let found = presets().into_iter().find(|p| p.name == name);
            found.ok_or("no such weather")?
        }
        None => leg_weather(leg),
    };
    let mut world = firn_world::World::build(mountain())?;
    let snow = Default::default();
    world.apply_conditions(&weather, &snow);
    let (trip, spawn) = Expedition::preview(seed, leg, &world);
    let gate = trip.next_gate().unwrap();
    daylight(&mut renderer);
    renderer.route_flags(&trip.flags, trip.next);
    let setup = Setup::in_weather(SkiPreset::AllMountain, &weather);
    let mut ride = Ride::real_mountain(world, spawn, setup, Default::default(), snow);
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    renderer.camera_cut();
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let mut pilot = Pilot::new(Plan::Glide, 2);
    let mut left = away.into_iter().peekable();
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    // Every frame is drawn, so that the snow in the air is there.
    for _ in 0..60 * 40 {
        pilot.plan = Plan::Reach {
            x: gate.x,
            z: gate.z + 5.,
            speed: 13.5,
        };
        let input = pilot.drive(ride.sim().unwrap(), &*ride.hill);
        let s = ride.advance(1. / 60., input);
        renderer.animate(&s, &*ride.hill);
        let (hill, _, spray) = ride.snow();
        renderer.particles.emit(&gpu.queue, &**hill, spray, s.time);
        let still = Default::default();
        let view = camera.update(&s, &*ride.hill, 1. / 60., still, Default::default());
        let size = [extent.width, extent.height];
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        gpu.device.poll(PollType::wait_indefinitely()).unwrap();
        let Some(&next) = left.peek() else {
            return Ok(());
        };
        if gate.z - s.com.z <= next {
            left.next();
            let pixels = read_pixels(gpu, texture, extent);
            let path = out.join(format!("expedition-{}-{next}m.png", leg + 1));
            save(&path, extent, &pixels)?;
            eprintln!("{} in {}", path.display(), weather.name);
        }
    }
    Err("the robot never got there".into())
}

pub(crate) fn save(path: &std::path::Path, extent: Extent3d, pixels: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    encode_png(file, extent, pixels, png::Compression::default())
}

pub(crate) fn encode_png(
    file: std::fs::File,
    extent: Extent3d,
    pixels: &[u8],
    compression: png::Compression,
) -> Result<(), String> {
    let mut output = std::io::BufWriter::new(file);
    let mut png = png::Encoder::new(&mut output, extent.width, extent.height);
    png.set_compression(compression);
    png.set_color(png::ColorType::Rgba);
    let mut writer = png.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    std::io::Write::flush(&mut output).map_err(|e| e.to_string())
}

pub(crate) fn read_pixels(gpu: &Gpu, texture: &Texture, extent: Extent3d) -> Vec<u8> {
    try_read_pixels(gpu, texture, extent, || true).expect("offscreen readback")
}

pub(crate) fn try_read_pixels(
    gpu: &Gpu,
    texture: &Texture,
    extent: Extent3d,
    blocking: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    use std::{sync::mpsc, time::Duration};
    let Extent3d { width, height, .. } = extent;
    let stride = (width * 4).next_multiple_of(256);
    let buffer = gpu.device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(stride) * u64::from(height),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        extent,
    );
    gpu.queue.submit([enc.finish()]);
    let (tx, rx) = mpsc::sync_channel(1);
    buffer.map_async(MapMode::Read, .., move |r| {
        let _ = tx.send(r);
    });
    // Submissions service the callback during play. A blocking device poll
    // shares a lock with present, so only use it offscreen or at shutdown.
    loop {
        if blocking() {
            gpu.device
                .poll(PollType::wait_indefinitely())
                .map_err(|e| e.to_string())?;
        }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(e) => return Err(e.to_string()),
            Ok(result) => {
                result.map_err(|e| e.to_string())?;
                break;
            }
        }
    }
    let data = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in data.chunks_exact(stride as usize) {
        pixels.extend_from_slice(&row[..width as usize * 4]);
    }
    drop(data);
    buffer.unmap();
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    const SIZE: [u32; 2] = [480, 300];

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn a_close_photo_keeps_the_snow_beneath_translucent_ice() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let format = TextureFormat::Rgba8UnormSrgb;
        let mut renderer = Renderer::new(&gpu, format);
        GraphicsTier::High.apply(&mut renderer.cfg);
        let mut ride = Ride::new(Lane::Powder);
        let s = ride.advance(0., Default::default());
        let x = Lane::Powder.centre();
        let z = 50.;
        let view = crate::camera::View {
            eye: DVec3::new(x, ride.hill.height(x, z) + 0.22, z),
            direction: DVec3::new(0.3, -0.9, 0.4).normalize(),
            fov: 55.,
            ..Default::default()
        };
        let mut photo = |crystals| {
            renderer.cfg.snow_layers.crystals = crystals;
            renderer.camera_cut();
            let shot = renderer.photograph(&gpu, format, [1280, 720], &mut ride, &s, view, None);
            read_pixels(&gpu, &shot, shot.size())
        };
        // Warm the terrain window before isolating the contribution of the
        // facets. These transmit most of the colour of the surface below.
        let _ = photo(false);
        let ground = photo(false);
        let ice = photo(true);
        let repeat = photo(true);
        let differences = ice.iter().zip(&repeat).filter(|(a, b)| a != b).count();
        assert_eq!(differences, 0, "ice changed on a second still exposure");
        let brightness = |p: &[u8; 4]| p[..3].iter().copied().map(u16::from).sum::<u16>();
        let mut changed = 0;
        let mut darkened = 0;
        for (a, b) in ground.as_chunks::<4>().0.iter().zip(ice.as_chunks::<4>().0) {
            let (snow, facet) = (brightness(a), brightness(b));
            changed += usize::from(snow.abs_diff(facet) > 3 * 6);
            darkened += usize::from(snow > 3 * 128 && facet * 2 < snow);
        }
        assert!(changed > 100, "ice should be visible in the close-up");
        assert!(
            darkened * 100 < changed,
            "{darkened} dark pixels among {changed} changed"
        );
    }

    #[test]
    fn capture_keeps_its_snow_layers_when_the_session_changes() {
        for selection in ["none", "crystals,settle", "all"] {
            let layers = snow_layers(selection).unwrap();
            let mut cfg = Settings {
                snow_layers: layers,
                ..Settings::default()
            };
            for storm in [0., 0.75, 1.] {
                let session = Settings {
                    storm,
                    snow_layers: snow_layers("powder").unwrap(),
                    ..Settings::default()
                };
                follow_session(&mut cfg, session);
                assert_eq!(cfg.snow_layers, layers);
                assert_eq!(cfg.storm, storm);
            }
        }
    }

    #[test]
    fn snow_layers_are_independent_and_old_files_default_to_enabled() {
        let all = snow_layers("all").unwrap();
        assert_eq!(all, crate::settings::Settings::default().snow_layers);
        assert_eq!(all, ron::from_str::<SnowLayers>("()").unwrap());
        assert_eq!(
            all,
            snow_layers("crystals,fill,settle,powder,transmission").unwrap()
        );
        let none = snow_layers("none").unwrap();
        assert_eq!(
            snow_layers("fill,settle").unwrap(),
            SnowLayers {
                fill: true,
                settle: true,
                ..none
            }
        );
        for invalid in ["", "al", "none,fill", "fill,", "powders"] {
            assert!(snow_layers(invalid).is_err());
        }
    }

    /// The hill as seen from `eye`, looking down it and a little to the left.
    fn picture(gpu: &Gpu, renderer: &mut Renderer, ride: &mut Ride, x: f64, z: f64) -> Vec<u8> {
        let extent = Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        };
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: None,
            size: extent,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        let s = ride.advance(0., Default::default());
        let mut view =
            Camera::default().update(&s, &*ride.hill, 0., Default::default(), Default::default());
        view.eye = DVec3::new(x, ride.hill.height(x, z) + 4., z);
        view.direction = DVec3::new(0.45, -0.16, 0.9).normalize();
        view.roll = 0.;
        renderer.camera_cut();
        renderer.freeze(gpu);
        let target = texture.create_view(&Default::default());
        renderer.draw(gpu, &target, SIZE, ride, &s, view);
        let pixels = read_pixels(gpu, &texture, extent);
        renderer.thaw();
        pixels
    }

    /// After a mountain run the Test Hill once kept the mountain's far ground,
    /// distant range and baked shadows, and its thrown snow would come back when the
    /// clock of the new run got to the same time.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn another_hill_leaves_nothing_of_the_last_one() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let format = TextureFormat::Rgba8UnormSrgb;
        let mut hill = Ride::new(Lane::Groomed);
        let mut mountain = Ride::mountain(&firn_world::mountains()[0], 5, None).unwrap();
        // Snow thrown on the mountain, in the air at the time and place of the
        // picture of the hill.
        let at = DVec3::new(54.7, hill.hill.height(52., 158.) + 3., 163.4);
        let thrown = firn_sim::snow::Thrown {
            parcel: firn_sim::snow::Parcel {
                position: at,
                velocity: DVec3::Y,
                mass: 0.3,
                density: 120.,
                age: 0.,
            },
            edge: [at + DVec3::X, at - DVec3::X],
            previous_edge: [at + DVec3::X, at - DVec3::X],
            span: 0.014,
        };
        let spray = [(hill.snapshot().time - 0.1, thrown)];
        let ground = firn_sim::test_hill::TestHill::default();
        let mut hill_shot = |r: &mut Renderer| picture(&gpu, r, &mut hill, 52., 158.);
        let mut mountain_shot = |r: &mut Renderer| picture(&gpu, r, &mut mountain, 2850., 1080.);
        let (mut a, mut b) = (Renderer::new(&gpu, format), Renderer::new(&gpu, format));
        let fresh = hill_shot(&mut a);
        let mountain_later = mountain_shot(&mut a);
        let mountain_fresh = mountain_shot(&mut b);
        b.particles
            .emit_timed(&gpu.queue, &ground, spray.into_iter());
        let hill_later = hill_shot(&mut b);
        for (name, now, then) in [
            ("Test Hill", &hill_later, &fresh),
            ("mountain", &mountain_later, &mountain_fresh),
        ] {
            let off = (now.as_chunks::<4>().0.iter())
                .zip(then.as_chunks::<4>().0)
                .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 8))
                .count();
            println!("{name}: {off} pixels differ");
            assert!(off < 150, "{name}: {off} pixels differ from a fresh start");
        }
    }
}
