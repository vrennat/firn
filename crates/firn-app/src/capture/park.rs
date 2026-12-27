//! Every part of a park lane as the skier sees it who rides it: 35 m before the
//! lip, at the lip and where they come down.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::game::loader::load_or_build;
use firn_sim::{sim::Setup, skier::SkierTuning, snapshot::SkierMode, weather::presets};
use firn_world::{
    Mountain,
    park::{
        line::Sort,
        trial::{Rider, stick},
    },
};
use std::{fs, path::Path, sync::Arc};

const DT: f64 = 1. / 60.;

/// `park-5` rides the fifth lane, `park-5-2` only its second part. `WEATHER`
/// picks a preset by its number.
pub(super) fn run(
    name: &str,
    place: &Arc<Mountain>,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let mut numbers = name.split('-').skip(1).map(|n| n.parse::<usize>());
    let lane = numbers
        .next()
        .and_then(Result::ok)
        .ok_or("expected park-LANE")?;
    let only = numbers.next().and_then(Result::ok);
    let weather = std::env::var("WEATHER").ok().and_then(|w| w.parse().ok());
    let snow = Default::default();
    let weather = &presets()[weather.unwrap_or(0)];
    let world = load_or_build(place, weather, &snow)?;
    let park = world.park().ok_or("not a park")?;
    let index = lane.wrapping_sub(1);
    let track = park.tracks().get(index).ok_or("no such lane")?.clone();
    // The sky of this weather, without its wind.
    let setup = Setup {
        sky: weather.sky,
        ..Setup::default()
    };
    let mut ride = Ride::real_mountain(world, track.start(), setup, SkierTuning::default(), snow);
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    for (i, part) in track.features().iter().enumerate() {
        if only.is_some_and(|o| o != i + 1) {
            continue;
        }
        let landing = match &part.sort {
            Sort::Jump(jump) => jump.distance,
            Sort::Hit { air, .. } => air * part.speed,
            _ => 0.6 * (part.end - part.at),
        };
        let stops = [part.at - 35., part.at - 1., part.at + landing];
        ride.restart(Some(track.run_in(i)));
        let mut rider = Rider::new(&track, 0.);
        let mut camera = Camera::default();
        crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
        renderer.camera_cut();
        let mut next = 0;
        for _ in 0..60 * 40 {
            let drive = |r: &Ride| stick(rider.steer(r.sim().unwrap()).unwrap_or(0.));
            let s = ride.advance_driven(DT, drive, |_| {});
            let view = camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
            renderer.draw(gpu, &target, size, &mut ride, &s, view);
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            if s.mode == SkierMode::Crashed {
                eprintln!("fell at {}", part.name);
                break;
            }
            if s.com.z >= stops[next] {
                let pixels = read_pixels(gpu, texture, extent);
                let name = format!("lane{lane}-{:02}{}", i + 1, ["a", "b", "c"][next]);
                save(&out.join(name + ".png"), extent, &pixels)?;
                next += 1;
                if next == stops.len() {
                    break;
                }
            }
        }
    }
    Ok(())
}
