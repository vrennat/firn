//! A day at the races: watches the skier on the courses of a place, keeps the best
//! run and moves the poles. Places without a course have none of it.

use crate::ride::Ride;
use firn_sim::snapshot::Snapshot;
use firn_world::course::clock::{Event, Race, State};
use firn_world::course::poles::{Knock, Poles};
use firn_world::{Mountain, course::Course};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The best run down a course, as it is kept on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Best {
    /// Which gates it was skied through. Times from before a gate moved do not count.
    pub key: u64,
    pub time: f64,
    pub splits: Vec<f64>,
    pub missed: usize,
}

/// The best run of every course, by the id of the course.
pub type Bests = BTreeMap<String, Best>;

/// Something to show for a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    /// Number of a missed gate, counted from 1.
    Missed(usize),
    /// Seconds behind the best run at a split, less than 0 ahead of it.
    Split(f64),
}

/// How a finished run went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Result {
    pub time: f64,
    pub missed: usize,
    /// Seconds behind the best run before this one, if there was one.
    pub behind: Option<f64>,
}

/// How long a note stays, s.
const NOTE: f64 = 2.2;

#[derive(Default)]
pub struct RaceDay {
    ground: u64,
    place: Option<Arc<Mountain>>,
    races: Vec<Race>,
    pub poles: Poles,
    note: Option<(Note, f64)>,
    result: Option<Result>,
    knocks: Vec<Knock>,
    now: f64,
}

impl RaceDay {
    /// Goes to the courses of the hill about to be skied.
    pub fn place(&mut self, ride: &Ride) {
        if self.ground == ride.ground() {
            return;
        }
        *self = Self {
            ground: ride.ground(),
            ..Self::default()
        };
        if let Some(world) = ride.hill.world()
            && !world.mountain().courses.is_empty()
        {
            self.races = vec![Race::default(); world.mountain().courses.len()];
            self.poles = Poles::new(world);
            self.place = Some(world.mountain().clone());
        }
    }

    /// Looks at the skier after every tick of the simulation. Runs count when a
    /// player skis them. Tells whether there is a new best run to keep.
    pub fn look(&mut self, snap: &Snapshot, counts: bool, bests: &mut Bests) -> bool {
        let Some(place) = &self.place else {
            return false;
        };
        self.now = snap.time;
        let mut better = false;
        for (course, race) in place.courses.iter().zip(&mut self.races) {
            let old = bests.get(&course.id).filter(|b| b.key == course.key);
            let previous = race.state;
            let mut told: [Option<Event>; 4] = [None; 4];
            race.look(course, snap, &mut |event| {
                if let Some(free) = told.iter_mut().find(|t| t.is_none()) {
                    *free = Some(event);
                }
            });
            for event in told.into_iter().flatten() {
                let note = match event {
                    Event::Missed(gate) => Note::Missed(gate + 1),
                    Event::Split(i) => {
                        let best = old.and_then(|b| b.splits.get(i));
                        let Some(best) = best else { continue };
                        Note::Split(race.splits[i] - best)
                    }
                    Event::Finish => {
                        let time = race.time(course);
                        let result = Result {
                            time,
                            missed: race.missed,
                            behind: old.map(|b| time - b.time),
                        };
                        self.result = Some(result);
                        better = counts && result.behind.is_none_or(|d| d < 0.0);
                        continue;
                    }
                    Event::Start | Event::Passed(_) => continue,
                };
                self.note = Some((note, snap.time));
            }
            if (matches!(race.state, State::Ready | State::Racing) && race.clock == 0.0)
                || (previous != State::Off && race.state == State::Off)
            {
                (self.note, self.result) = (None, None);
            }
            if better {
                let best = Best {
                    key: course.key,
                    time: race.time(course),
                    splits: race.splits.clone(),
                    missed: race.missed,
                };
                bests.insert(course.id.clone(), best);
                return true;
            }
        }
        false
    }

    /// Moves the poles from one drawn moment to the next.
    pub fn follow(&mut self, before: &Snapshot, now: &Snapshot) {
        let knocks = &mut self.knocks;
        self.poles.follow(before, now, &mut |k| knocks.push(k));
    }

    pub fn take_knocks(&mut self) -> Vec<Knock> {
        std::mem::take(&mut self.knocks)
    }

    /// The course the skier is on, if any.
    pub fn on(&self) -> Option<(&Course, &Race)> {
        let courses = &self.place.as_ref()?.courses;
        (courses.iter().zip(&self.races)).find(|(_, race)| race.state != State::Off)
    }

    pub fn note(&self) -> Option<Note> {
        let (note, at) = self.note?;
        (self.now - at < NOTE).then_some(note)
    }

    /// How the last run went, from the finish until the next one starts.
    pub fn result(&self) -> Option<Result> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::drop_spawn;
    use crate::settings::UserSettings;
    use firn_sim::{sim::Setup, skier::SkierTuning};
    use firn_world::course::racer::Racer;
    use firn_world::{HOME, World, mountain};

    fn ride(drop: usize) -> Ride {
        let world = World::build(mountain(HOME).unwrap()).unwrap();
        let spawn = drop_spawn(&world, drop).unwrap();
        let (skier, snow) = (SkierTuning::default(), Default::default());
        Ride::real_mountain(world, spawn, Setup::default(), skier, snow)
    }

    #[test]
    fn the_clock_is_of_the_course_you_are_on_and_keeps_the_best_run() {
        let mut bests = Bests::new();
        let mut day = RaceDay::default();
        // Ski once. The clock only needs the feet, mode and time to compare
        // this run to a faster pass on the same line.
        let mut ride = ride(10);
        day.place(&ride);
        let robot = Racer {
            lead: 1.,
            wide: 1.,
            ..Racer::default()
        };
        let place = day.place.clone().unwrap();
        let mut last = ride.snapshot().clone();
        let mut near = 0.;
        let mut ticks = Vec::new();
        for _ in 0..60 * 160 {
            let input = robot.input(&place.courses[1], &last, &mut near);
            let now = ride.advance_observed(1. / 60., input, |tick| {
                ticks.push((tick.time, tick.boots, tick.mode));
                // A run played back from a file does not count.
                assert!(!day.look(tick, false, &mut bests));
            });
            day.follow(&last, &now);
            last = now;
            if day.result().is_some() {
                break;
            }
            if let Some((course, _)) = day.on() {
                assert_eq!(course.plan.drop, 10, "the clock of the other course");
            }
        }
        let race = |day: &mut RaceDay, scale: f64, bests: &mut Bests| {
            let mut snap = Snapshot::default();
            let mut kept = false;
            for &(time, boots, mode) in &ticks {
                snap.time = time * scale;
                snap.boots = boots;
                snap.mode = mode;
                kept |= day.look(&snap, true, bests);
            }
            kept
        };
        assert!(day.result().is_some(), "stopped at {:?}", last.com);
        assert!(bests.is_empty() && day.result().unwrap().behind.is_none());
        assert!(!day.take_knocks().is_empty());
        assert!(race(&mut day, 1., &mut bests));
        assert!(race(&mut day, 0.9, &mut bests));
        let best = bests["alderhorn/pendulum"].clone();
        assert!(day.result().unwrap().behind.unwrap() < -1.0);
        assert!(!race(&mut day, 1., &mut bests));
        assert!(day.result().unwrap().behind.unwrap() > 1.0);
        assert_eq!(bests["alderhorn/pendulum"], best);
        assert_eq!((bests.len(), best.splits.len()), (1, 2));
        // It stays on disk, and is not used once a gate has moved.
        let mut settings = UserSettings {
            bests: bests.clone(),
            ..UserSettings::default()
        };
        let text = settings.to_ron().unwrap();
        assert_eq!(UserSettings::from_ron_recover(&text).bests, bests);
        settings.bests.get_mut("alderhorn/pendulum").unwrap().key ^= 1;
        assert!(race(&mut day, 1., &mut settings.bests));
        assert!(settings.bests["alderhorn/pendulum"].time > best.time + 1.0);
        // Nothing is counted on other hills.
        day.place(&Ride::new(firn_sim::test_hill::Lane::Groomed));
        assert!(day.on().is_none() && day.poles.all.is_empty());
    }
}
