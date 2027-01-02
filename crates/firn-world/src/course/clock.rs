//! Times a run and watches the gates, tick by tick.

use super::Course;
use super::set::Gate;
use crate::finishes::{FALL_LASTS, FALL_REACH};
use firn_sim::math::hypot;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};

/// How a race goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    /// Not on the course, or fallen too far above the finish: nothing is timed.
    #[default]
    Off,
    /// Above the wand. The clock starts there.
    Ready,
    Racing,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Start,
    Passed(usize),
    Missed(usize),
    /// Which split, counted from 0.
    Split(usize),
    Finish,
}

/// One run down a course.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Race {
    pub state: State,
    /// Seconds since the start, without what missed gates cost.
    pub clock: f64,
    /// Gates missed so far, and the next one to pass.
    pub missed: usize,
    pub next: usize,
    /// Times at the splits so far, with penalties.
    pub splits: Vec<f64>,
    since: f64,
    /// Where the feet were a tick ago, how far down that is, and when.
    last: Option<((f64, f64), f64, f64)>,
    /// How far down the course a fall began that may still reach the finish, and when.
    fell: Option<(f64, f64)>,
}

/// A foot this far outside of a pole still counts: the skier leans over it, m.
const LENIENT: f64 = 0.25;

/// Whether the feet went through between the poles on the way from `a` to `b`.
fn through(gate: &Gate, a: (f64, f64), b: (f64, f64)) -> bool {
    let [p, q] = gate.poles;
    let (dx, dz) = (q.0 - p.0, q.1 - p.1);
    let beside = |(x, z): (f64, f64)| (x - p.0) * dz - (z - p.1) * dx;
    let (from, to) = (beside(a), beside(b));
    if from * to > 0.0 || from == to {
        return false;
    }
    let t = from / (from - to);
    let (x, z) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let length = hypot(dx, dz);
    let along = ((x - p.0) * dx + (z - p.1) * dz) / length;
    (-LENIENT..=length + LENIENT).contains(&along)
}

impl Race {
    /// The time that counts.
    pub fn time(&self, course: &Course) -> f64 {
        self.clock + self.missed as f64 * course.plan.penalty
    }

    /// Looks at the skier after a tick.
    pub fn look(&mut self, course: &Course, snap: &Snapshot, tell: &mut dyn FnMut(Event)) {
        let down = snap.mode == SkierMode::Crashed;
        // In a fall the body takes the gates and the finish.
        let feet = if down && self.state == State::Racing {
            snap.com
        } else {
            (snap.boots[0].p + snap.boots[1].p) * 0.5
        };
        let at = (feet.x, feet.z);
        // A new run from the menu starts its time over.
        let again = snap.events.iter().any(|e| matches!(e, SimEvent::Restart))
            || self.last.is_some_and(|l| snap.time < l.2);
        // Away from a mountain start, free skiing doesn't need to project
        // both boots onto every race line every millisecond.
        if (self.state == State::Off || again) && !course.near_start(at) {
            if self.last.is_some() {
                *self = Self::default();
            }
            return;
        }
        let near = if again {
            0.0
        } else {
            self.last.map_or(0.0, |l| l.1)
        };
        let (s, u) = course.way.find(at, near);
        let approaching = again || matches!(self.state, State::Off | State::Ready);
        if (approaching && (!course.near_start(at) || u.abs() > super::WAND))
            || u.abs() >= course.plan.half + 12.
            || s >= course.finish + super::RUNOUT
        {
            *self = Self::default();
            return;
        }
        let now = snap.time;
        let before = self.last.replace((at, s, now));
        // Above the wand, and not on the hill beside.
        let ready = s < course.start && u.abs() < course.plan.half;
        let Some((from, s_before, t_before)) = before.filter(|_| !again) else {
            *self = Self {
                last: self.last,
                state: if ready { State::Ready } else { State::Off },
                ..Self::default()
            };
            return;
        };
        if down && self.state == State::Racing {
            let (at, since) = *self.fell.get_or_insert((s_before, t_before));
            if course.finish - at > FALL_REACH || now - since > FALL_LASTS {
                self.state = State::Off;
            }
        } else if (down && self.state != State::Done) || self.fell.is_some() {
            // Nobody gets up and races on.
            if self.state != State::Done {
                self.state = State::Off;
            }
            self.fell = None;
        }
        if down && self.state != State::Racing {
            return;
        }
        // When the feet were at a line across the course.
        let crossed = |line: f64| {
            (s_before < line && s >= line)
                .then(|| t_before + (now - t_before) * (line - s_before) / (s - s_before))
        };
        if self.state != State::Racing {
            if ready && self.state != State::Ready {
                *self = Self {
                    last: self.last,
                    state: State::Ready,
                    ..Self::default()
                };
            }
            if self.state == State::Ready
                && let Some(t) = crossed(course.start)
            {
                self.state = State::Racing;
                self.since = t;
                tell(Event::Start);
            }
            return;
        }
        self.clock = now - self.since;
        while let Some(gate) = course.gates.get(self.next) {
            if through(gate, from, at) {
                tell(Event::Passed(self.next));
            } else if s > gate.end + 0.5 {
                self.missed += 1;
                tell(Event::Missed(self.next));
            } else {
                break;
            }
            self.next += 1;
        }
        if let Some(&line) = course.splits.get(self.splits.len())
            && let Some(t) = crossed(line)
        {
            self.splits
                .push(t - self.since + self.missed as f64 * course.plan.penalty);
            tell(Event::Split(self.splits.len() - 1));
        }
        if let Some(t) = crossed(course.finish) {
            self.clock = t - self.since;
            self.state = State::Done;
            tell(Event::Finish);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_metre_of_room_at_either_pole() {
        // Open gates run across the hill, flush gates down it.
        for flush in [false, true] {
            let point = |x, z| if flush { (z, x) } else { (x, z) };
            let gate = Gate {
                poles: [point(10., 5.), point(14., 5.)],
                at: 5.,
                end: 5.,
                side: [0., 4.],
                red: true,
            };
            // The feet cross a quarter of the way through the tick. Neither
            // the previous nor the current position tells which side they took.
            let crosses_at = |x| through(&gate, point(x - 0.5, 4.), point(x + 1.5, 8.));
            assert!(crosses_at(9.75));
            assert!(crosses_at(14.25));
            assert!(!crosses_at(9.749));
            assert!(!crosses_at(14.251));
            assert!(!through(&gate, point(12., 3.), point(12., 4.)));
            assert!(through(&gate, point(12., 4.), point(12., 5.)));
        }
    }

    #[test]
    fn mountain_clock_belongs_to_the_gate_and_stays_behind_at_the_runout() {
        for c in &crate::mountain(crate::HOME).unwrap().courses {
            let mut race = Race::default();
            let mut time = 0.;
            let mut visit = |s, side| {
                time += 0.1;
                let mut snap = Snapshot {
                    time,
                    ..Snapshot::default()
                };
                let (x, z) = c.way.at(s, side);
                for boot in &mut snap.boots {
                    boot.p.x = x;
                    boot.p.z = z;
                }
                race.look(c, &snap, &mut |_| {});
                race.state
            };
            assert_eq!(visit(-400., 0.), State::Off);
            let (x, z) = c.way.at(-400., 0.);
            assert!(!c.holds(x, z));
            assert_eq!(visit(0., 0.), State::Ready);
            assert_eq!(visit(1., c.plan.half + 1.), State::Off);
            assert_eq!(visit(c.start + 0.1, 0.), State::Off);
            assert_eq!(visit(0., 0.), State::Ready);
            assert_eq!(visit(c.start + 0.1, 0.), State::Racing);
            assert_eq!(visit(10., c.plan.half + 14.), State::Off);
            assert_eq!(visit(0., 0.), State::Ready);
            assert_eq!(visit(c.start + 0.1, 0.), State::Racing);
            assert_eq!(visit(c.finish + 1., 0.), State::Done);
            let out = c.finish + super::super::RUNOUT + 1.;
            assert_eq!(visit(out, 0.), State::Off);
            let (x, z) = c.way.at(out, 0.);
            assert!(!c.holds(x, z));
        }
    }

    #[test]
    fn a_fall_restart_or_rewind_needs_a_new_start_at_the_wand() {
        let course = &crate::home().courses[0];
        let frame = |s, side, time| {
            let mut snap = Snapshot {
                time,
                ..Snapshot::default()
            };
            let (x, z) = course.way.at(s, side);
            for boot in &mut snap.boots {
                boot.p.x = x;
                boot.p.z = z;
            }
            snap
        };
        let mut race = Race::default();
        let mut look = |snap: &Snapshot| {
            let mut event = None;
            race.look(course, snap, &mut |e| event = Some(e));
            (race.state, event)
        };
        let wand = course.start;
        // Arriving from beside the course at the wand cannot start the clock.
        assert_eq!(look(&frame(0., course.plan.half, 0.)), (State::Off, None));
        assert_eq!(look(&frame(wand, 0., 0.5)), (State::Off, None));

        let mut fall = frame(wand + 2., 0., 3.);
        fall.mode = SkierMode::Crashed;
        let mut pin = frame(wand + 2., 0., 3.);
        pin.events.push(SimEvent::Restart);
        let rewind = frame(wand + 2., 0., 0.);
        for stop in [fall, pin, rewind] {
            assert_eq!(look(&frame(wand - 1., 0., 1.)), (State::Ready, None));
            let racing = frame(wand, 0., 2.);
            assert_eq!(look(&racing), (State::Racing, Some(Event::Start)));
            assert_eq!(look(&racing), (State::Racing, None));
            assert_eq!(look(&stop), (State::Off, None));
            assert_eq!(look(&frame(wand + 3., 0., 4.)), (State::Off, None));
        }
    }

    /// A fall in the last stretch that slides over the line ends the race there, with
    /// the time at which the body crossed it. From farther up it ends without one.
    #[test]
    fn a_fall_in_the_last_stretch_takes_the_time_at_the_line() {
        let course = &crate::home().courses[0];
        let run = |from: f64, to: f64, speed: f64, up_at: f64| {
            let mut race = Race::default();
            let (mut s, mut time) = (course.start - 1., 0.);
            let mut finish = None;
            while s < to {
                let mut snap = Snapshot {
                    time,
                    ..Snapshot::default()
                };
                let (x, z) = course.way.at(s, 0.);
                let at = firn_sim::glam::DVec3::new(x, 0., z);
                // The boots trail uphill of the body.
                let (bx, bz) = course.way.at(s - 0.8, 0.);
                snap.com = at;
                let down = s >= from && s < up_at;
                if down {
                    snap.mode = SkierMode::Crashed;
                    for boot in &mut snap.boots {
                        (boot.p.x, boot.p.z) = (bx, bz);
                    }
                } else {
                    for boot in &mut snap.boots {
                        boot.p = at;
                    }
                }
                race.look(course, &snap, &mut |e| {
                    if e == Event::Finish {
                        finish = Some(s);
                    }
                });
                s += speed * 0.01;
                time += 0.01;
            }
            (finish, race)
        };
        let end = course.finish + 5.;
        let (_, upright) = run(f64::INFINITY, end, 20., f64::INFINITY);
        assert_eq!(upright.state, State::Done);
        for before in [0.1, 20., 55.] {
            let (finish, race) = run(course.finish - before, end, 20., f64::INFINITY);
            assert!((finish.unwrap() - course.finish).abs() < 0.5, "{before}");
            assert_eq!(race.state, State::Done);
            assert!((race.clock - upright.clock).abs() < 0.02, "{before}");
            assert_eq!(race.missed, upright.missed);
        }
        // From too far up, for too long, or on the feet again before the line.
        assert_eq!(run(course.finish - 65., end, 20., f64::INFINITY).0, None);
        assert_eq!(run(course.finish - 50., end, 7., f64::INFINITY).0, None);
        let up = course.finish - 10.;
        assert_eq!(run(course.finish - 50., end, 20., up).0, None);
    }
}
