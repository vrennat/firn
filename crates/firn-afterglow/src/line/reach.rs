//! Can an unhurried skier get there? A rough picture of a gentle carve,
//! enough to leave out a gate that would ask for more than that.
use super::Gate;
use glam::DVec2;

/// Sideways pull of a carve at about 60% of full steering, m/s².
/// A side slope can take some of it away, so this is the lower end.
const PULL: f64 = 6.5;
/// The part of it a gate may ask for. The rest makes up for the snow, which
/// can carry the skier a couple of metres off this line in two seconds.
const ASK: f64 = 5.;
/// How fast that pull builds up or changes sides, m/s³.
const ROLL: f64 = 30.;
/// Stick needed for that pull.
const STICK: f64 = 0.6;
/// Pull of the light edge that a gate asks for, m/s².
const EDGE: f64 = 1.75;
/// Room to leave inside each pole for the skis and a loose line, m.
const ROOM: f64 = 1.4;
const STEP: f64 = 0.02;
/// Level speed of a long glide, m/s, and the time it takes to settle, s.
const GLIDE: f64 = 35.;
const SETTLE: f64 = 9.;
/// Share of the pull of a turn that slows the skier.
const DRAG: f64 = 0.1;

/// Where the skier is, seen from above, and how that is changing.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Drift {
    pub x: f64,
    /// Down the hill.
    pub z: f64,
    /// Level speed in all, and the part of it across the hill.
    pub pace: f64,
    pub speed: f64,
    pub pull: f64,
    /// The pull that the stick is asking for now.
    pub hand: f64,
}

impl Drift {
    /// Take in one reading. Smooth out the chatter of the edges.
    pub fn read(&mut self, feet: DVec2, velocity: DVec2, stick: f64, dt: f64) {
        let speed = velocity.x;
        if dt > 0. && dt < 0.1 {
            let pull = ((speed - self.speed) / dt).clamp(-2. * PULL, 2. * PULL);
            self.pull += (pull - self.pull) * (dt / 0.1).min(1.);
        } else if dt != 0. {
            self.pull = 0.;
        }
        self.x = feet.x;
        self.z = feet.y;
        self.pace = velocity.length();
        self.speed = speed;
        // A right turn leads towards smaller x.
        self.hand = (-stick / STICK * PULL).clamp(-1.4 * PULL, 1.4 * PULL);
    }

    // A turn trades speed down the hill for speed across it.
    fn slide(&mut self, dt: f64) {
        self.pace += ((GLIDE - self.pace) / SETTLE - DRAG * self.pull.abs()) * dt;
        self.x += self.speed * dt;
        self.z += (self.pace.powi(2) - self.speed.powi(2)).max(0.).sqrt() * dt;
    }

    fn roll(&mut self, want: f64, dt: f64) {
        self.pull += (want - self.pull).clamp(-ROLL * dt, ROLL * dt);
        self.speed += self.pull * dt;
        self.slide(dt);
    }

    /// Keep the stick where it is.
    pub fn hold(mut self, seconds: f64) -> Self {
        for _ in 0..(seconds / STEP).round() as usize {
            self.roll(self.hand, STEP);
        }
        self
    }

    /// Glide straight on without an edge.
    pub fn glide(mut self, seconds: f64) -> Self {
        self.pull = 0.;
        let steps = (seconds / STEP).ceil().max(1.);
        for _ in 0..steps as usize {
            self.slide(seconds / steps);
        }
        self
    }

    /// Ride through each gate in turn, acting on the last one only after
    /// `wait` seconds. `line` says where to pass the earlier ones, from their
    /// middle at 0 to close by a pole at 1. Returns the drift at the last, or
    /// none after a miss.
    pub fn through(mut self, now: f64, gates: &[Gate], wait: f64, line: f64) -> Option<Self> {
        let mut time = now;
        for (i, goal) in gates.iter().enumerate() {
            let last = i + 1 == gates.len();
            let from = if last { now + wait } else { now };
            let line = if last { 1. } else { line };
            while time < goal.at {
                let left = (goal.at - time).max(0.12);
                let want = if time < from {
                    self.hand
                } else {
                    let ahead = self.x + self.speed * left;
                    let room = (goal.half - ROOM) * line;
                    let aim = ahead.clamp(goal.center.x - room, goal.center.x + room);
                    let want = (2. * (aim - ahead) / (left * left)).clamp(-ASK, ASK);
                    // On line for it already, so just set the edge.
                    if want.abs() < EDGE && (self.x - goal.center.x).abs() < goal.half {
                        if goal.right { -EDGE } else { EDGE }
                    } else {
                        want
                    }
                };
                self.roll(want, STEP);
                time += STEP;
            }
            if (self.x - goal.center.x).abs() > goal.half - 0.6 * ROOM {
                return None;
            }
        }
        Some(self)
    }
}
