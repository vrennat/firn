//! Captures approaching, crossing and riding out past ski-through finish goals
//! (runs, shared stations and Expedition legs) with full HUD.

use super::{Gpu, Renderer, daylight, read_pixels, save};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{GameSession, expedition},
    settings::{TimeOfDay, UserSettings},
    ui::UiOverlay,
};
use firn_sim::{
    input::InputFrame,
    pilot::{Pilot, Plan},
    sim::Spawn,
};
use firn_world::Mountain;
use glam::{DVec2, DVec3};
use std::{path::Path, sync::Arc};

const DT: f64 = 1. / 60.;

/// `--capture finish --drop N --out DIR` spawns a skier 120 m uphill
/// of that drop's finish portal, skis smoothly through it under real physics, and
/// saves approach (`80m`, `32m`), crossing (`cross`), and post-finish free-ride
/// (`runout`) PNGs with live HUD. Set `TIME=Night` / `TIME=Dawn` / `TIME=Midday`.
pub(super) fn run(
    place: &Arc<Mountain>,
    drop: usize,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let mut settings = UserSettings {
        run: crate::game::Prefs {
            place: place.id.clone(),
            drop_index: drop,
            ..Default::default()
        },
        ..UserSettings::default()
    };
    if let Ok(time_str) = std::env::var("TIME")
        && let Ok(tod) = ron::from_str::<TimeOfDay>(&time_str)
    {
        settings.run.time_of_day = tod;
    }
    let mut session = GameSession::new_sync(settings, true)?;
    session.drop_in_sync()?;

    let world = session.ride.hill.world().ok_or("no world loaded")?;
    let goal = world
        .finishes()
        .iter()
        .find(|g| g.finishes_drop(drop))
        .ok_or_else(|| format!("{}/drop-{} has no finish goal", place.id, drop + 1))?
        .clone();

    // Place the skier ~115 m uphill along the authored route (or along -forward for park lanes).
    let route: Vec<(f64, f64)> = std::iter::once(place.drops[drop].at)
        .chain(place.route(drop))
        .collect();
    let goal_idx = route
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.0 - goal.center.x).hypot(a.1 - goal.center.z);
            let db = (b.0 - goal.center.x).hypot(b.1 - goal.center.z);
            da.total_cmp(&db)
        })
        .map_or(route.len().saturating_sub(1), |(i, _)| i);
    let start_idx = goal_idx.saturating_sub(115);
    let (sx, sz) = route[start_idx];
    let (nx, nz) = route[(start_idx + 12).min(goal_idx)];
    let heading = DVec3::new(nx - sx, 0.0, nz - sz).normalize_or(DVec3::new(
        goal.forward.x,
        0.0,
        goal.forward.y,
    ));
    session.ride.restart(Some(Spawn {
        x: sx,
        z: sz,
        heading,
        speed: 13.0,
    }));
    session.segment.stats = Default::default();
    session.finishes.place(&session.ride);
    session.finishes.reset();
    for _ in 0..2 {
        session.step_frame(
            DT,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    }

    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let target = texture.create_view(&Default::default());
    let mut ui = UiOverlay::new_headless(gpu, texture.format());
    let mut pilot = Pilot::new(Plan::Glide, 17);

    let mut draw = |label: &str, session: &mut GameSession| -> Result<(), String> {
        super::follow_session(&mut renderer.cfg, session.render_cfg);
        if session.take_camera_cut() {
            renderer.camera_cut();
        }
        let (clear, spray) = session.take_pending_spray();
        renderer.emit_spray(gpu, &*session.ride.hill, clear, &spray);
        let snap = session.last_snapshot.clone();
        renderer.stand(&session.race.poles.all);
        renderer.route_flags(&[], 0);
        renderer.set_finishes(None, false, session.finishes.crossed_ids());
        let view = session.view();
        renderer.draw(gpu, &target, size, &mut session.ride, &snap, view);
        if label.is_empty() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            return Ok(());
        }
        let points = size[1] as f32 / 1000.;
        ui.draw_headless(gpu, &target, size, points, session, InputDevice::Gamepad);
        let pixels = read_pixels(gpu, texture, extent);
        let path = out.join(format!("finish-{}-drop{}-{label}.png", place.id, drop + 1));
        save(&path, extent, &pixels)?;
        eprintln!("saved {}", path.display());
        Ok(())
    };

    let mut saved_80 = false;
    let mut saved_32 = false;
    let mut saved_cross = false;
    let mut after_cross = 0usize;

    for _ in 0..60 * 25 {
        let completed = session
            .finishes
            .arrival()
            .is_some_and(|a| a.outcome == crate::game::finishes::ArrivalOutcome::Complete);
        let pos = session.last_snapshot.com;
        let along = goal.signed_along(pos);
        let aim = if completed || along > -28.0 {
            DVec2::new(goal.center.x, goal.center.z)
                + goal.forward * if completed { 65.0 } else { 24.0 }
        } else {
            let near = route[start_idx..=goal_idx]
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    let da = (a.0 - pos.x).hypot(a.1 - pos.z);
                    let db = (b.0 - pos.x).hypot(b.1 - pos.z);
                    da.total_cmp(&db)
                })
                .map_or(start_idx, |(i, _)| start_idx + i);
            let look = (near + 26).min(goal_idx);
            DVec2::new(route[look].0, route[look].1)
        };
        pilot.plan = Plan::Reach {
            x: aim.x,
            z: aim.y,
            speed: 16.0,
        };
        let mut input = pilot.drive(session.ride.sim().unwrap(), &*session.ride.hill);
        if session.last_snapshot.velocity.length() < 9.5 {
            input =
                InputFrame::from_axes(input.steer(), input.stance(), 0.8, 0.0, Default::default());
        }
        session.step_frame(DT, input, DVec2::ZERO, MenuActions::default());

        let completed = session
            .finishes
            .arrival()
            .is_some_and(|a| a.outcome == crate::game::finishes::ArrivalOutcome::Complete);
        let dist = -goal.signed_along(session.last_snapshot.com);
        let mut label = "";
        if !saved_80 && dist <= 80.0 && dist > 40.0 {
            saved_80 = true;
            label = "80m";
        } else if !saved_32 && dist <= 32.0 && dist > 8.0 {
            saved_32 = true;
            label = "32m";
        } else if completed {
            after_cross += 1;
            if !saved_cross && after_cross >= 14 {
                saved_cross = true;
                label = "cross";
            } else if after_cross == 75 {
                draw("runout", &mut session)?;
                return Ok(());
            }
        }
        draw(label, &mut session)?;
    }

    if !saved_cross {
        return Err(format!(
            "skier never crossed finish goal {} on {}/drop-{}",
            goal.label,
            place.id,
            drop + 1
        ));
    }
    Ok(())
}

/// `--capture expedition-finish-N --out DIR` approaches and crosses an Expedition leg's
/// alpine finish portal and saves `80m`, `30m`, and `cross` frames.
pub(super) fn run_expedition(
    leg: usize,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    use firn_sim::{sim::Setup, ski::SkiPreset};
    let seed = std::env::var("SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(42);
    let weather = expedition::leg_weather(leg);
    let mut world = firn_world::World::build(expedition::mountain())?;
    let snow = Default::default();
    world.apply_conditions(&weather, &snow);
    let (mut trip, _) = expedition::Expedition::preview(seed, leg, &world);
    let goal = trip
        .finish_goal()
        .ok_or("expedition leg has no finish goal")?
        .clone();
    // Simulate a full tally on the approach to the finish arch.
    trip.next = trip.flags.len();
    trip.passed = trip.flags.len();
    let start_pos = goal.center - DVec3::new(goal.forward.x, 0.0, goal.forward.y) * 105.0;
    let spawn = Spawn {
        x: start_pos.x,
        z: start_pos.z,
        heading: DVec3::new(goal.forward.x, 0.0, goal.forward.y),
        speed: 13.0,
    };
    let setup = Setup::in_weather(SkiPreset::AllMountain, &weather);
    let mut session = GameSession::new_sync(UserSettings::default(), false)?;
    session.ride = crate::ride::Ride::real_mountain(world, spawn, setup, Default::default(), snow);
    session.expedition = Some(trip);
    session.screen = crate::game::Screen::Skiing;
    session.last_snapshot = session.ride.snapshot().clone();
    session.last_view = session.camera.update(
        &session.last_snapshot,
        &*session.ride.hill,
        0.0,
        InputFrame::default(),
        DVec2::ZERO,
    );
    daylight(&mut renderer);
    session.render_cfg = renderer.cfg;

    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let target = texture.create_view(&Default::default());
    let mut ui = UiOverlay::new_headless(gpu, texture.format());
    let mut pilot = Pilot::new(Plan::Glide, 7);

    let mut draw = |label: &str, session: &mut GameSession| -> Result<(), String> {
        super::follow_session(&mut renderer.cfg, session.render_cfg);
        let (clear, spray) = session.take_pending_spray();
        renderer.emit_spray(gpu, &*session.ride.hill, clear, &spray);
        let snap = session.last_snapshot.clone();
        let leg_ref = session.expedition.as_ref();
        let (flags, passed) = leg_ref.map_or((&[][..], 0), |e| (&e.flags[..], e.next));
        renderer.route_flags(flags, passed);
        let exp_crossed = leg_ref.is_some_and(|e| e.outcome == Some(expedition::Outcome::Clear));
        renderer.set_finishes(leg_ref.and_then(|e| e.finish_goal()), exp_crossed, &[]);
        let view = session.view();
        renderer.draw(gpu, &target, size, &mut session.ride, &snap, view);
        if label.is_empty() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            return Ok(());
        }
        let points = size[1] as f32 / 1000.;
        ui.draw_headless(gpu, &target, size, points, session, InputDevice::Gamepad);
        let pixels = read_pixels(gpu, texture, extent);
        let path = out.join(format!("expedition-finish-{}-{label}.png", leg + 1));
        save(&path, extent, &pixels)?;
        eprintln!("saved {}", path.display());
        Ok(())
    };

    let mut saved_80 = false;
    let mut saved_30 = false;
    let mut after_clear = 0usize;
    for _ in 0..60 * 20 {
        let aim = DVec2::new(goal.center.x, goal.center.z) + goal.forward * 30.0;
        pilot.plan = Plan::Reach {
            x: aim.x,
            z: aim.y,
            speed: 14.0,
        };
        let input = pilot.drive(session.ride.sim().unwrap(), &*session.ride.hill);
        session.step_frame(DT, input, DVec2::ZERO, MenuActions::default());
        let dist = -goal.signed_along(session.last_snapshot.com);
        let cleared = session
            .expedition
            .as_ref()
            .is_some_and(|e| e.outcome == Some(expedition::Outcome::Clear));
        let mut label = "";
        if !saved_80 && dist <= 80.0 && dist > 38.0 {
            saved_80 = true;
            label = "80m";
        } else if !saved_30 && dist <= 30.0 && dist > 8.0 {
            saved_30 = true;
            label = "30m";
        } else if cleared {
            after_clear += 1;
            // Then into the heap of snow behind it.
            label = match after_clear {
                16 => "cross",
                60 => "heap",
                95 => "dive",
                106 => "cloud",
                118 => "deep",
                165 => "rest",
                _ => "",
            };
            if label == "rest" {
                draw(label, &mut session)?;
                return Ok(());
            }
        }
        draw(label, &mut session)?;
    }
    Err("skier never crossed expedition finish portal".into())
}
