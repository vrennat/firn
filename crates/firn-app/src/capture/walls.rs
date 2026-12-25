//! A robot with two keys rides the curved walls of a place, seen through the
//! player's camera: `firn-app --capture walls-1 --mountain halfmoon --out DIR`.
//! `FROM` and `TO` are seconds, `EVERY` the step between frames and `KEY` how hard
//! the keys are pressed. All frames go into one sheet, `ACROSS` in a row. With
//! `COST=1` it keeps no pictures but times every frame, and with `HUD=1` the last frame
//! is also drawn with what the player reads over it, and with
//! `EYE=along,left,up` the camera stands there from the skier instead, m.
//! `TRICK=wall,spin,flip,let go` has a robot do that on the so-many-th wall, 1 the way
//! a plain air turns and -1 the other. `SEED` picks the robot, and `FROM` and `TO` then
//! count from the lip. `WEATHER` is the number of the weather, 0 for a blue sky.
use super::{Gpu, Renderer, Ride, read_pixels, save};
use crate::{
    camera::Camera,
    controls::InputDevice,
    game::{GameSession, UiCommand, loader::load_or_build},
    settings::UserSettings,
    ui::UiOverlay,
};
use firn_sim::{
    sim::{Setup, Sim, TICK},
    skier::SkierTuning,
    walls::{
        Habits, Keys, Rider,
        stunt::{Stunt, Stunter},
    },
    weather::presets,
};
use glam::DVec3;
use std::{path::Path, time::Instant};

pub(super) fn run(
    place: &std::sync::Arc<firn_world::Mountain>,
    drop: usize,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let number = |name: &str, usual: f64| match std::env::var(name) {
        Ok(v) => v.parse().map_err(|_| format!("{name} is a number")),
        Err(_) => Ok(usual),
    };
    let (mut from, mut to, every) = (
        number("FROM", 0.)?,
        number("TO", 12.)?,
        number("EVERY", 1.)?,
    );
    let across = number("ACROSS", 4.)?.max(1.) as usize;
    let eye: Option<Vec<f64>> = std::env::var("EYE")
        .ok()
        .map(|v| v.split(',').filter_map(|v| v.parse().ok()).collect());
    let snow = Default::default();
    let preset = &presets()[number("WEATHER", 0.)? as usize];
    let world = load_or_build(place, preset, &snow)?;
    let mut spawn = crate::ride::drop_spawn(&world, drop.saturating_sub(1))?;
    spawn.speed = number("SPEED", spawn.speed)?;
    let setup = Setup {
        wind: crate::ride::wind_from_preset(preset),
        seed: preset.seed,
        ..Setup::default()
    };
    let mut ride = Ride::real_mountain(world, spawn, setup, SkierTuning::default(), snow);
    let mut rider = Rider::new(Keys {
        first: number("FIRST", 1.)?,
        turn: number("KEY", 1.)?,
        ..Keys::default()
    });
    let mut stunter = match std::env::var("TRICK") {
        Ok(text) => {
            let n: Vec<f64> = text.split(',').filter_map(|v| v.parse().ok()).collect();
            let &[wall, spin, flip, until] = n.as_slice() else {
                return Err(format!("{text}: expected wall,spin,flip,let go"));
            };
            let stunt = Stunt {
                wall: wall as usize,
                spin,
                flip,
                until,
                ..Stunt::default()
            };
            let habits = Habits {
                seed: number("SEED", 1.)? as u64,
                ..Habits::default()
            };
            let robot = Stunter::new(stunt, habits);
            let mut sim = Sim::with_tuning(&*ride.hill, spawn, setup, SkierTuning::default());
            if !robot.clone().ride_to_lip(&*ride.hill, &mut sim, |_, _| {}) {
                return Err(format!("{text}: it never got to that wall"));
            }
            let lip = sim.snapshot().time;
            (from, to) = (from + lip, to + lip);
            Some(robot)
        }
        Err(_) => None,
    };
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let mut shots = Vec::new();
    let cost = std::env::var_os("COST").is_some();
    // Simulation, graphics card and the whole frame, ms.
    let mut times: [Vec<f64>; 3] = Default::default();
    let mut next = from;
    let ticks = 16;
    for _ in 0..(to / (ticks as f64 * TICK)) as usize + 1 {
        let began = Instant::now();
        let ms = || began.elapsed().as_secs_f64() * 1e3;
        for _ in 0..ticks {
            let (s, hill) = (ride.snapshot(), &*ride.hill);
            let input = match &mut stunter {
                Some(robot) => robot.press(s, hill),
                None => rider.press(s, hill),
            };
            ride.advance(TICK, input);
        }
        let s = ride.snapshot().clone();
        let sim = ms();
        let dt = ticks as f64 * TICK;
        let mut view = camera.update(&s, &*ride.hill, dt, Default::default(), Default::default());
        if let Some([along, left, up]) = eye.as_deref() {
            let front = s.velocity.with_y(0.).normalize_or(DVec3::Z);
            let offset = front * *along + DVec3::Y.cross(front) * *left + DVec3::Y * *up;
            view.eye = s.com + offset;
            view.direction = (-offset).normalize();
            view.roll = 0.;
        }
        if s.time + 2.0 < from {
            continue;
        }
        let timed = cost && s.time >= from;
        if timed {
            renderer.timer = crate::timing::Timer::new(&gpu.device);
        }
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        (gpu.device.poll(wgpu::PollType::wait_indefinitely())).map_err(|e| e.to_string())?;
        if timed {
            let whole = ms();
            let mut timer = renderer.timer.take().ok_or("GPU timestamps unavailable")?;
            timer.resolve_ready(gpu);
            (gpu.device.poll(wgpu::PollType::wait_indefinitely())).map_err(|e| e.to_string())?;
            // A frame now and then comes back without its clock. Leave it out.
            if let Some(span) = timer.span_ms() {
                for (all, ms) in times.iter_mut().zip([sim, f64::from(span), whole]) {
                    all.push(ms);
                }
            }
            continue;
        }
        if s.time >= next && s.time <= to + dt {
            next += every;
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let spot = ride.hill.spot(feet);
            eprintln!(
                "{:3} {:6.2} s {:?} {:5.1} m/s at {:.1} {:.1}{}",
                shots.len(),
                s.time,
                s.mode,
                s.velocity.length(),
                feet.x,
                feet.z,
                spot.map_or(String::new(), |p| format!(
                    ", {:.1} m up, {:.1} to the lip, {:.2} off, {:.1} over",
                    p.height, p.to_lip, p.off, p.over
                ))
            );
            shots.push(read_pixels(gpu, texture, extent));
        }
    }
    for (name, all) in ["simulation", "graphics card", "whole frame"]
        .iter()
        .zip(&mut times)
    {
        all.sort_by(f64::total_cmp);
        let at = |share: f64| all.get((all.len() as f64 * share) as usize).copied();
        if let (Some(half), Some(most), Some(worst)) = (at(0.5), at(0.95), at(0.99)) {
            println!(
                "{name:14} p50 {half:6.2} p95 {most:6.2} p99 {worst:6.2} ms, {} frames",
                all.len()
            );
        }
    }
    if cost {
        return Ok(());
    }
    if std::env::var_os("HUD").is_some() {
        let mut game = GameSession::new_sync(UserSettings::default(), true)?;
        game.apply_command(UiCommand::DropTestHill);
        game.last_snapshot = ride.snapshot().clone();
        game.ride = ride;
        let mut ui = UiOverlay::new_headless(gpu, texture.format());
        let points = size[1] as f32 / 1000.;
        let pad = InputDevice::Gamepad;
        ui.draw_headless(gpu, &target, size, points, &mut game, pad);
        let pixels = read_pixels(gpu, texture, extent);
        save(&out.join(format!("walls-{drop}-hud.png")), extent, &pixels)?;
    }
    // One sheet, left to right and down.
    let (w, h) = (size[0] as usize, size[1] as usize);
    let rows = shots.len().div_ceil(across);
    let mut sheet = vec![0; w * across * h * rows * 4];
    for (i, shot) in shots.iter().enumerate() {
        let (x, y) = (i % across * w, i / across * h);
        for (j, row) in shot.chunks_exact(w * 4).enumerate() {
            let at = ((y + j) * w * across + x) * 4;
            sheet[at..at + w * 4].copy_from_slice(row);
        }
    }
    let extent = wgpu::Extent3d {
        width: (w * across) as u32,
        height: (h * rows) as u32,
        depth_or_array_layers: 1,
    };
    save(&out.join(format!("walls-{drop}.png")), extent, &sheet)
}
