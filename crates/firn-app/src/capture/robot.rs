//! Live, consecutive chase frames. Use the same timestamped inputs, interpolation,
//! snow drains and drawing path as windowed play, including during warm-up.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::game::loader::load_or_generate_sync;
use firn_sim::{
    pilot::{Pilot, Plan, aim},
    sim::{Setup, Spawn},
    ski::SkiPreset,
    skier::SkierTuning,
    snapshot::SkierMode,
    terrain::Terrain,
    test_hill::Lane,
    trials::Trial,
    weather::presets,
};
use glam::DVec3;
use std::{fmt::Write, fs, path::Path, time::Instant};

const DT: f64 = 1. / 60.;

fn start(name: &str) -> Result<(Ride, Pilot, usize), String> {
    let (terrain, action) = name
        .trim_start_matches("robot-")
        .split_once('-')
        .ok_or("expected robot-{hill|mountain}-action")?;
    let (trial, frames) = match action {
        "overview" | "distant" if terrain == "mountain" => ("links-firm", 1),
        "links" => ("links-firm", 45),
        "carve" => ("links-firm", 105),
        "slip" | "skid" => ("slip", 114),
        "powder" => ("links-powder", 116),
        // A hard stop in deep snow, and a straight run seen from in front.
        "stop" | "storm-stop" if terrain == "mountain" => ("links-powder", 190),
        "wake" | "storm-wake" if terrain == "mountain" => ("links-powder", 100),
        "impact" | "crash" => ("random", 0),
        "edge" if terrain == "mountain" => ("links-firm", 0),
        "glide" | "profile" | "tuck" => ("turn-firm", 54),
        _ => return Err("unknown pilot action".into()),
    };
    let trial = Trial::named(trial).unwrap();
    let storm = action.starts_with("storm-");
    let deep = matches!(action.trim_start_matches("storm-"), "stop" | "wake");
    let powder = action == "powder" || deep;
    let edge = action == "edge";
    let crash = frames == 0 && !edge;
    let setup = Setup {
        ski: if powder {
            SkiPreset::Powder
        } else {
            SkiPreset::AllMountain
        },
        ..Setup::default()
    };
    let mut spawn = Spawn {
        heading: aim(-trial.start),
        speed: if crash { 18. } else { trial.speed },
        ..Spawn::default()
    };
    let snow = Default::default();
    let mut tune = SkierTuning::default();
    if crash {
        // Without balance or the steadying hand the skier soon goes down.
        tune.balance = [0.0; 2];
        tune.steady.side[1] = 0.0;
        tune.steady.fore[1] = 0.0;
        tune.steady.body = 0.0;
        tune.steady.skis[2] = 0.0;
        tune.steady.step[2] = 0.0;
        tune.steady.hold[1] = 0.0;
    }
    let ride = match terrain {
        "hill" => {
            let lane = if powder { Lane::Powder } else { Lane::Groomed };
            spawn.x = lane.centre();
            spawn.z = if trial.slope >= 20. || crash {
                194.
            } else {
                45.
            };
            let mut ride = Ride::real_test_hill(lane, setup, tune, snow);
            ride.restart(Some(spawn));
            ride
        }
        "mountain" => {
            let preset = &presets()[if edge || storm { 2 } else { 0 }];
            let world = load_or_generate_sync(preset, &snow)?;
            (spawn.x, spawn.z) = if deep && !storm {
                (2839.3, 565.1)
            } else if powder || deep || crash {
                (1570., 610.)
            } else if edge {
                (3165., 1626.)
            } else if action == "links" {
                // The lower piste gives the pilot room for three full
                // changes of direction before the runout.
                let mountain = firn_world::Mountain::parse(firn_world::MOUNTAIN)?;
                (mountain.piste_x(2800.), 2800.)
            } else {
                (2850., 1080.)
            };
            let n = world.surface(spawn.x, spawn.z).normal();
            let down = DVec3::new(n.x, 0., n.z).normalize_or(DVec3::Z);
            spawn.heading = if edge {
                spawn.speed = 20.;
                DVec3::X
            } else if deep {
                spawn.speed = 9.;
                down
            } else {
                glam::DQuat::from_rotation_y(trial.start) * down
            };
            let setup = Setup {
                wind: crate::ride::wind_from_preset(preset),
                seed: preset.seed,
                ..setup
            };
            Ride::real_mountain(world, spawn, setup, tune, snow)?
        }
        _ => return Err("unknown pilot terrain".into()),
    };
    let plan = match action {
        "glide" | "profile" | "edge" => Plan::Glide,
        "tuck" => Plan::Schuss,
        "wake" | "storm-wake" => Plan::Glide,
        "stop" | "storm-stop" => Plan::Stop,
        _ => trial.plan,
    };
    Ok((ride, Pilot::new(plan, 42), frames))
}

pub(super) fn run(
    name: &str,
    out: &Path,
    frames: usize,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let (mut ride, mut pilot, mut end) = start(name)?;
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut crash = None;
    let mut csv = format!(
        "frame,mode,speed_mps,ticks,worst_tick_us,sim_ms,clip_ms,cpu_ms,gpu_ms,frame_ms,{}\n",
        crate::timing::NAMES.join(",")
    );
    let mut measured = 0;
    eprintln!(
        "{}x{} scale {} medium {}",
        size[0], size[1], renderer.cfg.scale, renderer.cfg.medium
    );
    let mut frame = 0;
    loop {
        frame += 1;
        if end == 0 && frame > 600 {
            return Err("pilot did not crash".into());
        }
        let sample = end != 0 && frame > end + 30;
        if sample {
            renderer.timer = crate::timing::Timer::new(&gpu.device);
        }
        let mut ticks = 0;
        let mut worst = 0.;
        let start = Instant::now();
        let mut last = start;
        let s = ride.advance_driven(
            DT,
            |r| pilot.drive(r.sim().unwrap(), &*r.hill),
            |_| {
                let now = Instant::now();
                worst = f64::max(worst, (now - last).as_secs_f64() * 1e6);
                last = now;
                ticks += 1;
            },
        );
        let ms = || start.elapsed().as_secs_f64() * 1e3;
        let sim = ms();
        if s.mode == SkierMode::Crashed && crash.is_none() {
            crash = Some(frame);
            if end == 0 {
                end = frame
                    + if name.ends_with("-impact") {
                        10
                    } else if name.ends_with("-edge") {
                        // `LATER=seconds` looks at another moment of the flight.
                        let later = std::env::var("LATER").ok().and_then(|s| s.parse().ok());
                        (later.unwrap_or(0.25) * 60.) as usize
                    } else {
                        42
                    };
            }
            eprintln!("fell at frame {frame}");
        }
        let view = match name {
            "robot-mountain-skid" | "robot-hill-skid" => {
                let mid = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
                let n = ride.hill.surface(mid.x, mid.z).normal();
                let down = (n * n.y - DVec3::Y).normalize_or(DVec3::Z);
                let at = mid - down * 0.63;
                let offset = n * 3.1 - down * 1.75;
                crate::camera::View {
                    eye: at + offset,
                    direction: -offset.normalize(),
                    fov: 44.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            "robot-mountain-profile"
            | "robot-hill-profile"
            | "robot-mountain-tuck"
            | "robot-hill-tuck" => {
                let front = s.velocity.normalize_or(DVec3::Z);
                let left = DVec3::Y.cross(front).normalize_or(DVec3::X);
                let offset = left * 2.75 + front * 1.65 + DVec3::Y * 0.72;
                crate::camera::View {
                    eye: s.com + offset,
                    direction: -offset.normalize(),
                    fov: 42.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            "robot-mountain-stop" | "robot-mountain-storm-stop" => {
                let mid = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
                let n = ride.hill.surface(mid.x, mid.z).normal();
                let down = (n * n.y - DVec3::Y).normalize_or(DVec3::Z);
                let side = s.skis[0].pose.q * DVec3::Z;
                let offset = n * 1.9 - down * 3.6 + side * 0.8;
                crate::camera::View {
                    eye: mid + offset,
                    direction: (down * 0.4 + n * 0.45 - offset).normalize(),
                    fov: 50.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            "robot-mountain-wake" | "robot-mountain-storm-wake" => {
                let front = s.velocity.normalize_or(DVec3::Z);
                let n = ride.hill.surface(s.com.x, s.com.z).normal();
                let offset = front * 2.2 + n * 3.4;
                crate::camera::View {
                    eye: s.com + offset,
                    direction: (-front * 1.4 - offset).normalize(),
                    fov: 58.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            "robot-mountain-overview" => {
                camera.overview_view(ride.hill.world().unwrap(), 3, Default::default(), DT)
            }
            "robot-mountain-distant" => {
                let focus = DVec3::new(1600., 2370., 1100.);
                let direction = DVec3::new(0., -0.36, -1.).normalize();
                crate::camera::View {
                    eye: focus - direction * 3000.,
                    direction,
                    fov: 36.,
                    roll: 0.,
                    ..Default::default()
                }
            }
            _ => camera.update(&s, &*ride.hill, DT, Default::default(), Default::default()),
        };
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        let cpu = ms();
        let wait = || {
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap()
        };
        wait();
        let whole = ms();
        if sample {
            // Resolve after the timed completion fence. A new timer each
            // frame gives raw intervals without F1's rolling average.
            let mut timer = renderer.timer.take().ok_or("GPU timestamps unavailable")?;
            timer.resolve_ready(gpu);
            wait();
            let span = timer.span_ms().ok_or("missing GPU interval")?;
            let passes = timer.sample().ok_or("missing GPU passes")?;
            writeln!(csv,
                "{measured},{:?},{:.3},{ticks},{worst:.3},{sim:.5},{:.5},{cpu:.5},{span:.5},{whole:.5},{}",
                s.mode, s.velocity.length(), renderer.fill_ms, passes.map(|x|format!("{x:.5}")).join(",")
            ).unwrap();
            measured += 1;
            if measured == frames {
                return fs::write(out.join(format!("{name}-{}x{}.csv", size[0], size[1])), csv)
                    .map_err(|e| e.to_string());
            }
        }
        if frame == end {
            let k = &s.skis;
            eprintln!(
                "{name} {frame} {:?} {:?} {:.2} m/s edge {:?} slip {:?} sink {:?} effort {:.2}",
                s.mode,
                k[0].surface,
                s.velocity.length(),
                k.map(|v| v.edge_angle.to_degrees()),
                k.map(|v| v.slip_speed),
                k.map(|v| v.sinkage),
                s.control.effort
            );
            let pixels = read_pixels(gpu, texture, extent);
            save(&out.join(format!("{name}.png")), extent, &pixels)?;
            if frames == 0 {
                return Ok(());
            }
        }
    }
}
