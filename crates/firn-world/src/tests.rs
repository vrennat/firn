use super::*;
use firn_sim::{
    math::{Pcg32, atan},
    snow::{SnowPreset, SnowTuning},
    weather::{BasePack, WeatherPreset},
};
use std::sync::OnceLock;

/// The first mountain in winter.
fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut w = World::build(&mountains()[0]).unwrap();
        w.apply_with_workers(&winter(), &SnowTuning::default(), 1);
        w
    })
}

#[test]
fn continuous_gradient_and_snow() {
    let w = world();
    // A pit traps a slow skier even if both sides of a seam agree.
    let n = w.posts();
    for k in (n + 1..n * (n - 1)).step_by(97) {
        if !k.is_multiple_of(n) && k % n != n - 1 {
            assert_ne!(generate::downstream(w.ground(), n, k).0, k, "pit at {k}");
        }
    }
    let mut rng = Pcg32::new(4, 41);
    let mut p = ContactProfile::default();
    let e = 1e-5;
    for i in 0..1000 {
        let mut x = rng.range(2., 3198.);
        let mut z = rng.range(2., 3198.);
        if i % 2 == 0 {
            x = x.round()
        }
        if i % 3 == 0 {
            z = z.round()
        }
        if i < 4 {
            x = if i % 2 == 0 { 0. } else { 3200. };
            z = if i < 2 { 0. } else { 3200. };
        }
        let s = w.surface(x, z);
        for (dx, dz, g) in [(e, 0., s.dhdx), (0., e, s.dhdz)] {
            let a = w.surface(x - dx, z - dz);
            let b = w.surface(x + dx, z + dz);
            assert!(
                ((b.height - a.height) / (2. * e) - g).abs() < 0.0001,
                "{x},{z}"
            );
            assert!((a.normal() - b.normal()).length() < 0.0003, "seam {x},{z}");
        }
        w.profile(x, z, &mut p);
        assert_eq!(p.surface, w.appearance(x, z));
        assert!((p.depth - p.surface.depth as f64).abs() < 1e-5);
    }
}

#[test]
fn deterministic_static_cache() {
    let w = scenery::built(&park());
    let mut bytes = w.to_bytes();
    let m = w.mountain();
    assert!(World::build(m).unwrap().to_bytes() == bytes);
    let loaded = World::from_bytes(m, &bytes).unwrap();
    assert!(loaded.to_bytes() == bytes);
    assert_eq!(w.trees(), loaded.trees());
    assert_eq!(w.rocks(), loaded.rocks());
    assert_eq!(w.land(3., 320.).slope, loaded.land(3., 320.).slope);
    for n in [0, 9, 150, bytes.len() - 1] {
        assert!(World::from_bytes(m, &bytes[..n]).is_err())
    }
    bytes[9999] ^= 1;
    assert!(World::from_bytes(m, &bytes).is_err());
}

fn winter() -> WeatherPreset {
    WeatherPreset {
        name: "Winter".into(),
        summary: String::new(),
        seed: 3,
        base: vec![BasePack {
            from_elevation: 0.,
            layers: SnowPreset::SettledPowder.column(1.5).layers,
        }],
        hours: vec![],
        reference_elevation: 2000.,
        latitude: 46.,
        day_of_year: 32,
        run_hour: 12.,
        sky: Default::default(),
    }
}

#[test]
fn scheduling_preserves_snow() {
    let mut w = World::build(&park()).unwrap();
    w.apply_with_workers(&winter(), &SnowTuning::default(), 1);
    let serial = std::mem::replace(&mut w.snow, snow::Snow::bare(1, &SnowTuning::default()));
    let grid = std::mem::take(&mut w.grid);
    w.grid.resize(grid.len(), Sample::default());
    w.apply_with_workers(&winter(), &SnowTuning::default(), 4);
    assert!(w.snow == serial);
    for (p, q) in w.grid.iter().zip(grid) {
        assert_eq!(p.y.to_bits(), q.y.to_bits());
        assert_eq!(p.amplitude.to_bits(), q.amplitude.to_bits())
    }
}

/// Ridges speed the wind up, lee slopes and trees shelter from it, and nowhere does it
/// change so fast over the ground that a skier would feel a step.
#[test]
fn the_land_shapes_the_wind() {
    let w = world();
    let from = 5.;
    let size = w.mountain().size as f64;
    let at = |i: usize| size * (0.1 + 0.8 * (i as f64 * 0.754_877_666_2).fract());
    let mut seen = [[0., 0.]; 3];
    for i in 0..20_000 {
        let (x, z) = (at(i), at(i * 7 + 3));
        let open = w.openness(x, z, from);
        assert!((0.15..=1.36).contains(&open), "{open} at {x} {z}");
        let step = (w.openness(x + 0.5, z, from) - open).abs();
        assert!(step < 0.12, "{step} within half a metre at {x} {z}");
        let land = w.land(x, z);
        let bearing = (from * 8. / std::f64::consts::TAU).round() as usize % 8;
        let sort = match (land.exposure[bearing], land.tree_density) {
            (_, trees) if trees > 0.5 => 0,
            (..-60, trees) if trees < 0.05 => 1,
            (60.., trees) if trees < 0.05 => 2,
            _ => continue,
        };
        seen[sort][0] += open;
        seen[sort][1] += 1.;
    }
    let [wood, lee, ridge] = seen.map(|[sum, n]| {
        assert!(n > 20., "only {n} places");
        sum / n
    });
    assert!(
        wood < 0.75 && lee < 0.8 && ridge > 1.15,
        "{wood} {lee} {ridge}"
    );
}
/// A small park on stored ground, unlike the first mountain in every way the
/// format allows. It is not in the game.
const PARK: &str = r#"(
    name: "Dummy Park",
    about: "A plain slope to the west",
    credit: "Drawn by a test",
    kind: Park,
    size: 640,
    heights: (900, 1100),
    seed: 5,
    sun: 90,
    trees: (full: 1040, none: 1060, density: 0.5),
    ground: Stored((rain: 0, slides: 0)),
    relief: Some((detail: 0.1, ridge: 0, rock: 0)),
    drops: [
        (name: "West", note: "Groomed", at: (560, 320), line: [(400, 330), (60, 320)],
         run: Some((width: 20, bank: 0, even: 20, groomed: true))),
        (name: "Back", note: "Uphill on the map", at: (500, 560), line: [(300, 500), (60, 80)]),
    ],
    ways: [(path: [(480, 120), (320, 60), (80, 60)], run: (width: 8, bank: 0, even: 10, clear: Some(30)))],
    jumps: [(line: 0, at: 200, side: 0, width: 6, height: 2, ramp: 15, lip: Kicker)],
)"#;

/// Heights that fall evenly from the east side to the west side.
fn slope(side: usize) -> Vec<u8> {
    (0..side * side)
        .flat_map(|k| ((k % side * 65535 / (side - 1)) as u16).to_le_bytes())
        .collect()
}

fn park() -> Arc<Mountain> {
    Arc::new(Mountain::parse("dummy", PARK, &slope(81)).unwrap())
}

#[test]
fn saved_worlds_are_only_used_for_what_they_were_made_from() {
    let m = park();
    let bytes = World::build(&m).unwrap().to_bytes();
    assert!(is_current(&m, &bytes) && World::from_bytes(&m, &bytes).is_ok());
    let other = |text: &str, heights: &[u8]| {
        let m = Arc::new(Mountain::parse("dummy", text, heights).unwrap());
        assert!(!is_current(&m, &bytes) && World::from_bytes(&m, &bytes).is_err());
    };
    other(&PARK.replace("height: 2,", "height: 3,"), &slope(81));
    let mut dug = slope(81);
    dug[4000] ^= 1;
    other(PARK, &dug);
    assert!(!is_current(&mountains()[0], &bytes));
}

#[test]
fn mistakes_in_a_place_are_named() {
    let error = |from: &str, to: &str| {
        let text = PARK.replacen(from, to, 1);
        assert_ne!(text, PARK, "{from}");
        Mountain::parse("dummy", &text, &slope(81)).err().unwrap()
    };
    assert!(error("size: 640", "size: 650").contains("size"));
    let odd = Mountain::parse("dummy", PARK, &slope(81)[2..])
        .err()
        .unwrap();
    assert!(odd.contains("dummy.heights has 6560 posts"));
    assert!(error("(60, 80)", "(60, -80)").contains("\"Back\""));
    assert!(error("line: 0", "line: 2").contains("beside a line"));
    assert!(error("seed: 5", "sed: 5").contains("sed"));
    assert!(error("(900, 1100)", "(1100, 900)").contains("heights"));
    let pitch = "even: 20, pitch: Some((30, 10))";
    assert!(error("even: 20", pitch).contains("\"West\""));
}

/// A line with a `pitch` keeps to it on the finished mountain: no hidden step, no
/// climb, and nothing to hit on it, whatever detail and scenery add.
fn check_graded(w: &World, drop: usize) {
    let m = w.mountain();
    let Some((low, high)) = m.drops[drop].run.and_then(|r| r.pitch) else {
        return;
    };
    let name = format!("{}: {}", m.id, m.drops[drop].name);
    let path: Vec<_> = m.route(drop).collect();
    let y: Vec<_> = path.iter().map(|p| w.height(p.0, p.1)).collect();
    let run = m.drops[drop].run.unwrap();
    let mut wrong = std::collections::BTreeSet::new();
    // The first metres turn from the start onto the line.
    for k in (30..path.len() - 20).step_by(5) {
        let (x, z) = path[k];
        // The floor, less what a post of the grid is off.
        let open = run.floor(k as f64).0 - 4.;
        w.obstacles(x, z, open, &mut |o| {
            let at = o.position;
            wrong.insert(format!("something stands at {:.0}, {:.0}", at.x, at.z));
        });
        let fall = atan((y[k] - y[k + 20]) / 20.).to_degrees();
        if fall > high + 8. || fall < low - 9. {
            wrong.insert(format!("it falls {fall:.0} degrees at {k} m"));
        }
    }
    assert!(wrong.is_empty(), "{name}: {wrong:#?}");
}

/// What holds for every mountain and park, whatever its shape.
#[test]
fn every_place_is_sound() {
    scenery::check_clearance_probe();
    // Let the bigger worlds start first so the last worker does not get them all.
    let mut places = mountains().to_vec();
    places.sort_by_key(|m| std::cmp::Reverse(m.size));
    let done = park::trial::share(&places, check_mountain);
    assert_eq!(done.len(), places.len());
}

fn check_mountain(m: &Arc<Mountain>) {
    let built;
    let w = if Arc::ptr_eq(m, &mountains()[0]) {
        world()
    } else {
        built = World::build(m).unwrap();
        &built
    };
    scenery::check_scenery(w);
    scenery::check_contacts(w);
    finishes::check_world_finishes(w);
    assert!(!w.drop_points().is_empty(), "{}: no way down", m.id);
    for (i, d) in w.drop_points().iter().enumerate() {
        let at = d.position;
        let blocked = |_: &Obstacle| panic!("{}: {} is blocked", m.id, d.name);
        w.obstacles(at.x, at.z, 20., &mut { blocked });
        // Nor does a tree or a rock stand on the line itself.
        for (x, z) in m.route(i) {
            w.obstacles(x, z, 3., &mut |o| panic!("{}: {o:?} on {}", m.id, d.name));
        }
        let (x, z) = m.route(i).last().unwrap();
        let fall = at.y - w.height(x, z);
        assert!(fall > 20., "{}: {} falls {fall} m", m.id, d.name);
    }
    for i in 0..m.drops.len() {
        check_graded(w, i);
    }
    check_long_descent(w);
}

// A gentle pitch can pass every 20 m check and still cost a skier all
// their speed. Measure the drop over the old slow stretches, stopping
// short of any flat meant for braking at the foot of the mountain.
fn check_long_descent(w: &World) {
    let m = w.mountain();
    let (line, from, to, minimum) = match m.id.as_str() {
        "firn" => ("Chalk Flute", 2380, 2620, 56.),
        "kiln" => ("Crucible", 400, 1400, 260.),
        "stormglass" => ("Falling Glass", 400, 700, 90.),
        "whalebone" => ("Baleen", 1800, 2200, 85.),
        "sawtooth" => ("Saddle Chute", 1740, 2440, 150.),
        "plumbline" => ("Hourglass", 1840, 2560, 155.),
        "cinderbank" => ("Flashover", 1000, 1900, 185.),
        "splitstone" => ("Split Rail", 2180, 2620, 90.),
        _ => return,
    };
    let drop = m.drops.iter().position(|d| d.name == line).unwrap();
    let height = |at: usize| {
        let (x, z) = m.route(drop).nth(at - 1).unwrap();
        w.height(x, z)
    };
    let fall = height(from) - height(to);
    assert!(fall > minimum, "{line} falls {fall} m from {from} to {to}");
}

#[test]
fn every_place_file_is_in_the_game() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/mountains");
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        let id = path.file_stem().unwrap().to_str().unwrap();
        assert!(mountain(id).is_some(), "{id} is missing in mountain.rs");
    }
}

mod big_air;
mod scenery;
mod summit;
mod wall;

#[test]
fn adding_the_two_nightjar_itineraries_keeps_the_old_snow_and_obstacles() {
    let place = mountain("nightjar").unwrap();
    let mut original = (**place).clone();
    original.drops.retain(|d| !d.itinerary);
    assert_eq!(original.drops.len(), 4);
    assert_eq!(place.drops.len(), 6);
    let w = World::build(place).unwrap();
    // Retain the same cache key on this in-memory copy. The bytes include
    // ground heights, snow masks and horizon at every post.
    let before = World::build(&std::sync::Arc::new(original)).unwrap();
    assert!(w.to_bytes() == before.to_bytes());
    assert!(w.props.things == before.props.things);
    assert!(w.props.solids == before.props.solids);
    assert!(w.miniature_file() == before.miniature_file());
    assert_eq!(w.drop_points()[4].position, w.drop_points()[0].position);
    assert_eq!(w.drop_points()[5].position, w.drop_points()[2].position);
}

#[test]
fn nightjar_connections_keep_falling_through_the_junctions() {
    let w = World::build(mountain("nightjar").unwrap()).unwrap();
    let m = w.mountain();
    assert_eq!(m.drops[0].at, m.drops[1].at);
    let fork = |i| m.route(i).find(|&(_, z)| z > 675.).unwrap().0;
    assert!(fork(1) - fork(0) > 450.);
    assert_eq!(m.connections().count(), 7);
    let mut errors = vec![];
    for (i, way) in m.connections().enumerate() {
        let line: Vec<_> = crate::mountain::metres(way[0], way).collect();
        let h: Vec<_> = line.iter().map(|&(x, z)| w.height(x, z)).collect();
        let worst = h
            .windows(31)
            .enumerate()
            .map(|(i, v)| (i, v[0] - v[30]))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        if worst.1 < 0.5 {
            errors.push(format!(
                "way {} at {} m drops {:.1} m in the next 30 m",
                i + 1,
                worst.0,
                worst.1
            ));
        }
    }
    assert!(errors.is_empty(), "{errors:?}");
}

// The natural fall line sent a neutral skier off the side of these
// starts before they could build up speed on the marked line.
fn check_roll_in(w: &World, drop: usize) {
    let d = &w.drop_points()[drop];
    let (x, z) = w.mountain().route(drop).nth(59).unwrap();
    let ahead = DVec3::new(x - d.position.x, 0., z - d.position.z).normalize();
    let aligned = d.facing.with_y(0.).normalize().dot(ahead);
    let fall = d.position.y - w.height(x, z);
    assert!(
        aligned > 0.98 && fall > 16.,
        "{}: start alignment {aligned}, drop in the first 60 m: {fall}",
        d.name
    );
}

#[test]
fn whalebone_starts_along_the_spines() {
    let w = scenery::built(mountain("whalebone").unwrap());
    for drop in [0, 1, 3] {
        check_roll_in(&w, drop);
    }
}

#[test]
fn stormglass_runs_into_the_bowl_without_a_push() {
    let w = scenery::built(mountain("stormglass").unwrap());
    check_roll_in(&w, 0);
    check_roll_in(&w, 1);
    check_roll_in(&w, 4);
    check_long_descent(&w);
}

#[test]
fn alderhorn_park_jumps_and_rails_are_clear_and_rideable() {
    use crate::leaps::{WAYS, leap, leaps};
    use crate::rails::trial::{Entry, attempt};
    use firn_sim::ski::SkiPreset;
    use firn_sim::weather::presets;

    let place = mountain(HOME).unwrap();
    let mut w = World::build(place).unwrap();
    // Soundness, scenery/lift clearances, graded pitches, and finishes.
    check_mountain(place);
    scenery::check_lifts(&w);

    // Test every jump on boilerplate (hardest landings) for both glide and tuck+pop.
    w.apply_with_workers(&presets()[3], &SnowTuning::default(), 1);
    let jumps = leaps(&w);
    assert!(
        jumps.len() >= 27,
        "expected Alderhorn jumps, got {}",
        jumps.len()
    );
    for jump in &jumps {
        for way in [WAYS[0], WAYS[3]] {
            let from = jump.near[usize::from(way.tuck)];
            let told = leap(&w, jump, from, way, SkiPreset::AllMountain);
            assert!(
                told.air > 0.0 && !told.fell && told.share < 0.98,
                "alderhorn jump {} ({way:?}) failed: {told:#?}",
                jump.name
            );
        }
    }

    // These three street and backcountry features sit outside the park lines.
    // Keep their normal approach when the mountain moves in the map grid.
    let in_park = |name: &str| !matches!(name, "Windfall" | "Farm Stile" | "Market Steps");

    // On Boilerplate the skier can sail over the entire Bow Rail. Check
    // the eastern parks at three approach speeds, including the fast line.
    let mut park_rails = 0;
    for (idx, rail) in w.rails().iter().enumerate() {
        let name = &rail.plan.name;
        if !in_park(name) {
            continue;
        }
        park_rails += 1;
        for pace in [1.0, 1.8, 2.2] {
            let ride = attempt(
                &w,
                idx,
                &Entry {
                    pace,
                    ..Entry::default()
                },
                |_, _| {},
            );
            assert!(
                ride.fell.is_none()
                    && ride
                        .on
                        .is_some_and(|start| start + ride.slid > 0.9 * rail.length())
                    && ride.slid >= 2.0,
                "alderhorn/{name} on Boilerplate (pace={pace}, ~{:.0} m/s): {ride:?}",
                pace * 10.0
            );
        }
    }

    assert!(
        park_rails >= 17,
        "expected 17 eastern park features, got {park_rails}"
    );

    // Test every rail on winter snow for clearance, height above snow, spacing, and real rideability.
    w.apply_with_workers(&presets()[0], &SnowTuning::default(), 1);
    let rails = w.rails();
    assert!(
        rails.len() >= 20,
        "expected strengthened Alderhorn rail park, got {}",
        rails.len()
    );
    for (idx, rail) in rails.iter().enumerate() {
        let name = &rail.plan.name;
        let mut s = 0.0;
        while s <= rail.length() {
            let p = rail.at(s).p;
            let high = p.y - w.surface(p.x, p.z).height;
            assert!(
                (0.08..2.3).contains(&high),
                "alderhorn/{name}: rail height {high:.2} m at {s:.1} m"
            );
            s += 0.5;
        }
        // Clear run-in and runout of obstacles and barriers.
        let mut s = -10.0;
        while s <= rail.length() + 18.0 {
            let p = rail.at(s).p;
            w.obstacles(p.x, p.z, 3.5, &mut |o| {
                panic!("alderhorn/{name}: obstacle {o:?} beside rail at {s:.1} m");
            });
            w.contacts(p.x, p.z, 3.5, 0.0, &mut |c| {
                panic!("alderhorn/{name}: contact {c:?} beside rail at {s:.1} m");
            });
            s += 1.5;
        }
        // No rail runout ends in another rail's takeoff heap.
        let (start, end) = (rail.at(0.0).p, rail.at(rail.length() + 12.0).p);
        for other in rails.iter().filter(|o| *o != rail) {
            let heap = other.lip();
            let beside = (heap.top.x - end.x).abs() > 4.0;
            let away = heap.top.z < start.z + 1.0 || heap.top.z - heap.run > end.z;
            assert!(
                beside || away,
                "alderhorn/{name} runs into {}",
                other.plan.name
            );
        }
        // Ride every rail at normal pace and the park rails slow and fast too.
        let paces: &[f64] = if in_park(name) {
            &[1.0, 0.9, 1.15]
        } else {
            &[1.0]
        };
        for &pace in paces {
            let entry = Entry {
                pace,
                ..Entry::default()
            };
            let ride = attempt(&w, idx, &entry, |_, _| {});
            let reached = ride.on.unwrap_or(-99.0) + ride.slid;
            assert!(
                ride.fell.is_none()
                    && ride.on.is_some()
                    && reached > 0.9 * rail.length()
                    && ride.slid > 0.45 * rail.length(),
                "alderhorn/{name} (pace={pace}): {ride:?}",
            );
        }
    }
}
