//! Tricks over the jumps of the mountain as strips of pictures, one sheet each:
//! `TRICK=1,0 VIEW=beside firn --capture trick --out dir --size 360x360`.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `TRICK` | Turns to the right and forward, and when the stick is let go after the lip, s, or never. `/2` or `/2,1.1` behind it: grab 1 to 4, and when that is let go. More with `;` between |
//! | `JUMP` | The run and how far down it the jump is, m. The first of Big Air if left out |
//! | `SPEED` | On the way to the lip, 24 m/s if left out |
//! | `TAP` | One tap in all of them: when after the lip and how long, s, and how far to the right and forward |
//! | `VIEW` | A view of the game by name, usually `chase`, or `beside` |
//! | `LOOK` | Who skis, as for `--capture skier` |
//! | `EVERY` | Seconds from one picture to the next |
//! | `HUD` | Set: more pictures of each, with the hint to let go and with its name. `known`: for a player who has landed some |
use super::save;
use super::{Camera, Gpu, Renderer, Ride, read_pixels, skier::Sheet};
use crate::controls::InputDevice;
use crate::game::{GameSession, UiCommand, loader::load_or_build};
use crate::settings::{TRICKS_LEARNT, UserSettings};
use crate::ui::UiOverlay;
use firn_sim::{
    sim::Setup,
    skier::{Grab, SkierTuning},
    snapshot::{SimEvent, SkierMode},
    weather::presets,
};
use firn_world::{
    leaps,
    stunt::{Robot, Stunt},
};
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
    let speed = number("SPEED", 24.)?;
    let jump = set("JUMP").unwrap_or("Big Air,113".into());
    let place = firn_world::home();
    let snow = Default::default();
    let world = load_or_build(place, &presets()[0], &snow)?;
    let leap = jump
        .split_once(',')
        .and_then(|(run, at)| leaps::on(&world, run, at.parse().ok()?));
    let leap = leap.ok_or_else(|| format!("JUMP: no jump at {jump}"))?;
    let start = leap.from;
    let mut ride =
        Ride::real_mountain(world, start, Setup::default(), SkierTuning::default(), snow);
    if let Some(name) = set("LOOK") {
        let looks = super::skier::look(&name)?;
        renderer.wear(looks.first().ok_or("LOOK names nobody")?);
    }
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let mut hud = match set("HUD") {
        Some(who) => {
            let mut settings = UserSettings::default();
            if who == "known" {
                settings.ui.flips_landed = TRICKS_LEARNT;
                settings.ui.spins_landed = TRICKS_LEARNT;
            }
            let mut game = GameSession::new_sync(settings, true)?;
            game.apply_command(UiCommand::DropTestHill);
            Some((game, UiOverlay::new_headless(gpu, texture.format())))
        }
        None => None,
    };
    let tap = set("TAP").unwrap_or_default();
    let tap: Vec<f64> = tap.split(',').filter_map(|v| v.parse().ok()).collect();
    let tricks = set("TRICK").ok_or("set TRICK=spin,flip")?;
    for text in tricks.split(';') {
        let read =
            |text: &str| -> Vec<f64> { (text.split(',').filter_map(|v| v.parse().ok())).collect() };
        let (turns, hand) = text.split_once('/').unwrap_or((text, ""));
        let (n, hand) = (read(turns), read(hand));
        let (spin, flip, until) = match n[..] {
            [spin, flip] => (spin, flip, None),
            [spin, flip, until] => (spin, flip, Some(until)),
            _ => return Err(format!("{text}: expected spin,flip")),
        };
        let grabs = [Grab::Safety, Grab::Mute, Grab::Tail, Grab::TruckDriver];
        let grab = (hand.first()).and_then(|n| grabs.get((*n as usize).checked_sub(1)?));
        let grab = grab.map(|grab| (*grab, hand.get(1).copied().unwrap_or(99.)));
        let stunt = Stunt {
            spin,
            flip,
            holds: until.is_none(),
            until: until.unwrap_or_default(),
            grab,
            told: None,
            taps: match tap[..] {
                [at, long, right, ahead] => [([right, ahead], [at, long]), Default::default()],
                _ => Default::default(),
            },
            speed,
            pop: true,
            push: 0.,
        };
        let mut robot = Robot::new(&leap, stunt);
        let spawn = robot.spawn();
        ride.restart(Some(spawn));
        let mut camera = Camera::default();
        crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
        if let Some(mode) = set("VIEW").and_then(|v| crate::camera::Mode::named(&v)) {
            camera.set_mode(mode);
        }
        renderer.camera_cut();
        renderer.new_skier();
        let mut sheet = Sheet::new(extent, 6);
        let (mut started, mut after, mut told) = (None, 0, 0);
        for frame in 0..60 * 12 {
            let s = ride.advance_driven(DT, |r| robot.drive(r.snapshot()), |_| {});
            for e in &s.events {
                if let SimEvent::Trick { trick, landed } = e {
                    if let Some((game, _)) = &mut hud {
                        game.segment.trick_note = Some((*trick, *landed, 1.5));
                    }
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
            if let Some((game, _)) = &mut hud {
                game.last_snapshot = s.clone();
                game.step_hints(DT as f32);
                told += usize::from(game.lets_go_now());
            }
            // The hint in the middle of the trick, and the name after it.
            let kind = match after {
                0 if told == 6 => Some("hint"),
                12 => Some("hud"),
                _ => None,
            };
            if let Some((game, ui)) = &mut hud
                && let Some(kind) = kind
            {
                told += 1;
                let points = size[1] as f32 / 1000.;
                ui.draw_headless(gpu, &target, size, points, game, InputDevice::Gamepad);
                let name = text.replace([',', '.', '/'], "_").replace('-', "m");
                let pixels = read_pixels(gpu, texture, extent);
                save(
                    &out.join(format!("trick-{name}-{kind}.png")),
                    extent,
                    &pixels,
                )?;
            }
            let flew = frame - first > 40;
            after += usize::from(flew && s.mode != SkierMode::Airborne);
            if after > 40 {
                break;
            }
        }
        let name = text.replace([',', '.', '/'], "_").replace('-', "m");
        if let Some((game, _)) = &mut hud {
            game.segment.trick_note = None;
            game.hints = Default::default();
        }
        sheet.save(&out.join(format!("trick-{name}.png")))?;
    }
    if let Some((game, ui)) = &mut hud {
        game.apply_command(UiCommand::OpenControls);
        for _ in 0..30 {
            game.step_frame(
                DT,
                Default::default(),
                Default::default(),
                Default::default(),
            );
        }
        let points = size[1] as f32 / 1000.;
        ui.draw_headless(gpu, &target, size, points, game, InputDevice::Gamepad);
        save(
            &out.join("trick-help.png"),
            extent,
            &read_pixels(gpu, texture, extent),
        )?;
    }
    Ok(())
}
