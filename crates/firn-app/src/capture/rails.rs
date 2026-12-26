//! A robot on one rail, seen by the player's camera: a sheet of twelve pictures
//! from the run-in to the landing.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::game::loader::load_or_build;
use firn_sim::{
    grind::Mode, math::TAU, sim::Setup, sim::TICK, skier::SkierTuning, snapshot::SkierMode,
    terrain::Terrain, weather::presets,
};
use firn_world::{
    Mountain,
    rails::trial::{Entry, Trick, approach, keys},
};
use std::{fs, path::Path, sync::Arc};

const DT: f64 = 1. / 60.;
const ACROSS: u32 = 4;
const STOPS: usize = 12;

/// `rail-3` rides the fourth rail, `rail-3-1` with the second trick of the test
/// bench. `ASIDE`, `AIM`, `SIDE`, `SWITCH` and `HOLD` are as there. `EYE=20,2` looks from 20
/// degrees around the skier and 2 m farther up in place of the player's camera.
/// `SPAN=-1,4` spreads the pictures evenly from 1 m before the rail to 4 m along
/// it.
pub(super) fn run(
    name: &str,
    place: &Arc<Mountain>,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let number = |v: String| v.parse::<f64>().ok();
    let env = |name: &str| std::env::var(name).ok().and_then(number);
    let mut numbers = name.split('-').skip(1).map(|n| n.parse::<usize>());
    let index = numbers
        .next()
        .and_then(Result::ok)
        .ok_or("expected rail-NUMBER")?;
    let trick = numbers.next().and_then(Result::ok).unwrap_or(0);
    let entry = Entry {
        aside: env("ASIDE").unwrap_or(0.),
        aim: env("AIM").unwrap_or(0.),
        pace: env("PACE").unwrap_or(1.),
        switch: env("SWITCH").is_some(),
        side: env("SIDE").unwrap_or(1.),
        trick: match env("HOLD") {
            Some(long) => Trick::Hold(long),
            None => *Trick::ALL.get(trick).ok_or("no such trick")?,
        },
        ..Entry::default()
    };
    let snow = Default::default();
    let weather = env("WEATHER").unwrap_or(0.) as usize;
    let world = load_or_build(place, &presets()[weather], &snow)?;
    let rail = world.rails().get(index).ok_or("no such rail")?.clone();
    let spawn = approach(&world, index, &entry);
    let setup = Setup::default();
    let mut ride = Ride::real_mountain(world, spawn, setup, SkierTuning::default(), snow);
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let sheet = wgpu::Extent3d {
        width: size[0] * ACROSS,
        height: size[1] * (STOPS as u32).div_ceil(ACROSS),
        depth_or_array_layers: 1,
    };
    let mut pixels = vec![0; (sheet.width * sheet.height * 4) as usize];
    let long = rail.length();
    let list = |name: &str| -> Option<Vec<f64>> {
        let v = std::env::var(name).ok()?;
        Some(v.split(',').filter_map(|n| n.parse().ok()).collect())
    };
    let (span, eye) = (list("SPAN"), list("EYE"));
    let stops: [f64; STOPS] = std::array::from_fn(|i| match i {
        _ if let Some([from, to, ..]) = span.as_deref() => {
            from + (to - from) * i as f64 / (STOPS - 1) as f64
        }
        0 => -9.,
        1 => -4.,
        2 => -0.8,
        3 => 0.6,
        9 => long + 1.2,
        10 => long + 3.,
        11 => long + 8.,
        _ => 0.6 + (long - 0.8) * (i as f64 - 3.) / 5.,
    });
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    let (mut next, mut on, mut time) = (0, 0., 0.);
    for _ in 0..60 * 12 {
        let drive = |r: &Ride| {
            let g = &r.sim().unwrap().skier.grind;
            time += TICK;
            if g.mode == Mode::On {
                on += TICK;
            }
            keys(&entry, g, long, on, time)
        };
        let s = ride.advance_driven(DT, drive, |_| {});
        let mut view = camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
        if let Some([turn, up, ..]) = eye.as_deref() {
            let arm = view.eye - s.com;
            let q = glam::DQuat::from_rotation_y(turn / 360. * TAU);
            view.eye = s.com + q * arm + glam::DVec3::Y * *up;
            view.direction = (s.com + glam::DVec3::Y * 0.1 - view.eye).normalize();
        }
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        if s.mode == SkierMode::Crashed {
            eprintln!("fell");
        }
        let feet = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        let at = rail.nearest(feet, None);
        if at >= stops[next] {
            let part = read_pixels(gpu, texture, extent);
            let (x, y) = (next as u32 % ACROSS, next as u32 / ACROSS);
            for (row, line) in part.chunks_exact(size[0] as usize * 4).enumerate() {
                let start = ((y * size[1] + row as u32) * sheet.width + x * size[0]) as usize * 4;
                pixels[start..start + line.len()].copy_from_slice(line);
            }
            next += 1;
            if next == STOPS {
                break;
            }
        }
    }
    save(&out.join(format!("{name}.png")), sheet, &pixels)
}
