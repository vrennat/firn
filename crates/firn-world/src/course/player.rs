//! Robots that ski a course like a person with a pad: the stick is all the way over
//! or let go, every change of it comes late, go is held in presses, and no turn is
//! judged exactly. How they hold the stick follows a logged run of the player's.

use std::collections::VecDeque;

use super::Course;
use super::racer::{self, Told};
use crate::World;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{atan2, clamp, cos, fmax, lerp, sin, tan};
use firn_sim::sim::TICK;
use firn_sim::ski::SkiPreset;

/// How a person skis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player {
    pub ski: SkiPreset,
    /// This long before a turn they look at the one after it, s: least and most,
    /// another one in every run.
    pub lead: (f64, f64),
    /// Shortest and longest time until the thumb follows the eye, s.
    pub react: (f64, f64),
    /// They count on the skis to go on turning for this long, s.
    pub early: f64,
    /// Coming out this far from where they want to be is good enough, m.
    pub slack: f64,
    /// Share of the time that go is held.
    pub go: f64,
    /// How far they misjudge a turn, m to each side at most.
    pub off: f64,
    /// Room they leave beside a pole on top of what the dye line has, m.
    pub room: f64,
    /// Every number is another run by the same person.
    pub run: u64,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            ski: SkiPreset::AllMountain,
            lead: (0.5, 0.7),
            react: (0.2, 0.3),
            early: 0.1,
            slack: 0.3,
            go: 0.6,
            off: 0.4,
            room: 1.0,
            run: 0,
        }
    }
}

/// Seconds from one press on go to the next.
const PRESS: f64 = 1.7;
/// The eye takes this long to see how fast the path turns, s.
const SEE: f64 = 0.1;
/// What a practised skier expects of the skis: full stick pushes them sideways this
/// hard, m/s², after about this long, s. Thought through in steps of `FEEL` s.
const TURN: f64 = 8.0;
const LAG: f64 = 0.2;
const FEEL: f64 = 0.025;

/// A number from 0 to 1 that belongs to a run and to one thing in it.
fn chance(run: u64, what: u64) -> f64 {
    let mut h = (run << 32 | what).wrapping_add(0x9e37_79b9_7f4a_7c15);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

impl Player {
    /// Skis a course from the start to the finish, or until they fall.
    pub fn ski(&self, world: &World, course: &Course) -> Told {
        let (mut near, mut time) = (0.0, 0.0);
        let lead = lerp(self.lead.0, self.lead.1, chance(self.run, 1 << 22));
        let usual = 0.5 * (self.react.0 + self.react.1);
        // Where the stick is, what the eye wants, and what the thumb still has to do.
        let (mut stick, mut wanted, mut changes) = (0.0, 0.0, 0);
        let mut coming: VecDeque<(f64, f64)> = VecDeque::new();
        // Which way they went a tick ago, and how fast that turns.
        let (mut last, mut rate) = (None, 0.0);
        racer::run(world, course, self.ski, |s| {
            let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
            let (mut down, mut left) = course.way.find((feet.x, feet.z), near);
            near = down;
            let (dx, dz) = course.way.along(down);
            let v = s.velocity;
            let speed = fmax(v.length(), 1.0);
            let mut way = atan2(v.x * dz - v.z * dx, v.x * dx + v.z * dz);
            rate += ((way - last.unwrap_or(way)) / TICK - rate) * (TICK / SEE);
            last = Some(way);

            // Where that takes them by the time the thumb can do anything new.
            let (mut soon, mut held) = (rate, stick);
            for k in 0..(usual / FEEL) as usize {
                let then = time + k as f64 * FEEL;
                if let Some(c) = coming.iter().rfind(|c| c.0 <= then) {
                    held = c.1;
                }
                // Left on the map is a negative stick.
                soon += (-held * TURN / speed - soon) * (FEEL / LAG);
                way = clamp(way + soon * FEEL, -1.2, 1.2);
                down += speed * cos(way) * FEEL;
                left += speed * sin(way) * FEEL;
            }

            let (n, (at, turn)) = course.line.turn(down + lead * speed);
            let mistake = self.off * (2.0 * chance(self.run, (1 << 21) + n as u64) - 1.0);
            let aim = turn + turn.signum() * self.room + mistake;
            let comes = clamp(way + soon * self.early, -1.2, 1.2);
            let short = aim - left - tan(comes) * fmax(at - down, 2.0);
            let want = if short.abs() > self.slack {
                -short.signum()
            } else {
                0.0
            };
            if want != wanted {
                wanted = want;
                changes += 1;
                let react = lerp(self.react.0, self.react.1, chance(self.run, changes));
                let after = coming.back().map_or(0.0, |c| c.0);
                coming.push_back((fmax(time + react, after), want));
            }
            while let Some(c) = coming.pop_front_if(|c| c.0 <= time) {
                stick = c.1;
            }
            time += TICK;
            let press = time / PRESS + chance(self.run, 1 << 20);
            let go = f64::from(press.fract() < self.go);
            InputFrame::from_axes(stick, 0.0, go, 0.0, Buttons::default())
        })
    }
}
