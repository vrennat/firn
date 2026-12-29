//! The on-snow controls, using actual changes in stance, terrain and flight.
//! `None` still drains spray on frames between screenshots.
use crate::{
    controls::InputDevice::{self, Gamepad, KeyboardMouse},
    game::{GameSession, Guide, UiCommand},
    ui::prompts::PadStyle,
};
use firn_sim::{
    input::{Buttons, InputFrame},
    skier::Grab,
    walls::{Keys, Rider},
};
use firn_world::{
    park::stunt::{Robot, Stunt},
    rails::trial,
};
use glam::DVec2;

fn step(game: &mut GameSession, input: InputFrame) {
    game.step_frame(1. / 60., input, DVec2::ZERO, Default::default());
}

fn stunt_track(game: &GameSession) -> Result<&firn_world::park::Track, String> {
    game.ride
        .hill
        .world()
        .and_then(|world| world.park())
        .and_then(|park| park.tracks().get(5))
        .ok_or_else(|| "Missing the offline stunt track".into())
}

pub(crate) fn run(
    game: &mut GameSession,
    mut draw: impl FnMut(Option<&str>, &mut GameSession, InputDevice) -> Result<(), String>,
) -> Result<(), String> {
    game.set_controller(Some("DualSense"), PadStyle::PlayStation);
    let frames = std::env::var("FIRN_HINT_FRAMES").unwrap_or_default();
    let (pivot, tricks) = match frames.as_str() {
        "" => (false, false),
        "switch" => (true, false),
        "tricks" => (false, true),
        _ => return Err("FIRN_HINT_FRAMES expects switch or tricks".into()),
    };
    game.settings.drop_index = 1;
    game.drop_in_sync()?;
    for frame in 1..=690 {
        let mut input = InputFrame::default();
        if matches!(frame, 330 | 585) {
            input.buttons = Buttons::SWITCH;
        }
        step(game, input);
        let switch = game.ride.sim().unwrap().skier.tricks.in_switch();
        if matches!(frame, 320 | 390 | 550 | 680) {
            assert_eq!(
                switch,
                matches!(frame, 390 | 550),
                "stance at frame {frame}"
            );
        }
        if pivot {
            let file = format!("switch-{frame:04}");
            draw(
                (frame >= 300 && frame % 2 == 0).then_some(file.as_str()),
                game,
                Gamepad,
            )?;
            continue;
        }
        if frame == 85 {
            draw(Some("05v-start-keys"), game, KeyboardMouse)?;
        }
        let name = match frame {
            320 => Some("05i-approach"),
            390 => Some("05j-switch"),
            550 => Some("05k-switch-held"),
            680 => Some("05l-forward"),
            _ => None,
        };
        draw(name, game, Gamepad)?;
        if frame == 390 {
            draw(Some("05m-switch-keys"), game, KeyboardMouse)?;
        }
    }
    if pivot {
        return Ok(());
    }
    game.apply_command(UiCommand::QuitToTitle);
    game.apply_command(UiCommand::OpenControls);
    game.transition_t = 1.;
    for (name, page) in [
        ("13e-pad", Guide::Skiing),
        ("13f-tricks", Guide::Tricks),
        ("13g-camera", Guide::Camera),
    ] {
        game.apply_command(UiCommand::SelectGuide(page));
        draw(Some(name), game, Gamepad)?;
    }
    game.apply_command(UiCommand::Back);
    // The stunt robot uses a retired training track. This capture has its
    // own settings and never opens or saves a player profile.
    game.settings.progress = Default::default();
    game.settings.choose_place("park");
    game.drop_in_sync()?;
    let track = stunt_track(game)?;
    let stunt = Stunt {
        spin: 1.,
        pace: 1.,
        pop: true,
        grab: Some((Grab::Mute, 1.1)),
        told: Some(0.18),
        ..Default::default()
    };
    let mut robot = Robot::new(track, 3, stunt);
    let spawn = robot.spawn(track, 3);
    game.restart_with_tuning(("park".into(), spawn));
    let (mut air, mut release, mut landing, mut crouch) = (0, 0, 0, 0);
    for frame in 1..=540 {
        let input = robot.drive(&game.last_snapshot);
        step(game, input);
        if game.last_snapshot.control.draw > 0.45 && air == 0 {
            crouch += 1;
            if crouch == 20 && !tricks {
                draw(Some("05u-pop"), game, Gamepad)?;
            }
        }
        air += i32::from(game.last_snapshot.trick.on);
        release += i32::from(game.says_let_go());
        landing += i32::from(game.trick_note.is_some());
        if tricks {
            let file = format!("grab-{frame:04}");
            draw((frame % 2 == 0).then_some(file.as_str()), game, Gamepad)?;
            if landing >= 90 {
                break;
            }
            continue;
        }
        let name = match (air, release, landing) {
            (_, _, 18) => Some("05p-landing"),
            (_, 4, _) => Some("05o-release"),
            (24, _, _) => Some("05n-air"),
            _ => None,
        };
        draw(name, game, Gamepad)?;
        if landing >= 18 {
            break;
        }
    }
    assert!(air >= 24 && release >= 4 && landing >= 18 && crouch >= 20);

    // Let the stick go early to land a clean 180 on the same jump. The
    // player may need the exit control here even after the start has faded.
    let track = stunt_track(game)?;
    let half = Stunt {
        spin: 0.5,
        until: 0.4,
        grab: None,
        told: None,
        ..stunt
    };
    let mut robot = Robot::new(track, 3, half);
    let spawn = robot.spawn(track, 3);
    game.restart_with_tuning(("park".into(), spawn));
    let mut down = 0;
    for frame in 1..=540 {
        let input = robot.drive(&game.last_snapshot);
        step(game, input);
        down += i32::from(down > 0 || game.trick_note.is_some());
        if down == 26 {
            assert_eq!(game.trick_note.unwrap().0.spins, 1);
            assert!(game.ride.sim().unwrap().skier.tricks.in_switch());
            if !tricks {
                draw(Some("05s-switch-landing"), game, Gamepad)?;
                draw(Some("05t-landing-keys"), game, KeyboardMouse)?;
                break;
            }
        }
        if tricks {
            let file = format!("landing-{frame:04}");
            draw((frame % 2 == 0).then_some(file.as_str()), game, Gamepad)?;
            if down >= 150 {
                return Ok(());
            }
        } else {
            draw(None, game, Gamepad)?;
        }
    }
    assert_eq!(down, 26);
    super::menus::replay_lead_in(game, |e| matches!(e, firn_sim::snapshot::SimEvent::Takeoff))?;
    draw(Some("10f-jump"), game, KeyboardMouse)?;
    game.apply_command(UiCommand::ExitReplay);

    let spawn = trial::approach(game.ride.hill.world().unwrap(), 0, &trial::Entry::default());
    game.restart_with_tuning(("park".into(), spawn));
    let mut rail = 0;
    for _ in 0..240 {
        step(game, InputFrame::default());
        rail += i32::from(game.last_snapshot.grind.on);
        draw((rail == 15).then_some("05q-rail"), game, Gamepad)?;
        if rail >= 15 {
            break;
        }
    }
    assert_eq!(rail, 15);
    game.settings.choose_place("halfmoon");
    game.drop_in_sync()?;
    let mut rider = Rider::new(Keys::default());
    let mut wall = 0;
    for _ in 0..900 {
        let input = rider.press(&game.last_snapshot, &*game.ride.hill);
        step(game, input);
        wall += i32::from(game.ride.sim().unwrap().skier.ride.on());
        draw((wall == 20).then_some("05r-wall"), game, KeyboardMouse)?;
        if wall >= 20 {
            break;
        }
    }
    assert_eq!(wall, 20);
    Ok(())
}
