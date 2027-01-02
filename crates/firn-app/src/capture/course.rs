//! A robot races down a course in the whole game, with its clock and its sounds
//! off: a picture at the start, at gates, when it hits a pole, at the finish and
//! after going back to the start, and one from above.
use super::{Gpu, Renderer, read_pixels, save};
use crate::{
    camera::View,
    controls::{InputDevice, MenuActions},
    game::{GameSession, UiCommand},
    settings::{CameraPreset, UserSettings},
    ui::UiOverlay,
};
use firn_sim::{
    input::{Buttons, InputFrame},
    terrain::Terrain,
};
use firn_world::{
    Mountain,
    course::{Course, clock::State, racer::Racer},
};
use glam::{DVec2, DVec3};
use std::{path::Path, sync::Arc};

const DT: f64 = 1. / 60.;

/// `course-1` skis the first course. `VIEW=chase` picks the camera, by its name in
/// the menus. `SKIP=6,2` passes two gates by from the seventh on. `GATES=1,7`
/// takes pictures 12 m before these. `RACER=1.0,4,1.0` is how it looks ahead,
/// steers and swings.
pub(super) fn run(
    name: &str,
    place: &Arc<Mountain>,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let list = |name: &str| -> Option<Vec<f64>> {
        let v = std::env::var(name).ok()?;
        Some(v.split(',').filter_map(|n| n.parse().ok()).collect())
    };
    let number = name.strip_prefix("course-").and_then(|n| n.parse().ok());
    let index: usize = number.ok_or("expected course-1")?;
    let course = (place.courses.get(index.wrapping_sub(1))).ok_or("no such course")?;
    let wanted = std::env::var("VIEW").unwrap_or("chase".into());
    let mut settings = UserSettings {
        run: crate::game::Prefs {
            place: place.id.clone(),
            drop_index: course.plan.drop,
            ..Default::default()
        },
        ..UserSettings::default()
    };
    let named = |c: &CameraPreset| c.label().to_lowercase().starts_with(&wanted);
    settings.view.camera = *CameraPreset::ALL
        .iter()
        .find(|c| named(c))
        .ok_or("no such view")?;
    let mut racer = Racer::default();
    if let Some([lead, gain, wide]) = list("RACER").as_deref() {
        (racer.lead, racer.gain, racer.wide) = (*lead, *gain, *wide);
    }
    if let Some([from, count]) = list("SKIP").as_deref() {
        racer.skip = (*from as usize, *count as usize);
    }
    let gates = list("GATES").unwrap_or(vec![1., 2., 7., 8., 14., 17.]);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;

    let extent = texture.size();
    let size = [extent.width, extent.height];
    let target = texture.create_view(&Default::default());
    let mut ui = UiOverlay::new_headless(gpu, texture.format());
    let mut session = GameSession::new_sync(settings, true)?;
    let mut draw = |label: &str, session: &mut GameSession, own: Option<View>| {
        super::follow_session(&mut renderer.cfg, session.render_cfg);
        if session.take_camera_cut() {
            renderer.camera_cut();
        }
        let (clear, spray) = session.take_pending_spray();
        renderer.emit_spray(gpu, &*session.ride.hill, clear, &spray);
        let snap = session.last_snapshot.clone();
        renderer.stand(&session.race.poles.all);
        let view = own.unwrap_or(session.view());
        renderer.draw(gpu, &target, size, &mut session.ride, &snap, view);
        if label.is_empty() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            return Ok(());
        }
        if own.is_none() {
            let points = size[1] as f32 / 1000.;
            ui.draw_headless(gpu, &target, size, points, session, InputDevice::Gamepad);
        }
        let pixels = read_pixels(gpu, texture, extent);
        save(
            &out.join(format!("{name}-{wanted}-{label}.png")),
            extent,
            &pixels,
        )
    };

    for (label, page) in [
        ("00-places", UiCommand::EnterMountainMap),
        ("00-start", UiCommand::GoOverview),
    ] {
        session.apply_command(page);
        for _ in 0..30 {
            let still = InputFrame::default();
            session.step_frame(DT, still, DVec2::ZERO, MenuActions::default());
        }
        draw("", &mut session, None)?;
        draw(label, &mut session, None)?;
    }
    session.drop_in_sync()?;
    let mut near = 0.;
    let mut shots: Vec<(f64, String)> = vec![(course.start + 3., "02-wand".into())];
    let before = |g: f64| course.gates.get(g as usize - 1).map(|gate| gate.at - 12.);
    shots.extend(
        gates
            .iter()
            .filter_map(|&g| Some((before(g)?, format!("03-gate-{g:02}")))),
    );
    let last = (0..course.splits.len()).map(|i| course.splits[i] + 6.);
    shots.extend(last.zip(1..).map(|(s, i)| (s, format!("05-split-{i}"))));
    shots.push((course.finish - 14., "06-finish".into()));
    let (mut hit, mut ended) = (0, 0);
    for frame in 0..60 * 90 {
        let input = racer.input(course, session.ride.snapshot(), &mut near);
        let input = if ended > 0 {
            InputFrame::default()
        } else {
            input
        };
        session.step_frame(DT, input, DVec2::ZERO, MenuActions::default());
        let knocks = session.race.take_knocks();
        hit += usize::from(!knocks.is_empty() || (1..5).contains(&hit));
        let at = near;
        let due = shots.iter().position(|shot| at >= shot.0);
        let label = match due {
            _ if frame == 8 => "01-start".into(),
            Some(i) => shots.remove(i).1,
            None if hit == 2 => "04-hit-a".into(),
            None if hit == 4 => "04-hit-b".into(),
            None => String::new(),
        };
        draw(&label, &mut session, None)?;
        ended += usize::from(
            session
                .race
                .on()
                .is_some_and(|(_, r)| r.state == State::Done),
        );
        if ended == 50 {
            break;
        }
    }
    draw("07-done", &mut session, None)?;
    if let Some(result) = session.race.result() {
        println!("{}: {result:?}", course.name);
    }
    // Back to the start, as a player goes there.
    let again = InputFrame::from_axes(0., 0., 0., 0., Buttons::RESTART);
    let ready = |s: &GameSession| s.race.on().is_some_and(|(_, r)| r.state == State::Ready);
    let mut frames = 0;
    while !ready(&session) && frames < 300 {
        session.step_frame(DT, again, DVec2::ZERO, MenuActions::default());
        frames += 1;
    }
    println!(
        "in the start gate again after {:.2} s",
        f64::from(frames) * DT
    );
    for _ in 0..4 {
        session.step_frame(
            DT,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        draw("", &mut session, None)?;
    }
    draw("08-again", &mut session, None)?;
    for (label, from, to, up) in [
        ("09-above-top", 0.02, 0.18, 34.),
        ("09-above", -0.12, 0.34, 120.),
        ("09-above-end", 0.72, 0.95, 40.),
    ] {
        let point = |t: f64, up: f64| spot(course, &*session.ride.hill, t * course.finish, up);
        let eye = point(from, up);
        let view = View {
            eye,
            direction: (point(to, 0.) - eye).normalize(),
            roll: 0.,
            fov: 58.,
            ..session.view()
        };
        draw("", &mut session, Some(view))?;
        draw(label, &mut session, Some(view))?;
    }
    Ok(())
}

fn spot(course: &Course, hill: &dyn Terrain, s: f64, up: f64) -> DVec3 {
    let (dx, dz) = course.way.along(s);
    let (x, z) = course.way.at(s, 0.);
    let past = s.min(0.);
    let (x, z) = (x + dx * past, z + dz * past);
    let inside = hill.bounds();
    let y = hill.height(x.max(inside.min_x), z.max(inside.min_z));
    DVec3::new(x, y + up, z)
}
