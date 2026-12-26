//! The race courses: robots who make every gate, one who does not, and the clock.

use std::sync::{Arc, OnceLock};

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::sim::{Setup, Sim};
use firn_sim::skier::SkierTuning;
use firn_sim::terrain::Terrain;
use firn_world::course::clock::{Event, Race, State};
use firn_world::course::player::Player;
use firn_world::course::poles::Poles;
use firn_world::course::racer::{Racer, Told};
use firn_world::park::trial::share;
use firn_world::{Mountain, World, mountain};

fn hill() -> &'static World {
    static HILL: OnceLock<World> = OnceLock::new();
    HILL.get_or_init(|| World::build(mountain("clatter").unwrap()).unwrap())
}

/// Who pushes all the way, close to the poles, and who never pushes at all.
fn robots() -> [Racer; 2] {
    let fast = Racer {
        lead: 1.0,
        wide: 1.0,
        ..Racer::default()
    };
    let tidy = Racer { go: 0.0, ..fast };
    [fast, tidy]
}

fn race(robots: &[Racer], course: usize) -> Vec<Told> {
    let course = &hill().mountain().courses[course];
    share(robots, |r| r.ski(hill(), course))
}

#[test]
fn robots_make_every_gate_and_pushing_is_faster() {
    for (i, course) in hill().mountain().courses.iter().enumerate() {
        let told = race(&robots(), i);
        for t in &told {
            assert_eq!(t.fell, None, "{}", course.name);
            assert_eq!(t.missed, [0; 0], "{}", course.name);
            assert_eq!(t.race.splits.len(), course.splits.len());
            assert!(t.race.splits.is_sorted());
        }
        let [fast, tidy] = [0, 1].map(|k| told[k].time.expect("the finish"));
        println!("{}: {fast:.2} s, without a push {tidy:.2} s", course.name);
        assert!(fast > 25.0 && fast + 2.0 < tidy && tidy < 75.0);
    }
}

/// Somebody with a pad, full stick from side to side and a quarter of a second
/// late, gets down both courses at a good speed, misses a gate now and then, and
/// has a clean run sometimes.
#[test]
fn a_player_gets_down_and_misses_a_gate_when_late() {
    const RUNS: u64 = 12;
    let all: Vec<_> = (0..RUNS)
        .map(|run| Player {
            run,
            ..Player::default()
        })
        .collect();
    let courses = &hill().mountain().courses;
    for (course, kmh) in courses.iter().zip([48.0..57.0, 55.0..66.0]) {
        let told = share(&all, |p| p.ski(hill(), course));
        let missed: usize = told.iter().map(|t| t.missed.len()).sum();
        let clean = told.iter().filter(|t| t.missed.is_empty()).count();
        let speeds: Vec<f64> = told.iter().flat_map(|t| &t.speeds).copied().collect();
        let speed = speeds.iter().sum::<f64>() / speeds.len() as f64 * 3.6;
        println!(
            "{}: {missed} missed in {RUNS} runs, {clean} clean, {speed:.0} km/h",
            course.name
        );
        assert!(told.iter().all(|t| t.time.is_some()), "{}", course.name);
        assert!((1..=3 * RUNS as usize).contains(&missed) && clean > 0);
        assert!(kmh.contains(&speed), "{speed} km/h");
    }
}

/// Going straight past gates costs more than it saves.
#[test]
fn a_missed_gate_is_counted_and_never_pays() {
    let [fast, _] = robots();
    for (i, course) in hill().mountain().courses.iter().enumerate() {
        let last = course.gates.len();
        let skips = [(0, 0), (2, 1), (last / 2, 3), (last - 4, 4)];
        let told = race(&skips.map(|skip| Racer { skip, ..fast }), i);
        let clean = told[0].time.unwrap();
        for ((from, count), t) in skips.into_iter().zip(&told).skip(1) {
            let left_out = (from + 1..=from + count).filter(|n| t.missed.contains(n));
            assert!(left_out.count() > 0, "{}: {:?}", course.name, t.missed);
            assert_eq!(t.race.missed, t.missed.len());
            let time = t.time.unwrap();
            let cost = t.missed.len() as f64 * course.plan.penalty;
            assert!((time - t.race.clock - cost).abs() < 1e-9);
            println!("{}: {:?} missed, {time:.2} s", course.name, t.missed);
            assert!(time > clean + 0.5, "{time} after {clean}");
        }
    }
}

#[test]
fn holding_restart_arms_the_clock_again() {
    let course = &hill().mountain().courses[0];
    let setup = Setup::default();
    let mut sim = Sim::with_tuning(hill(), course.spawn(), setup, SkierTuning::default());
    let (mut race, mut near) = (Race::default(), 0.0);
    let mut told = Vec::new();
    let mut go = |sim: &mut Sim, race: &mut Race, seconds: f64, held: bool| {
        for _ in 0..(seconds * 1000.0) as usize {
            let input = if held {
                InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::RESTART)
            } else {
                robots()[0].input(course, sim.snapshot(), &mut near)
            };
            sim.step(hill(), &input);
            race.look(course, sim.snapshot(), &mut |e| told.push(e));
            if held && race.state == State::Ready {
                return;
            }
        }
    };
    go(&mut sim, &mut race, 0.2, false);
    assert_eq!((race.state, race.clock), (State::Ready, 0.0));
    go(&mut sim, &mut race, 9.0, false);
    assert_eq!(race.state, State::Racing);
    assert!(race.next > 1 && race.clock > 5.0);
    let before = sim.snapshot().time;
    go(&mut sim, &mut race, 1.0, true);
    assert_eq!((race.state, race.clock, race.next), (State::Ready, 0.0, 0));
    assert!(sim.snapshot().time - before < 1.0);
    let at = sim.snapshot().com;
    let start = course.spawn();
    assert!((at.x - start.x).hypot(at.z - start.z) < 1.0);
    go(&mut sim, &mut race, 5.0, false);
    assert_eq!(race.state, State::Racing);
    assert!((2.0..5.0).contains(&race.clock));
    assert_eq!(told.iter().filter(|e| **e == Event::Start).count(), 2);
}

#[test]
fn a_new_run_from_the_menu_stops_the_old_clock() {
    let course = &hill().mountain().courses[1];
    let run = || {
        let (setup, tuning) = (Setup::default(), SkierTuning::default());
        Sim::with_tuning(hill(), course.spawn(), setup, tuning)
    };
    let (mut race, mut near) = (Race::default(), 0.0);
    let mut sim = run();
    for _ in 0..6000 {
        let input = robots()[0].input(course, sim.snapshot(), &mut near);
        sim.step(hill(), &input);
        race.look(course, sim.snapshot(), &mut |_| {});
    }
    assert_eq!(race.state, State::Racing);
    let mut sim = run();
    sim.step(hill(), &InputFrame::default());
    race.look(course, sim.snapshot(), &mut |_| {});
    assert_eq!((race.state, race.clock, race.next), (State::Ready, 0.0, 0));
}

/// Poles go over when a skier hits them and stand up again.
#[test]
fn poles_bend_and_spring_back() {
    let course = &hill().mountain().courses[0];
    let mut poles = Poles::new(hill());
    let all: usize = hill()
        .mountain()
        .courses
        .iter()
        .map(|c| c.gates.len())
        .sum();
    assert_eq!(poles.all.len(), 2 * all);
    let setup = Setup::default();
    let mut sim = Sim::with_tuning(hill(), course.spawn(), setup, SkierTuning::default());
    // Straight at the turning poles.
    let racer = Racer {
        wide: 1.0,
        ..robots()[0]
    };
    let (mut near, mut knocks, mut most) = (0.0, 0, 0.0f64);
    let mut last = sim.snapshot().clone();
    for tick in 1..=16_000 {
        let input = racer.input(course, sim.snapshot(), &mut near);
        sim.step(hill(), &input);
        if tick % 16 == 0 {
            let now = sim.snapshot().clone();
            poles.follow(&last, &now, &mut |k| {
                assert!((2.0..40.0).contains(&k.speed));
                knocks += 1;
            });
            last = now;
            most = poles
                .all
                .iter()
                .map(|p| p.lean.length())
                .fold(most, f64::max);
        }
    }
    println!("{knocks} hits, farthest over {most:.2} rad");
    assert!(sim.fall().is_none());
    assert!(knocks > 2 && most > 0.8 && most < 1.6);
    // Those far behind stand still and straight again.
    let first = poles.all.iter().take(4);
    assert!(first.into_iter().all(|p| p.lean.length() < 0.01));
}

#[test]
fn gates_stand_on_the_piste_with_nothing_in_the_way() {
    for course in &hill().mountain().courses {
        for (gate, (x, z), _) in course.poles() {
            assert!(hill().groomed(x, z), "{} m down", gate.at);
        }
        for s in 0..course.finish as usize + 40 {
            let (x, z) = course.way.at(s as f64, course.line.at(s as f64).0);
            hill().obstacles(x, z, 6.0, &mut |o| panic!("{o:?} on {}", course.name));
        }
        // The way through a gate down the hill is open to the eye from above it.
        for gate in course.gates.iter().filter(|g| g.end > g.at) {
            assert!((gate.side[0] - gate.side[1]).abs() > 1.5, "{} m", gate.at);
        }
        // Red and blue in turn, and every gate below the one before.
        for pair in course.gates.windows(2) {
            assert!(pair[0].red != pair[1].red && pair[0].end < pair[1].at);
        }
    }
}

#[test]
fn mistakes_in_a_course_are_named() {
    let text = include_str!("../../../../data/mountains/clatter.ron");
    let error = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        let text = text.replacen(from, to, 1);
        Mountain::parse("race", &text, &[]).err().expect(to)
    };
    assert!(error("drop: 1, style", "drop: 7, style").contains("no drop"));
    assert!(error("count: 6, step: 21", "count: 60, step: 21").contains("needs"));
    assert!(error("swing: 2.2", "swing: 35").contains("gate 1"));
    assert!(error("splits: [9, 19]", "splits: [9, 79]").contains("split"));
}

/// Best times are kept for the gates they were skied through.
#[test]
fn a_moved_gate_changes_the_key() {
    let text = include_str!("../../../../data/mountains/clatter.ron");
    let key = |text: &str| Mountain::parse("race", text, &[]).unwrap().courses[0].key;
    let same = text.replace("tagline: \"Slalom.", "tagline: \"Still.");
    assert_eq!(key(text), key(&same));
    assert_ne!(
        key(text),
        key(&text.replacen("swing: 2.2", "swing: 2.3", 1))
    );
}

/// Courses do not change the ground: only their place's own file does.
#[test]
fn other_places_have_no_courses() {
    let racing: Vec<_> = (firn_world::mountains().iter())
        .filter(|m: &&Arc<Mountain>| !m.courses.is_empty())
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(racing, ["clatter"]);
}
