//! A single-jump test starts 45 m above a lip at a fixed speed. Here the
//! skier has to build speed from the drop and carry it through all three.
use super::*;
use crate::leaps::{Leap, WAYS, Way, leaps, ride};
use firn_sim::{
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn, TICK},
    ski::SkiPreset,
    skier::{Grab, Landed},
    snapshot::{SimEvent, SkierMode},
    terrain::ContactKind,
    weather::presets,
};

pub(super) const BIG_AIR: usize = 13;
// Minimum speed, airtime and height on the first jump in a tuck.
const FIRST_TUCK: (f64, f64, f64) = (27., 4., 11.);

fn start_gate(w: &World) -> Spawn {
    let dp = &w.drop_points()[BIG_AIR];
    Spawn {
        x: dp.position.x,
        z: dp.position.z,
        heading: dp.facing.with_y(0.).normalize(),
        speed: 2.5,
    }
}

/// However often snow is laid, it has the fill once.
#[test]
fn the_first_landing_is_filled_once() {
    let mut w = World::build(mountain(HOME).unwrap()).unwrap();
    let gate = start_gate(&w);
    let landing = |w: &World| w.height(gate.x, gate.z + 136.);
    let weather = &presets()[2];
    w.apply_conditions(weather, &SnowTuning::default());
    let laid = landing(&w);
    w.apply_conditions(weather, &SnowTuning::default());
    assert_eq!(landing(&w), laid);
    w.grade_landing();
    assert!((landing(&w) - laid - 0.95).abs() < 0.0001);
}

pub(super) fn check_first_drop(w: &World, jump: &Leap, weather: &WeatherPreset) {
    // The ordinary 18 m/s fixture starts 69 m into the run. Keep it as
    // an underspeed control without requiring a fall on the short landing.
    let ski = SkiPreset::AllMountain;
    let short = jump.from;
    assert_eq!(short.speed, 18.);
    let slow = crate::leaps::leap(w, jump, short, WAYS[3], ski);
    println!("{} short approach: {slow:.5?}", jump.name);
    let (speed, air, _) = FIRST_TUCK;
    assert!(
        slow.speed < speed && slow.air > 0. && slow.air < air,
        "{slow:?}"
    );

    // Build speed from the actual drop. Require the same speed, flight
    // and clean landing as the first jump of a linked run.
    for way in [WAYS[0], WAYS[3]] {
        let mut sim = Sim::new(w, start_gate(w), Setup::in_weather(ski, weather));
        link_jumps(w, &mut sim, &[jump], way, 0., &weather.name).unwrap();
    }
}

#[test]
fn alderhorn_big_air() {
    let m = mountain(HOME).unwrap();
    let mut w = World::build(m).unwrap();
    // The menus use the bare mountain, before any snowpack is applied.
    assert!(
        w.miniature_file() == include_bytes!("../../../../data/mountains/alderhorn.map").as_slice(),
        "refresh the Alderhorn miniature after changing the park"
    );
    check_access(&w);
    let all = leaps(&w);
    let jumps: Vec<_> = all.iter().filter(|j| j.line == BIG_AIR).collect();
    assert_eq!(jumps.len(), 3);
    let mut failures = Vec::new();
    for index in [0, 1, 3, 6] {
        let weather = &presets()[index];
        w.apply_with_workers(weather, &SnowTuning::default(), 1);
        if index == 1 {
            let dp = &w.drop_points()[BIG_AIR];
            // On spring corn, a deep patch of cover used to end abruptly
            // under the skis on the first landing and send them airborne again.
            let pitch = |metres: i32| {
                let at = dp.position + dp.facing.with_y(0.).normalize() * f64::from(metres);
                atan(-w.surface(at.x, at.z).dhdz).to_degrees()
            };
            for d in (184..216).step_by(2) {
                let change = pitch(d + 2) - pitch(d);
                assert!(change.abs() < 1.5, "first landing at {d} m rolls {change}°");
            }
        }
        let start = start_gate(&w);
        let ski = if index == 6 {
            SkiPreset::FlatTail
        } else {
            SkiPreset::AllMountain
        };
        let setup = Setup::in_weather(ski, weather);
        let mut sim = Sim::new(&w, start, setup);
        // Make the moves with ordinary stick inputs on a fresh approach.
        // Hold through the first spin before tipping into the double.
        if matches!(index, 0 | 6) {
            for release in [4.2, 4.35] {
                first_turn(&w, &sim, jumps[0], [6, -2], release, |elapsed| {
                    if elapsed < 1.3 {
                        [1., 0.]
                    } else {
                        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
                        [diagonal, -diagonal]
                    }
                });
            }
        }
        if index == 6 {
            // Open earlier for the double than the 1080. Leave 0.2 s either
            // way to release the stick and still ride away in heavy snow.
            for offset in [-0.2, 0., 0.2] {
                first_turn(&w, &sim, jumps[0], [0, -2], 2.0 + offset, |_| [0., -1.]);
                first_turn(&w, &sim, jumps[0], [6, 0], 2.8 + offset, |_| [1., 0.]);
            }
        }
        // Include early and late flicks in the default weather.
        for way in WAYS {
            let offsets: &[f64] = if index == 0 && way.pop {
                &[0., -0.08, 0.08]
            } else {
                &[0.]
            };
            for &offset in offsets {
                let run = format!("{} {way:?} {offset:+.2}", weather.name);
                if let Err(reason) = link_jumps(&w, &mut sim, &jumps, way, offset, &run) {
                    failures.push(reason);
                } else if !run_out(&w, &mut sim, start.z + 850.) {
                    let s = sim.snapshot();
                    failures.push(format!("{run} ended {:?} at {:?}", s.mode, s.com));
                }
                restart(&w, &mut sim, start.z);
            }
        }
        if index == 0 {
            first_grab(&w, &mut sim, jumps[0]);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn link_jumps(
    w: &World,
    sim: &mut Sim,
    jumps: &[&Leap],
    way: Way,
    offset: f64,
    run: &str,
) -> Result<(), String> {
    let go = f64::from(u8::from(way.tuck));
    let began = sim.snapshot().time;
    for (index, jump) in jumps.iter().enumerate() {
        let mut at = None;
        let told = ride(w, jump, sim, |sim, past| {
            let s = sim.snapshot();
            if past >= 0. {
                at.get_or_insert(s.time - began);
            }
            let before = -past / s.velocity.z.max(1.);
            InputFrame::from_axes(0., 0., go, 0., Buttons::default())
                .with_body(way.body(before + offset), 0.)
        });
        println!("{run} {} at {at:.3?}: {told:.5?}", jump.name);
        // Get to a first trick quickly, with extra airtime for a tuck.
        let first = index == 0;
        let (speed, air, high) = match (first, way.tuck) {
            (true, true) => FIRST_TUCK,
            (true, false) => (21., 2.2, 5.),
            (false, true) => (30., 2.5, 6.),
            (false, false) => (14., 1., 2.),
        };
        if (first && at.is_none_or(|t| t > 8.))
            || told.speed < speed
            || told.air < air
            || told.high <= high
            || told.climb <= 1.
            || told.fell
            || told.share >= 0.98
        {
            return Err(format!("{run} {}: {told:?}", jump.name));
        }
    }
    Ok(())
}

fn check_access(w: &World) {
    let m = w.mountain();
    let d = &m.drops[BIG_AIR];
    assert_eq!(d.name, "Big Air");
    assert!(d.freestyle && d.is_groomed());
    let village = m
        .stations
        .iter()
        .find(|s| s.name == "Village Square")
        .unwrap();
    assert!(village.departures.contains(&BIG_AIR));
    assert!(
        w.finishes()
            .iter()
            .any(|g| g.label == village.name && g.finishes_drop(BIG_AIR))
    );

    // Include the long landings beyond the 70 m that mountain jumps clear.
    for (x, z) in m.route(BIG_AIR).take(880) {
        assert!(w.groomed(x, z), "bare patch at {x}, {z}");
        w.obstacles(x, z, 14., &mut |o| panic!("blocked at {z}: {o:?}"));
        w.contacts(x, z, 14., 0., &mut |c| {
            assert_ne!(c.kind, ContactKind::Barrier, "at {z}: {c:?}")
        });
    }
    let dp = &w.drop_points()[BIG_AIR];
    // The map offers a departure only when both walks fit nearby_lift.
    let (x, z) = village.at;
    let apron = DVec3::new(x, w.height(x, z), z);
    let ground = |p: DVec3| p.with_y(w.height(p.x, p.z));
    assert!(w.ropes().iter().any(|rope| {
        let low = ground(rope.posts[0]);
        let high = ground(*rope.posts.last().unwrap());
        high.y > low.y
            && (low - apron).with_y(0.).length() <= 110.
            && (low.y - apron.y).abs() <= 32.
            && high.distance(dp.position) <= 105.
    }));
}

// Let the fastest landing run out, then lap from the selected drop.
fn run_out(w: &World, sim: &mut Sim, end: f64) -> bool {
    for _ in 0..(15. / TICK) as usize {
        if sim.fall().is_some() || sim.snapshot().com.z >= end {
            break;
        }
        sim.step(w, &InputFrame::default());
    }
    let s = sim.snapshot();
    s.mode == SkierMode::Skiing && s.com.z >= end
}

fn restart(w: &World, sim: &mut Sim, start: f64) {
    let restart = InputFrame {
        buttons: Buttons::RESTART.with(Buttons::RUN_START),
        ..Default::default()
    };
    for _ in 0..(sim.falls.hold / TICK).ceil() as usize + 1 {
        sim.step(w, &restart);
        if (sim.here().z - start).abs() < 1. {
            return;
        }
    }
    panic!("restart missed Big Air");
}

// A beginner can glide off the first lip and hold a safety for 0.7 s.
fn first_grab(w: &World, sim: &mut Sim, jump: &Leap) {
    let mut lip = None;
    let mut result = None;
    let told = ride(w, jump, sim, |sim, past| {
        let s = sim.snapshot();
        for event in &s.events {
            if let SimEvent::Trick { trick, landed } = *event {
                result = Some((trick.grab, landed));
            }
        }
        if past >= 0. {
            let elapsed = s.time - *lip.get_or_insert(s.time);
            if (0.25..0.95).contains(&elapsed) {
                return InputFrame::default().with_body(-1., 0.);
            }
        }
        InputFrame::default()
    });
    println!("First safety {result:?}: {told:.5?}");
    assert!(
        !told.fell
            && matches!(
                result,
                Some((Some(Grab::Safety), Landed::Clean | Landed::Sketchy))
            )
    );
}

// Pop out of a tuck, turn with the left stick and open up before the catch.
// The event counts half turns for spins and full turns for flips. Keep skiing
// past the event so a late fall cannot pass as a landed trick.
fn first_turn(
    w: &World,
    start: &Sim,
    jump: &Leap,
    target: [i8; 2],
    release: f64,
    stick: impl Fn(f64) -> [f64; 2],
) {
    let mut sim = start.clone();
    let mut lip = None;
    let mut result = None;
    let way = Way {
        tuck: true,
        pop: true,
    };
    let told = ride(w, jump, &mut sim, |sim, past| {
        let s = sim.snapshot();
        for event in &s.events {
            if let SimEvent::Trick { trick, landed } = *event {
                result = Some(([trick.spins, trick.flips], landed));
            }
        }
        if past >= 0. {
            lip.get_or_insert(s.time);
        }
        let elapsed = lip.map_or(0., |t| s.time - t);
        let [spin, flip] = if (0.05..release).contains(&elapsed) {
            stick(elapsed)
        } else {
            [0., 0.]
        };
        let before = -past / s.velocity.z.max(1.);
        InputFrame::from_axes(spin, flip, 1., 0., Buttons::default())
            .with_body(way.body(before), 0.)
    });
    println!("Turns {target:?}, released at {release:.2}: {result:?}, {told:.3?}");
    assert!(
        !told.fell
            && told.share < 0.98
            && sim.snapshot().mode == SkierMode::Skiing
            && result == Some((target, Landed::Clean)),
        "{target:?}, released at {release}: {result:?}, {told:.3?}"
    );
}
