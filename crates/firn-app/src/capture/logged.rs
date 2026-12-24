//! A moment of a run from its log, drawn with today's renderer:
//! `RUN=run.csv AT=36.9 EYE=0.5,-3.5,1.5 firn --capture run --out dir`.
//! `EYE` is where the camera stands from the skis, m: along them, down the
//! hill, and up. Several moments (`AT=17.6,18.4`) and several places
//! (`EYE=0.4,-4.2,1.4/3.6,1.6,1.3`) give a picture each, `run-MOMENT-PLACE.png`.
use super::{Gpu, Renderer, Ride, read_pixels, save};
use crate::{camera::View, game::loader::load_or_generate_sync, runlog::Run};
use firn_sim::{sim::TICK, snapshot::Snapshot, test_hill::Lane};
use glam::DVec3;
use std::path::Path;

/// Drawn before the picture, s, so that the snow and the powder clouds hold
/// everything they would in play.
const LEAD: f64 = 8.;

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let env = |name: &str| std::env::var(name).map_err(|_| format!("set {name}"));
    let text = std::fs::read_to_string(env("RUN")?).map_err(|e| e.to_string())?;
    let at = env("AT")?;
    let at: Result<Vec<f64>, _> = at.split(',').map(str::parse).collect();
    let mut at = at.map_err(|_| "AT is in seconds")?;
    at.sort_by(f64::total_cmp);
    let eyes = env("EYE").unwrap_or("0.8,-3.6,1.9".into());
    let eyes: Option<Vec<[f64; 3]>> = eyes
        .split('/')
        .map(|eye| {
            let eye: Result<Vec<f64>, _> = eye.split(',').map(str::parse).collect();
            eye.ok()?.try_into().ok()
        })
        .collect();
    let eyes = eyes.ok_or("EYE is along,down,up")?;
    let run = Run::parse(&text)?;
    let h = run.header;
    let (start, inputs) = run.legs.into_iter().next().ok_or("the run is empty")?;
    let mut ride = match h.mountain {
        Some((_, key)) => {
            let world = load_or_generate_sync(&key.preset(), &h.snow)?;
            Ride::real_mountain(world, start.spawn, h.setup, h.skier.clone(), h.snow.clone())?
        }
        None => Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone()),
    };
    ride.reset_sim(start.spawn, h.setup, h.skier, h.snow);
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let tick = |t: f64| ((t.max(0.) / TICK) as usize).min(inputs.len());
    let mut done = tick(at[0] - LEAD);
    for input in &inputs[..done] {
        ride.advance(TICK, *input);
    }
    let size = [extent.width, extent.height];
    for (moment, end) in at.iter().map(|&t| tick(t)).enumerate() {
        for frame in inputs[done..end].chunks(16) {
            for input in frame {
                ride.advance(TICK, *input);
            }
            let s = ride.snapshot().clone();
            let from = view(&ride, &s, eyes[0]);
            renderer.draw(gpu, &target, size, &mut ride, &s, from);
            (gpu.device.poll(wgpu::PollType::wait_indefinitely())).map_err(|e| e.to_string())?;
        }
        done = done.max(end);
        let s = ride.snapshot().clone();
        eprintln!(
            "{:.2} s {:?} at {:.1} {:.1}, {:.2} m/s",
            s.time,
            s.mode,
            s.com.x,
            s.com.z,
            s.velocity.length()
        );
        for (place, eye) in eyes.iter().enumerate() {
            // The last frame is drawn already when there is one place.
            if eyes.len() > 1 {
                let from = view(&ride, &s, *eye);
                renderer.draw(gpu, &target, size, &mut ride, &s, from);
            }
            let name = if at.len() * eyes.len() == 1 {
                "run.png".into()
            } else {
                format!("run-{moment}-{place}.png")
            };
            let picture = read_pixels(gpu, texture, extent);
            save(&out.join(name), extent, &picture)?;
        }
    }
    Ok(())
}

/// Looks at the skis from `along`, `down` the hill and `up`, m.
fn view(ride: &Ride, s: &Snapshot, [along, down, up]: [f64; 3]) -> View {
    let mid = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
    let n = ride.hill.surface(mid.x, mid.z).normal();
    let fall = (n * n.y - DVec3::Y).normalize_or(DVec3::Z);
    let front = (s.skis[0].pose.q * DVec3::Z).normalize_or(DVec3::Z);
    let offset = front * along + fall * down + n * up;
    View {
        eye: mid + offset,
        direction: (n * 0.45 - offset).normalize(),
        fov: 50.,
        roll: 0.,
    }
}
