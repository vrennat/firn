//! Matched shots on the playable mountain. Keep the same ski path for
//! `--snow none`, one layer, and the combined picture on a given tier.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save, trails::env};
use crate::{camera::View, game::loader::load_or_build};
use firn_sim::{
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    ski::SkiPreset,
    terrain::Terrain,
    weather::presets,
};
use glam::DVec3;
use std::path::Path;

const DT: f64 = 1. / 60.;

pub(super) fn run(
    study: &str,
    out: &Path,
    frames: usize,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let stopping = study == "stop";
    let storm = study == "refill";
    let close = study == "grains";
    let crossing = study == "cross";
    let locked = storm || close || study == "bank";
    if !locked && !stopping && !crossing && study != "turns" {
        return Err(
            "expected snow-stop, snow-turns, snow-cross, snow-bank, snow-refill or snow-grains"
                .into(),
        );
    }
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    super::daylight(&mut renderer);
    let place = firn_world::mountain(firn_world::HOME).unwrap();
    let snow = Default::default();
    let weather = &presets()[if storm { 2 } else { 0 }];
    let world = load_or_build(place, weather, &snow)?;
    // North Bowl. X and Z let us repeat this e.g. among the White Pines.
    let (x, z) = if storm { (1280., 824.) } else { (1255., 427.) };
    let (x, z) = (env("X", x), env("Z", z));
    let n = world.surface(x, z).normal();
    let heading = DVec3::new(n.x, 0., n.z).normalize_or(DVec3::Z);
    let spawn = Spawn {
        x,
        z,
        speed: env("SPEED", 13.),
        heading,
    };
    let setup = Setup::in_weather(SkiPreset::Powder, weather);
    let mut ride = Ride::real_mountain(world, spawn, setup, Default::default(), snow);
    let sun = crate::render::sun_over(renderer.cfg.sun, ride.hill.world()).as_dvec3();
    let bearing = sun.x.atan2(sun.z) + env("ANGLE", -11.).to_radians();
    let toward = DVec3::new(bearing.sin(), 0., bearing.cos());
    let plan = if stopping {
        Plan::Stop
    } else {
        Plan::Links {
            stick: 0.8,
            across: 0.8,
        }
    };
    let mut pilot = Pilot::new(plan, 42);
    let mut camera = Camera::default();
    let target = texture.create_view(&Default::default());
    let size = [texture.width(), texture.height()];
    let rig = std::env::var("RIG").unwrap_or_default();
    let stats = std::env::var_os("STATS").is_some();
    let start = env(
        "START",
        if crossing {
            0.
        } else if stopping {
            0.8
        } else {
            1.5
        },
    );
    let first = (start / DT).round().clamp(1., 3600.) as usize;
    let count = if locked {
        1
    } else if frames > 0 {
        frames
    } else {
        61
    };
    let mut fixed = View::default();
    if crossing {
        // Leave both a physical trench and the fine prints of the first
        // descent. Restart exactly as in play, keeping the snow in place.
        let mut point = DVec3::ZERO;
        for i in 1..=108 {
            let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            if i == 57 {
                point = s.skis[0].pose.p;
            }
            if i == 108 {
                point.y = ride.hill.height(point.x, point.z);
                let side = DVec3::Y.cross(heading);
                let eye = point + side * 1.4 - heading * 1.8 + DVec3::Y * env("HEIGHT", 2.9);
                fixed = View {
                    eye,
                    direction: (point - eye).normalize(),
                    fov: env("FOV", 56.),
                    ..Default::default()
                };
                renderer.draw(gpu, &target, size, &mut ride, &s, fixed);
            }
        }
        let across = DVec3::Y.cross(heading);
        let from = point - across * 6. - heading * 3.8;
        ride.restart(Some(Spawn {
            x: from.x,
            z: from.z,
            heading: (across + heading * 0.47).normalize(),
            speed: spawn.speed,
        }));
        pilot = Pilot::new(Plan::Glide, 42);
    }
    let mut focus = None;
    let mut s = ride.snapshot().clone();
    for i in 1..first + count {
        s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
        let a = s.skis[0].pose.p;
        let b = s.skis[1].pose.p;
        let midpoint = (a + b) * 0.5;
        if locked {
            // No drifting spray between the camera and the moving wall.
            let _ = ride.snow().2.drain_timed(s.time).count();
            if i == first.saturating_sub(12) {
                focus = Some((a, s.velocity.normalize_or(heading)));
            }
            if i != first {
                continue;
            }
        }
        let floor = |mut p: DVec3| {
            p.y = ride.hill.height(p.x, p.z);
            p
        };
        if locked {
            // Leave the camera beside the outside ski, just behind its tail.
            let (focus, along) = focus.unwrap_or((a - heading * 1.55, heading));
            let cross = DVec3::Y.cross(along).normalize_or(DVec3::X);
            let cross = cross * env("SIDE", 1.);
            let focus = focus - along * env("BEHIND", 0.);

            let offset = if close {
                cross * 0.32 - along * 0.18
            } else {
                cross * 1.35 - along * 0.7
            };
            let height = env("HEIGHT", if close { 0.18 } else { 0.62 });
            let eye = floor(focus + offset) + DVec3::Y * height;
            let at = floor(focus) - DVec3::Y * if close { 0.025 } else { 0.065 };
            fixed = View {
                eye,
                direction: (at - eye).normalize(),
                fov: 51.,
                ..Default::default()
            };
            break;
        }
        let view = if crossing {
            fixed
        } else if rig == "light" {
            // Keep the sun in frame as the skier crosses its path.
            let eye =
                floor(midpoint - toward * env("DISTANCE", 5.2)) + DVec3::Y * env("HEIGHT", 0.58);
            let at = s.com + DVec3::Y * env("LIFT", 0.24);
            View {
                eye,
                direction: (at - eye).normalize(),
                fov: env("FOV", 46.),
                ..Default::default()
            }
        } else if rig == "side" || rig == "low" {
            let across = DVec3::Y.cross(heading);
            let offset = if rig == "side" {
                across * 5.3
            } else {
                across * 1.6 - heading * 4.1
            };
            let eye = floor(midpoint + offset) + DVec3::Y * env("HEIGHT", 0.62);
            let at = s.com - heading * 0.8 - DVec3::Y * 0.28;
            View {
                eye,
                direction: (at - eye).normalize(),
                fov: 52.,
                ..Default::default()
            }
        } else {
            camera.update(&s, &*ride.hill, DT, Default::default(), Default::default())
        };
        let started = std::time::Instant::now();
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        if stats {
            eprintln!(
                "{study} frame {i} {:.3} ms",
                started.elapsed().as_secs_f64() * 1e3
            );
        }
        if i >= first && (frames > 0 || (i - first).is_multiple_of(12)) {
            let path = out.join(format!("{study}-{:04}.png", i - first));
            save(
                &path,
                texture.size(),
                &read_pixels(gpu, texture, texture.size()),
            )?;
        }
    }
    if !locked {
        return Ok(());
    }
    eprintln!(
        "Active sluff {:.3} kg",
        ride.sim().unwrap().tiles.sluff.mass()
    );
    let base = s.time;
    let weather = ride.sim().unwrap().tiles.weather();
    let ages: &[f64] = if storm {
        &[0., 10., 25., 45., 75.]
    } else {
        &[0., 0.33, 0.67, 1.2]
    };
    let pictures = if frames > 0 { frames } else { ages.len() };
    for i in 0..pictures {
        let age = if frames == 0 {
            ages[i]
        } else {
            i as f64 * ages.last().unwrap() / frames.saturating_sub(1).max(1) as f64
        };
        if storm {
            // A time lapse with just the weather clock advanced.
            s.time = base + age;
            ride.sim_mut()
                .unwrap()
                .tiles
                .weather_to(weather + age * setup.weather_rate());
        } else {
            // Continue the actual descent. The loose front must move on
            // and expose the bed instead of churning in the same spot.
            while s.time + DT * 0.5 < base + age {
                let now = s.time;
                s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
                let _ = ride.snow().2.drain_timed(s.time).count();
                if s.time <= now {
                    return Err("snow capture stopped advancing".into());
                }
            }
        }
        eprintln!(
            "{study} +{age:.3} s, {:?}, {:.0} mm sinkage",
            s.skis[0].surface,
            s.skis[0].sinkage * 1000.
        );
        // Let the terrain window and its lighting settle before the first image.
        for _ in 0..if i == 0 { 12 } else { 1 } {
            renderer.draw(gpu, &target, size, &mut ride, &s, fixed);
        }
        let path = out.join(format!("{study}-{i:04}.png"));
        save(
            &path,
            texture.size(),
            &read_pixels(gpu, texture, texture.size()),
        )?;
    }
    Ok(())
}
