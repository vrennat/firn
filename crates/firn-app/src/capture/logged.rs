//! A moment of a run from its log, drawn with today's renderer:
//! `RUN=run.csv AT=36.9 EYE=0.5,-3.5,1.5 firn --capture run --out dir`.
//! `EYE` is where the camera stands from the skis, m: along them, down the
//! hill, and up. `EYE=chase` looks from where the player did.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{game::loader::load_or_generate_sync, runlog::Run};
use firn_sim::{sim::TICK, test_hill::Lane};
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
    let end: f64 = env("AT")?.parse().map_err(|_| "AT is in seconds")?;
    let eye = env("EYE").unwrap_or("0.8,-3.6,1.9".into());
    let mut chase = (eye == "chase").then(Camera::default);
    let eye: Vec<f64> = eye.split(',').filter_map(|v| v.parse().ok()).collect();
    let [along, down, up] = match eye[..] {
        [along, down, up] => [along, down, up],
        _ if chase.is_some() => [0.; 3],
        _ => return Err("EYE is along,down,up or chase".into()),
    };
    if chase.is_some() {
        super::daylight(&mut renderer);
    }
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
    let ticks = ((end / TICK) as usize).min(inputs.len());
    let first = ticks.saturating_sub((LEAD / TICK) as usize);
    for input in &inputs[..first] {
        ride.advance(TICK, *input);
    }
    for frame in inputs[first..ticks].chunks(16) {
        for input in frame {
            ride.advance(TICK, *input);
        }
        let s = ride.snapshot().clone();
        let mid = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        let n = ride.hill.surface(mid.x, mid.z).normal();
        let fall = (n * n.y - DVec3::Y).normalize_or(DVec3::Z);
        let front = (s.skis[0].pose.q * DVec3::Z).normalize_or(DVec3::Z);
        let offset = front * along + fall * down + n * up;
        let view = match &mut chase {
            Some(camera) => {
                let dt = TICK * frame.len() as f64;
                camera.update(&s, &*ride.hill, dt, Default::default(), Default::default())
            }
            None => crate::camera::View {
                eye: mid + offset,
                direction: (n * 0.45 - offset).normalize(),
                fov: 50.,
                roll: 0.,
            },
        };
        renderer.draw(
            gpu,
            &target,
            [extent.width, extent.height],
            &mut ride,
            &s,
            view,
        );
        (gpu.device.poll(wgpu::PollType::wait_indefinitely())).map_err(|e| e.to_string())?;
    }
    let s = ride.snapshot();
    eprintln!(
        "{:.2} s {:?} at {:.1} {:.1}, {:.2} m/s",
        s.time,
        s.mode,
        s.com.x,
        s.com.z,
        s.velocity.length()
    );
    save(
        &out.join("run.png"),
        extent,
        &read_pixels(gpu, texture, extent),
    )
}
