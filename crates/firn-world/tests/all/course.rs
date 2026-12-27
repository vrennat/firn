//! Clock and gate geometry. The game race test skis a real course.
use firn_sim::snapshot::{SkierMode, Snapshot};
use firn_sim::terrain::Terrain;
use firn_world::course::clock::{Event, Race, State};
use firn_world::{Mountain, World, mountain};

/// Run the same boots through the first gate and outside its poles.
/// Crossing the finish then restarting must leave a clean clock.
#[test]
fn a_missed_gate_is_counted_and_never_pays() {
    for course in &mountain("clatter").unwrap().courses {
        let first = &course.gates[0];
        let mut race = Race::default();
        // Ski at 15 m/s, once crossing lines between ticks and once on the metre.
        for (miss, stride, offset) in [(true, 2., 0.5), (false, 1., 0.)] {
            let mut snap = Snapshot::default();
            let (mut gates, mut splits) = (0, 0);
            let elapsed = |s: f64| (s - course.start) / 15.;
            for tick in 0..=((course.finish / stride).ceil() as usize + 1) {
                let s = tick as f64 * stride + offset;
                let side = if miss && (s - first.at).abs() < 3. {
                    first.side[0].max(first.side[1]) + 2.
                } else {
                    course.line.at(s).0
                };
                let (x, z) = course.way.at(s, side);
                for boot in &mut snap.boots {
                    boot.p.x = x;
                    boot.p.z = z;
                }
                snap.time = 7. + s / 15.;
                race.look(course, &snap, &mut |event| match event {
                    Event::Passed(i) | Event::Missed(i) => {
                        assert_eq!(i, gates);
                        assert_eq!(event == Event::Missed(i), miss && i == 0);
                        if miss && i == 0 {
                            assert!(s > first.end + 0.5, "still within half a metre of the pole");
                        }
                        gates += 1;
                    }
                    Event::Split(i) => {
                        assert_eq!(i, splits);
                        splits += 1;
                    }
                    Event::Start | Event::Finish => {}
                });
                if tick == 0 {
                    assert_eq!((race.state, race.clock, race.next), (State::Ready, 0., 0));
                } else if s >= first.at && s < course.finish {
                    assert!((race.clock - elapsed(s)).abs() < 1e-9);
                }
            }
            assert_eq!(race.state, State::Done, "{}", course.name);
            assert_eq!((gates, splits), (course.gates.len(), course.splits.len()));
            assert_eq!(race.missed, usize::from(miss), "{}", course.name);
            assert_eq!(race.splits.len(), course.splits.len());
            assert!(race.splits.is_sorted());
            let cost = race.missed as f64 * course.plan.penalty;
            for (&time, &line) in race.splits.iter().zip(&course.splits) {
                assert!((time - elapsed(line) - cost).abs() < 1e-9);
            }
            assert!((race.clock - elapsed(course.finish)).abs() < 1e-9);
            assert!((race.time(course) - race.clock - cost).abs() < 1e-9);

            // A fall in the runout cannot cancel a finish.
            snap.time += 1.;
            snap.mode = SkierMode::Crashed;
            race.look(course, &snap, &mut |e| panic!("{e:?} after the finish"));
            assert_eq!(race.state, State::Done);
        }
    }
}

#[test]
fn gates_stand_on_the_piste_with_nothing_in_the_way() {
    let hill = World::build(mountain("clatter").unwrap()).unwrap();
    for course in &hill.mountain().courses {
        for (gate, (x, z), _) in course.poles() {
            assert!(hill.groomed(x, z), "{} m down", gate.at);
        }
        for s in 0..course.finish as usize + 40 {
            let (x, z) = course.way.at(s as f64, course.line.at(s as f64).0);
            hill.obstacles(x, z, 6.0, &mut |o| panic!("{o:?} on {}", course.name));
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
    let last = mountain("clatter").unwrap().courses[0].gates.len();
    let splits = |a, b| format!("splits: [{a}, {b}]");
    let original = splits(9, 19);
    let extremes = text.replacen(&original, &splits(1, last - 1), 1);
    Mountain::parse("race", &extremes, &[]).unwrap();
    for (a, b) in [(0, 19), (9, 9), (19, 9), (9, last), (9, 79)] {
        let err = error(&original, &splits(a, b));
        assert!(err.contains("split"), "{a}, {b}: {err}");
    }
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
