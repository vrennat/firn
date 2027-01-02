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

fn alderhorn(drop: usize) -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.run.drop_index = drop;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    game
}

#[test]
fn a_meeting_moves_both_the_local_pilot_and_the_player() {
    let mut game = game(LocalSkiers::Cruiser);
    let ride = &mut game.ride;
    let rear = Spawn {
        x: firn_sim::test_hill::Lane::Groomed.centre(),
        z: 45.,
        heading: glam::DVec3::Z,
        speed: 25.,
    };
    let ahead = Spawn {
        z: rear.z + 18.,
        speed: 8.,
        ..rear
    };
    ride.restart(Some(rear));
    let mut group = Group::new(ride, 0, LocalSkiers::Cruiser, true, false).unwrap();
    let slot = &mut group.skiers[0];
    slot.skier = Some(Box::new(Skier::new(
        &ride.hill,
        ride.sim().unwrap(),
        slot.style,
        group.at,
        ahead,
        0,
    )));
    let mut other = None;
    for _ in 0..150 {
        ride.advance(0.01, InputFrame::default());
        // Let both glide straight, bypassing the pilot's normal avoidance.
        // Leave the pilot to take the blow on its own next update.
        if other.is_none() {
            let pilot = group.skiers[0].skier.as_mut().unwrap();
            // Keep the pilot's position on the course up to date.
            let _ = pilot.guide.drive(&pilot.sim, &ride.hill, &group.piste, &[]);
            while pilot.sim.snapshot().tick < ride.snapshot().tick {
                pilot.sim.step(&*ride.hill, &InputFrame::default());
            }
        }
        group.step(ride, false);
        let pilot = group.skiers[0].skier.as_ref().unwrap();
        if pilot.bump.is_some() || other.is_some() {
            let mut partner = Partner::default();
            partner.local(pilot.sim.snapshot(), &mut Vec::new(), 1., &*ride.hill);
            let own = ride.snapshot().com;
            let body = partner.shown(own - glam::DVec3::Z * 4., own);
            assert_eq!(body.map(|s| s.fade), Some(1.));
        }
        if let Some(opposite) = other {
            assert!(ride.pressed().iter().any(
                |(_, c)| matches!(c,crate::ride::Change::Bump(hit) if hit.opposite()==opposite)
            ));
            assert!(pilot.bump.is_none());
            for s in [ride.snapshot(), pilot.sim.snapshot()] {
                assert_eq!(s.mode, firn_sim::snapshot::SkierMode::Crashed);
            }
            return;
        }
        other = pilot.bump;
    }
    panic!("the two skiers passed through each other");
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
    let mut g = alderhorn(11);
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
    assert_eq!(g.settings.run.drop_index, 11);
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
    let mut g = alderhorn(5);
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
fn ptarmigan_skiers_arrive_on_the_cabins_from_north_star() {
    let g = alderhorn(18);
    let world = g.ride.hill.world().unwrap();
    let piste = Piste::for_run(&g.ride.hill, 18).unwrap();
    let laps = piste.laps.unwrap();
    let gate = DVec2::from(world.mountain().drops[18].at);
    // The other lift to this summit comes from the opposite valley.
    let rope = &world.ropes()[13];
    let walk = rope.posts.last().unwrap().xz().distance(gate) / 2.;
    let mut riders = 0;
    for (i, ride) in rope.ascents().take(2).enumerate() {
        let mid = (ride.start + ride.end) / 2.;
        let cabin = rope.carriers(mid).nth(2 * i).unwrap();
        let centre = rope.point(rope.length() / 2.);
        assert!((cabin.position.distance(centre) - firn_world::scenery::Rope::GAUGE).abs() < 1e-6);
        let mut last = ride.end + walk;
        for look in laps::PARTIES[i] {
            let time = ride.end + walk + 10.;
            let d = laps.passing(look, 12., time, 75.).unwrap();
            assert!(d.start > last && d.start < time);
            assert!((d.along - (time - d.start) * 12.).abs() < 1e-6);
            last = d.start;
            riders += 1;
        }
    }
    assert_eq!(riders, 8);
}

#[test]
fn moving_the_observer_does_not_move_the_skiers_on_bell_run() {
    let mut game = alderhorn(0);
    let piste = Piste::for_run(&game.ride.hill, 0).unwrap();
    let mut a = Passer::group(LocalSkiers::Mixed, true, false, None);
    let mut b = Passer::group(LocalSkiers::Mixed, true, false, None);
    let mut seen = 0;
    for tick in 0..=30 {
        game.step_frame(
            1. / 30.,
            Default::default(),
            DVec2::ZERO,
            Default::default(),
        );
        for (left, right) in a.iter_mut().zip(&mut b) {
            for (skier, at) in [(&mut *left, 0), (&mut *right, 32)] {
                skier.step(
                    &game,
                    &piste,
                    true,
                    at,
                    tick * 33,
                    game.ride.snapshot().time,
                    true,
                    &[],
                    Fitting::default(),
                );
            }
            let ((fa, a), (fb, b)) = (left.snapshot(), right.snapshot());
            if fa > 0.5 && fb > 0.5 {
                assert_eq!(a.com, b.com);
                assert_eq!(a.velocity, b.velocity);
                seen += 1;
            }
        }
    }
    assert!(seen > 10, "no shared view of the passing skiers");
}

#[test]
fn restarting_on_ptarmigan_does_not_rewind_other_skiers() {
    let mut game = alderhorn(18);
    let mut locals = Locals::default();
    frame(&mut locals, &mut game);
    let mut restarts = 0;
    let mut followed = 0;
    for i in 0..240 {
        let before = locals.group.as_ref().unwrap();
        let clock = before.clock;
        let riders: Vec<_> = before
            .skiers
            .iter()
            .map(|s| s.skier.as_ref().map(|b| b.sim.snapshot().tick))
            .collect();
        let input = InputFrame {
            buttons: if i % 60 == 0 {
                Default::default()
            } else {
                firn_sim::input::Buttons::RESTART
            },
            ..Default::default()
        };
        game.step_frame(1. / 60., input, DVec2::ZERO, Default::default());
        frame(&mut locals, &mut game);
        if game.last_snapshot.events.contains(&SimEvent::Restart) {
            restarts += 1;
            let group = locals.group.as_ref().unwrap();
            assert!(
                group.clock > clock,
                "other skiers went back to the gate at {clock}"
            );
            for (was, slot) in riders.iter().zip(&group.skiers) {
                if let (Some(tick), Some(rider)) = (was, &slot.skier) {
                    assert!(rider.sim.snapshot().tick > *tick);
                    followed += 1;
                }
            }
        }
    }
    assert_eq!(restarts, 4);
    assert!(followed > 0);
    let clock = locals.group.as_ref().unwrap().clock;
    game.apply_command(crate::game::UiCommand::RestartRun);
    frame(&mut locals, &mut game);
    assert_eq!(locals.group.as_ref().unwrap().clock, clock);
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
fn local_skiers_return_the_hill_after_every_frame() {
    let mut g = alderhorn(0);
    g.settings.local_skiers = LocalSkiers::Mixed;
    let mut locals = Locals::default();
    for _ in 0..2 {
        g.step_frame(0.05, Default::default(), DVec2::ZERO, Default::default());
        frame(&mut locals, &mut g);
        assert!(locals.group.is_some());
        let Hill::Mountain(world) = &mut g.ride.hill else {
            unreachable!()
        };
        // Only a sole owner may change the weather or the mountain.
        assert!(Arc::get_mut(world).is_some());
    }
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
    let mut overlapped = false;
    for i in 0..150 {
        let dt = [0.05, 1. / 120., 1. / 80., 0.0002, 0.05][i % 5];
        a.step_frame(dt, InputFrame::default(), DVec2::ZERO, Default::default());
        b.step_with_skiers(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
            Some(&mut parallel),
        );
        overlapped |= parallel
            .group
            .as_ref()
            .unwrap()
            .skiers
            .iter()
            .any(|s| s.before_glide.is_some());
        let x = frame(&mut serial, &mut a);
        let y = frame(&mut parallel, &mut b);
        let Hill::Fixture(hill) = &mut b.ride.hill else {
            unreachable!()
        };
        assert!(Arc::get_mut(hill).is_some(), "weather update would be lost");
        assert_eq!(x.len(), y.len());
        let left = serial.group.as_ref().unwrap();
        let right = parallel.group.as_ref().unwrap();
        assert_eq!(left.clock, right.clock);
        for (a, b) in left.skiers.iter().zip(&right.skiers) {
            assert_eq!(
                a.skier.as_ref().map(|s| s.sim.snapshot()),
                b.skier.as_ref().map(|s| s.sim.snapshot())
            );
        }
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
    if !parallel.group.as_ref().unwrap().workers.is_empty() {
        assert!(overlapped);
        #[cfg(not(target_arch = "wasm32"))]
        {
            assert!(parallel.take_wait() > 0.);
            assert_eq!(parallel.take_wait(), 0.);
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
    assert_eq!((settings.view.fov, settings.haptics.rumble), (71., 0.42));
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
    for _ in 0..120 {
        g.step_frame(
            1. / 120.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        let shown = frame(&mut locals, &mut g);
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
            .start(hill, 180, style, false, &player, true, &occupied, None)
            .unwrap();
        let at = DVec2::new(spawn.x, spawn.z);
        assert!(at.y - player.com.z >= 95.);
        assert!(occupied.iter().flatten().all(|q| at.distance(*q) >= 10.));
        occupied[i] = Some(at);
    }
    // Block the preferred start, including when the old skier is fading.
    let cruiser = styles(LocalSkiers::Cruiser)[0];
    let (_, next, _) = piste
        .start(
            hill,
            180,
            cruiser,
            false,
            &player,
            true,
            &occupied[1..2],
            None,
        )
        .unwrap();
    assert!(DVec2::new(next.x, next.z).distance(occupied[1].unwrap()) >= 10.);
    let solo = |mode| piste.start(hill, 180, styles(mode)[0], false, &player, false, &[], None);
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

#[test]
fn public_traffic_yields_to_real_visitors_and_never_owns_the_session() {
    let mut game = alderhorn(0);
    game.settings.local_skiers = LocalSkiers::Busy;
    let mut locals = Locals::default();
    let draw = |locals: &mut Locals, g: &mut GameSession, seat, n| {
        let real: Vec<_> = (0..n)
            .map(|i| {
                let mut skier = Partner::default().hidden();
                skier.pose.origin.x = i as f64;
                skier.fade = 0.9;
                skier
            })
            .collect();
        let mut shown = real.clone();
        locals.shared(g, seat, g.ride.snapshot().time, &mut shown, |i| {
            assert!(i > n && i < CAPACITY, "fit {i} reserved {n}");
            Fitting::default()
        });
        assert!(shown.len() < CAPACITY);
        assert!(
            shown[..n]
                .iter()
                .zip(real)
                .all(|(s, real)| s.fade == real.fade && s.pose == real.pose)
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
    let mut g = alderhorn(0);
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
            for i in 0..720 {
                let input = if parked {
                    InputFrame::from_axes(0., 0., 0., 1., Default::default())
                } else {
                    at = piste.nearest(g.ride.snapshot().com.xz(), Some(at));
                    let goal = piste.line(at as f64 + 45., 0., 0.);
                    pilot.plan = Plan::Reach {
                        x: goal.x,
                        z: goal.y,
                        speed: 17.,
                    };
                    pilot.drive(g.ride.sim().unwrap(), &*g.ride.hill)
                };
                g.step_frame(1. / 30., input, DVec2::ZERO, Default::default());
                let shown = if shared {
                    let mut shown = Vec::new();
                    let time = g.ride.snapshot().time;
                    locals.shared(&mut g, Some(1), time, &mut shown, |_| Fitting::default());
                    shown
                } else {
                    frame(&mut locals, &mut g)
                };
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
            println!(
                "shared {shared} parked {parked}, projected skier-frames per 180: {before:?} -> {after:?}"
            );
            assert!(after.iter().sum::<usize>() > before.iter().sum::<usize>() + 720);
            assert!(after.iter().all(|&n| n > 0));
        }
    }
}

#[test]
fn a_new_pilot_gives_a_passing_skier_time_to_fade() {
    let mut g = alderhorn(0);
    let mut locals = Locals::default();
    let brake = InputFrame::from_axes(0., 0., 0., 1., Default::default());
    for _ in 0..180 {
        g.step_frame(1. / 30., brake, DVec2::ZERO, Default::default());
        let shown = frame(&mut locals, &mut g);
        let group = locals.group.as_mut().unwrap();
        let Some(i) = shown
            .iter()
            .enumerate()
            .skip(group.skiers.len())
            .find_map(|(i, s)| {
                (s.fade >= 0.99 && s.pose.origin.distance(g.last_snapshot.com) > 25.).then_some(i)
            })
        else {
            continue;
        };
        // Arrange a lift arrival beside a skier already in view.
        let (_, s) = group.traffic[i - group.skiers.len()].snapshot();
        let at = group.piste.nearest(s.com.xz(), None);
        let spawn = Spawn {
            x: s.com.x,
            z: s.com.z,
            heading: s.velocity.normalize(),
            speed: s.velocity.length(),
        };
        let slot = &mut group.skiers[0];
        slot.skier = Some(Box::new(Skier::new(
            &g.ride.hill,
            g.ride.sim().unwrap(),
            slot.style,
            at,
            spawn,
            group.clock,
        )));
        g.step_frame(1. / 30., brake, DVec2::ZERO, Default::default());
        let next = frame(&mut locals, &mut g);
        assert!((0.04..0.07).contains(&next[0].fade));
        assert!(
            (0.90..0.97).contains(&next[i].fade),
            "passer at {}",
            next[i].fade
        );
        return;
    }
    panic!("no skier passed the Bell Run terrace");
}

#[test]
fn a_solo_start_leaves_room_before_the_first_passing_skier() {
    let mut g = alderhorn(18);
    let mut locals = Locals::default();
    let mut near = f64::INFINITY;
    for frame_no in 0..=50 {
        if frame_no > 0 {
            g.step_frame(
                1. / 60.,
                InputFrame::default(),
                DVec2::ZERO,
                Default::default(),
            );
        }
        let shown = frame(&mut locals, &mut g);
        for drawn in shown {
            if drawn.fade > 0.2 {
                let d = drawn.pose.origin.distance(g.last_snapshot.com);
                near = near.min(d);
            }
        }
    }
    // The run still has company farther down the slope.
    assert!(near.is_finite());
    assert!(
        near > 38.,
        "nearest arrival in the first 0.83 s at {near:.1} m"
    );
}

#[test]
fn each_lift_sends_other_people_down_first_and_they_rode_up_in_it() {
    let mut first = Vec::new();
    for drop in [0, 4, 5, 6, 18, 19, 25, 26] {
        let mut g = alderhorn(drop);
        let mut locals = Locals::default();
        frame(&mut locals, &mut g);
        let group = locals.group.as_ref().unwrap();
        let laps = group.piste.laps.as_ref().unwrap();
        let mut all = Vec::new();
        for (cabin, party) in laps::PARTIES.iter().enumerate() {
            let riders = laps::PARTIES[aboard(laps.lift, cabin)];
            for &look in party {
                let jacket = laps.jacket(look);
                assert!(riders.contains(&jacket), "{jacket} was not in that cabin");
                all.push(jacket);
            }
        }
        // The Cruiser is often the first to come by.
        first.push(laps.jacket(1));
        all.sort_unstable();
        assert!(
            all.windows(2).all(|w| w[0] != w[1]),
            "two in the same clothes"
        );
    }
    first.sort_unstable();
    first.dedup();
    assert!(first.len() >= 4, "only {first:?} come by first");
}

#[test]
fn parks_have_passing_skiers_clear_of_the_features() {
    let mut g = alderhorn(7);
    for drop in [7, 8, 12, 13] {
        g.settings.run.drop_index = drop;
        g.drop_in_sync().unwrap();
        let mut locals = Locals::default();
        for (mode, count) in [
            (LocalSkiers::Off, 0),
            (LocalSkiers::Learner, 1),
            (LocalSkiers::Quiet, 2),
            (LocalSkiers::Mixed, 5),
            (LocalSkiers::Busy, 8),
        ] {
            g.settings.local_skiers = mode;
            assert_eq!(frame(&mut locals, &mut g).len(), count, "{drop} {mode:?}");
        }
        let mut peak = 0;
        for _ in 0..360 {
            g.step_frame(
                1. / 30.,
                InputFrame::default(),
                DVec2::ZERO,
                Default::default(),
            );
            frame(&mut locals, &mut g);
            let group = locals.group.as_ref().unwrap();
            assert!(
                group.piste.park && group.skiers.is_empty(),
                "park {drop} at {:?} became {:?}",
                g.ride.snapshot().com,
                locals.key
            );
            let mut visible = 0;
            for (fade, skier) in locals.nearby() {
                if fade > 0. {
                    assert!(group.piste.available(&g.ride.hill, skier.com.xz()));
                    visible += 1;
                }
            }
            peak = peak.max(visible);
        }
        eprintln!("park {drop} peak {peak}");
        assert!(peak >= 2, "park {drop} peak {peak}");
        g.settings.local_skiers = LocalSkiers::Off;
        assert!(frame(&mut locals, &mut g).is_empty());
        assert!(locals.group.is_none());
    }
}

#[test]
fn shared_park_uses_one_clock_and_roster_across_solo_preferences() {
    // Keep the observer on the same turns as well as replaying the
    // same three seconds of the mountain clock.
    let sample = |mode| {
        let mut g = alderhorn(7);
        g.lobby.shared = true;
        g.lobby.seat = Some(1);
        g.settings.local_skiers = mode;
        let mut locals = Locals::default();
        for i in 0..90 {
            g.step_frame(
                1. / 30.,
                Default::default(),
                DVec2::ZERO,
                Default::default(),
            );
            locals.shared(
                &mut g,
                Some(1),
                1_800_000_059. + i as f64 / 30.,
                &mut Vec::new(),
                |_| Fitting::default(),
            );
        }
        if let Some(group) = &locals.group {
            assert_eq!(group.traffic.len(), 8);
            for skier in &group.traffic {
                if !skier.visible {
                    assert_eq!(skier.shown(g.last_view.eye, g.last_snapshot.com).fade, 0.);
                }
            }
        }
        locals
            .nearby()
            .map(|(fade, s)| (fade, s.com, s.velocity))
            .collect::<Vec<_>>()
    };
    let all = sample(LocalSkiers::Busy);
    assert_eq!(all.len(), 8);
    assert!(all[..5].iter().any(|(fade, _, _)| *fade > 0.));
    assert_eq!(sample(LocalSkiers::Mixed), all[..5]);
    assert_eq!(sample(LocalSkiers::Quiet), all[..2]);
    assert!(sample(LocalSkiers::Off).is_empty());
    for (i, mode) in [
        LocalSkiers::Learner,
        LocalSkiers::Cruiser,
        LocalSkiers::Racer,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(sample(mode), [all[5 + i]]);
    }
}

#[test]
fn big_air_keeps_the_same_skiers_in_sight_past_the_takeoff() {
    let mut game = alderhorn(13);
    game.settings.local_skiers = LocalSkiers::Mixed;
    let mut locals = Locals::default();
    let mut visible = Vec::new();
    for tick in 0..=300 {
        game.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        let shown = frame(&mut locals, &mut game);
        if tick == 60 {
            visible = shown.iter().map(|body| body.fade > 0.99).collect();
            assert!(visible.iter().any(|&v| v));
        }
        if tick > 60 {
            for (i, &seen) in visible.iter().enumerate() {
                if seen {
                    assert!(shown[i].fade > 0.99, "skier {i} at frame {tick}");
                }
            }
        }
    }
}

#[test]
fn a_timetabled_skier_only_reacts_to_a_local_hit_when_shown() {
    use firn_sim::snapshot::SkierMode::Crashed;
    let mut g = alderhorn(0);
    g.lobby.shared = true;
    for mode in [LocalSkiers::Quiet, LocalSkiers::Busy] {
        g.settings.local_skiers = mode;
        g.ride.restart(None);
        let mut locals = Locals::default();
        let time = 0.94;
        locals.draw(&mut g, |_| Fitting::default(), 0, time);
        let group = locals.group.as_mut().unwrap();
        // Aim a fifth of a second behind the third skier on Bell Run.
        // Quiet draws only the first two, keeping the same timetable.
        let skier = &mut group.traffic[2];
        for clock in [0, 1000] {
            skier.step(
                &g,
                &group.piste,
                true,
                0,
                clock,
                time,
                true,
                &[],
                Fitting::default(),
            );
        }
        let (fade, s) = skier.snapshot();
        assert_eq!(fade, 1.);
        let heading = s.velocity.normalize();
        let start = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5 - heading * 5.4;
        g.ride.restart(Some(Spawn {
            x: start.x,
            z: start.z,
            heading,
            speed: 27.,
        }));
        group.last = g.ride.snapshot().tick;
        group.clock = 1000;
        let mut bumps = 0;
        for k in 1..=26 {
            g.ride.advance(0.016, InputFrame::default());
            locals.draw(
                &mut g,
                |_| Fitting::default(),
                0,
                time - 0.2 + k as f64 * 0.016,
            );
            bumps += g
                .ride
                .pressed()
                .iter()
                .filter(|(_, c)| matches!(c, crate::ride::Change::Bump(_)))
                .count();
        }
        let (fade, other) = locals.group.as_ref().unwrap().traffic[2].snapshot();
        let hit = mode == LocalSkiers::Busy;
        assert_eq!(bumps, usize::from(hit));
        assert_eq!(g.ride.snapshot().mode == Crashed, hit);
        assert_eq!(other.mode == Crashed, hit);
        assert_eq!(fade, 1.);
        if hit {
            // Once out of sight the same departure must stay off the hill.
            let group = locals.group.as_mut().unwrap();
            let skier = &mut group.traffic[2];
            skier.yield_slot();
            for tick in [1500, 2400] {
                skier.step(
                    &g,
                    &group.piste,
                    true,
                    0,
                    tick,
                    time,
                    true,
                    &[],
                    Fitting::default(),
                );
            }
            assert_eq!(skier.snapshot().0, 0.);
        }
    }
}

#[test]
fn the_perch_has_company_well_ahead_on_the_open_straight() {
    let mut settings = UserSettings::default();
    settings.choose_place("horseshoe");
    settings.run.drop_index = 2;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    let hill = &game.ride.hill;
    let piste = Piste::for_run(hill, 2).unwrap();
    let mut player = game.ride.snapshot().clone();
    player.tick = 65_700;
    let from = piste.nearest(DVec2::new(1841., 2263.), None);
    let mut min = f64::INFINITY;
    let mut count = 0;
    for k in (from - 200..=from + 200).step_by(10) {
        let p = piste.line(k as f64, 0., 0.);
        let f = (piste.line(k as f64 + 1., 0., 0.) - p).normalize();
        player.com = glam::DVec3::new(p.x, hill.height(p.x, p.y) + 1., p.y);
        player.velocity = glam::DVec3::new(f.x, 0., f.y) * 29.;
        for &style in styles(LocalSkiers::Mixed) {
            if let Some((_, spawn, _)) =
                piste.start(hill, k, style, false, &player, true, &[], None)
            {
                let dist = p.distance(DVec2::new(spawn.x, spawn.z));
                count += 1;
                min = min.min(dist);
            }
        }
    }

    assert!(
        count > 0 && min >= 280.,
        "{count} arrivals, nearest at {min} m"
    );
}

#[test]
fn a_passing_skier_goes_around_a_stopped_player() {
    let mut g = alderhorn(0);
    let piste = Piste::for_run(&g.ride.hill, 0).unwrap();
    let mut traffic = Passer::group(LocalSkiers::Busy, false, false, None);
    let skier = &mut traffic[2];
    // Put the player right on the skier's line and run the same pass again.
    let draw = |skier: &mut Passer, g: &GameSession, tick: u64, time: f64| {
        skier.step(
            g,
            &piste,
            true,
            0,
            tick,
            time,
            true,
            &[],
            Fitting::default(),
        );
    };
    draw(skier, &g, 0, 0.94);
    draw(skier, &g, 1000, 0.94);
    let (fade, s) = skier.snapshot();
    assert_eq!(fade, 1.);
    let base = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
    g.ride.restart(Some(Spawn {
        x: base.x,
        z: base.z,
        heading: s.velocity,
        speed: 0.,
    }));
    skier.yield_slot();
    let mut nearest = f64::INFINITY;
    for frame in 0..=200 {
        draw(skier, &g, frame * 20, 0.94 + frame as f64 * 0.02 - 2.);
        let (fade, s) = skier.snapshot();
        if (90..=110).contains(&frame) {
            assert_eq!(fade, 1.);
        }
        if fade > 0. {
            nearest = nearest.min(s.com.xz().distance(g.ride.snapshot().com.xz()));
        }
    }
    assert!(nearest > 1.5, "passing at {nearest} m");
}

#[test]
fn horseshoe_groomers_get_traffic_but_race_and_jump_lines_stay_clear() {
    let mut settings = UserSettings::default();
    settings.choose_place("horseshoe");
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    let mountain = firn_world::mountain("horseshoe").unwrap();
    let mut covered = Vec::new();
    for (i, start) in mountain.drops.iter().enumerate() {
        if mountain.courses.iter().any(|c| c.plan.drop == i) {
            assert!(Group::new(&game.ride, i, LocalSkiers::Quiet, true, false).is_none());
            continue;
        }
        if !start.is_groomed() && !start.freestyle {
            continue;
        }
        let mut group = Group::new(&game.ride, i, LocalSkiers::Quiet, true, false).unwrap();
        if start.freestyle {
            assert!(group.traffic.is_empty() && group.skiers.is_empty());
            continue;
        }
        assert_eq!(group.traffic.len(), 2);
        let piste = &group.piste;
        assert!(piste.traffic_laps().is_some(), "{}", start.name);
        // Follow the groomed centre until another skier really comes into view.
        let mut seen = false;
        for frame in 0..600 {
            let at = frame * 2;
            let t = at as f64 / 18.;
            let p = piste.line(at as f64, 0., 0.);
            let dir = piste.line(at as f64 + 1., 0., 0.) - p;
            game.ride.restart(Some(Spawn {
                x: p.x,
                z: p.y,
                heading: glam::DVec3::new(dir.x, 0., dir.y),
                speed: 18.,
            }));
            let mut budget = 24;
            for skier in &mut group.traffic {
                *skier.settle_budget() = budget;
                skier.step(
                    &game,
                    piste,
                    false,
                    at,
                    (t * 1000.) as u64,
                    t,
                    true,
                    &[],
                    Fitting::default(),
                );
                budget = *skier.settle_budget();
                let (alpha, s) = skier.snapshot();
                if alpha > 0.5 && s.com.distance(game.ride.snapshot().com) < 140. {
                    assert!(piste.available(&game.ride.hill, s.com.xz()));
                    seen = true;
                }
            }
            if seen {
                break;
            }
        }
        assert!(seen, "{}", start.name);
        covered.push(i);
    }
    assert!(covered.contains(&2) && covered.contains(&6) && covered.contains(&7));
}
