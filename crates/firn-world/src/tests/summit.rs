//! The two sides of the horn share a gondola and a finish at Bell House.
use super::*;
use crate::scenery::LiftKind;
use firn_sim::{
    pilot::{Pilot, Plan, ski},
    sim::{Setup, Sim, TICK},
    ski::SkiPreset,
    weather::presets,
};

const KEYHOLE: usize = 14;
const UNDERTOW: usize = 15;

#[test]
fn alderhorn_summit_lines() {
    let m = mountain(HOME).unwrap();
    let mut w = World::build(m).unwrap();
    let west = m.route(KEYHOLE).nth(499).unwrap();
    let east = m.route(UNDERTOW).nth(499).unwrap();
    assert!(
        east.0 - west.0 > 180.,
        "the lines should split around the horn"
    );

    let days = presets();
    for weather in [&days[0], &days[3]] {
        w.apply_with_workers(weather, &SnowTuning::default(), 1);
        let setup = Setup::in_weather(SkiPreset::AllMountain, weather);
        for i in [KEYHOLE, UNDERTOW] {
            let route: Vec<_> = m.route(i).collect();
            check_roll_in(&w, i);
            check_graded(&w, i);
            check_face(&w, i, &route);
            check_start(&w, i, setup);
            check_return(&w, i, setup, &route);
        }
    }
}

// Measure sustained pitch along the suggested line, excluding the steep banks.
fn check_face(w: &World, i: usize, route: &[(f64, f64)]) {
    let d = &w.drop_points()[i];
    let name = &d.name;
    assert!(!w.mountain().drops[i].is_groomed());
    let y: Vec<_> = route.iter().map(|&(x, z)| w.height(x, z)).collect();
    assert!(d.position.y - y.last().unwrap() > 900., "{name}");
    let mut steep = 0;
    for (k, span) in y.windows(21).enumerate() {
        let pitch = atan((span[0] - span[20]) / 20.).to_degrees();
        assert!((1. ..56.).contains(&pitch), "{name} at {k} m: {pitch}°");
        if k < 650 && pitch > 45. {
            steep += 1;
        }
    }
    assert!(steep >= 200, "{name}: only {steep} m above 45°");
}

fn check_start(w: &World, i: usize, setup: Setup) {
    let d = &w.drop_points()[i];
    let start = Spawn {
        x: d.position.x,
        z: d.position.z,
        heading: d.facing.with_y(0.).normalize(),
        speed: 2.5,
    };
    let mut sim = Sim::new(w, start, setup);
    let glide = ski(&mut sim, w, &mut Pilot::new(Plan::Glide, 2), 4.);
    assert!(
        sim.fall().is_none() && glide.speed > 12.,
        "{}: {glide:?}",
        d.name
    );
}

fn check_return(w: &World, i: usize, setup: Setup, route: &[(f64, f64)]) {
    let d = &w.drop_points()[i];
    let bell = w
        .mountain()
        .stations
        .iter()
        .find(|s| s.name == "Bell House")
        .unwrap();
    let goal = w.finishes().iter().find(|g| g.finishes_drop(i)).unwrap();
    assert_eq!(goal.label, bell.name);
    assert!(bell.departures.contains(&i));

    // The last waypoint is uphill of the arch. Carry speed from the last turn.
    let (x, z) = route[route.len() - 25];
    let approach = Spawn {
        x,
        z,
        speed: 12.,
        heading: DVec3::new(goal.center.x - x, 0., goal.center.z - z).normalize(),
    };
    let mut sim = Sim::new(w, approach, setup);
    let mut crossed = false;
    for _ in 0..(5. / TICK) as usize {
        let was = sim.snapshot().com;
        sim.step(w, &Default::default());
        assert!(sim.fall().is_none(), "{} fell on the apron", d.name);
        crossed |= goal.crossed(was, sim.snapshot().com);
    }
    assert!(crossed, "{} missed Bell House", d.name);

    // Match nearby_lift for a lap and a transfer from the village.
    let ground = |p: DVec3| p.with_y(w.height(p.x, p.z));
    let arrivals = [goal.center, w.drop_points()[0].position];
    assert!(
        w.ropes().iter().any(|rope| {
            let bottom = ground(rope.posts[0]);
            let top = ground(*rope.posts.last().unwrap());
            rope.kind == LiftKind::Gondola
                && top.y > bottom.y
                && top.distance(d.position) <= 105.
                && arrivals.iter().all(|&p| {
                    (p - bottom).with_y(0.).length() <= 110. && (p.y - bottom.y).abs() <= 32.
                })
        }),
        "{} has no lift",
        d.name
    );
}
