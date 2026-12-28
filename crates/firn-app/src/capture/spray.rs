//! Snow spray in short strips, from where the player looks and from the side:
//! `firn-app --capture spray-stop-powder --out dir`, or `spray-all` for every
//! scene. Each scene is a robot skier on fixed snow, so two builds draw the
//! same moment. `SHADE=1` puts the sun behind the hill, `TIME=Midday` picks the
//! light, `AGAINST=1` puts the sun low ahead of the skier, `SPEED=27.8` sets
//! how fast he starts, m/s, `STATS=1` prints how much snow the skis threw.
//! `FILM=1` records six seconds of one scene with stereo game audio.
//! `RIG=helmet` or `RIG=chase` repeats the same ride from another camera.
//! For `spray-sluff`, `EDGE_RELEASE=1.67 STEER=-0.62` leaves the stop
//! after 1.67 seconds and holds the stick at -0.62.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::{camera::View, game::loader::load_or_build};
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
const GENTLE: Plan = Plan::Links {
    stick: 0.4,
    across: 0.35,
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
            "gentle-powder",
            Mountain(BLUEBIRD, BOWL.0, BOWL.1),
            16.7,
            GENTLE,
            Start,
            (1.6, 0.2),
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
    let speed = std::env::var("SPEED").ok().and_then(|v| v.parse().ok());
    let mut spawn = Spawn {
        speed: speed.unwrap_or(scene.speed),
        ..Spawn::default()
    };
    match scene.place {
        Place::Mountain(weather, ..) | Place::Piste(weather, _) => {
            let place = &firn_world::mountains()[0];
            let (x, z) = match scene.place {
                Place::Mountain(_, x, z) => (x, z),
                Place::Piste(_, z) | Place::Hill(_, z) => (place.piste_x(z).unwrap_or_default(), z),
            };
            let preset = &presets()[weather];
            let world = load_or_build(place, preset, &snow)?;
            let n = world.surface(x, z).normal();
            (spawn.x, spawn.z) = (x, z);
            spawn.heading = DVec3::new(n.x, 0., n.z).normalize_or(DVec3::Z);
            if std::env::var("AGAINST").is_ok() {
                renderer.cfg.sun = [spawn.heading.x as f32, 0.28, spawn.heading.z as f32];
            }
            setup = Setup::in_weather(setup.ski, preset);
            // More wind than the weather has, to see it carry snow.
            let gale = std::env::var("WIND")
                .ok()
                .and_then(|v| v.parse::<f64>().ok());
            if let Some(speed) = gale {
                setup.wind = setup.wind.normalize_or(DVec3::X) * speed;
            }
            Ok(Ride::real_mountain(world, spawn, setup, tune, snow))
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
        ..Default::default()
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
    if wanted == "aging" {
        let scene = scene(
            "aging",
            Place::Mountain(STORM, 2000., 1200.),
            11.,
            TURNS,
            Moment::Start,
            (0., 0.),
        );
        let mut ride = start(&scene, &mut renderer)?;
        let mut pilot = Pilot::new(scene.plan, 42);
        let target = texture.create_view(&Default::default());
        let mut camera = Camera::default();
        let mut view = View::default();
        for _ in 0..165 {
            let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            view = camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
        }
        // Leave the camera over the track while the skier moves away.
        for _ in 0..65 {
            ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
        }
        // Hold the gust, lighting and skier fixed to isolate the changed snow.
        let s = ride.snapshot().clone();
        for seconds in [0, 90] {
            let sim = ride.sim_mut().unwrap();
            let rate = sim.setup.weather_rate();
            for _ in 0..seconds * 1000 / 16 {
                sim.tiles.weather_by(rate * 0.016);
            }
            let deepest = sim
                .tiles
                .tiles()
                .flat_map(|(_, t)| t.cells.iter())
                .map(|c| c.packed)
                .fold(0f32, f32::max);
            eprintln!("{seconds} s, peak cut {deepest:.4} m, rate {rate:.5}/s");
            renderer.camera_cut();
            for _ in 0..12 {
                renderer.draw(
                    gpu,
                    &target,
                    [texture.width(), texture.height()],
                    &mut ride,
                    &s,
                    view,
                );
                gpu.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|e| e.to_string())?;
            }
            save(
                &out.join(format!("track-{seconds}.png")),
                texture.size(),
                &read_pixels(gpu, texture, texture.size()),
            )?;
        }
        return Ok(());
    }
    let filming = std::env::var("FILM").as_deref() == Ok("1");
    if wanted == "sluff" || filming {
        let sluff = scene(
            "sluff",
            Place::Mountain(
                BLUEBIRD,
                super::trails::env("X", 332.),
                super::trails::env("Z", 632.),
            ),
            8.,
            Plan::Stop,
            Moment::Start,
            (0., 0.),
        );
        let scene = if wanted == "sluff" {
            &sluff
        } else {
            SCENES
                .iter()
                .find(|s| s.name == wanted)
                .ok_or("film needs one named spray scene")?
        };
        let mut ride = start(scene, &mut renderer)?;
        let mut film = filming
            .then(|| super::film::Film::create(out))
            .transpose()?;
        let mut pilot = Pilot::new(scene.plan, 42);
        let target = texture.create_view(&Default::default());
        let mut camera = Camera::default();
        crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
        let rig = std::env::var("RIG").ok();
        match rig.as_deref() {
            Some("helmet") => camera.set_mode(crate::camera::Mode::Helmet),
            Some("chase") => camera.set_mode(crate::camera::Mode::Chase),
            Some("ski") => camera.set_mode(crate::camera::Mode::Ski),
            Some("action") | None => {}
            Some(_) => return Err("choose RIG=action, chase, helmet or ski".into()),
        }
        let chase = rig.is_some() || wanted != "sluff" || std::env::var("CHASE").is_ok();
        // The skier faces across the hill at the end of the stop. Use
        // the normal chase stick to watch the release run past.
        let look = glam::DVec2::new(
            super::trails::env("LOOK", 0.),
            super::trails::env("PITCH", 0.),
        );
        let bare = std::env::var("BARE").is_ok();
        let start = ride.snapshot().com;
        let n = ride.hill.surface(start.x, start.z).normal();
        let along = (-DVec3::Y).reject_from(n).normalize_or(DVec3::Z);
        let at = start + along * super::trails::env("ALONG", 16.);
        let eye = at
            + n * super::trails::env("HEIGHT", 7.5)
            + along * 4.
            + DVec3::Y.cross(along).normalize() * super::trails::env("SIDE", 6.);
        let view = View {
            eye,
            direction: (at - eye).normalize(),
            fov: 53.,
            ..Default::default()
        };
        if shade {
            renderer.cfg.sun = [-along.x as f32, 0.13, -along.z as f32];
        }
        let release = super::trails::env("EDGE_RELEASE", f64::INFINITY);
        let steer = super::trails::env("STEER", -0.25).clamp(-1., 1.);
        for frame in 1..=360 {
            if wanted == "sluff" && (frame - 1) as f64 * DT >= release {
                pilot.plan = Plan::Hold(steer);
            }
            let s = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            let view = if chase {
                let turn = ((s.time - 1.4) / 1.2).clamp(0., 1.);
                camera.update(&s, &*ride.hill, DT, Default::default(), look * turn)
            } else {
                view
            };
            if bare {
                ride.snow().2.drain_new();
            }
            if !filming && frame % 6 != 0 {
                continue;
            }
            renderer.draw(
                gpu,
                &target,
                [texture.width(), texture.height()],
                &mut ride,
                &s,
                view,
            );
            if let Some(film) = &mut film {
                let rgba = read_pixels(gpu, texture, texture.size());
                film.frame(&rgba, &ride, &s, view, renderer.cfg.storm)
                    .map_err(|e| e.to_string())?;
            } else if frame % 30 == 0 {
                let n = ride.hill.surface(s.com.x, s.com.z).normal();
                let slide = &ride.sim().unwrap().tiles.sluff;
                eprintln!(
                    "moving {:.2} kg, head distances {:.1?}",
                    slide.mass(),
                    slide.fingers.map(|f| if f.mass > 0. {
                        f.position.distance(start)
                    } else {
                        0.
                    })
                );
                eprintln!(
                    "{} {:.1}° {:?} {:?} load {:.1?} slip {:.1?} edge {:.1?} travel {:.1} m",
                    s.time,
                    n.y.acos().to_degrees(),
                    s.mode,
                    s.skis[0].surface,
                    s.skis.map(|k| k.load),
                    s.skis.map(|k| k.slip_speed),
                    s.skis.map(|k| k.edge_angle),
                    s.com.distance(start)
                );
                save(
                    &out.join(format!("sluff-{:02}.png", frame / 30)),
                    texture.size(),
                    &read_pixels(gpu, texture, texture.size()),
                )?;
            }
        }
        return Ok(());
    }
    if wanted == "ridge" {
        let scene = scene(
            "ridge",
            Place::Mountain(
                if std::env::var("CLEAR").is_ok() {
                    BLUEBIRD
                } else {
                    STORM
                },
                2100.,
                648.,
            ),
            0.,
            Plan::Glide,
            Moment::Start,
            (0., 0.),
        );
        let mut ride = start(&scene, &mut renderer)?;
        let mut skier = ride.snapshot().clone();
        let along = ride.air().mean.normalize_or(DVec3::X);
        let side = DVec3::Y.cross(along);
        let at = skier.com + along * 2. - DVec3::Y * 0.25;
        let mut eye = at - side * 7. + along * 0.6;
        eye.y = (at.y - 0.8).max(ride.hill.height(eye.x, eye.z) + 0.8);
        let view = View {
            eye,
            direction: (at - eye).normalize(),
            fov: 46.,
            ..Default::default()
        };
        let target = texture.create_view(&Default::default());
        for (i, t) in [0.5, 0.7, 0.9, 1.1, 3., 6.].into_iter().enumerate() {
            skier.time = t;
            eprintln!(
                "t {t:.2} wind {:.2} m/s",
                ride.air().at(skier.com, t).length()
            );
            renderer.draw(
                gpu,
                &target,
                [texture.width(), texture.height()],
                &mut ride,
                &skier,
                view,
            );
            save(
                &out.join(format!("ridge-{i}.png")),
                texture.size(),
                &read_pixels(gpu, texture, texture.size()),
            )?;
        }
        return Ok(());
    }
    let mut found = false;
    for scene in SCENES {
        if wanted != "all" && wanted != scene.name {
            continue;
        }
        found = true;
        for side in [false, true] {
            if side && std::env::var("CHASE").is_ok() {
                continue;
            }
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
    let interval = super::trails::env("INTERVAL", scene.step);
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
        if t + 1e-9 < origin + scene.at + interval * shot as f64 {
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

    fn canvas(gpu: &Gpu, width: u32, height: u32) -> Texture {
        gpu.device.create_texture(&TextureDescriptor {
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
        })
    }

    /// In the shade the spray shone, and slightly green, as if it was pasted on the picture.
    /// Thrown snow is lit like the slope behind it.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn thrown_snow_has_the_light_of_the_slope() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let texture = canvas(&gpu, 960, 600);
        let scene = SCENES.iter().find(|s| s.name == "stop-powder").unwrap();
        // The second picture, with and without the spray.
        let picture = |sun: Option<[f32; 3]>, looks: fn(&mut Renderer)| {
            let mut renderer = Renderer::new(&gpu, texture.format());
            crate::capture::daylight(&mut renderer);
            renderer.cfg.sun = sun.unwrap_or(renderer.cfg.sun);
            looks(&mut renderer);
            let mut out = vec![];
            let keep = |i, rgba: &[u8]| {
                if i == 1 {
                    out = rgba.to_vec();
                }
                Ok(())
            };
            strip(scene, false, "light", &gpu, &texture, &mut renderer, keep).unwrap();
            out
        };
        let bare = |r: &mut Renderer| {
            let l = &mut r.particles.looks;
            for look in [&mut l.powder, &mut l.wind_pack, &mut l.groomed, &mut l.hoar] {
                (look.full, look.run) = (1e6, 0.);
            }
        };
        let linear = |v: u8| (f32::from(v) / 255.).powf(2.2);
        let pair = |sun| [|_: &mut Renderer| {}, bare].map(|looks| picture(sun, looks));
        let [sunny, shaded] = [None, Some([0.1, 0.17, -0.98])].map(pair);
        // To the left of the skier, where the slash goes, and there where one sees it in the sun.
        let place: Vec<usize> = (430..590)
            .flat_map(|y| (60..400).map(move |x| (y * 960 + x) * 4))
            .filter(|i| linear(sunny[0][*i]) > 1.2 * linear(sunny[1][*i]))
            .collect();
        assert!(place.len() > 5_000, "{} pixels of spray", place.len());
        // Mean colour with the spray over that without it.
        let ratio = |[with, bare]: &[Vec<u8>; 2]| {
            [0, 1, 2].map(|c| {
                let sum = |all: &[u8]| place.iter().map(|i| linear(all[i + c])).sum::<f32>();
                sum(with) / sum(bare)
            })
        };
        let (shade, sunny) = (ratio(&shaded), ratio(&sunny));
        println!("in the shade {shade:.3?}, in the sun {sunny:.3?}");
        for c in shade {
            assert!((0.95..1.14).contains(&c), "{shade:?}");
        }
        assert!(shade[1] < 1.01 * shade[0], "greener: {shade:?}");
        assert!(sunny[1] > shade[1], "the sun lights it: {sunny:?}");
    }

    /// One pixel on the thin edge of a ski once became so bright that the bloom
    /// grew it into a white ball as wide as the skier.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn no_skier_flares_into_a_white_ball() {
        let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
        let (width, height) = (1600, 1000);
        let texture = canvas(&gpu, width, height);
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
