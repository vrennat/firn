use super::*;
use crate::game::ReturnTo;
use crate::settings::{TEST_HILL, UserSettings};
use firn_sim::{
    input::InputFrame,
    pilot::{Pilot, Plan},
};
use glam::DVec2;

fn game(mode: LocalSkiers) -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    settings.local_skiers = mode;
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.drop_in_sync().unwrap();
    game
}

fn frame(locals: &mut Locals, g: &mut GameSession) -> Vec<Shown> {
    locals.frame(g, |_| Fitting::default())
}

#[test]
fn offline_ski_bends_are_in_metres_from_the_first_frame() {
    let mut locals = Locals::default();
    let mut g = game(LocalSkiers::Cruiser);
    let mut first = None;
    for i in 0..45 {
        g.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        let shown = frame(&mut locals, &mut g);
        if shown[0].fade == 0. {
            continue;
        }
        first.get_or_insert((i, shown[0].fade));
        let slot = &locals.group.as_ref().unwrap().skiers[0];
        let sim = slot.skier.as_ref().unwrap().sim.snapshot();
        let (_, drawn) = slot.partner.snapshot();
        for (shown, actual) in drawn.skis.iter().zip(&sim.skis) {
            for (bend, at) in shown.nodes.iter().zip(&actual.nodes) {
                assert_eq!(
                    bend.s, at.s,
                    "bent a local ski as a normalised network packet"
                );
            }
        }
        assert_eq!(drawn.tick, sim.tick, "trail and rendered skier out of step");
    }
    assert_eq!(
        first,
        Some((0, 1.)),
        "the skier belongs on the starting grid"
    );
}

#[test]
fn the_hub_picks_up_skiers_arriving_from_the_summit() {
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.drop_index = 11;
    settings.local_skiers = LocalSkiers::Mixed;
    let mut g = GameSession::new_sync(settings, true).unwrap();
    g.drop_in_sync().unwrap();
    let mut locals = Locals::default();
    assert!(frame(&mut locals, &mut g).is_empty());
    let hub = g.mapped_place().lines[0].1[0];
    g.ride.restart(Some(Spawn {
        x: hub.x,
        z: hub.y,
        heading: glam::DVec3::Z,
        speed: 8.,
    }));
    assert_eq!(frame(&mut locals, &mut g).len(), 8);
    g.step_frame(0.03, InputFrame::default(), DVec2::ZERO, Default::default());
    frame(&mut locals, &mut g);
    let group = locals.group.as_ref().unwrap();
    let skiers: Vec<_> = group
        .skiers
        .iter()
        .filter_map(|b| b.skier.as_ref())
        .collect();
    assert_eq!(skiers.len(), 2);
    for bot in skiers {
        assert!(bot.sim.snapshot().com.xz().distance(hub) > 45.);
    }
    assert_eq!(g.settings.drop_index, 11);
    g.ride.restart(None);
    assert!(frame(&mut locals, &mut g).is_empty());
}

#[test]
fn traffic_is_on_for_native_skiing_and_an_explicit_opt_out_sticks() {
    let load = |s| UserSettings::from_ron_recover(s).local_skiers;
    let expected = if cfg!(target_arch = "wasm32") {
        LocalSkiers::Off
    } else {
        LocalSkiers::Mixed
    };
    assert_eq!(load("()"), expected);
    assert_eq!(load("(place: \"firn\")"), expected);
    assert_eq!(load("(local_skiers: Off)"), LocalSkiers::Off);
}

#[test]
fn learners_wait_for_the_gentler_part_of_copper_road() {
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.drop_index = 5;
    settings.local_skiers = LocalSkiers::Mixed;
    let mut g = GameSession::new_sync(settings, true).unwrap();
    g.drop_in_sync().unwrap();
    let mut locals = Locals::default();
    frame(&mut locals, &mut g);
    g.step_frame(0.03, InputFrame::default(), DVec2::ZERO, Default::default());
    frame(&mut locals, &mut g);
    let group = locals.group.as_ref().unwrap();
    assert!(group.skiers[0].skier.is_none());
    assert!(group.skiers[1].skier.is_some());
}

#[test]
fn unseen_simulation_does_not_move_paused_or_restart_on_the_old_slope() {
    let mut locals = Locals::default();
    let mut g = game(LocalSkiers::Cruiser);
    assert_eq!(frame(&mut locals, &mut g).len(), 1);
    for _ in 0..70 {
        g.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        frame(&mut locals, &mut g);
    }
    let pose = frame(&mut locals, &mut g)[0].pose.origin;
    let clock = locals.group.as_ref().unwrap().clock;
    assert!(clock > 1000);
    for screen in [
        Screen::Pause,
        Screen::MountainMap,
        Screen::Settings {
            return_to: ReturnTo::Pause,
        },
    ] {
        g.screen = screen;
        assert_eq!(frame(&mut locals, &mut g)[0].pose.origin, pose);
        assert_eq!(locals.group.as_ref().unwrap().clock, clock);
    }
    g.settings.local_skiers = LocalSkiers::Off;
    assert!(frame(&mut locals, &mut g).is_empty());
    assert!(locals.group.is_none());
    g.settings.local_skiers = LocalSkiers::Mixed;
    g.screen = Screen::Skiing;
    g.ride.clear_tracks();
    assert!(frame(&mut locals, &mut g).iter().all(|s| s.fade == 0.));
    let fresh = locals.group.as_ref().unwrap();
    assert_eq!(fresh.skiers.len(), 3);
    assert_eq!(fresh.clock, 0);
    g.screen = Screen::Replay;
    assert!(frame(&mut locals, &mut g).is_empty());
    assert!(locals.group.is_none());
}

#[test]
fn holding_restart_brings_the_group_back_to_the_start() {
    let mut locals = Locals::default();
    let mut g = game(LocalSkiers::Cruiser);
    let room = g.ride.room();
    let held = InputFrame::from_axes(0., 0., 0., 0., firn_sim::input::Buttons::RESTART);
    for i in 0..38 {
        let input = if i < 24 { InputFrame::default() } else { held };
        g.step_frame(0.05, input, DVec2::ZERO, Default::default());
        frame(&mut locals, &mut g);
        if g.last_snapshot.events.contains(&SimEvent::Restart) {
            assert_eq!(locals.group.as_ref().unwrap().clock, 0);
            assert_eq!(g.ride.room(), room);
            return;
        }
    }
    panic!("never got back to the drop");
}

#[test]
fn serial_and_parallel_pilots_see_the_same_hill_and_press_the_same_snow() {
    let mut serial = Locals::default();
    let mut parallel = Locals::default();
    let mut a = game(LocalSkiers::Mixed);
    let mut b = game(LocalSkiers::Mixed);
    frame(&mut serial, &mut a);
    frame(&mut parallel, &mut b);
    serial.group.as_mut().unwrap().workers.clear();
    let mut samples = 0;
    for _ in 0..65 {
        for g in [&mut a, &mut b] {
            g.step_frame(0.05, InputFrame::default(), DVec2::ZERO, Default::default());
        }
        let x = frame(&mut serial, &mut a);
        let y = frame(&mut parallel, &mut b);
        let Hill::Fixture(hill) = &mut b.ride.hill else {
            unreachable!()
        };
        assert!(Arc::get_mut(hill).is_some(), "weather update would be lost");
        assert_eq!(a.ride.pressed(), b.ride.pressed());
        assert_eq!(a.ride.snapshot(), b.ride.snapshot());
        if y.iter().all(|p| p.fade > 0.) {
            samples += 1;
        }
        for (a, b) in x.iter().zip(y) {
            assert_eq!(a.pose.origin, b.pose.origin);
            assert_eq!(a.fade, b.fade);
        }
    }
    assert!(samples > 0);
    assert_eq!(a.ride.sim().unwrap().tiles, b.ride.sim().unwrap().tiles);
}

#[test]
fn old_display_only_preferences_still_leave_real_ski_tracks() {
    let mut settings = UserSettings::from_ron_recover(
        "(other_tracks: Seen, local_skiers: Learner, fov: 71.0, rumble: 0.42)",
    );
    assert_eq!(settings.local_skiers, LocalSkiers::Learner);
    assert_eq!((settings.fov, settings.rumble), (71., 0.42));
    settings.choose_place(TEST_HILL);
    let mut g = GameSession::new_sync(settings, false).unwrap();
    g.drop_in_sync().unwrap();
    let mut locals = Locals::default();
    let mut cuts = 0;
    let mut bands = 0;
    let mut solo = game(LocalSkiers::Off);
    let mut empty = Locals::default();
    for _ in 0..90 {
        g.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        frame(&mut locals, &mut g);
        cuts += g.ride.pressed().len();
        bands += g.ride.take_bands().len();
        solo.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        assert!(frame(&mut empty, &mut solo).is_empty());
        assert!(solo.ride.pressed().is_empty());
        assert!(solo.ride.take_bands().is_empty());
    }
    println!("drawn {bands} bands, pressed {cuts} cuts");
    assert!(bands > 20);
    assert_ne!(g.ride.sim().unwrap().tiles, solo.ride.sim().unwrap().tiles);
    assert!(cuts > 10, "drawn {bands} bands but pressed {cuts} cuts");
    assert!(!g.settings.to_ron().unwrap().contains("other_tracks"));
}

#[test]
fn a_felt_guests_snow_plays_back_without_another_guest() {
    let mut locals = Locals::default();
    let mut g = game(LocalSkiers::Racer);
    g.ride.start_recording(None);
    for _ in 0..90 {
        g.ride.advance(1. / 60., InputFrame::default());
        frame(&mut locals, &mut g);
    }
    let tape = g.ride.stop_recording().unwrap();
    assert!(tape.strips.len() > 20);
    assert!(tape.strips.iter().all(|(_, s)| s.sound()));
    let last = g.ride.snapshot().clone();
    let snow = g.ride.sim().unwrap().tiles.clone();
    g.ride.start_playback(tape).unwrap();
    while g.ride.is_playing_back() {
        assert!(frame(&mut locals, &mut g).is_empty());
        g.ride.advance(1. / 30., InputFrame::default());
    }
    assert_eq!(g.ride.snapshot(), &last);
    assert_eq!(g.ride.sim().unwrap().tiles, snow);
}

#[test]
fn three_skiers_take_different_lines_and_turn_at_different_speeds() {
    let mut locals = Locals::default();
    let mut g = game(LocalSkiers::Mixed);
    let mut pilot = Pilot::new(
        Plan::Reach {
            x: 20.,
            z: 360.,
            speed: 16.,
        },
        2,
    );
    let mut pace = [0.; 3];
    let mut frames = 0;
    let mut cuts = 0;
    for _ in 0..60 * 15 {
        let input = pilot.drive(g.ride.sim().unwrap(), &*g.ride.hill);
        g.step_frame(1. / 60., input, DVec2::ZERO, Default::default());
        let group = frame(&mut locals, &mut g);
        cuts += g.ride.pressed().len();
        if group.iter().all(|s| s.fade > 0.5) {
            for i in 0..3 {
                let slot = &locals.group.as_ref().unwrap().skiers[i];
                let skier = slot.skier.as_ref().unwrap();
                assert!(skier.sim.fall().is_none());
                pace[i] += skier.sim.snapshot().velocity.length();
                for j in 0..i {
                    assert_ne!(group[i].look, group[j].look);
                    let gap = group[i].pose.origin.distance(group[j].pose.origin);
                    assert!(
                        gap > 0.8,
                        "slots {i} and {j} at {}s, {gap:.3} m",
                        g.ride.snapshot().time
                    );
                }
            }
            frames += 1;
        }
    }
    let speed = pace.map(|x| x / f64::from(frames));
    assert!(frames > 180);
    assert!(
        speed[0] + 2. < speed[1] && speed[1] + 1. < speed[2],
        "{speed:?}"
    );
    assert!(cuts > 200);
}

#[test]
fn fast_descent_has_two_skiers_in_view_on_the_steep_groomer() {
    let mut g = game(UserSettings::default().local_skiers);
    g.ride.restart(Some(Spawn {
        x: firn_sim::test_hill::Lane::Groomed.centre(),
        z: 180.,
        heading: glam::DVec3::Z,
        speed: 33.,
    }));
    g.camera.reset_cut();
    let mut locals = Locals::default();
    let mut seen = 0;
    let mut cost = Vec::new();
    for _ in 0..120 {
        g.step_frame(
            1. / 120.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        let start = std::time::Instant::now();
        let shown = frame(&mut locals, &mut g);
        cost.push(start.elapsed().as_secs_f64() * 1000.);
        let view = g.view();
        for (drawn, (_, s)) in shown.iter().zip(locals.nearby()) {
            if drawn.fade > 0.5
                && s.com.z > g.last_snapshot.com.z
                && view
                    .project_uv(s.com, 1.6)
                    .is_some_and(|(x, y)| (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y))
            {
                seen += 1;
            }
        }
    }
    cost.sort_by(f64::total_cmp);
    let mean = cost.iter().sum::<f64>() / cost.len() as f64;
    let variance = cost.iter().map(|ms| (ms - mean).powi(2)).sum::<f64>() / cost.len() as f64;
    println!(
        "{seen} skier frames in 120 frames, locals wall time mean {mean:.3} ms, sd {:.3}, p95 {:.3}",
        variance.sqrt(),
        cost[113]
    );
    // A learner alone cannot enter this 25 degree section and the racer
    // is still waiting. With only one cruiser the maximum would be 120.
    assert!(seen > 200, "{seen}");
}

#[test]
fn mixed_arrivals_reserve_space_and_only_retire_a_clear_pass() {
    let g = game(LocalSkiers::Mixed);
    let hill = &g.ride.hill;
    let piste = Piste::for_run(hill, 0).unwrap();
    let mut player = g.ride.snapshot().clone();
    player.com.x = firn_sim::test_hill::Lane::Groomed.centre();
    player.com.z = 180.;
    player.com.y = hill.height(player.com.x, player.com.z) + 1.;
    player.velocity = glam::DVec3::Z * 33.;
    let mut occupied = [None; 3];
    for (i, &style) in styles(LocalSkiers::Mixed).iter().enumerate() {
        let (_, spawn, _) = piste
            .start(hill, 180, style, false, &player, true, &occupied)
            .unwrap();
        let at = DVec2::new(spawn.x, spawn.z);
        assert!(at.y - player.com.z >= 95.);
        assert!(occupied.iter().flatten().all(|q| at.distance(*q) >= 10.));
        occupied[i] = Some(at);
    }
    // Block the preferred start, including when the old skier is fading.
    let cruiser = styles(LocalSkiers::Cruiser)[0];
    let (_, next, _) = piste
        .start(hill, 180, cruiser, false, &player, true, &occupied[1..2])
        .unwrap();
    assert!(DVec2::new(next.x, next.z).distance(occupied[1].unwrap()) >= 10.);
    let solo = |mode| piste.start(hill, 180, styles(mode)[0], false, &player, false, &[]);
    assert!(solo(LocalSkiers::Learner).is_none());
    assert!(solo(LocalSkiers::Racer).unwrap().1.z < player.com.z);
    let mut other = player.clone();
    other.com.z -= 40.;
    assert!(!piste.passed(180, &player, &other));
    other.velocity.z = 14.;
    assert!(piste.passed(180, &player, &other));
    other.com.z += 20.;
    assert!(!piste.passed(180, &player, &other));
}

fn bell_house() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.drop_index = 0;
    settings.weather_index = 0;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    game
}

#[test]
fn public_traffic_yields_to_real_visitors_and_never_owns_the_session() {
    let mut game = bell_house();
    let mut locals = Locals::default();
    let mut real = Partner::default().hidden();
    real.fade = 0.9;
    let draw = |locals: &mut Locals, g: &mut GameSession, seat, n| {
        let mut shown = vec![real.clone(); n];
        locals.shared(g, seat, &mut shown, |i| {
            assert!(i > n && i < CAPACITY, "fit {i} reserved {n}");
            Fitting::default()
        });
        assert!(shown.len() < CAPACITY);
        assert!(
            shown[..n]
                .iter()
                .all(|s| s.fade == real.fade && s.pose == real.pose)
        );
        shown[n..].iter().filter(|s| s.fade > 0.5).count()
    };
    game.company = Some(crate::net::Company {
        line: "real".into(),
        at: None,
    });
    // Private pair, opening stream, seat allocated but not yet accepted.
    assert!(frame(&mut locals, &mut game).is_empty());
    assert_eq!(draw(&mut locals, &mut game, Some(1), 1), 0);
    game.lobby.shared = true;
    assert_eq!(draw(&mut locals, &mut game, None, 0), 0);
    assert_eq!(draw(&mut locals, &mut game, Some(1), 0), 0);
    assert!(locals.group.is_none());
    game.lobby.seat = Some(1);
    let visitor = game.ride.snapshot().com + glam::DVec3::X * 25.;
    game.lobby.locations.push(visitor);
    let room = game.ride.room();
    let mut peak = 0;
    let mut previous = [0.; 8];
    for _ in 0..60 {
        game.step_frame(
            1. / 30.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        peak = peak.max(draw(&mut locals, &mut game, Some(1), 1));
        for (last, (fade, skier)) in previous.iter_mut().zip(locals.nearby()) {
            assert!(fade <= *last + 0.05, "abrupt arrival {last} -> {fade}");
            *last = fade;
            if fade > 0. {
                assert!(skier.velocity.z > 0.);
                for ski in &skier.skis {
                    let p = ski.pose.p;
                    assert_eq!(p.y, game.ride.hill.height(p.x, p.z));
                    assert!(ski.pose.q.is_normalized());
                }
            }
        }
        assert_eq!(game.ride.room(), room);
        assert_eq!(game.lobby.locations, [visitor]);
        assert_eq!(game.lobby.seat, Some(1));
        assert_eq!(game.company.as_ref().unwrap().line, "real");
    }
    assert!((3..=6).contains(&peak), "{peak}");
    let group = locals.group.as_ref().unwrap();
    assert!(group.skiers.is_empty() && group.workers.is_empty());
    game.lobby.locations.resize(4, visitor);
    for _ in 0..16 {
        game.step_frame(
            1. / 30.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        draw(&mut locals, &mut game, Some(1), 4);
    }
    assert!(locals.nearby().all(|(fade, _)| fade == 0.));
    for n in 1..CAPACITY {
        draw(&mut locals, &mut game, Some(1), n);
    }
    assert!(locals.nearby().all(|(fade, _)| fade == 0.));

    game.lobby.locations.clear();
    for mode in [
        LocalSkiers::Racer,
        LocalSkiers::Learner,
        LocalSkiers::Cruiser,
    ] {
        game.settings.local_skiers = mode;
        draw(&mut locals, &mut game, Some(1), 0);
        assert_eq!(locals.nearby().count(), 1);
    }
    let strip = crate::cuts::tests::line(visitor, visitor + glam::DVec3::Z)[0];
    game.ride.follow_seat(2, [(strip, true)]);
    game.settings.local_skiers = LocalSkiers::Off;
    assert_eq!(draw(&mut locals, &mut game, Some(1), 1), 0);
    assert!(locals.group.is_none());
    assert_eq!(game.ride.room(), room - 1);
    game.settings.local_skiers = LocalSkiers::Mixed;
    game.ride.start_recording(None);
    game.ride.advance(0.02, InputFrame::default());
    let tape = game.ride.stop_recording().unwrap();
    game.ride.start_playback(tape).unwrap();
    assert_eq!(draw(&mut locals, &mut game, Some(1), 0), 0);
    game.ride.advance(0.03, InputFrame::default());
    assert!(!game.ride.is_playing_back());
    assert_eq!(draw(&mut locals, &mut game, Some(1), 0), 0);
    assert!(locals.group.is_none());
}

/// The first three solo slots are the original pilots. Count them in the
/// same camera as the additional skiers. Public previously had none.
/// Screen projection doesn't account for occlusion or GPU outfit readiness.
#[test]
fn bell_run_population() {
    let mut g = bell_house();
    for shared in [false, true] {
        g.lobby.shared = shared;
        g.lobby.seat = shared.then_some(1);
        for parked in [true, false] {
            g.drop_in_sync().unwrap();
            let piste = Piste::for_run(&g.ride.hill, 0).unwrap();
            let mut locals = Locals::default();
            let mut pilot = Pilot::new(Plan::Glide, 2);
            let mut at = 0;
            let mut before = [0_usize; 4];
            let mut after = [0_usize; 4];
            let mut cost = Vec::new();
            for i in 0..720 {
                let input = if parked {
                    InputFrame::from_axes(0., 0., 0., 1., Default::default())
                } else {
                    at = piste.nearest(g.ride.snapshot().com.xz(), Some(at));
                    let goal = piste.line(at as f64 + 45., 0.);
                    pilot.plan = Plan::Reach {
                        x: goal.x,
                        z: goal.y,
                        speed: 17.,
                    };
                    pilot.drive(g.ride.sim().unwrap(), &*g.ride.hill)
                };
                g.step_frame(1. / 30., input, DVec2::ZERO, Default::default());
                let start = std::time::Instant::now();
                let shown = if shared {
                    let mut shown = Vec::new();
                    locals.shared(&mut g, Some(1), &mut shown, |_| Fitting::default());
                    shown
                } else {
                    frame(&mut locals, &mut g)
                };
                cost.push(start.elapsed().as_secs_f64() * 1000.);
                let view = g.view();
                for (j, p) in shown.iter().enumerate() {
                    if p.fade > 0.5
                        && view.project_uv(p.pose.origin, 1.6).is_some_and(|(x, y)| {
                            (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)
                        })
                    {
                        after[i / 180] += 1;
                        if !shared && j < 3 {
                            before[i / 180] += 1;
                        }
                    }
                }
            }
            let mean = cost.iter().sum::<f64>() / cost.len() as f64;
            let variance = cost.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / cost.len() as f64;
            cost.sort_by(f64::total_cmp);
            println!(
                "shared {shared} parked {parked}, projected skier-frames per 180: {before:?} -> {after:?}, n=720 locals mean {mean:.3} ms sd {:.3} p95 {:.3}",
                variance.sqrt(),
                cost[683]
            );
            assert!(after.iter().sum::<usize>() > before.iter().sum::<usize>() + 720);
            assert!(after.iter().all(|&n| n > 0));
        }
    }
}
