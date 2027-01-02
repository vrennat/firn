//! One line for the session log about each hill, landing and fall, and one about
//! what the player did before it. A player may choose to share that log, so nothing here names the song or its file. The
//! seed rebuilds the hill for whoever has the same song.
use super::{Slope, player::LEAD};
use firn_sim::{
    input::InputFrame,
    sim::FallCause,
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::DVec3;
use std::collections::VecDeque;

/// How far back the sticks are told, s, and in how many steps at most.
const BACK: f64 = 4.;
const STEPS: usize = 40;
/// A flight from which a landing is worth telling them for, s.
const FLIGHT: f64 = 0.5;

#[derive(Default)]
pub(super) struct Journal {
    pub(super) lines: Vec<String>,
    // The last moment on their feet, and whether a fall awaits its cause.
    upright: Option<Moment>,
    fell: bool,
    /// How far the skier had turned when last in the air, and since when they
    /// have been up. The touch clears the turn before its frame is done.
    turned: [f64; 2],
    up: Option<f64>,
    sticks: Sticks,
}

impl Journal {
    pub(super) fn new(hill: &Slope) -> Self {
        let line = format!(
            "afterglow_hill seed={} jumps={} rails={}",
            hill.seed,
            hill.flights.len(),
            hill.forks.len()
        );
        Self {
            lines: vec![line],
            ..Self::default()
        }
    }

    pub(super) fn tick(&mut self, hill: &Slope, s: &Snapshot, input: InputFrame) {
        self.sticks.note(s.time, input);
        if s.mode == SkierMode::Crashed {
            self.fell |= self.upright.is_some();
            self.up = None;
            return;
        }
        let mut now = Moment::of(s);
        let flown = self.up.map_or(0., |from| s.time - from);
        if s.mode == SkierMode::Airborne {
            self.turned = s.trick.turned;
            self.up.get_or_insert(s.time);
        } else {
            if self.up.take().is_some() && now.turned == [0.; 2] {
                now.turned = self.turned;
            }
            self.turned = [0.; 2];
        }
        for event in &s.events {
            if let SimEvent::Landing { speed } = event {
                let at = now.told(hill);
                let bank = hill.wave().z;
                let [beat, strong] = hill
                    .off_beat(s.time)
                    .map(|off| off.map_or("none".into(), |off| format!("{off:+.3}")));
                self.lines.push(format!(
                    "afterglow_landing {at} impact_mps={speed:.1} bank_m={bank:.2} beat_s={beat} strong_s={strong}"
                ));
                if flown > FLIGHT {
                    self.lines.push(self.sticks.told(s.time));
                }
            }
        }
        self.upright = Some(now);
    }

    /// The simulation knows the cause once its frame is done.
    pub(super) fn cause(&mut self, hill: &Slope, cause: Option<FallCause>) {
        if std::mem::take(&mut self.fell)
            && let Some(at) = self.upright.take()
        {
            let at = at.told(hill);
            let cause = cause.map_or("Unknown".into(), |c| format!("{c:?}"));
            self.lines
                .push(format!("afterglow_fall {at} cause={cause}"));
            self.lines.push(self.sticks.told(self.sticks.now));
        }
    }
}

/// The sticks each time they moved.
#[derive(Default)]
struct Sticks {
    now: f64,
    moved: VecDeque<(f64, [i32; 4])>,
}

impl Sticks {
    fn note(&mut self, now: f64, input: InputFrame) {
        // A new start can set the clock back.
        if now < self.now {
            self.moved.clear();
        }
        self.now = now;
        let all = [input.steer(), input.stance(), input.body(), input.side()];
        let all = all.map(|v| (v * 10.).round() as i32 * 10);
        if self.moved.back().is_none_or(|(_, last)| *last != all) {
            self.moved.push_back((now, all));
        }
        // The last one from before then still held at that time.
        while self.moved.len() > STEPS || self.moved.get(1).is_some_and(|m| now - m.0 > BACK) {
            self.moved.pop_front();
        }
    }

    /// Seconds ago, then steering, stance, body and side in percent.
    fn told(&self, now: f64) -> String {
        let steps = self.moved.iter().map(|(at, [steer, stance, body, side])| {
            format!("{:.2}:{steer}/{stance}/{body}/{side}", (now - at).min(BACK))
        });
        let steps = steps.collect::<Vec<_>>().join(",");
        format!("afterglow_sticks {steps}")
    }
}

struct Moment {
    time: f64,
    z: f64,
    velocity: DVec3,
    skis: DVec3,
    turned: [f64; 2],
}

impl Moment {
    fn of(s: &Snapshot) -> Self {
        Self {
            time: s.time - LEAD,
            z: s.com.z,
            velocity: s.velocity,
            skis: s.skis[0].pose.forward() + s.skis[1].pose.forward(),
            turned: s.trick.turned,
        }
    }

    fn told(&self, hill: &Slope) -> String {
        let jump = hill.flights.partition_point(|f| f.lip <= self.z);
        let lip = jump.checked_sub(1).map_or(0., |i| hill.flights[i].lip);
        let off = self.skis.with_y(0.).angle_between(self.velocity.with_y(0.));
        let [spin, flip] = self.turned.map(f64::to_degrees);
        format!(
            "seed={} music_s={:.3} jump={jump} past_lip_m={:.1} speed_mps={:.1} ski_deg={:.0} spin_deg={spin:.0} flip_deg={flip:.0}",
            hill.seed,
            self.time,
            self.z - lip,
            self.velocity.length(),
            off.to_degrees(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhythm::{Chart, Stage, decode::Song};
    use firn_sim::input::Buttons;

    #[test]
    fn a_landing_tells_the_turn_that_the_touch_has_cleared_and_what_the_sticks_did() {
        let song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 24000],
        };
        let (stage, _) = Stage::course(Chart::read(&song), 3.);
        let mut journal = Journal::new(&stage.hill);
        let mut s = stage.snap.clone();
        let steer = |v| InputFrame::from_axes(v, 0., 0., 0., Buttons::default());
        let start = s.time;
        for i in 0..=100 {
            s.time = start + f64::from(i) / 50.;
            let landed = i == 100;
            s.mode = if landed {
                SkierMode::Skiing
            } else {
                SkierMode::Airborne
            };
            s.trick.turned = if landed { [0.; 2] } else { [1.5, 0.] };
            s.events.clear();
            if landed {
                s.events.push(SimEvent::Landing { speed: 4. });
            }
            journal.tick(&stage.hill, &s, steer(if i < 50 { 0.52 } else { 0. }));
        }
        let [_, landing, sticks] = &journal.lines[..] else {
            panic!("{:#?}", journal.lines);
        };
        assert!(landing.contains(" spin_deg=86 flip_deg=0 "), "{landing}");
        assert_eq!(sticks, "afterglow_sticks 2.00:50/0/0/0,1.00:0/0/0/0");
    }
}
