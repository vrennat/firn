//! A game without a window or a player, to try the network between two machines:
//! `firn-app --host --robot 60` on one and `firn-app --join ADDRESS --robot 60`
//! on the other. It skis at the pace of a real game and says how the other one
//! came across.

use std::{thread, time::Duration, time::Instant};

use firn_sim::{
    crash::CrashStart,
    input::{Buttons, InputFrame},
    pilot::{Pilot, Plan},
    snapshot::SkierMode,
};
use glam::{DVec2, DVec3};

use super::Net;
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
    let seconds = duration(seconds)?;
    let way = choice.way.as_ref();
    let mut net = Net::open(way.ok_or("--robot needs --host or --join")?)?;
    let mut settings = UserSettings::default();
    choice.apply(&mut settings);
    let mountain = settings.mountain().is_some();
    let mut game = GameSession::new_sync(settings, mountain)?;
    game.lobby.guest = matches!(way, Some(super::Way::Join(_)));
    game.drop_in_sync()?;
    let plan = Plan::Links {
        stick: 0.5,
        across: 0.7,
    };
    let mut robot = Robot::new(plan, u64::from(way == Some(&super::Way::Host)));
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
        let company = net.frame(&game, now);
        net.follow(&mut game.ride, true);
        let took = began.elapsed().as_secs_f64() * 1e3;
        slowest = slowest.max(took);
        work += took;
        frames += 1;
        match (company.at, seen.last) {
            (Some(at), last) => {
                seen.frames += 1;
                if let Some((from, then)) = last {
                    let speed = net.partner.velocity();
                    let step = at - from - speed * (now - then);
                    let kind = match net.partner.mode() {
                        _ if net.partner.gliding() => 2,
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
        let since = now - told;
        if company.line != said && since > 1. || since > 5. {
            told = now;
            let own = game.last_snapshot.com;
            let far = company.at.map_or("nobody seen".into(), |at| {
                format!("{:.0} m away", at.distance(own))
            });
            println!("{now:5.1} s  {}, {far}", company.line);
            said = company.line;
        }
        let next = f64::from(frames) * FRAME;
        let left = next - start.elapsed().as_secs_f64();
        if left > 0. {
            thread::sleep(Duration::from_secs_f64(left));
        }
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
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_robot_stops_at_some_time() {
        assert_eq!(super::duration("60"), Ok(60.));
        for never in ["NaN", "inf", "1e300", "0", "-5", "3601", "", "x"] {
            assert!(super::duration(never).is_err(), "{never}");
        }
    }
}
