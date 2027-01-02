//! Supplemental screen checks for `--scenario shell --menus`. Use the live
//! shell and the same painter as the skiing scenario, without a window or a save.
use crate::{
    controls::{
        InputDevice::{self, Gamepad, KeyboardMouse},
        MenuActions,
    },
    game::{
        Confirm, GameSession, Guide, OverviewTab, Screen, UiCommand,
        expedition::{Outcome, Phase},
        wardrobe::{Dress as Outfit, Row, Tab},
    },
    ui::prompts::PadStyle,
};
use firn_sim::{
    input::InputFrame,
    skier::{Landed, Trick},
};
use glam::{DVec2, DVec3};
use std::time::{Duration, Instant};

fn step(game: &mut GameSession, actions: MenuActions) {
    game.step_frame(1. / 60., Default::default(), DVec2::ZERO, actions);
}

fn settle(game: &mut GameSession) {
    for _ in 0..72 {
        step(game, MenuActions::default());
    }
}

pub(crate) fn wait_for_place(game: &mut GameSession) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(180);
    while matches!(game.screen, Screen::Loading { .. }) {
        if Instant::now() > deadline {
            return Err("timed out waiting for the mountain".into());
        }
        step(game, MenuActions::default());
        std::thread::sleep(Duration::from_millis(10));
    }
    game.load_error().map_or(Ok(()), |err| Err(err.into()))
}

/// Hold just before a recorded moment so its position on the replay timeline
/// can be checked against the skiing. Never synthesize an event for the UI.
pub(crate) fn replay_lead_in(
    game: &mut GameSession,
    matches: impl Fn(firn_sim::snapshot::SimEvent) -> bool,
) -> Result<(), String> {
    game.apply_command(UiCommand::EnterReplay);
    let at = game
        .replay
        .player
        .as_ref()
        .and_then(|p| p.clip().events.iter().rev().find(|e| matches(e.event)))
        .ok_or("expected a recorded event in the replay")?
        .record_time;
    game.apply_command(UiCommand::ReplayTogglePause);
    game.apply_command(UiCommand::ReplayScrub(at - 0.45));
    step(game, MenuActions::default());
    Ok(())
}

/// A live run, its map and a waypoint back on skis. Uses the same input,
/// projection, terrain and controller legend as the interactive game.
pub(crate) fn map(
    game: &mut GameSession,
    mut capture: impl FnMut(&str, &mut GameSession, InputDevice) -> Result<(), String>,
) -> Result<(), String> {
    game.set_controller(Some("DualSense Wireless Controller"), PadStyle::PlayStation);
    game.drop_in_sync()?;
    for i in 0..540 {
        let steering = 0.16 * (i as f64 * 0.024).sin();
        game.step_frame(
            1. / 60.,
            InputFrame::from_axes(steering, 0., 0.9, 0., Default::default()),
            DVec2::ZERO,
            Default::default(),
        );
    }
    let toggle = MenuActions {
        mountain_map: true,
        ..Default::default()
    };
    let snap = game.ride.snapshot().clone();
    step(game, toggle);
    assert_eq!(game.screen, Screen::MountainMap);
    settle(game);
    capture("map", game, Gamepad)?;
    for _ in 0..25 {
        game.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::X,
            Default::default(),
        );
    }
    assert!(game.map.turn > 0.5);
    capture("orbit", game, Gamepad)?;
    game.apply_command(UiCommand::MapCentre);
    assert_eq!(game.map.turn, 0.);
    for _ in 0..7 {
        game.step_frame(
            1. / 60.,
            InputFrame::from_axes(0., -0.9, 0., 0., Default::default()),
            DVec2::ZERO,
            Default::default(),
        );
    }
    game.apply_command(UiCommand::MapMark);
    capture("detail", game, KeyboardMouse)?;
    step(game, toggle);
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.ride.snapshot().tick, snap.tick);
    assert_eq!(game.ride.snapshot().pelvis, snap.pelvis);
    capture("bearing", game, Gamepad)?;
    if game.ride.place() == firn_world::HOME {
        village(game, &mut capture)?;
    }
    Ok(())
}

/// Ski full laps from lift to lift using the same actions as a human.
/// No direct position changes, fall recovery or menu restarts.
fn village(
    g: &mut GameSession,
    capture: &mut impl FnMut(&str, &mut GameSession, InputDevice) -> Result<(), String>,
) -> Result<(), String> {
    use firn_sim::pilot::{Pilot, Plan};
    let toggle = MenuActions {
        mountain_map: true,
        ..Default::default()
    };
    g.drop_in_sync()?;
    let original = g.ride.ground();
    let laps = [0, 1, 11];
    for (lap, &run) in laps.iter().enumerate() {
        let mut pilot = Pilot::new(Plan::Glide, 2);
        assert_eq!(g.settings.run.drop_index, run);
        let path: Vec<_> = g.ride.hill.world().unwrap().mountain().route(run).collect();
        let mut at = 0;
        for frame in 1..=60 * 240 {
            let p = g.last_snapshot.com;
            let far = |k: usize| (path[k].0 - p.x).hypot(path[k].1 - p.z);
            at = (at..(at + 60).min(path.len()))
                .min_by(|a, b| far(*a).total_cmp(&far(*b)))
                .unwrap();
            let (x, z) = path[(at + 45).min(path.len() - 1)];
            pilot.plan = Plan::Reach { x, z, speed: 18. };
            let input = pilot.drive(g.ride.sim().unwrap(), &*g.ride.hill);
            g.step_frame(1. / 60., input, DVec2::ZERO, Default::default());
            if g.ride.sim().unwrap().fall().is_some() {
                return Err(format!("fall on lap {run} after {at} m, at {p:.1?}"));
            }
            if g.nearby_lift().is_some() && at + 12 >= path.len() {
                println!(
                    "lap {} reached a gondola at {p:.1?} in {:.2} s, {} route metres, {} trail samples",
                    lap + 1,
                    frame as f64 / 60.,
                    at,
                    g.trail.points().len()
                );
                break;
            }
            let _ = g.take_pending_spray();
        }
        if g.nearby_lift().is_none() || at + 12 < path.len() {
            return Err(format!(
                "no lift on lap {run} after {at} m at {:.1?}",
                g.last_snapshot.com
            ));
        }
        if lap + 1 == laps.len() {
            break;
        }
        let next = laps[lap + 1];
        capture(if lap == 0 { "apron" } else { "bell-apron" }, g, Gamepad)?;
        // Two rides from the village to the summit. On the upper lap
        // we can board directly at Bell House.
        let transfer = lap == 0;
        step(g, toggle);
        for _ in 0..g.mapped_place().lines.len() {
            if g.map.selected == next {
                break;
            }
            step(
                g,
                MenuActions {
                    map_run: 1,
                    ..Default::default()
                },
            );
        }
        if transfer {
            capture("plan", g, Gamepad)?;
            // Stage a second skier, a pin and a waypoint together on this
            // actual descent. Restore all three before the pilot boards.
            let points = g.trail.points();
            let friend = points[points.len() / 2].pos;
            let mark = points[points.len() * 3 / 4].pos;
            let pin = g.ride.pin();
            let spawn = g.ride.spawn();
            let target = g.map.on_sheet(mark.x, mark.z);
            let waypoint = g.map.waypoint.replace(target);
            let company = g.company.replace(crate::net::Company {
                line: "With a friend".into(),
                at: Some(friend),
            });
            g.ride.sim_mut().unwrap().set_pin(Some(spawn));
            let captured = capture("connection", g, KeyboardMouse);
            g.ride.sim_mut().unwrap().set_pin(pin);
            g.company = company;
            g.map.waypoint = waypoint;
            captured?;
        }
        for drop in transfer.then_some(0).into_iter().chain([next]) {
            assert_eq!(g.map.selected, next);
            step(
                g,
                MenuActions {
                    lift: true,
                    ..Default::default()
                },
            );
            for _ in 0..54 {
                step(g, Default::default());
            }
            assert_eq!(g.map.ascent.unwrap().lift.drop, drop);
            capture(
                match drop {
                    0 => "transfer",
                    1 => "ascent",
                    _ => "town-ascent",
                },
                g,
                Gamepad,
            )?;
            for _ in 0..64 {
                step(g, Default::default());
            }
            let expected = if drop == next {
                Screen::Skiing
            } else {
                Screen::MountainMap
            };
            assert_eq!(g.screen, expected);
            assert_eq!(g.ride.ground(), original);
            assert_eq!(g.settings.run.drop_index, drop);
            capture(
                match drop {
                    0 => "bell",
                    1 => "return",
                    _ => "top-to-town",
                },
                g,
                Gamepad,
            )?;
        }
    }
    step(g, toggle);
    settle(g);
    let points = g.trail.points();
    assert!(points[0].segment != points.last().unwrap().segment);
    capture("laps", g, Gamepad)
}

pub(crate) fn run(
    game: &mut GameSession,
    mut capture: impl FnMut(&str, &mut GameSession, InputDevice) -> Result<(), String>,
) -> Result<(), String> {
    use UiCommand::*;
    settle(game);
    capture("01a-keyboard", game, KeyboardMouse)?;
    // Show the invitation flow without opening a port. The displayed
    // address is a documentation example, never a local interface.
    game.apply_command(OpenTogether);
    settle(game);
    capture("01b-together", game, Gamepad)?;
    game.apply_command(Together(crate::game::lobby::Action::Address));
    settle(game);
    capture("01b-address", game, KeyboardMouse)?;
    game.lobby.type_address("192.0.2.999");
    game.apply_command(Together(crate::game::lobby::Action::Join));
    assert!(game.lobby.error.is_some());
    capture("01c-invalid", game, KeyboardMouse)?;
    game.apply_command(Back);
    game.apply_command(Together(crate::game::lobby::Action::Address));
    game.lobby.type_address("192.0.2.14");
    settle(game);
    capture("01c-join", game, Gamepad)?;
    game.apply_command(Back);
    game.company = Some(crate::net::Company {
        line: "Waiting for a friend at 192.0.2.14".into(),
        at: Option::None,
    });
    game.lobby.focus = 0;
    capture("01d-host", game, KeyboardMouse)?;
    game.company = Option::None;
    game.apply_command(Back);
    let choose = MenuActions {
        down: true,
        ..Default::default()
    };
    let enter = MenuActions {
        confirm: true,
        ..Default::default()
    };
    // Run setup lives on the map. The optional online row changes how
    // many steps it takes to get there from the solo start.
    let title = game.title_items();
    assert_eq!(title[game.menus.title_focus].command, DropIn);
    let map = title
        .iter()
        .position(|row| row.command == EnterMountainMap)
        .unwrap();
    for _ in 0..map {
        step(game, choose);
    }
    assert_eq!(
        game.title_items()[game.menus.title_focus].command,
        EnterMountainMap
    );
    step(game, enter);
    wait_for_place(game)?;
    settle(game);
    assert_eq!(game.screen, Screen::MountainMap);
    step(
        game,
        MenuActions {
            action_x: true,
            ..Default::default()
        },
    );
    wait_for_place(game)?;
    settle(game);
    assert_eq!(game.screen, Screen::Overview);
    capture("02a-direct", game, KeyboardMouse)?;
    game.apply_command(Back);
    assert_eq!(game.screen, Screen::MountainMap);
    game.apply_command(Back);
    assert_eq!(game.screen, Screen::Title);
    game.apply_command(OpenControls);
    game.transition_t = 1.;
    for (name, page) in [
        ("13a-basics", Guide::Basics),
        ("13a-tricks", Guide::Tricks),
        ("13a-camera", Guide::Camera),
    ] {
        game.apply_command(SelectGuide(page));
        capture(name, game, KeyboardMouse)?;
    }
    game.apply_command(Back);
    game.transition_t = 1.;
    game.apply_command(Ask(Confirm::Quit));
    capture("14a-cancel", game, KeyboardMouse)?;
    game.apply_command(ChooseConfirm(0));
    game.apply_command(EnterMountainMap);
    for (drop, name) in [
        (7, "freight-yard"),
        (8, "spillway"),
        (12, "juniper-park"),
        (13, "big-air"),
    ] {
        game.apply_command(MapRun(drop));
        assert_eq!(game.map.selected, drop);
        settle(game);
        capture(&format!("02d-{name}"), game, Gamepad)?;
    }
    game.apply_command(GoOverview);
    game.apply_command(SelectOverviewTab(OverviewTab::GearAndLight));
    settle(game);
    capture("02g-starter-kit", game, KeyboardMouse)?;
    game.apply_command(SelectOverviewTab(OverviewTab::Conditions));
    game.apply_command(SelectDrop(7));
    settle(game);
    capture("02e-approach", game, KeyboardMouse)?;
    game.apply_command(ScoutDrop);
    settle(game);
    capture("03d-scout", game, Gamepad)?;
    step(
        game,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    assert_eq!(game.screen, Screen::Overview);
    game.apply_command(SelectOverviewTab(OverviewTab::Conditions));
    game.apply_command(SelectWeather(game.custom_weather_index()));
    settle(game);
    step(
        game,
        MenuActions {
            down: true,
            ..Default::default()
        },
    );
    capture("03e-weather-editor", game, KeyboardMouse)?;
    game.apply_command(SelectWeather(0));
    game.apply_command(SelectOverviewTab(OverviewTab::Conditions));
    game.apply_command(OpenSettings);
    settle(game);
    game.apply_command(Ask(Confirm::ResetOptions(game.menus.options_tab)));
    capture("14b-reset", game, Gamepad)?;
    game.apply_command(ChooseConfirm(0));
    game.apply_command(Back);
    game.apply_command(DropIn);
    wait_for_place(game)?;
    assert_eq!(game.screen, Screen::Skiing);
    for _ in 0..12 {
        step(game, MenuActions::default());
    }
    // UI fixtures only. No multiplayer connections or trick scores.
    game.company = Some(crate::net::Company {
        line: "Together".into(),
        at: Some(game.last_snapshot.com + DVec3::new(70., -20., 30.)),
    });
    game.segment.trick_note = Some((
        Trick {
            spins: 2,
            ..Default::default()
        },
        Landed::Clean,
        1.,
    ));
    // Settle the staged landing, without moving the skier or the camera.
    game.step_hints(0.25);
    capture("05b-trick-and-friend", game, KeyboardMouse)?;
    game.company = Option::None;
    game.segment.trick_note = Option::None;
    for _ in 0..315 {
        step(game, MenuActions::default());
    }
    capture("05d-downhill", game, Gamepad)?;
    let hud = game.settings.ui.hud;
    game.settings.ui.hud = crate::settings::HudMode::Off;
    game.settings.ui.button_hints = false;
    capture("05e-clear", game, Gamepad)?;
    game.settings.ui.hud = hud;
    game.settings.ui.button_hints = true;
    game.apply_command(EnterReplay);
    game.apply_command(ReplayTogglePause);
    step(game, MenuActions::default());
    capture("10a-paused", game, KeyboardMouse)?;
    game.apply_command(ReplayToggleOrbit);
    step(game, MenuActions::default());
    capture("10b-orbit", game, Gamepad)?;
    let at = game.replay.player.as_ref().unwrap().replay_time();
    game.apply_command(Photo(crate::game::photo::Command::Open));
    assert!(game.photo.is_some());
    capture("10f-photo", game, KeyboardMouse)?;
    game.apply_command(Photo(crate::game::photo::Command::FocusTools));
    capture("10g-focus", game, Gamepad)?;
    game.apply_command(Back);
    let player = game.replay.player.as_ref().unwrap();
    assert!(player.is_paused() && player.is_free_orbit());
    assert_eq!(player.replay_time(), at);
    game.apply_command(ReplayToggleOrbit);
    game.apply_command(ReplayTrim);
    game.apply_command(ReplayScrub(at + 1.));
    game.apply_command(ReplayTrim);
    assert_eq!(
        game.marked_clip(),
        Some((at, crate::clips::FPS as usize + 1))
    );
    capture("10h-trim", game, KeyboardMouse)?;
    game.apply_command(ReplayTrim);
    game.apply_command(ReplayScrub(at));
    game.apply_command(ReplayTogglePause);
    for _ in 0..180 {
        step(game, MenuActions::default());
    }
    capture("10c-playing", game, Gamepad)?;
    step(
        game,
        MenuActions {
            left: true,
            ..Default::default()
        },
    );
    capture("10d-scrub", game, Gamepad)?;
    game.apply_command(ExitReplay);
    game.controller_lost();
    game.transition_t = 1.;
    capture("12a-disconnect", game, KeyboardMouse)?;
    game.status_banner = Option::None;
    let at = game.last_snapshot.time;
    step(game, choose);
    step(game, choose);
    assert_eq!(
        game.pause_items()[game.menus.pause_focus].command,
        GoOverview
    );
    step(game, enter);
    step(game, choose);
    settle(game);
    capture("12b-preview", game, Gamepad)?;
    game.apply_command(Back);
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.last_snapshot.time, at);
    game.apply_command(EnterMountainMap);
    settle(game);
    for name in ["11a-load", "11b-slip", "11c-plain"] {
        game.apply_command(CycleOverlay);
        capture(name, game, KeyboardMouse)?;
    }
    game.apply_command(CycleOverlay);
    game.apply_command(Ask(Confirm::ClearTracks));
    capture("14c-clear-tracks", game, Gamepad)?;
    game.apply_command(ChooseConfirm(0));
    game.apply_command(Back);
    game.apply_command(OpenWardrobe);
    for tab in Tab::all() {
        if matches!(
            tab.label(),
            "Looks" | "Body" | "Skis" | "Jacket" | "Headwear"
        ) {
            continue;
        }
        game.apply_command(Dress(Outfit::Tab(tab)));
        settle(game);
        let label = tab.label().to_lowercase().replace(' ', "-");
        let name = format!("13b-skier-{label}");
        // The first pass supplies the usable part of the viewport to the camera.
        capture(&name, game, KeyboardMouse)?;
        step(game, MenuActions::default());
        capture(&name, game, KeyboardMouse)?;
    }
    let jacket = Tab::Part(crate::character::look::Part::Jacket);
    let main = jacket
        .rows()
        .iter()
        .position(|&r| r == Row::Dye(0))
        .unwrap();
    game.apply_command(Dress(Outfit::Tab(jacket)));
    game.apply_command(Dress(Outfit::Focus(main)));
    game.apply_command(ConfirmWardrobe);
    settle(game);
    capture("13d-palette", game, Gamepad)?;
    game.apply_command(Back);
    game.apply_command(Back);
    game.apply_command(QuitToTitle);

    // One continuous left turn on White Pines. The uphill warning
    // belongs only in the middle frame, even as the skier slows and pivots.
    game.apply_command(GoOverview);
    game.apply_command(SelectDrop(3));
    game.drop_in_sync()?;
    let left = InputFrame::from_axes(-1., 0., 0., 0., Default::default());
    for frame in 1..=710 {
        let input = if frame <= 180 {
            InputFrame::default()
        } else {
            left
        };
        game.step_frame(1. / 60., input, DVec2::ZERO, MenuActions::default());
        let name = match frame {
            476 => "05f-traverse",
            575 => "05g-uphill",
            710 => "05h-turned",
            _ => continue,
        };
        capture(name, game, Gamepad)?;
    }
    game.apply_command(QuitToTitle);

    // Exercise the map before a switch to a race start.
    game.apply_command(EnterMountainMap);
    wait_for_place(game)?;
    for (drop, name) in [
        (11, "02h-top-to-town"),
        (12, "02i-park"),
        (10, "02f-race-course"),
    ] {
        game.apply_command(MapRun(drop));
        assert_eq!(game.map.selected, drop);
        settle(game);
        capture(name, game, Gamepad)?;
    }
    assert_eq!(game.screen, Screen::MountainMap);
    game.apply_command(MapStart);
    wait_for_place(game)?;
    for _ in 0..30 {
        step(game, MenuActions::default());
    }
    assert!(game.race.on().is_some());
    capture("05c-race", game, Gamepad)?;

    game.apply_command(QuitToTitle);
    game.apply_command(NewExpedition);
    game.expedition.as_mut().unwrap().seed = 42;
    wait_for_place(game)?;
    game.set_controller(Some("Xbox Controller"), PadStyle::Xbox);
    settle(game);
    capture("15-expedition", game, Gamepad)?;
    game.apply_command(Ask(Confirm::Leave));
    capture("14d-end-expedition", game, Gamepad)?;
    game.apply_command(ChooseConfirm(0));
    game.apply_command(game.expedition_items()[0].command.clone());
    for _ in 0..15 {
        step(game, MenuActions::default());
    }
    capture("15a-gates", game, Gamepad)?;
    game.focus_lost();
    game.transition_t = 1.;
    capture("15b-expedition-pause", game, Gamepad)?;
    // Stage each stop explicitly. The expedition pilot tests the actual journey.
    game.screen = Screen::Expedition;
    for (name, phase, leg) in [
        ("15c-hut", Phase::Hut, 2),
        ("15d-retry", Phase::Recover, 2),
        ("15e-lost", Phase::Lost, 2),
        ("15f-final", Phase::Fork, 5),
        ("15g-won", Phase::Won, 6),
    ] {
        let e = game.expedition.as_mut().unwrap();
        e.phase = phase;
        e.cleared = leg;
        e.outcome = matches!(phase, Phase::Lost | Phase::Recover).then_some(Outcome::Missed);
        e.recoveries = match phase {
            Phase::Lost => 0,
            Phase::Recover => 1,
            _ => 2,
        };
        // Rounded sample totals from the seed 42 pilot, so the result rows
        // exercise real time, vertical and speed widths.
        (e.seconds, e.vertical) = match leg {
            6 => (601., 2444.),
            5 => (493., 2059.),
            _ => (167., 888.),
        };
        e.top_speed = 15.56;
        e.crashes = u8::from(matches!(phase, Phase::Lost | Phase::Recover));
        capture(name, game, Gamepad)?;
    }
    Ok(())
}
