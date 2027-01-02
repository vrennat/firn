use super::*;

fn at_village() -> GameSession {
    let mut game = GameSession::new_sync(Default::default(), true).unwrap();
    game.drop_in_sync().unwrap();
    game.settings.ui.reduced_motion = false;
    let world = game.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).last().unwrap();
    // Only the readout is staged. The offscreen shell also skis all three laps.
    game.last_snapshot.com = DVec3::new(x, game.ride.hill.height(x, z), z);
    assert!(game.nearby_lift().is_some());
    game
}

#[test]
fn map_can_start_the_selected_run_without_moving_either_pin() {
    let mut game = at_village();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    let here = game.ride.spawn();
    let next = crate::ride::drop_spawn(game.ride.hill.world().unwrap(), 1).unwrap();
    let pin = |start: firn_sim::sim::Spawn| firn_sim::sim::Spawn {
        z: start.z + 20.,
        speed: 0.,
        ..start
    };
    for (index, spawn) in [(1, next), (0, here)] {
        game.settings.run.drop_index = index;
        game.settings
            .set_run_pin(game.ride.place(), Some(pin(spawn)));
    }
    game.ride.sim_mut().unwrap().set_pin(Some(pin(here)));
    let pins = game.settings.run.pins.clone();
    let ground = game.ride.ground();
    let click = |g: &mut GameSession, name| click_label(&ctx, g, size, name);
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::EnterMountainMap);
    game.apply_command(UiCommand::MapMark);
    let mark = game.map.waypoint.unwrap();
    click(&mut game, "North Bowl");
    assert_eq!(game.ride.pin(), Some(pin(here)));
    assert_eq!(game.settings.run.drop_index, 0);
    // Move off the route start. Travel must use its marked drop, never the cursor.
    game.apply_command(UiCommand::MapCentre);
    click(&mut game, "Drop in");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.run.drop_index, 1);
    assert_eq!(game.ride.start().1, next);
    assert_eq!(game.ride.spawn(), next);
    assert_eq!(game.ride.pin(), Some(pin(next)));
    assert_eq!(game.map.waypoint, Some(mark));
    assert_eq!(game.ride.ground(), ground);
    assert!(
        game.last_snapshot
            .events
            .contains(&firn_sim::snapshot::SimEvent::Restart)
    );
    game.apply_command(UiCommand::EnterMountainMap);
    click(&mut game, "Bell Run");
    click(&mut game, "Go to start");
    assert_eq!(game.ride.spawn(), here);
    assert_eq!(game.ride.pin(), Some(pin(here)));
    assert_eq!(game.settings.run.pins, pins);
}

#[test]
fn map_travel_cannot_skip_an_expedition_or_interrupt_an_input_tape() {
    let mut g = at_village();
    let here = g.last_snapshot.com;
    g.company = Some(crate::net::Company {
        line: String::new(),
        at: Some(here),
    });
    g.lobby.riders = vec![(0, here)];
    let blocked = |g: &mut GameSession| {
        g.apply_command(UiCommand::EnterMountainMap);
        let start = g.ride.start();
        g.apply_command(UiCommand::MapRun(1));
        assert!(!g.can_start_map_run());
        assert_eq!(g.next_skier(), None);
        g.apply_command(UiCommand::MapSkier(0));
        g.apply_command(UiCommand::RideNearby(0));
        g.apply_command(UiCommand::MapStart);
        assert_eq!(g.screen, Screen::MountainMap);
        assert_eq!(g.ride.start(), start);
        g.apply_command(UiCommand::Back);
    };
    g.expedition = Some(crate::game::expedition::Expedition::new(1, g.settings.ski));
    blocked(&mut g);
    g.expedition = None;
    g.start_recording().unwrap();
    g.step_frame(
        0.05,
        Default::default(),
        Default::default(),
        Default::default(),
    );
    blocked(&mut g);
    let tape = g.ride.stop_recording().unwrap();
    g.start_playback(tape).unwrap();
    blocked(&mut g);
    assert!(g.ride.is_playing_back());
}

#[test]
fn lift_view_only_fades_against_snow_and_eases_from_the_previous_zoom() {
    let mut g = at_village();
    let step = |g: &mut GameSession| {
        g.step_frame(0.01, Default::default(), DVec2::ZERO, Default::default());
    };
    g.apply_command(UiCommand::Gondola);
    assert!(!g.covers_run());
    assert_eq!(g.lift_fade(), 0.);
    for i in 1..180 {
        step(&mut g);
        let ride = g.map.ascent.unwrap();
        assert_eq!(ride.framing(), (ride.lift.bottom, 1.));
        match i {
            6 | 19 | 172 => assert!((ride.snow_transition() - 0.5).abs() < 1e-5),
            12 => assert!((g.lift_fade() - 1.).abs() < 1e-5),
            90 => assert_eq!(ride.snow_transition(), 0.),
            _ => {}
        }
    }
    g.apply_command(UiCommand::Back);
    g.apply_command(UiCommand::EnterMountainMap);
    g.apply_command(UiCommand::MapRun(1));
    g.map.magnify(4.);
    let start = (g.map.centre, g.map.zoom);
    g.apply_command(UiCommand::Gondola);
    assert_eq!(g.map.ascent.unwrap().framing(), start);
    let mut zoom = start.1;
    for frame in 1..180 {
        step(&mut g);
        let ride = g.map.ascent.unwrap();
        assert_eq!(ride.snow_transition(), 0.);
        let next = ride.framing().1;
        if frame == 18 {
            assert!((next - 4.).abs() < 1e-6);
        }
        assert!((1.0..=zoom).contains(&next));
        zoom = next;
    }
    assert_eq!(zoom, 1.);
    g.apply_command(UiCommand::Back);
    assert_eq!((g.map.centre, g.map.zoom), start);
}

#[test]
fn map_keeps_the_destination_through_a_change_and_both_rides() {
    let mut game = at_village();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.apply_command(UiCommand::EnterMountainMap);
    game.transition_t = 1.;
    let pin = game.ride.spawn();
    game.ride.sim_mut().unwrap().set_pin(Some(pin));
    game.company = Some(crate::net::Company {
        line: "With a friend".into(),
        at: Some(game.last_snapshot.com),
    });
    game.apply_command(UiCommand::MapMark);
    let click = |g: &mut GameSession, label| click_label(&ctx, g, size, label);
    click(&mut game, "North Bowl");
    assert_eq!(game.map.selected, 1);
    let labels = |g: &mut GameSession| painted(&ctx, g, size, vec![]).0;
    let plan = labels(&mut game);
    for name in ["Waypoint", "Restart pin", "Partner", "Change at Bell House"] {
        assert!(plan.iter().any(|(s, _)| s == name), "{name}");
    }
    // Even with every symbol present the connection must not sit on top
    // of a legend entry or the track controls.
    let key: Vec<_> = plan
        .iter()
        .filter(|(_, r)| r.left() > size.x * 0.78 && r.bottom() < size.y * 0.9)
        .collect();
    assert!(key.iter().any(|(t, _)| t == "Board lift"));
    for (i, (label, rect)) in key.iter().enumerate() {
        for (other, area) in &key[i + 1..] {
            assert!(!rect.intersects(*area), "{label} overlaps {other}");
        }
    }
    // At the smallest size the list scrolls. Each run must still get a
    // full-height row and stay under the pointer as it becomes selected.
    let count = game.mapped_place().lines.len();
    for i in 0..count {
        game.apply_command(UiCommand::MapRun(i));
        let rows = labels(&mut game);
        let lines = &game.mapped_place().lines;
        let routes: Vec<_> = rows
            .iter()
            .filter(|(name, r)| r.right() < size.x * 0.29 && lines.iter().any(|(n, _)| n == name))
            .collect();
        let first = i.saturating_sub(4).min(count - 9);
        assert_eq!(
            routes.iter().map(|row| &row.0).collect::<Vec<_>>(),
            lines[first..first + 9]
                .iter()
                .map(|row| &row.0)
                .collect::<Vec<_>>()
        );
        assert!(routes.iter().any(|(name, _)| name == &lines[i].0));
        assert!(
            routes.len() >= 2
                && routes
                    .windows(2)
                    .all(|pair| pair[1].1.center().y - pair[0].1.center().y >= 20.)
        );
    }
    game.apply_command(UiCommand::MapRun(1));
    labels(&mut game);
    click(&mut game, "Overlay");
    assert_eq!(game.overlay, crate::game::trail::LineOverlay::Load);
    click(&mut game, "Board lift");
    assert_eq!(game.map.ascent.unwrap().lift.drop, 0);
    assert_eq!(game.map.preview_run(), 1);
    let ride = labels(&mut game);
    assert!(ride.iter().any(|(s, _)| s == "Then North Bowl"));
    click(&mut game, "Cancel");
    assert_eq!(game.map.selected, 1);
    click(&mut game, "Board lift");
    click(&mut game, "Skip ride");
    assert_eq!(game.map.selected, 1);
    assert!(game.map.ascent.is_none());
    let direct = labels(&mut game);
    assert!(
        direct
            .iter()
            .any(|(s, r)| s == "North Bowl" && r.left() > size.x * 0.7)
    );
    click(&mut game, "Board lift");
    assert_eq!(game.map.ascent.unwrap().lift.drop, 1);
    click(&mut game, "Skip ride");
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.settings.run.drop_index, 1);
}

#[test]
fn station_actions_fade_with_the_run_and_stop_accepting_clicks_on_departure() {
    let mut game = at_village();
    game.settings.ui.button_hints = true;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.step_hints(1. / 60.);
    let first = game.hints.opacity;
    assert!(first > 0. && first < 1.);
    // Repainting the window cannot advance the fade.
    painted(&ctx, &mut game, size, vec![]);
    assert_eq!(game.hints.opacity, first);
    for _ in 0..15 {
        game.step_hints(1. / 60.);
    }
    assert_eq!(game.hints.opacity, 1.);
    let labels = painted(&ctx, &mut game, size, vec![]).0;
    let actions = [
        ("Gondola to ", UiCommand::Gondola),
        ("Map", UiCommand::EnterMountainMap),
        ("Pause", UiCommand::Pause),
    ];
    let targets = actions.map(|(label, cmd)| {
        let (_, rect) = labels
            .iter()
            .find(|(s, _)| s.starts_with(label))
            .expect(label);
        assert!(rect.right() <= size.x && rect.bottom() <= size.y);
        assert_eq!(click_at(&ctx, &mut game, size, rect.center()), cmd);
        rect.center()
    });
    // Both ends of Bell Run have a lift. Pick a point on the piste.
    let world = game.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).nth(450).unwrap();
    game.last_snapshot.com = DVec3::new(x, game.ride.hill.height(x, z), z);
    assert!(game.nearby_lift().is_none());
    game.step_hints(1. / 60.);
    assert!(game.hints.opacity > 0. && game.hints.opacity < 1.);
    for pos in targets {
        assert_eq!(click_at(&ctx, &mut game, size, pos), UiCommand::None);
    }
}

#[test]
fn map_honours_hidden_hints_and_leaves_boarding_available() {
    let mut game = at_village();
    let ctx = egui::Context::default();
    let size = vec2(1280., 720.);
    game.settings.ui.reduced_motion = true;
    game.settings.ui.button_hints = true;
    game.step_hints(1. / 60.);
    let has_prompt = |g: &mut GameSession| {
        painted(&ctx, g, size, vec![])
            .0
            .iter()
            .any(|(t, _)| t.contains("Gondola"))
    };
    has_prompt(&mut game);
    assert!(has_prompt(&mut game));
    game.settings.ui.button_hints = false;
    assert!(!has_prompt(&mut game));
    assert!(game.nearby_lift().is_some());
    game.apply_command(UiCommand::EnterMountainMap);
    click_label(&ctx, &mut game, size, "Board lift");
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn a_cluster_selects_individual_skiers_and_travel_needs_an_explicit_click() {
    let mut g = at_village();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    g.settings.ui.ui_size = crate::settings::UiSize::Large;
    g.apply_command(UiCommand::EnterMountainMap);
    let before = g.ride.start();
    let world = g.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).nth(450).unwrap();
    let at = DVec3::new(x, g.ride.hill.height(x, z) + 1., z);
    g.company = Some(crate::net::Company {
        line: String::new(),
        at: Some(at),
    });
    g.lobby.shared = true;
    g.lobby.seat = Some(1);
    g.lobby.locations = vec![at, at];
    g.lobby.riders = vec![(11, at), (6, at)];
    g.lobby.public_skiers = Some(4);
    let click = |g: &mut GameSession, label| click_label(&ctx, g, size, label);
    click(&mut g, "×2");
    assert_eq!(g.map.target, Target::Rider(6));
    click(&mut g, "×2");
    assert_eq!(g.map.target, Target::Rider(11));
    click(&mut g, "Next skier");
    assert_eq!(g.map.target, Target::Rider(6));
    let labels = painted(&ctx, &mut g, size, vec![]).0;
    assert!(labels.iter().any(|(s, _)| s.starts_with("Skier 6 ")));
    let button = |name: &str| labels.iter().find(|(s, _)| s == name).unwrap().1;
    assert!(button("Next skier").right() < button("Ride nearby").left());
    click(&mut g, "Mark");
    let mark = g.map.waypoint.unwrap();
    click(&mut g, "North Bowl");
    assert_eq!(g.map.target, Target::Run);
    assert!(g.can_start_map_run());
    let labels = painted(&ctx, &mut g, size, vec![]).0;
    let bounds = |name: &str| labels.iter().find(|(s, _)| s == name).unwrap().1;
    assert!(bounds("Alderhorn").right() < bounds("4 skiers").left());
    click(&mut g, "Find skier");
    assert_eq!(g.ride.start(), before);
    g.apply_command(UiCommand::Ask(Confirm::ClearTracks));
    g.apply_command(UiCommand::RideNearby(6));
    assert_eq!(g.ride.start(), before);
    click(&mut g, "Cancel");
    click(&mut g, "Ride nearby");
    assert_eq!(g.screen, Screen::Skiing);
    assert_eq!(g.map.waypoint, Some(mark));
    assert!(g.last_snapshot.com.distance(at) < 16.);
}

#[test]
fn the_shared_start_counts_visitors_once_and_splits_as_the_map_zooms_in() {
    let mut game = GameSession::new_sync(Default::default(), true).unwrap();
    game.drop_in_sync().unwrap();
    game.apply_command(UiCommand::EnterMountainMap);
    let ctx = egui::Context::default();
    let here = game.last_snapshot.com;
    game.lobby.shared = true;
    game.company = Some(crate::net::Company {
        line: String::new(),
        at: Some(here),
    });
    for size in [vec2(960., 540.), vec2(1600., 900.)] {
        game.map.zoom = 1.;
        // Four rows at the gate, with one newcomer farther up the slope.
        game.lobby.locations = (0..14)
            .map(|i| here - DVec3::new(f64::from(i % 4), 0., f64::from(i / 4)) * 3.5)
            .chain([here - DVec3::Z * 42.])
            .collect();
        let groups = |g: &mut GameSession| {
            painted(&ctx, g, size, vec![])
                .0
                .into_iter()
                .filter_map(|(label, _)| label.starts_with('×').then_some(label))
                .collect::<Vec<_>>()
        };
        assert_eq!(groups(&mut game), ["×15"]);
        game.map.zoom = 24.;
        assert_eq!(groups(&mut game), ["×14"]);
        game.lobby.locations.clear();
        assert!(groups(&mut game).is_empty());
    }
}

#[test]
fn the_park_pill_identifies_big_air_without_replacing_the_written_key() {
    let mut game = at_village();
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::EnterMountainMap);
    let big = game
        .drop_infos
        .iter()
        .position(|i| i.name == "Big Air")
        .unwrap();
    game.apply_command(UiCommand::MapRun(big));
    let ctx = egui::Context::default();
    let theme = UiTheme::load_embedded();
    for size in [vec2(800., 450.), vec2(1512., 949.)] {
        painted(&ctx, &mut game, size, vec![]);
        let rows = painted(&ctx, &mut game, size, vec![]).0;
        assert!(rows.iter().any(|(name, _)| name.starts_with("Park ")));
        let out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                let scale = UiTheme::scale_for(ctx.content_rect(), game.settings.ui.ui_size);
                theme.apply_to_ctx(ctx, scale);
                draw(ctx, &theme, &mut game, InputDevice::KeyboardMouse, scale);
            },
        );
        let mut marked = Vec::new();
        for shape in &out.shapes {
            if let Shape::Rect(sign) = &shape.shape
                && sign.fill == Color32::from_rgb(251, 132, 29)
            {
                let pill = sign.rect;
                assert!(pill.width() > 2. * pill.height() && pill.height() >= 4.);
                assert!(sign.corner_radius.is_same());
                assert!(f32::from(sign.corner_radius.nw) >= pill.height() / 2.);
                let row = rows
                    .iter()
                    .find(|(label, r)| {
                        r.y_range().contains(pill.center().y)
                            && r.right() < pill.left()
                            && game.drop_infos.iter().any(|d| &d.name == label)
                    })
                    .expect("a park sign alongside a numbered run");
                marked.push(row.0.as_str());
            }
        }
        let expected = rows
            .iter()
            .filter(|(name, r)| {
                r.right() < size.x * 0.29
                    && ["Freight Yard", "Spillway", "Juniper Park", "Big Air"]
                        .contains(&name.as_str())
            })
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>();
        assert!(expected.contains(&"Big Air"));
        assert_eq!(marked, expected);
    }
}

#[test]
fn the_full_map_keeps_the_chosen_run_above_the_lifts() {
    use egui::epaint::ColorMode;
    let mut game = at_village();
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::EnterMountainMap);
    let white = game
        .drop_infos
        .iter()
        .position(|i| i.name == "White Arrow")
        .unwrap();
    game.apply_command(UiCommand::MapRun(white));
    let ctx = egui::Context::default();
    let size = vec2(1512., 949.);
    let room = Rect::from_min_size(Pos2::ZERO, vec2(590., 720.));
    let mut counts = Vec::new();
    for zoom in [1., 6.] {
        let mut out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                let layer = ctx.layer_painter(egui::LayerId::background());
                let chart = relief::sheet(ctx, &game);
                let view = Projection::fit(room, &chart.model, game.map.centre, zoom, 0.);
                ink::paint(
                    &layer.with_clip_rect(room),
                    &game,
                    &view,
                    1.,
                    UiTheme::load_embedded().accent_warm(),
                );
            },
        );
        out.textures_delta.clear();
        let mut chosen = None;
        let mut cables = Vec::new();
        let mut ends = Vec::new();
        let mut towers = 0;
        for (i, shape) in out.shapes.iter().enumerate() {
            match &shape.shape {
                Shape::Path(path)
                    if path.points.len() > 3
                        && path.stroke.color == ColorMode::Solid(ink::ROUTE) =>
                {
                    chosen = Some(i)
                }
                Shape::Path(path) if path.stroke.color == ColorMode::Solid(ink::LIFT) => {
                    cables.push(i)
                }
                Shape::LineSegment { stroke, .. } if stroke.color == ink::LIFT => towers += 1,
                Shape::Rect(r) if r.fill == ink::LIFT && r.rect.size() == vec2(7., 7.) => {
                    ends.push(i)
                }
                _ => (),
            }
        }
        assert!(!cables.is_empty());
        let chosen = chosen.expect("highlighted run");
        assert_eq!(ends.len(), 2 * cables.len());
        assert!(ends.iter().all(|i| *i > chosen));
        counts.push((cables.len(), towers, cables.iter().all(|i| *i < chosen)));
    }
    assert_eq!(counts[0].0, counts[1].0);
    assert!(
        counts[0].1 > 0 && counts[0].1 * 2 < counts[1].1,
        "{counts:?}"
    );
    assert!(counts.iter().all(|e| e.2), "{counts:?}");
}

#[test]
fn route_descriptions_fit_small_maps_and_explain_both_double_black_labels() {
    let mut game = at_village();
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::EnterMountainMap);
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    for i in 0..game.drop_infos.len() {
        game.apply_command(UiCommand::MapRun(i));
        let rows = painted(&ctx, &mut game, size, vec![]).0;
        let (_, steep) = rows
            .iter()
            .find(|(label, _)| label.starts_with("Steepest ") && label.contains("° for "))
            .unwrap();
        assert!(steep.right() < size.x / 3.);
        assert!(rows.iter().any(|(label, _)| label.contains("° start")));
        let tagline = &game.drop_infos[i].tagline;
        let note = tagline.strip_prefix("Double black. ").unwrap_or(tagline);
        let (_, area) = rows.iter().find(|(name, _)| name == note).unwrap();
        assert!(
            area.bottom() < size.y - 45. && area.right() < size.x / 3.,
            "{note}: {area:?}"
        );
        if tagline.starts_with("Double") {
            assert!(
                rows.iter()
                    .any(|(name, _)| name.starts_with("Double black "))
            );
        }
    }
}

#[test]
fn gondola_waits_for_the_map_and_stops_before_the_cut_to_snow() {
    let mut g = at_village();
    g.apply_command(UiCommand::Gondola);
    let mut previous = 0.;
    for i in 0..180 {
        let ride = g.map.ascent.unwrap();
        let progress = ride.progress();
        if i < 26 {
            assert_eq!(progress, 0., "moving at {i} cs");
        }
        if i >= 155 {
            assert_eq!(progress, 1., "still moving at {i} cs");
        }
        assert!(progress >= previous && progress - previous < 0.013);
        previous = progress;
        g.step_frame(0.01, Default::default(), DVec2::ZERO, Default::default());
    }
    assert!(g.lift_fade() > 0.99);
    for _ in 0..16 {
        g.step_frame(0.01, Default::default(), DVec2::ZERO, Default::default());
    }
    assert_eq!(g.lift_fade(), 0.);
    assert_eq!(g.screen, Screen::Skiing);
}

#[test]
fn horseshoe_keeps_the_runs_and_stations_clear_when_reopening_and_turning_the_map() {
    use crate::settings::{UiSize, UserSettings};
    let mut settings = UserSettings::default();
    settings.choose_place("horseshoe");
    settings.ui.reduced_motion = true;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    game.drop_in_sync().unwrap();
    game.apply_command(UiCommand::EnterMountainMap);
    game.apply_command(UiCommand::MapRun(3));
    game.apply_command(UiCommand::MapStart);
    assert_eq!(game.status_banner.as_ref().unwrap().0, "Bowline");
    game.apply_command(UiCommand::EnterMountainMap);
    assert!(game.status_banner.is_none());
    game.transition_t = 1.;
    let size = vec2(800., 450.);
    for scale in [UiSize::Small, UiSize::Large] {
        game.settings.ui.ui_size = scale;
        let ctx = egui::Context::default();
        for (run, turn, names) in [
            (4, 0., &["Bowline", "Anchor", "East Rim"][..]),
            (9, 0., &["Shore Pine", "Lakeside", "Pry", "Sugar Bush"][..]),
            (6, 90., &["Shore Pine"][..]),
            (8, 202.5, &["Pry"][..]),
        ] {
            game.apply_command(UiCommand::MapRun(run));
            game.map.turn = f64::to_radians(turn);
            let labels = painted(&ctx, &mut game, size, vec![]).0;
            let landmarks = [
                "East Dock",
                "West Dock",
                "The Crown",
                "The Perch",
                "Icehouse",
                "Crowbar",
                "Sugarhouse",
                "Horseshoe Lake",
            ];
            for name in landmarks.into_iter().chain(names.iter().copied()) {
                let (_, rect) = labels.iter().find(|(s, _)| s == name).expect(name);
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(*rect));
                for (other, area) in &labels {
                    if other != name {
                        assert!(!rect.shrink(1.).intersects(*area), "{name} covers {other}");
                    }
                }
            }
        }
    }
}

#[test]
fn every_painted_trail_name_selects_its_own_run_even_after_turning() {
    for mountain in ["alderhorn", "horseshoe"] {
        let mut settings = crate::settings::UserSettings::default();
        settings.choose_place(mountain);
        settings.ui.ui_size = crate::settings::UiSize::Large;
        let mut game = GameSession::new_sync(settings, true).unwrap();
        game.drop_in_sync().unwrap();
        game.apply_command(UiCommand::EnterMountainMap);
        game.transition_t = 1.;
        let ctx = egui::Context::default();
        let size = vec2(960., 540.);
        let theme = UiTheme::load_embedded();
        for turn in [0., 90., 202.5] {
            game.map.turn = f64::to_radians(turn);
            let mut out = ctx.run_pass(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    let scale = UiTheme::scale_for(ctx.content_rect(), game.settings.ui.ui_size);
                    theme.apply_to_ctx(ctx, scale);
                    draw(ctx, &theme, &mut game, InputDevice::KeyboardMouse, scale);
                },
            );
            out.textures_delta.clear();
            let mut checked = 0;
            for item in &out.shapes {
                // Exclude the list and station plates. The Perch names
                // both a ridge and a descent.
                let Shape::Text(t) = &item.shape else {
                    continue;
                };
                if item.clip_rect.width() >= size.x
                    || !matches!(t.galley.job.sections[0].format.color, ink::INK | ink::ROUTE)
                {
                    continue;
                }
                let title = t.galley.text();
                let Some(index) = game
                    .mapped_place()
                    .lines
                    .iter()
                    .position(|(n, _)| n == title)
                else {
                    continue;
                };
                let at = t.visual_bounding_rect().center();
                assert_eq!(
                    click_at(&ctx, &mut game, size, at),
                    UiCommand::MapRun(index),
                    "{mountain} {turn}° {title} at {at:?}"
                );
                checked += 1;
            }
            assert!(checked > 0, "{mountain} {turn}°");
        }
    }
}
