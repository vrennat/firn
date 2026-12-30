//! The ordinary public join path with a simulated skier, no window or sound.
//! Use a clean, disposable user directory, as with the other network robots.
use super::*;
use crate::game::{Screen, UiCommand, lobby::Action};

pub fn run(seconds: &str) -> Result<(), String> {
    let seconds = duration(seconds)?;
    let mut settings = UserSettings::default();
    settings.choose_place(firn_world::HOME);
    settings.drop_index = 0;
    settings.weather_index = 0;
    let mut game = GameSession::new_sync(settings, true)?;
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Mountain));
    let mut link = None;
    game.lobby.update(&mut link, Net::open);
    let mut net = link.ok_or_else(|| {
        game.lobby
            .error
            .take()
            .unwrap_or_else(|| "Shared mountain unavailable.".to_owned())
    })?;
    let start = Instant::now();
    let seat = loop {
        let now = start.elapsed().as_secs_f64();
        game.company = Some(net.frame(&game, now));
        game.shared_arrival(&net);
        if let Some(seat) = net.seat() {
            break seat;
        }
        if net.trouble.is_some() || now > 17. {
            return Err(net.trouble.unwrap_or("Timed out joining Alderhorn").into());
        }
        thread::sleep(Duration::from_millis(10));
    };
    if game.screen != Screen::Skiing {
        return Err("The robot did not reach Bell House.".into());
    }
    let mut robot = Robot::new(
        Plan::Links {
            stick: 0.5,
            across: 0.7,
        },
        u64::from(seat),
    );
    let (mut frames, mut last, mut pressed, mut looking) = (0_u32, None, 0, 0);
    let mut peak = 0;
    let mut slowest = 0_f64;
    let skiing = Instant::now();
    while skiing.elapsed().as_secs_f64() < seconds {
        let input = robot.input(&game, FRAME);
        game.step_frame(FRAME, input, DVec2::ZERO, MenuActions::default());
        pressed += game.ride.pressed().len();
        let before = Instant::now();
        game.company = Some(net.frame(&game, start.elapsed().as_secs_f64()));
        game.shared_arrival(&net);
        if net.seat() != Some(seat) {
            return Err(net.trouble.unwrap_or("Seat lost on the mountain").into());
        }
        net.follow(&mut game.ride);
        let count = game.lobby.locations.len();
        let shown = net.shown(&game).iter().filter(|s| s.fade > 0.).count();
        peak = peak.max(count);
        looking += usize::from(shown > 0);
        slowest = slowest.max(before.elapsed().as_secs_f64() * 1e3);
        if last != Some(count) || frames.is_multiple_of(300) {
            println!(
                "t={:.2} seat={seat} others={count} visible={shown} strips={pressed}",
                skiing.elapsed().as_secs_f64()
            );
            last = Some(count);
        }
        frames += 1;
        let left = f64::from(frames) * FRAME - skiing.elapsed().as_secs_f64();
        if left > 0. {
            thread::sleep(Duration::from_secs_f64(left));
        }
    }
    println!(
        "Seat {seat} completed {frames} frames, peak others {peak}, others visible in {looking}, pressed {pressed} strips, sent {} bytes, slowest network frame {slowest:.3} ms",
        net.sent()
    );
    Ok(())
}
