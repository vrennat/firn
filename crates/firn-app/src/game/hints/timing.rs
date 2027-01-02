use super::*;

fn riding() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.begin_drop_in();
    game.last_snapshot.velocity = DVec3::Z * 14.;
    game
}

#[test]
fn the_first_drop_teaches_skiing_without_a_flash_of_the_departure_lift() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.apply_command(UiCommand::DropIn);
    let start = game.last_snapshot.com;
    let lift = game.nearby_lift().expect("station beside the first drop");
    // The Fishhook gondola beside Bell Run stays in boarding range well
    // after the starting controls fade. Follow the skier off the apron.
    for frame in 1..=15 * 60 {
        game.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            Default::default(),
        );
        if (30..=255).contains(&frame) {
            assert_eq!(game.hints.cue, Some(Cue::Start), "frame {frame}");
            assert_eq!(game.hints.opacity, 1.);
        }
        assert!(
            !matches!(game.hints.cue, Some(Cue::Lift(_))),
            "frame {frame}"
        );
        if frame == 330 {
            assert_eq!(game.hints.cue, None);
            assert_eq!(game.nearby_lift().unwrap().drop, lift.drop);
        }
        if frame > 330 && game.nearby_lift().is_none() {
            break;
        }
    }
    assert_eq!(game.last_snapshot.mode, SkierMode::Skiing);
    assert!(game.nearby_lift().is_none());
    assert_eq!(game.hints.cue, None);
    // Returning to the same platform should offer a ride as usual.
    game.last_snapshot.com = start;
    for _ in 0..24 {
        game.step_hints(1. / 60.);
    }
    assert_eq!(game.hints.cue, Some(Cue::Lift(lift.drop)));
}

#[test]
fn stopping_at_the_drop_offers_a_ride_and_boarding_never_needs_the_hint() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.apply_command(UiCommand::DropIn);
    let lift = game.nearby_lift().unwrap();
    let brake = InputFrame::from_axes(0., 0., 0., 1., Default::default());
    for _ in 0..150 {
        game.step_frame(1. / 60., brake, DVec2::ZERO, Default::default());
    }
    assert_eq!(game.hints.cue, Some(Cue::Lift(lift.drop)));
    game.drop_in_sync().unwrap();
    game.settings.ui.reduced_motion = false;
    game.step_hints(1. / 60.);
    assert_eq!(game.hints.cue, Some(Cue::Start));
    game.apply_command(UiCommand::Gondola);
    assert_eq!(game.map.ascent.unwrap().lift.drop, lift.drop);
}

#[test]
fn short_wall_hops_have_no_flash_of_air_controls() {
    let mut game = riding();
    game.ride.sim_mut().unwrap().skier.ride.stick = Some(0.);
    for hz in [30, 60, 120] {
        let dt = 1. / hz as f32;
        for duration in [0.20, 0.36, 0.49, 0.64] {
            game.hints.restart();
            game.last_snapshot.mode = SkierMode::Airborne;
            for frame in 1..=(duration / dt) as usize {
                let flight = &mut game.ride.sim_mut().unwrap().skier.control.flight;
                flight.air = f64::from(frame as f32 * dt);
                flight.left = f64::from(duration) - flight.air;
                game.step_hints(dt);
                assert_eq!(
                    game.hints.cue, None,
                    "{duration} s at {hz} Hz, frame {frame}"
                );
            }
        }
    }
}

#[test]
fn wall_only_coaches_an_uphill_crouch_and_clears_at_takeoff() {
    let mut game = riding();
    game.ride.sim_mut().unwrap().skier.ride.stick = Some(0.);
    for (rise, draw) in [(-2.5, 0.), (-2., 1.), (0., 1.), (2., 0.)] {
        game.last_snapshot.velocity.y = rise;
        game.last_snapshot.control.draw = draw;
        for _ in 0..60 {
            game.step_hints(1. / 60.);
            assert_eq!(game.hints.cue, None);
        }
    }
    // A brief pull crossing the bottom can already be opening again.
    for _ in 0..19 {
        game.last_snapshot.control.draw = 1.;
        game.step_hints(0.01);
        assert_eq!(game.hints.cue, None);
    }
    game.last_snapshot.control.draw = 0.;
    game.step_hints(0.01);
    game.last_snapshot.control.draw = 1.;
    for _ in 0..20 {
        game.step_hints(1. / 60.);
    }
    assert_eq!(game.hints.cue, Some(Cue::Pop));
    game.last_snapshot.mode = SkierMode::Airborne;
    game.step_hints(1. / 60.);
    assert_eq!(game.hints.cue, None);
    game.last_snapshot.mode = SkierMode::Skiing;
    game.last_snapshot.velocity.y = -3.;
    for _ in 0..60 {
        game.step_hints(1. / 60.);
        assert_eq!(game.hints.cue, None);
    }
}

#[test]
fn wall_pop_coaching_retires_only_after_following_the_cue_into_the_air() {
    use SkierMode::{Airborne, Skiing};

    for hz in [30, 60, 120, 240] {
        let mut game = riding();
        game.ride.sim_mut().unwrap().skier.ride.stick = Some(0.);
        let ride = |game: &mut GameSession, mode, draw, climb, seconds: f32| {
            game.last_snapshot.mode = mode;
            game.last_snapshot.control.draw = draw;
            game.last_snapshot.velocity.y = climb;
            for _ in 0..(seconds * hz as f32).round() as usize {
                game.step_hints(1. / hz as f32);
            }
            game.hints.cue
        };
        let crouch = |g: &mut GameSession| ride(g, Skiing, 1., 2., 0.35);
        // A passive hop, a flip started in the air and an early flick with
        // no takeoff should all get another chance to learn on the next wall.
        for draw in [1., -1.] {
            assert_eq!(crouch(&mut game), Some(Cue::Pop));
            ride(&mut game, Airborne, draw, 1., 0.20);
            ride(&mut game, Skiing, 0., -2., 0.4);
        }
        assert_eq!(crouch(&mut game), Some(Cue::Pop));
        ride(&mut game, Skiing, -1., 2., 0.06);
        ride(&mut game, Skiing, 0., 2., 0.7);
        for retry in [false, true] {
            assert_eq!(crouch(&mut game), Some(Cue::Pop));
            // Cross neutral, flick and take off after the cue has faded.
            ride(&mut game, Skiing, 0., 2., 0.04);
            ride(&mut game, Skiing, -1., 2., 0.06);
            ride(&mut game, Skiing, 0., 2., 0.18);
            assert_eq!(ride(&mut game, Airborne, 0., 1.8, 0.20), None);
            ride(&mut game, Skiing, 0., -2., 0.4);
            assert_eq!(crouch(&mut game), None);
            if retry {
                game.hints.restart();
            } else {
                game.ride.sim_mut().unwrap().skier.ride.stick = None;
                ride(&mut game, Skiing, 0., 0., 0.2);
                game.ride.sim_mut().unwrap().skier.ride.stick = Some(0.);
            }
        }
        assert_eq!(crouch(&mut game), Some(Cue::Pop));
    }
}

#[test]
fn a_held_flip_goes_straight_to_release_without_a_flash_of_controls() {
    let mut game = riding();
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    game.last_snapshot.trick.tuck = 0.8;
    game.ride.sim_mut().unwrap().skier.control.flight.left = 2.;
    for frame in 1..=38 {
        game.last_snapshot.trick.turned[1] = -0.02 * f64::from(frame);
        game.last_snapshot.trick.due = frame >= 33;
        game.step_hints(1. / 120.);
        assert_eq!(game.hints.cue, None, "frame {frame}");
        assert_eq!(game.hints.release > 0., frame >= 33);
    }
}

#[test]
fn a_trick_started_midflight_does_not_reopen_the_tutorial() {
    let mut game = riding();
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    for frame in 1..=40 {
        let flight = &mut game.ride.sim_mut().unwrap().skier.control.flight;
        flight.air = 0.8 + f64::from(frame) / 60.;
        flight.left = 2.5 - flight.air;
        game.step_hints(1. / 60.);
        assert_eq!(game.hints.cue, None);
    }
}

#[test]
fn a_late_change_in_the_landing_estimate_cannot_start_a_short_prompt() {
    let mut game = riding();
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    for frame in 1..=60 {
        let left = if frame < 50 { 0.85 } else { 1.1 };
        game.ride.sim_mut().unwrap().skier.control.flight.left = left;
        game.step_hints(1. / 60.);
        assert_eq!(game.hints.cue, None);
    }
}

#[test]
fn a_long_rotation_offers_a_grab_then_leaves_the_landing_clear() {
    let mut game = riding();
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    game.last_snapshot.trick.turned[0] = 1.;
    game.last_snapshot.trick.tuck = 0.35;
    let step = |game: &mut GameSession, left| {
        game.ride.sim_mut().unwrap().skier.control.flight.left = left;
        game.step_hints(1. / 60.);
        game.hints.cue
    };
    for _ in 0..25 {
        step(&mut game, 1.2);
    }
    assert_eq!(game.hints.cue, Some(Cue::Grab));
    assert_eq!(step(&mut game, 0.6), Some(Cue::Grab));
    game.last_snapshot.trick.due = true;
    game.last_snapshot.trick.tuck = 1.;
    assert_eq!(step(&mut game, 0.35), None);
    assert!(game.hints.release > 0.);
    game.last_snapshot.trick.due = false;
    assert_eq!(step(&mut game, 1.2), None);
}
