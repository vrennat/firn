//! A game without a window or a player, to try the network between two machines:
//! `firn-app --host --robot 60` on one and `firn-app --join ADDRESS --robot 60`
//! on the other. It skis at the pace of a real game and says how the other one
//! came across.

pub mod mountain;

use std::{
    io::{self, BufRead, IsTerminal, Write},
    thread,
    time::Duration,
    time::Instant,
};

use firn_sim::{
    crash::CrashStart,
    input::{Buttons, InputFrame},
    pilot::{Pilot, Plan},
    snapshot::SkierMode,
};
use glam::{DVec2, DVec3};

use super::{Net, Role, Way};
use crate::{controls::MenuActions, game::GameSession, ride::Ride, settings::UserSettings};

const FRAME: f64 = 1. / 60.;

/// Skis for a robot, and gets up after a fall.
pub(crate) struct Robot {
    pilot: Pilot,
    down: f64,
}

impl Robot {
    pub fn new(plan: Plan, seed: u64) -> Self {
        Self {
            pilot: Pilot::new(plan, seed),
            down: 0.,
        }
    }

    pub fn input(&mut self, game: &GameSession, dt: f64) -> InputFrame {
        let Some(sim) = game.ride.sim() else {
            return InputFrame::default();
        };
        if sim.snapshot().mode == SkierMode::Crashed {
            self.down += dt;
            let press = match self.down {
                12.0.. => Buttons::RESTART,
                2.0..2.2 => Buttons::POLE_PUSH,
                _ => Buttons::default(),
            };
            return InputFrame::from_axes(0., 0., 0., 0., press);
        }
        self.down = 0.;
        // It counts time in ticks.
        let ticks = (dt * 1000.).round() as usize;
        (0..ticks.max(1))
            .map(|_| self.pilot.drive(sim, &*game.ride.hill))
            .last()
            .unwrap_or_default()
    }
}

/// A real fall that begins now, with one ski lost and a push to the side.
pub(crate) fn trip(ride: &mut Ride) {
    let Some(sim) = ride.sim_mut() else { return };
    let mut upper = sim.skier.upper;
    upper.velocity += DVec3::X * 3.;
    let start = CrashStart {
        upper,
        pelvis: sim.skier.pelvis,
        feet: sim.skier.feet,
        attached: [true, false],
        seed: 5,
    };
    sim.topple(&start);
}

/// What was seen of the other skier.
#[derive(Default)]
struct Seen {
    frames: u32,
    /// Times they went out of sight.
    lost: u32,
    /// How far each picture was off from where the speed would have them, mm: while
    /// they ski, while they are down, and while nothing new had come from them.
    steps: [Vec<f64>; 3],
    last: Option<(glam::DVec3, f64)>,
    /// Longest between two of this side's own frames, ms.
    stall: f64,
    before: f64,
}

/// What is kept of a run grows with it, so there is an end to it.
fn duration(seconds: &str) -> Result<f64, String> {
    (seconds.parse().ok())
        .filter(|s| (1.0..=3600.).contains(s))
        .ok_or_else(|| "--robot needs from 1 to 3600 seconds".into())
}

pub fn run(choice: &crate::Choice, seconds: &str) -> Result<(), String> {
    ski(choice, duration(seconds)?, None)
}

#[cfg(unix)]
fn pipe(stream: &(impl IsTerminal + std::os::fd::AsFd)) -> bool {
    use std::os::unix::fs::FileTypeExt;
    !stream.is_terminal()
        && stream
            .as_fd()
            .try_clone_to_owned()
            .and_then(|fd| std::fs::File::from(fd).metadata())
            .is_ok_and(|m| m.file_type().is_fifo())
}

#[cfg(windows)]
fn pipe(stream: &(impl IsTerminal + std::os::windows::io::AsRawHandle)) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};
    // SAFETY: the borrowed standard stream outlives the handle query.
    !stream.is_terminal() && unsafe { GetFileType(stream.as_raw_handle()) == FILE_TYPE_PIPE }
}

#[cfg(not(any(unix, windows)))]
fn pipe(_: &impl IsTerminal) -> bool {
    false
}

const INVALID: &str = "Invalid robot invitation.";

fn valid(code: &str) -> bool {
    code.len() == 32
        && code
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn guest(input: impl BufRead) -> Result<Way, &'static str> {
    let mut line = String::new();
    input.take(34).read_line(&mut line).map_err(|_| INVALID)?;
    let code = line
        .strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(&line);
    if !valid(code) {
        return Err(INVALID);
    }
    Way::internet_join(code).map_err(|_| INVALID)
}

const DELIVERY: &str = "Could not deliver the robot invitation.";

fn deliver(code: &str) -> Result<thread::JoinHandle<io::Result<()>>, &'static str> {
    if !valid(code) {
        return Err(INVALID);
    }
    // Even a stalled pipe reader must not block the robot's network frames.
    let code = code.to_owned();
    thread::Builder::new()
        .spawn(move || {
            let mut out = io::stdout().lock();
            writeln!(out, "INVITE {code}")?;
            out.flush()
        })
        .map_err(|_| DELIVERY)
}

pub fn invite(role: Role, seconds: &str) -> Result<(), String> {
    let seconds = duration(seconds)?;
    // Read before launching either the game or a network worker. A regular
    // file or a terminal is never an invitation channel.
    let way = match role {
        Role::Host if pipe(&io::stdout()) => Way::InternetHost,
        Role::Join if pipe(&io::stdin()) => guest(io::stdin().lock())?,
        _ => return Err("An invitation robot needs a pipe.".into()),
    };
    let choice = crate::Choice {
        way: Some(way),
        ..Default::default()
    };
    ski(&choice, seconds, Some(role))
}

fn connect(
    game: &mut GameSession,
    way: &Way,
    open: impl FnOnce(&Way) -> Result<Net, String>,
) -> Result<Net, String> {
    use crate::game::{UiCommand, lobby::Action};

    // Keep the explicit address and drop options for direct connections.
    if !matches!(way, Way::InternetHost | Way::InternetJoin(_)) {
        game.lobby.guest = way.guest();
        game.drop_in_sync()?;
        return open(way);
    }

    game.apply_command(UiCommand::OpenTogether);
    if let Way::InternetJoin(code) = way {
        game.apply_command(UiCommand::Together(Action::InternetJoin));
        game.lobby.enter_invite(&code.0, true);
        game.apply_command(UiCommand::Together(Action::Join));
    } else {
        game.apply_command(UiCommand::Together(Action::InternetHost));
    }
    let mut link = None;
    game.lobby.update(&mut link, open);
    let mut net = link.ok_or("Could not open the internet robot.")?;
    net.play_frame(game, 0., true, |_| Default::default());
    if !game.lobby.guest {
        // A guest drops automatically when the host starts skiing.
        game.apply_command(UiCommand::Together(Action::Meet));
    }
    Ok(net)
}

fn ski(choice: &crate::Choice, seconds: f64, invite: Option<Role>) -> Result<(), String> {
    let way = choice
        .way
        .as_ref()
        .ok_or("--robot needs a host or join option")?;
    let mut settings = UserSettings::default();
    choice.apply(&mut settings);
    let mountain = settings.mountain().is_some();
    let mut game = GameSession::new_sync(settings, mountain)?;
    // Finish loading before the relay starts its first-greeting deadline.
    let mut net = connect(&mut game, way, Net::open)?;
    let mut waiting = invite == Some(Role::Host);
    let mut delivery = None;
    let plan = Plan::Links {
        stick: 0.5,
        across: 0.7,
    };
    let mut robot = Robot::new(plan, u64::from(!way.guest()));
    let start = Instant::now();
    let mut seen = Seen::default();
    let (mut said, mut told) = (String::new(), f64::NEG_INFINITY);
    let (mut slowest, mut work, mut frames) = (0_f64, 0., 0_u32);
    loop {
        let now = start.elapsed().as_secs_f64();
        if now >= seconds {
            break;
        }
        seen.stall = seen.stall.max((now - seen.before) * 1e3);
        seen.before = now;
        let input = robot.input(&game, FRAME);
        game.step_frame(FRAME, input, DVec2::ZERO, MenuActions::default());
        let began = Instant::now();
        net.play_frame(&mut game, now, true, |_| Default::default());
        // The game lets go of a group that refused it or ended.
        let Some(company) = game.company.as_ref() else {
            return Err("The other side refused or ended the connection.".into());
        };
        net.follow(&mut game.ride);
        let took = began.elapsed().as_secs_f64() * 1e3;
        slowest = slowest.max(took);
        work += took;
        frames += 1;
        match (company.at, seen.last) {
            (Some(at), last) => {
                seen.frames += 1;
                if let Some((from, then)) = last {
                    let speed = net.friend.partner.velocity();
                    let step = at - from - speed * (now - then);
                    let kind = match net.friend.partner.mode() {
                        _ if net.friend.partner.gliding() => 2,
                        SkierMode::Crashed => 1,
                        _ => 0,
                    };
                    seen.steps[kind].push(step.length() * 1e3);
                }
                seen.last = Some((at, now));
            }
            (None, Some(_)) => {
                seen.lost += 1;
                seen.last = None;
            }
            (None, None) => {}
        }
        // The invite must precede the status reports on the host pipe.
        if waiting
            && delivery.is_none()
            && let Some(code) = net.invitation()
        {
            delivery = Some(deliver(code)?);
        }
        if delivery
            .as_ref()
            .is_some_and(thread::JoinHandle::is_finished)
            && let Some(writer) = delivery.take()
        {
            writer.join().map_err(|_| DELIVERY)?.map_err(|_| DELIVERY)?;
            waiting = false;
        }
        // Do not forward arbitrary connection status text to a QA pipe.
        let line = match invite {
            None => company.line.as_str(),
            Some(_) if company.at.is_some() => "Together",
            Some(_) => "Waiting for a skier",
        };
        let since = now - told;
        if !waiting && (line != said && since > 1. || since > 5.) {
            told = now;
            let own = game.last_snapshot.com;
            let far = company.at.map_or("nobody seen".into(), |at| {
                format!("{:.0} m away", at.distance(own))
            });
            println!("{now:5.1} s  {line}, {far}");
            line.clone_into(&mut said);
        }
        let next = f64::from(frames) * FRAME;
        let left = next - start.elapsed().as_secs_f64();
        if left > 0. {
            thread::sleep(Duration::from_secs_f64(left));
        }
    }
    if waiting {
        return Err("No robot invitation received.".into());
    }
    let mut all = seen.steps.concat();
    all.sort_by(f64::total_cmp);
    let of = |v: &[f64], share: f64| {
        let i = (v.len().saturating_sub(1)) as f64 * share;
        v.get(i as usize).copied().unwrap_or(0.)
    };
    let at = |share| of(&all, share);
    for (name, steps) in ["skiing", "down", "nothing new"]
        .iter()
        .zip(&mut seen.steps)
    {
        steps.sort_by(f64::total_cmp);
        println!(
            "  {name}: {} frames, 99 of 100 below {:.1} mm, worst {:.1} mm",
            steps.len(),
            of(steps, 0.99),
            of(steps, 1.)
        );
    }
    println!("  longest between two frames here {:.0} ms", seen.stall);
    println!(
        "{frames} frames, the other skier seen in {}, out of sight {} times\n\
         sent {:.0} bytes a second\n\
         picture off from an even way: median {:.1} mm, 99 of 100 below {:.1} mm, worst {:.1} mm\n\
         work for the network each frame: {:.3} ms, worst {slowest:.3} ms",
        seen.frames,
        seen.lost,
        net.sent() as f64 / seconds,
        at(0.5),
        at(0.99),
        at(1.),
        work / f64::from(frames.max(1)),
    );
    if invite == Some(Role::Host) {
        drop(net);
        super::internet::drain_robot_host();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn invite_robots_join_the_hosts_run_and_weather() {
        use super::*;
        use crate::{
            game::{Screen, UiCommand},
            net::pretend,
            settings::TEST_HILL,
        };
        use std::{cell::Cell, rc::Rc};

        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        let mut host = GameSession::new_sync(settings.clone(), false).unwrap();
        let mut guest = GameSession::new_sync(settings, false).unwrap();
        host.apply_command(UiCommand::SelectWeather(2));
        let delay: pretend::Delay = Rc::new(|_| 0.);
        let [a, b] = pretend::pair(&Rc::new(Cell::new(0.)), &delay);
        let mut send = connect(&mut host, &Way::InternetHost, |_| {
            Ok(Net::hosting(Box::new(a)))
        })
        .unwrap();
        let way = Way::internet_join(&"a".repeat(32)).unwrap();
        let mut receive = connect(&mut guest, &way, |requested| {
            assert_eq!(requested, &way);
            Ok(Net::new(Box::new(b), "Waiting".into()))
        })
        .unwrap();
        assert!(host.lobby.invited() && guest.lobby.group_guest());
        assert_eq!(guest.screen, Screen::Together);
        assert_ne!(
            guest.settings.run.weather_index,
            host.settings.run.weather_index
        );
        for now in [0.10, 0.16, 0.22] {
            send.play_frame(&mut host, now, true, |_| Default::default());
            receive.play_frame(&mut guest, now, true, |_| Default::default());
        }
        assert_eq!(guest.screen, Screen::Skiing);
        assert_eq!(guest.grounds(), host.grounds());
    }

    #[test]
    fn one_bounded_code_line_only() {
        let code = "a".repeat(32);
        for end in ["", "\n", "\r\n"] {
            let line = format!("{code}{end}");
            assert!(super::guest(line.as_bytes()).is_ok_and(|way| way.guest()));
        }
        let lines = format!("{code}\nnext\n");
        let mut input = lines.as_bytes();
        assert!(super::guest(&mut input).is_ok());
        assert_eq!(input, b"next\n");
        let long = "a".repeat(1000);
        let mut input = long.as_bytes();
        assert!(super::guest(&mut input).is_err());
        assert_eq!(input.len(), 966);
        for bad in [
            "",
            "invalid",
            &"A".repeat(32),
            &format!("INVITE {code}"),
            &format!("{code}x"),
        ] {
            assert_eq!(super::guest(bad.as_bytes()).err(), Some(super::INVALID));
        }
    }

    #[test]
    fn a_robot_stops_at_some_time() {
        assert_eq!(super::duration("60"), Ok(60.));
        assert_eq!(super::duration("1"), Ok(1.));
        assert_eq!(super::duration("3600"), Ok(3600.));
        for never in ["NaN", "inf", "1e300", "0", "-5", "3601", "", "x"] {
            assert!(super::duration(never).is_err(), "{never}");
        }
    }
}
