//! Tricks over the jumps of the park as strips of pictures, one sheet each:
//! `TRICK=6,4,1,0 VIEW=beside firn --capture trick --out dir --size 360x360`.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `TRICK` | Lane, part, turns to the right and forward. `h` behind them holds the stick to the end. More with `;` between |
//! | `VIEW` | `chase`, the view of the game, or `beside` |
//! | `EVERY` | Seconds from one picture to the next |
//! | `LATE` | How much too late the stick is let go, s |
use super::{Camera, Gpu, Renderer, Ride, read_pixels, skier::Sheet};
use crate::game::loader::load_or_build;
use firn_sim::{
    sim::Setup,
    skier::SkierTuning,
    snapshot::{SimEvent, SkierMode},
    weather::presets,
};
use firn_world::park::stunt::{Robot, Stunt};
use glam::DVec3;
use std::path::Path;

const DT: f64 = 1. / 60.;

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let set = |name: &str| std::env::var(name).ok();
    let number = |name: &str, usual: f64| {
        set(name).map_or(Ok(usual), |v| v.parse().map_err(|_| format!("{name}: {v}")))
    };
    let every = (number("EVERY", 0.0833)? / DT).round().max(1.) as usize;
    let beside = set("VIEW").is_some_and(|v| v == "beside");
    let place = crate::find_mountain("park")?;
    let snow = Default::default();
    let world = load_or_build(place, &presets()[0], &snow)?;
    let tracks = world.park().ok_or("no park")?.tracks().to_vec();
    let start = tracks[0].start();
    let mut ride =
        Ride::real_mountain(world, start, Setup::default(), SkierTuning::default(), snow);
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let tricks = set("TRICK").ok_or("set TRICK=lane,part,spin,flip")?;
    for text in tricks.split(';') {
        let holds = text.ends_with('h');
        let n: Vec<f64> = (text.trim_end_matches('h').split(','))
            .filter_map(|v| v.parse().ok())
            .collect();
        let [lane, part, spin, flip] = n[..] else {
            return Err(format!("{text}: expected lane,part,spin,flip"));
        };
        let (lane, part) = (lane as usize - 1, part as usize - 1);
        let track = tracks.get(lane).ok_or("no such lane")?.clone();
        let stunt = Stunt {
            spin,
            flip,
            holds,
            pace: 1.,
            pop: true,
            push: 0.05,
            late: number("LATE", 0.)?,
        };
        let mut robot = Robot::new(&track, part, stunt);
        let spawn = robot.spawn(&track, part);
        ride.restart(Some(spawn));
        let mut camera = Camera::default();
        crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
        renderer.camera_cut();
        renderer.new_skier();
        let mut sheet = Sheet::new(extent, 6);
        let (mut started, mut after) = (None, 0);
        for frame in 0..60 * 12 {
            let s = ride.advance_driven(DT, |r| robot.drive(r.snapshot()), |_| {});
            for e in &s.events {
                if let SimEvent::Trick { trick, landed } = e {
                    eprintln!(
                        "{text}: {trick:?} {landed:?} at picture {:?}",
                        started.map(|f| (frame - f) / every)
                    );
                }
            }
            let mut view =
                camera.update(&s, &*ride.hill, DT, Default::default(), Default::default());
            if beside {
                let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
                let offset = way.cross(DVec3::Y) * 5.2 + way * 1.2 + DVec3::Y * 0.5;
                view = crate::camera::View {
                    eye: s.com + offset,
                    direction: (-offset).normalize(),
                    fov: 30.,
                    roll: 0.,
                    ..Default::default()
                };
            }
            renderer.draw(gpu, &target, size, &mut ride, &s, view);
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            // From the crouch to a little after the landing.
            if s.control.draw > 0.5 && started.is_none() {
                started = Some(frame);
            }
            let Some(first) = started else { continue };
            if (frame - first) % every == 0 {
                sheet.push(read_pixels(gpu, texture, extent));
            }
            let flew = frame - first > 40;
            after += usize::from(flew && s.mode != SkierMode::Airborne);
            if after > 40 {
                break;
            }
        }
        let name = text.replace([',', '.'], "_").replace('-', "m");
        sheet.save(&out.join(format!("trick-{name}.png")))?;
    }
    Ok(())
}
