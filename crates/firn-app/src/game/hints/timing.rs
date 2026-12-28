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
fn a_long_rotation_offers_a_grab_then_leaves_the_landing_clear() {
    let mut game = riding();
    game.last_snapshot.mode = SkierMode::Airborne;
    game.last_snapshot.trick.on = true;
    game.last_snapshot.trick.turned[0] = 1.;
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
