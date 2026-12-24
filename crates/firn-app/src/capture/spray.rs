//! Snow spray in short strips, from where the player looks and from the side:
//! `firn-app --capture spray-stop-powder --out dir`, or `spray-all` for every
//! scene. Each scene is a robot skier on fixed snow, so two builds draw the
//! same moment. `SHADE=1` puts the sun behind the hill, `TIME=Midday` picks the
//! light, `STATS=1` prints how much snow the skis threw.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{camera::View, game::loader::load_or_generate_sync};
use firn_sim::{
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    ski::SkiPreset,
    skier::SkierTuning,
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
    test_hill::Lane,
    weather::presets,
};
use glam::DVec3;
use std::path::Path;

const DT: f64 = 1. / 60.;

/// Where a scene takes place.
#[derive(Clone, Copy)]
enum Place {
    /// The mountain under a weather preset, from a point down the fall line.
    Mountain(usize, f64, f64),
    /// The middle of the groomed run, this far down the mountain.
    Piste(usize, f64),
    /// A lane of the Test Hill, from this far down.
    Hill(Lane, f64),
}

/// The moment the strip starts from.
#[derive(Clone, Copy, PartialEq)]
enum Moment {
    Start,
    Landing,
    Fall,
}

struct Scene {
    name: &'static str,
    place: Place,
    speed: f64,
    plan: Plan,
    from: Moment,
    /// First picture after `from`, s, and the time between pictures.
    at: f64,
    step: f64,
}

const fn scene(
    name: &'static str,
    place: Place,
    speed: f64,
    plan: Plan,
    from: Moment,
    (at, step): (f64, f64),
) -> Scene {
    Scene {
        name,
        place,
        speed,
        plan,
        from,
        at,
        step,
    }
}

const TURNS: Plan = Plan::Links {
    stick: 0.8,
    across: 0.8,
};
const CARVES: Plan = Plan::Links {
    stick: 0.55,
    across: 0.7,
};
/// Deep, open snow with room below, and a slope that turns to corn in spring.
const BOWL: (f64, f64) = (2839.3, 565.1);
const SUNNY: (f64, f64) = (2000., 1200.);
const BLUEBIRD: usize = 0;
const CORN: usize = 1;
const STORM: usize = 2;

const SCENES: &[Scene] = {
    use Moment::{Fall, Landing, Start};
    use Place::{Hill, Mountain, Piste};
    use Plan::{Glide, Stop};
    &[
        scene(
            "straight-powder",
            Mountain(BLUEBIRD, BOWL.0, BOWL.1),
            11.,
            Glide,
            Start,
            (1.6, 0.1),
        ),
        scene(
            "turns-powder",
            Mountain(BLUEBIRD, BOWL.0, BOWL.1),
            11.,
            TURNS,
            Start,
            (2.4, 0.2),
        ),
        scene(
            "stop-powder",
            Mountain(BLUEBIRD, BOWL.0, BOWL.1),
            13.,
            Stop,
            Start,
            (1., 0.2),
        ),
        scene(
            "stop-groomed",
            Piste(BLUEBIRD, 1080.),
            16.,
            Stop,
            Start,
            (0.9, 0.2),
        ),
        scene(
            "carve-groomed",
            Piste(BLUEBIRD, 2800.),
            15.,
            CARVES,
            Start,
            (2., 0.2),
        ),
        scene(
            "turns-ice",
            Hill(Lane::Ice, 180.),
            13.,
            TURNS,
            Start,
            (1.6, 0.15),
        ),
        scene(
            "stop-ice",
            Hill(Lane::Ice, 180.),
            15.,
            Stop,
            Start,
            (1., 0.2),
        ),
        scene(
            "turns-crust",
            Hill(Lane::Crust, 180.),
            11.,
            TURNS,
            Start,
            (1.6, 0.15),
        ),
        scene(
            "turns-corn",
            Mountain(CORN, SUNNY.0, SUNNY.1),
            13.,
            TURNS,
            Start,
            (2., 0.15),
        ),
        scene(
            "landing",
            Hill(Lane::Drop, 185.),
            13.,
            Glide,
            Landing,
            (0.05, 0.12),
        ),
        scene(
            "crash-powder",
            Mountain(BLUEBIRD, BOWL.0, BOWL.1),
            15.,
            Plan::Random,
            Fall,
            (0.1, 0.15),
        ),
        scene(
            "crash-groomed",
            Hill(Lane::Groomed, 194.),
            18.,
            Plan::Random,
            Fall,
            (0.1, 0.15),
        ),
        scene(
            "turns-storm",
            Mountain(STORM, SUNNY.0, SUNNY.1),
            11.,
            TURNS,
            Start,
            (2.4, 0.2),
        ),
    ]
};
const SHOTS: usize = 6;

/// A skier without balance or the steadying hand soon goes down.
fn unsteady() -> SkierTuning {
    let mut tune = SkierTuning {
        balance: [0.; 2],
        ..SkierTuning::default()
    };
    tune.steady.side[1] = 0.;
    tune.steady.fore[1] = 0.;
    tune.steady.body = 0.;
    tune.steady.skis[2] = 0.;
    tune.steady.step[2] = 0.;
    tune.steady.hold[1] = 0.;
    tune
}

fn start(scene: &Scene, renderer: &mut Renderer) -> Result<Ride, String> {
    let tune = if scene.from == Moment::Fall {
        unsteady()
    } else {
        SkierTuning::default()
    };
    let snow = Default::default();
    let mut setup = Setup {
        ski: SkiPreset::Powder,
        ..Setup::default()
    };
    let mut spawn = Spawn {
        speed: scene.speed,
        ..Spawn::default()
    };
    renderer.cfg.storm = 0.;
    renderer.cfg.snowfall = 0.;
    renderer.cfg.spindrift = 0.;
    match scene.place {
        Place::Mountain(weather, ..) | Place::Piste(weather, _) => {
            let (x, z) = match scene.place {
                Place::Mountain(_, x, z) => (x, z),
                Place::Piste(_, z) | Place::Hill(_, z) => {
                    let mountain = firn_world::Mountain::parse(firn_world::MOUNTAIN)?;
                    (mountain.piste_x(z), z)
                }
            };
            let preset = &presets()[weather];
            let world = load_or_generate_sync(preset, &snow)?;
            let n = world.surface(x, z).normal();
            (spawn.x, spawn.z) = (x, z);
            spawn.heading = DVec3::new(n.x, 0., n.z).normalize_or(DVec3::Z);
            setup.wind = crate::ride::wind_from_preset(preset);
            setup.seed = preset.seed;
            // More wind than the weather has, to see it carry snow.
            let gale = std::env::var("WIND")
                .ok()
                .and_then(|v| v.parse::<f64>().ok());
            if let Some(speed) = gale {
                setup.wind = setup.wind.normalize_or(DVec3::X) * speed;
            }
            // As the game does for the weather it plays.
            let wind = setup.wind.length() as f32;
            renderer.cfg.storm = preset.murk as f32;
            renderer.cfg.snowfall = preset.falling_snow as f32;
            renderer.cfg.wind = wind.max(0.8);
            renderer.cfg.spindrift = ((wind - 4.) / 10.).clamp(0., 1.);
            Ride::real_mountain(world, spawn, setup, tune, snow)
        }
        Place::Hill(lane, z) => {
            (spawn.x, spawn.z) = (lane.centre(), z);
            spawn.heading = DVec3::Z;
            let mut ride = Ride::real_test_hill(lane, setup, tune, snow);
            ride.restart(Some(spawn));
            Ok(ride)
        }
    }
}

/// Level with the skier and beside the track, looking a little behind them.
fn beside(s: &Snapshot, front: DVec3, hill: &dyn Terrain) -> View {
    let left = DVec3::Y.cross(front).normalize_or(DVec3::X);
    let at = s.com - front * 1.4 - DVec3::Y * 0.35;
    let mut eye = at + left * 5.6 + DVec3::Y * 0.5;
    eye.y = eye.y.max(hill.height(eye.x, eye.z) + 0.6);
    View {
        eye,
        direction: (at - eye).normalize(),
        fov: 50.,
        roll: 0.,
    }
}

pub(super) fn run(
    name: &str,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let shade = std::env::var("SHADE").is_ok();
    super::daylight(&mut renderer);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let wanted = name.trim_start_matches("spray-");
    let mut found = false;
    for scene in SCENES {
        if wanted != "all" && wanted != scene.name {
            continue;
        }
        found = true;
        for side in [false, true] {
            let eye = if side { "side" } else { "chase" };
            let dark = if shade { "-shade" } else { "" };
            let label = format!("{}-{eye}{dark}", scene.name);
            strip(
                scene,
                side,
                &label,
                gpu,
                texture,
                &mut renderer,
                |i, rgba| save(&out.join(format!("{label}-{i}.png")), texture.size(), rgba),
            )?;
        }
    }
    found.then_some(()).ok_or("unknown spray scene".into())
}

fn strip(
    scene: &Scene,
    side: bool,
    label: &str,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    renderer: &mut Renderer,
    mut keep: impl FnMut(usize, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let mut ride = start(scene, renderer)?;
    let mut pilot = Pilot::new(scene.plan, 42);
    let mut camera = Camera::default();
    crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
    renderer.particles.clear();
    renderer.camera_cut();
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let stats = std::env::var("STATS").is_ok();
    // The same run without spray, to see what the spray itself costs.
    let bare = std::env::var("BARE").is_ok();
    let mut origin = (scene.from == Moment::Start).then_some(0.);
    let mut front = DVec3::Z;
    let (mut flew, mut shot) = (0, 0);
    for frame in 1..1200 {
        let t = f64::from(frame) * DT;
        let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
        match s.mode {
            SkierMode::Airborne => flew += 1,
            SkierMode::Skiing if flew > 12 && scene.from == Moment::Landing => {
                origin = origin.or(Some(t));
            }
            SkierMode::Skiing => flew = 0,
            SkierMode::Crashed if scene.from == Moment::Fall => origin = origin.or(Some(t)),
            SkierMode::Crashed => {}
        }
        let ahead = DVec3::new(s.velocity.x, 0., s.velocity.z);
        let follow = if frame == 1 { 1. } else { 0.06 };
        if ahead.length() > 1. {
            front = front.lerp(ahead.normalize(), follow).normalize();
        }
        let view = if side {
            beside(&s, front, &*ride.hill)
        } else {
            camera.update(&s, &*ride.hill, DT, Default::default(), Default::default())
        };
        let thrown: Vec<_> = ride.snow().2.drain_timed(s.time).collect();
        if !bare {
            renderer.emit_spray(gpu, &*ride.hill, false, &thrown);
        }
        let start = crate::shell::now();
        renderer.draw(
            gpu,
            &target,
            [extent.width, extent.height],
            &mut ride,
            &s,
            view,
        );
        (gpu.device.poll(wgpu::PollType::wait_indefinitely())).map_err(|e| e.to_string())?;
        let Some(origin) = origin else { continue };
        if stats {
            eprintln!(
                "{label} frame {frame} {:.2} ms",
                (crate::shell::now() - start) * 1e3
            );
        }
        if t + 1e-9 < origin + scene.at + scene.step * shot as f64 {
            continue;
        }
        let k = &s.skis;
        if stats && !side {
            let mass: f64 = thrown.iter().map(|(_, p)| p.parcel.mass).sum();
            let mean = |f: &dyn Fn(&firn_sim::snow::Thrown) -> f64| {
                thrown
                    .iter()
                    .map(|(_, p)| f(p) * p.parcel.mass)
                    .sum::<f64>()
                    / mass.max(1e-9)
            };
            eprintln!(
                "{label}-{shot} {:?} {:?} {:.1} m/s slip {:.1?} edge {:.0?} sink {:.3?}: \
                 {} parcels {:.4} kg, thrown at {:.1} m/s, up {:.1}, density {:.0}",
                s.mode,
                k[0].surface,
                s.velocity.length(),
                k.map(|v| v.slip_speed),
                k.map(|v| v.edge_angle.to_degrees()),
                k.map(|v| v.sinkage),
                thrown.len(),
                mass,
                mean(&|p| p.parcel.velocity.length()),
                mean(&|p| p.parcel.velocity.y),
                mean(&|p| p.parcel.density),
            );
        }
        keep(shot, &read_pixels(gpu, texture, extent))?;
        shot += 1;
        if shot == SHOTS {
            return Ok(());
        }
    }
    eprintln!("{label}: stopped after {shot} pictures");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::*;

    /// One pixel on the thin edge of a ski once became so bright that the bloom
    /// grew it into a white ball as wide as the skier.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn no_skier_flares_into_a_white_ball() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let (width, height) = (1600, 1000);
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        for (name, side) in [
            ("turns-crust", true),
            ("landing", false),
            ("stop-ice", false),
        ] {
            let scene = SCENES.iter().find(|s| s.name == name).unwrap();
            let mut renderer = Renderer::new(&gpu, texture.format());
            crate::capture::daylight(&mut renderer);
            strip(
                scene,
                side,
                name,
                &gpu,
                &texture,
                &mut renderer,
                |i, rgba| {
                    // A patch 24 pixels wide, all of it pure white.
                    let white = |x: u32, y: u32| {
                        let at = ((y * width + x) * 4) as usize;
                        rgba[at..at + 3].iter().all(|v| *v >= 252)
                    };
                    let patch = |x: u32, y: u32| {
                        (0..5).all(|j| (0..5).all(|i| white(x + i * 6, y + j * 6)))
                    };
                    let found = (height * 3 / 10..height * 85 / 100)
                        .step_by(4)
                        .flat_map(|y| {
                            (width * 15 / 100..width * 85 / 100)
                                .step_by(4)
                                .map(move |x| (x, y))
                        })
                        .find(|(x, y)| patch(*x, *y));
                    assert_eq!(found, None, "{name} picture {i}");
                    Ok(())
                },
            )
            .unwrap();
        }
    }
}
