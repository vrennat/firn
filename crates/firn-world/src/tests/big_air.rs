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

const BIG_AIR: usize = 13;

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
        let dp = &w.drop_points()[BIG_AIR];
        let start = Spawn {
            x: dp.position.x,
            z: dp.position.z,
            heading: dp.facing.with_y(0.).normalize(),
            speed: 2.5,
        };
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
            (true, true) => (27., 4., 11.),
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
        rope.kind == crate::scenery::LiftKind::Gondola
            && high.y > low.y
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
