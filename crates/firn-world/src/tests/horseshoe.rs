use super::*;
use firn_sim::weather::presets;

mod air;
mod dips;
mod slab;

fn snow() -> &'static World {
    static HILL: OnceLock<World> = OnceLock::new();
    HILL.get_or_init(|| {
        let m = mountain("horseshoe").unwrap();
        let mut w = World::build(m).unwrap();
        assert!(m.miniature().is_some());
        assert!(
            w.miniature_file()
                == include_bytes!("../../../../data/mountains/horseshoe.map").as_slice(),
            "regenerate the relief with cargo xtask world horseshoe"
        );
        w.apply_conditions(&presets()[0], &SnowTuning::default());
        w
    })
}

#[test]
fn crown_descents_keep_their_elevation_through_both_dock_approaches() {
    let w = snow();
    // The scale of the stored posts and the elevation bands used for
    // snowfall both depend on the outlet below Icehouse.
    assert_eq!(w.mountain().heights, (1624., 3986.));
    for (x, z, elevation) in [
        // The shared gate tips into Bowline above the fork.
        (2688, 384, 3781.400),
        (2742, 492, 3686.862),
        (2656, 1272, 2904.),
        (2656, 1312, 2883.200),
        (2616, 1278, 2900.880),
        // The upper roll carries speed down Sounding to the fork.
        (2720, 1352, 2900.500),
        (2688, 1642, 2830.210),
        (1388, 2632, 2323.824),
        (3850, 3200, 2165.302),
    ] {
        let y = f64::from(w.ground()[z / 2 * w.posts() + x / 2]);
        assert!((y - elevation).abs() < 0.01, "at {x}, {z}: {y} m");
    }
}

#[test]
fn bowline_descends_south_and_the_western_gully_drains() {
    let w = snow();
    let path = &w.mountain().drops[3];
    assert_eq!(path.name, "Bowline");
    // The shoulder interpolates easting between successive z coordinates.
    let mut z = path.at.1;
    for &(_, south) in &path.line {
        assert!(south > z);
        z = south;
    }
    // Snow against the western spur needs a way onto the fan below it.
    for x in (2626_usize..=2642).step_by(2) {
        for z in (1796..=1832).step_by(2) {
            let at = |j: usize| w.ground()[j / 2 * w.posts() + x / 2];
            assert!(at(z) > at(z + 4), "gully closes at {x}, {z}");
        }
    }
}

#[test]
fn all_lines_reach_their_station_through_clear_snow() {
    let w = snow();
    finishes::check_world_finishes(w);
    let m = w.mountain();
    for (i, name) in [
        "West Dock",
        "East Dock",
        "West Dock",
        "East Dock",
        "East Dock",
        "East Dock",
        "Icehouse",
        "Icehouse",
        "West Dock",
        "East Dock",
        "Switchyard",
        "Flats",
        "The Yard",
        "The Yard",
        "Outrun",
        "Corral",
    ]
    .into_iter()
    .enumerate()
    {
        let dock = w.finishes().iter().find(|g| g.label == name).unwrap();
        assert!(dock.finishes_drop(i));
        let line: Vec<_> = m.route(i).collect();
        let h: Vec<_> = line.iter().map(|&(x, z)| w.height(x, z)).collect();
        assert!(
            h.iter().all(|y| y.is_finite()),
            "non-finite height on run {i}"
        );
        let mut peak = 0_f64;
        for (k, pair) in h.windows(25).enumerate() {
            let (x, z) = line[k];
            let fall = pair[0] - pair[24];
            // A kicker intentionally rises into a short catch.
            let jump = m
                .jumps()
                .iter()
                .any(|j| j.line == i && (j.at.saturating_sub(60)..=j.at + 20).contains(&k));
            assert!(jump || fall > -0.2, "run {i} climbs at {x} {z}");
            peak = peak.max(atan(fall / 24.).to_degrees());
            w.obstacles(x, z, 4., &mut |_| panic!("blocked at {x} {z}"));
        }
        if i == 6 {
            assert!(peak < 17., "Shore Pine peaks at {peak}");
        }
        if i == 9 {
            assert!(peak < 30., "Sugar Bush peaks at {peak}");
        }
        if i < 2 {
            assert!((50.0..60.0).contains(&peak), "chute {i} peaks at {peak}");
        }
    }
}

#[test]
fn fall_line_keeps_the_rolls_between_gates_and_both_chair_trails_open() {
    let w = snow();
    let m = w.mountain();
    let c = m
        .courses
        .iter()
        .find(|c| c.id == "horseshoe/fall-line")
        .unwrap();
    assert_eq!(c.plan.drop, 15);
    assert_eq!(c.gates.len(), 40);
    assert_eq!(m.floor_half_width(15, 640.), Some(29.));
    assert_eq!(m.floor_half_width(15, 1400.), Some(18.));
    let y = |s| {
        let (x, z) = c.way.at(c.start + s, 0.);
        w.height(x, z)
    };
    assert!((409.0..412.).contains(&(y(0.) - y(c.finish - c.start))));
    for (gate, roll) in [(8, 211.), (25, 642.)] {
        assert!(c.gates[gate - 1].end < c.start + roll - 8.);
        assert!(c.gates[gate].at > c.start + roll + 35.);
        assert!(y(roll) - y(roll + 12.) > y(roll - 12.) - y(roll) + 2.);
    }
    for i in [9, 26] {
        assert_eq!(c.gates[i].side[0].abs(), 0.35);
    }
    for start in [(1824., 4312.), (1884., 4856.), (911., 3705.)] {
        let path = m.connections().find(|line| line[0] == start).unwrap();
        let heights: Vec<_> = crate::mountain::metres(start, &path[1..])
            .map(|(x, z)| {
                assert!(w.water(x, z).is_none(), "wet at {x} {z}");
                w.obstacles(x, z, 3., &mut |_| panic!("blocked at {x} {z}"));
                w.height(x, z)
            })
            .collect();
        for (k, segment) in heights.windows(25).enumerate() {
            assert!(segment[0] > segment[24], "climb from {start:?} at {k}");
        }
    }
}

#[test]
fn fall_line_has_a_clear_braking_lane_up_the_far_bank() {
    let w = snow();
    let race = &w.mountain().courses[0];
    let (x, z) = race.way.at(race.finish, 0.);
    let (u, v) = race.way.along(race.finish);
    let at = |d: f64, r: f64| (x + u * d + v * r, z + v * d - u * r);
    // Follow a straight skier through the arch, not the trail to Corral.
    for d in (0..=336).step_by(2) {
        for r in [-6., 0., 6.] {
            let (a, b) = at(f64::from(d), r);
            assert!(w.groomed(a, b), "loose snow at {a} {b}");
            w.obstacles(a, b, 1., &mut |_| panic!("blocked at {a} {b}"));
        }
    }
    let (a, b) = at(336., 0.);
    assert!(w.height(a, b) > w.height(x, z) + 20.);
}

#[test]
fn the_step_is_optional_and_both_lanes_have_room_to_brake() {
    let w = snow();
    let step = |x| w.height(x, 1272.) - w.height(x, 1280.);
    assert!((7.0..8.5).contains(&step(2656.)));
    for x in [2616., 2720.] {
        assert!(step(x) < 5., "abrupt bypass at {x}");
    }
    for (x, fall) in [(2656., 5.6), (2704., 32.48), (2720., 32.48)] {
        let drop = w.height(x, 1448.) - w.height(x, 1608.);
        assert!((drop - fall).abs() < 0.2);
    }
}

#[test]
fn small_and_the_park_link_have_a_clear_view_before_they_meet() {
    let w = snow();
    // Paired positions 140, 125, 110, 95 and 80 m before the merge.
    // A skier's shoulders must clear the bank from either direction.
    for ((x, z), u) in [
        ((654., 2261.), 620.),
        ((660., 2275.), 635.),
        ((669., 2287.), 650.),
        ((679., 2298.), 665.),
        ((691., 2308.), 680.),
    ] {
        let a = DVec3::new(x, w.height(x, z) + 1.25, z);
        let b = DVec3::new(u, w.height(u, 2366.) + 1.25, 2366.);
        for i in 1..112 {
            let p = a.lerp(b, f64::from(i) / 112.);
            assert!(w.height(p.x, p.z) < p.y, "blocked at {p:?}");
        }
    }
}

#[test]
fn lifts_have_room_for_every_mast_and_both_cabins() {
    let w = snow();
    use crate::scenery::Terminal;
    for (from, to, count, terminal) in [
        ((1256., 2744.), (544., 1064.), 15, Terminal::WestDock),
        ((3928., 3264.), (4680., 728.), 24, Terminal::EastDock),
        ((1392., 2704.), (2640., 352.), 24, Terminal::WestDock),
        ((2652., 4844.), (1384., 2772.), 17, Terminal::Icehouse),
        ((2752., 4840.), (3760., 3296.), 16, Terminal::Icehouse),
        ((3744., 3236.), (2740., 350.), 28, Terminal::EastDock),
        ((348., 2070.), (348., 1100.), 14, Terminal::Station),
        ((540., 2206.), (122., 2206.), 6, Terminal::Station),
        ((1030., 2470.), (160., 2438.), 13, Terminal::Station),
        ((1940., 4820.), (922., 3704.), 23, Terminal::Station),
    ] {
        let lift = w
            .mountain()
            .scenery
            .lifts
            .iter()
            .find(|l| l.from == from)
            .unwrap();
        assert_eq!(lift.from_station, terminal);
        assert_eq!(lift.to, to);
        let rope = w
            .ropes()
            .iter()
            .find(|r| (r.posts[0].x - from.0).abs() < 0.01 && (r.posts[0].z - from.1).abs() < 0.01)
            .unwrap();
        assert_eq!(
            rope.posts.len(),
            count + 2,
            "lift at {from:?} lost a support"
        );
        let a = rope.posts[0];
        let b = rope.posts[count + 1];
        assert!((b.x - lift.to.0).abs() < 0.01 && (b.z - lift.to.1).abs() < 0.01);
        let length = (b - a).with_y(0.).length();
        let spacing = (length - 52.) / (count - 1) as f64;
        for (i, p) in rope.posts[1..=count].iter().enumerate() {
            assert!(w.water(p.x, p.z).is_none(), "mast in water {p:?}");
            let at = (*p - a).with_y(0.).length();
            // The park chair threads two banks of kickers. The mast
            // survey shares a detour round the last landing.
            if from == (1030., 2470.) && i > 0 {
                let span = (*p - rope.posts[i]).with_y(0.).length();
                assert!((span - spacing).abs() < 4., "park span {i} is {span} m");
            } else {
                assert!(
                    (at - 26. - spacing * i as f64).abs() < 0.01,
                    "lift at {from:?} mast {} shifted at {at}",
                    i + 1
                );
            }
        }
        let up = rope.along();
        let mut min = f64::INFINITY;
        let mut over_water = false;
        for i in 0..=(rope.length() * 4.) as usize {
            let p = rope.point(i as f64 / 4.);
            let at = (p - a).with_y(0.).length();
            if !(26. ..=length - 26.).contains(&at) {
                continue;
            }
            for side in [-1., 1.] {
                let x = p.x + up.y * side * crate::scenery::Rope::GAUGE;
                let z = p.z - up.x * side * crate::scenery::Rope::GAUGE;
                let y = if let Some(water) = w.water(x, z) {
                    over_water = true;
                    water.level
                } else {
                    w.height(x, z)
                };
                min = min.min(p.y - 4.6 - y);
            }
        }
        assert_eq!(over_water, from == (2652., 4844.));
        assert!(min > 10., "lift at {from:?} has {min} m beneath the cabin");
    }
}

#[test]
fn a_skier_can_land_keel_or_roll_by_then_stop_before_the_merge() {
    use firn_sim::{
        input::InputFrame,
        sim::{Setup, Sim, Spawn, TICK},
        ski::SkiPreset,
    };
    let w = snow();
    let setup = Setup::in_weather(SkiPreset::Powder, &presets()[0]);
    let skier = |x, z, speed| {
        Sim::new(
            w,
            Spawn {
                x,
                z,
                speed,
                heading: DVec3::Z,
            },
            setup,
        )
    };
    for (x, z, speed) in [
        (2656., 1254., 25.),
        (2616., 1260., 21.),
        (2720., 1254., 25.),
    ] {
        let mut sim = skier(x, z, speed);
        let mut air = 0.;
        let mut landing = None;
        for i in 0..(4.5 / TICK) as usize {
            sim.step(w, &InputFrame::default());
            assert!(sim.fall().is_none(), "fall on the approach at x={x}");
            if i as f64 * TICK > 0.1 && sim.skier.skis.iter().all(|s| s.report.load <= 0.) {
                air += TICK;
            } else if air > 0.1 {
                landing.get_or_insert(sim.snapshot().com.z);
            }
        }
        if x == 2656. {
            assert!(air > 1. && (1280. ..1352.).contains(&landing.unwrap()));
        } else {
            assert!(air < 0.1, "unexpected air at x={x}");
        }
        assert!(sim.snapshot().com.z > 1340.);
    }
    for x in [2656., 2720.] {
        let mut sim = skier(x, 1448., 25.);
        let brake = InputFrame::from_axes(0., 0., 0., 1., Default::default());
        for i in 0..(14. / TICK) as usize {
            let input = if i as f64 * TICK >= 0.8 {
                brake
            } else {
                InputFrame::default()
            };
            sim.step(w, &input);
            assert!(sim.fall().is_none());
            if sim.snapshot().velocity.length() < 1. {
                break;
            }
        }
        let end = sim.snapshot();
        assert!(
            end.velocity.length() < 1. && end.com.z < 1608.,
            "ran out of room at x={x}"
        );
    }
}

#[test]
fn perch_rock_stands_below_a_snowy_roll_between_the_exits() {
    use crate::scenery::Model;
    let w = snow();
    let mut rocks = vec![];
    w.things(2691., 1724., 25., &mut |t| {
        if t.model == Model::PerchRock {
            rocks.push(*t);
        }
    });
    let [slab] = rocks.as_slice() else {
        panic!("expected one slab on The Perch");
    };
    assert_eq!(slab.size, 10.);
    for x in [2684., 2690., 2696.] {
        for z in (1670..1684).step_by(2) {
            let up = w.surface(x, f64::from(z)).normal().y;
            assert!(up > 0.48, "bare cliff on the approach at {x}, {z}: {up}");
        }
    }
    // Sample both triangles of each snow panel, including its three
    // edges and the steep back of the lip. The toe is partially buried.
    let rows = crate::scenery::perch::drift().map(|row| row.map(|v| slab.point(v.as_dvec3())));
    for pair in rows.windows(2) {
        for j in 0..6 {
            let [a, b, c, d] = [pair[0][j], pair[1][j], pair[0][j + 1], pair[1][j + 1]];
            for [a, b, c] in [[a, b, c], [d, c, b]] {
                for u in 0..=6 {
                    for v in 0..=6 - u {
                        let p = a + (b - a) * (f64::from(u) / 6.) + (c - a) * (f64::from(v) / 6.);
                        let top = w.snow_bed(p.x, p.z).height.max(p.y);
                        assert!((w.height(p.x, p.z) - top).abs() < 0.02, "snow at {p}");
                    }
                }
            }
        }
    }
    crate::scenery::perch::walls(0, |_, quad, _| {
        let [a, b, c, d] = quad.map(|v| slab.point(v.as_dvec3()));
        for triangle in [[a, b, c], [a, c, d]] {
            if triangle.iter().all(|p| p.y < w.snow_bed(p.x, p.z).height) {
                continue;
            }
            let p = triangle.iter().sum::<DVec3>() / 3.;
            let mut found = false;
            w.rock_faces(p, 0.02, &mut |face| {
                found |= face.iter().all(|q| triangle.contains(q));
            });
            assert!(found, "missing face at {p}");
        }
    });
}

#[test]
fn the_slab_kicks_a_skier_onto_the_west_snowfield() {
    use firn_sim::{
        sim::{Setup, Sim, Spawn, TICK},
        ski::SkiPreset,
    };
    let w = snow();
    let mut slab = None;
    w.things(2691., 1724., 2., &mut |t| {
        if t.model == crate::scenery::Model::PerchRock {
            slab = Some(*t);
        }
    });
    let slab = slab.unwrap();
    let heading = DVec3::new(-slab.front.y, 0., slab.front.x);
    let start = slab.position - 20. * heading;
    for speed in [24., 26.] {
        let mut sim = Sim::new(
            w,
            Spawn {
                x: start.x,
                z: start.z,
                heading,
                speed,
            },
            Setup::in_weather(SkiPreset::Powder, &presets()[0]),
        );
        let mut air = 0.;
        let mut landed = false;
        let mut along = -20.;
        for _ in 0..(9. / TICK) as usize {
            sim.step(w, &Default::default());
            let p = sim.snapshot().com;
            along = (p - slab.position).dot(heading);
            assert!(
                sim.fall().is_none(),
                "fell at {along} on a {speed} m/s approach"
            );
            if along > 10. && !landed {
                if sim.skier.skis.iter().all(|s| s.report.load <= 0.) {
                    air += TICK;
                } else if air > 0.5 {
                    assert!(w.surface(p.x, p.z).normal().dot(heading) > 0.);
                    assert!(w.land(p.x, p.z).rock < 0.1);
                    landed = true;
                }
            }
            if along > 48. {
                break;
            }
        }
        assert!(
            landed && air > 1. && along > 48.,
            "air {air}, reached {along}"
        );
    }
}

#[test]
fn east_dock_has_level_snow_under_the_waiting_room_and_a_clear_ski_lane() {
    use crate::scenery::Model;
    use firn_sim::{
        sim::{Sim, Spawn},
        snapshot::SkierMode,
    };
    let w = snow();
    let mut dock = None;
    w.things(3744., 3236., 1., &mut |t| {
        if t.model == Model::EastDock {
            dock = Some(*t);
        }
    });
    let dock = dock.unwrap();
    let front = DVec3::new(dock.front.x, 0., dock.front.y);
    let foot = dock.model.foot();
    let mut variation = 0_f64;
    for i in -26..=26 {
        for j in -22..=4 {
            let p = dock.point(DVec3::new(
                foot.x * f64::from(i) / 26.,
                0.,
                foot.y * f64::from(j) / 22.,
            ));
            variation = variation.max((w.snow_bed(p.x, p.z).height - dock.position.y).abs());
        }
    }
    let rope = w
        .ropes()
        .iter()
        .find(|r| (r.posts[0].x - dock.position.x).abs() < 0.01)
        .unwrap();
    let mut margin = f64::INFINITY;
    for i in 0..=64 {
        let car = rope.point(f64::from(i) * 0.25);
        for x in [-4.45, -3.4, -2.35, 2.35, 3.4, 4.45] {
            for z in [-1.15, 0., 1.15] {
                let p = car + front * z + front.cross(DVec3::Y) * x;
                margin = margin.min(p.y - 4.45 - w.surface(p.x, p.z).height);
            }
        }
    }
    assert!(margin > 0.14, "only {margin} m under the cabin");
    for (start, dir) in [(-17., 1.), (5., -1.)] {
        let p = dock.position + front * start;
        let heading = front * dir;
        let mut sim = Sim::new(
            w,
            Spawn {
                x: p.x,
                z: p.z,
                heading,
                speed: 22.,
            },
            Default::default(),
        );
        for _ in 0..1150 {
            sim.step(w, &Default::default());
            assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
        }
        let distance = (sim.snapshot().com - p).dot(heading);
        assert!(distance > 22.);
    }
    assert!(
        variation < 0.01,
        "snow under the building varies by {variation} m"
    );
}

#[test]
fn twins_water_stops_at_the_two_islands_and_both_banks() {
    let w = snow();
    for (x, z, basin) in [
        (2500., 2800., 0),
        (2892., 3140., 0),
        (2080., 4100., 1),
        (3312., 3460., 0),
        (1880., 2900., 0),
    ] {
        let water = w.water(x, z).unwrap_or_else(|| panic!("dry at {x} {z}"));
        assert_eq!(water.basin, basin);
        assert!(water.depth > 0.);
        assert!((water.level - water.depth - w.snow_bed(x, z).height).abs() < 1e-6);
    }
    for (x, z) in [
        (2740., 3060.),
        (2960., 3160.),
        (2688., 4768.),
        (1992., 4196.),
        (2688., 1642.),
    ] {
        assert!(w.water(x, z).is_none(), "wet at {x} {z}");
    }
    for i in 0..w.drop_points().len() {
        for (x, z) in w.mountain().route(i) {
            assert!(w.water(x, z).is_none(), "run {i} at {x} {z}");
        }
    }
}

#[test]
fn inundated_starts_reach_a_clear_bank_on_the_same_basin() {
    use firn_sim::sim::Spawn;
    let w = snow();
    for (x, z) in [(2500., 2800.), (2080., 4100.), (2670., 2450.)] {
        let start = Spawn {
            x,
            z,
            heading: DVec3::Z,
            speed: 0.,
        };
        let dry = w.dry_start(start);
        let banks = w.shore(w.water(x, z).unwrap().basin);
        assert!(banks.contains(&dry));
        let d = |p: Spawn| firn_sim::math::hypot(p.x - x, p.z - z);
        if z == 2450. {
            assert!(d(dry) < 60., "long return from the north bank: {dry:?}");
        }
        for &p in banks {
            assert!(d(dry) <= d(p));
            assert_eq!(w.dry_start(p), p);
            assert_eq!(p.speed, 0.);
            assert!(p.heading.is_normalized());
            assert!(w.surface(p.x, p.z).normal().y > 0.87, "steep {p:?}");
            for step in 0..=32 {
                let q = DVec3::new(p.x, 0., p.z) + p.heading * f64::from(step);
                assert_eq!(w.water(q.x, q.z), None, "{p:?} {step}");
                w.obstacles(q.x, q.z, 1.5, &mut |o| panic!("{p:?} at {step}: {o:?}"));
            }
        }
    }
}

#[test]
fn the_west_rim_rolls_down_without_an_uphill_step() {
    let w = snow();
    for x in [2614., 2616., 2618.] {
        for k in 0..60 {
            let z = 1710. + 0.25 * f64::from(k);
            let slope = w.surface(x, z).dhdz;
            assert!(slope < 0., "rising at {x}, {z}: {slope}");
        }
    }
}

// Carry the speed and heading earned on the descent through the last turn.
// Starting at the arch misses the crossings below the lift supports.
fn ski_to_dock(drop: usize, via_keel: bool, speed: f64) {
    use firn_sim::{
        math::{cos, hypot, sin},
        pilot::{Pilot, Plan},
        sim::{Setup, Sim, Spawn, TICK},
    };
    let w = snow();
    let m = w.mountain();
    let mut line: Vec<_> = m.route(drop).collect();
    let finish = if via_keel {
        let fork = (2688., 1648.);
        line.truncate(line.iter().position(|&p| p == fork).unwrap());
        line.extend(m.route(0).skip_while(|&p| p != fork));
        0
    } else {
        drop
    };
    // Look through the gate rather than aiming to stop in it.
    let (x, z) = *line.last().unwrap();
    let (a, b) = line[line.len() - 25];
    let d = hypot(x - a, z - b);
    line.extend((1..=45).map(|i| {
        (
            x + (x - a) * f64::from(i) / d,
            z + (z - b) * f64::from(i) / d,
        )
    }));
    let gate = w
        .finishes()
        .iter()
        .find(|g| g.finishes_drop(finish))
        .unwrap();
    let start = &w.drop_points()[drop];
    let spawn = Spawn {
        x: start.position.x,
        z: start.position.z,
        heading: start.facing.with_y(0.).normalize(),
        speed: 2.5,
    };
    let weather = &presets()[0];
    let wind = weather.hours.last().map_or(DVec3::ZERO, |h| {
        DVec3::new(-sin(h.wind_from), 0., cos(h.wind_from)) * h.wind
    });
    let mut sim = Sim::new(
        w,
        spawn,
        Setup {
            wind,
            seed: weather.seed,
            ..Setup::default()
        },
    );
    let mut pilot = Pilot::new(Plan::Glide, 2);
    let mut at = 0;
    for _ in 0..(400. / TICK) as usize {
        let p = sim.snapshot().com;
        let far = |i: usize| hypot(line[i].0 - p.x, line[i].1 - p.z);
        at = (at..(at + 60).min(line.len()))
            .min_by(|&i, &j| far(i).total_cmp(&far(j)))
            .unwrap();
        let (x, z) = line[(at + 45).min(line.len() - 1)];
        pilot.plan = Plan::Reach { x, z, speed };
        let mut input = pilot.drive(&sim, w);
        if sim.snapshot().velocity.length() < 7. && input.slow == 0 {
            input.go = u16::MAX;
            input.steer /= 2;
        }
        sim.step(w, &input);
        assert!(
            sim.fall().is_none(),
            "fall at {at} m near {p:?}: {:?}",
            sim.fall_cause()
        );
        if gate.crossed(p, sim.snapshot().com) {
            return;
        }
    }
    panic!(
        "missed {} at {speed} m/s near {:?}",
        gate.label,
        sim.snapshot().com
    );
}

#[test]
fn sounding_via_keel_reaches_west_dock_at_18() {
    ski_to_dock(1, true, 18.);
}

#[test]
fn sounding_via_keel_reaches_west_dock_at_22() {
    ski_to_dock(1, true, 22.);
}

#[test]
fn sugar_bush_reaches_east_dock_at_14() {
    ski_to_dock(9, false, 14.);
}

#[test]
fn sugar_bush_reaches_east_dock_at_20() {
    ski_to_dock(9, false, 20.);
}

#[test]
fn east_rim_reaches_east_dock_at_20() {
    ski_to_dock(5, false, 20.);
}

#[test]
fn sounding_keeps_speed_through_the_sign_without_a_push() {
    use firn_sim::{
        input::InputFrame,
        sim::{Setup, Sim, Spawn},
        ski::SkiPreset,
    };
    let w = snow();
    for x in [2704., 2720., 2729., 2743.] {
        let mut prev = w.height(x, 1238.);
        for z in 1239..=1498 {
            let y = w.height(x, f64::from(z));
            assert!(
                (0.12..0.65).contains(&(prev - y)),
                "break at {x} {z}: {}",
                prev - y
            );
            prev = y;
        }
    }
    let mut sim = Sim::new(
        w,
        Spawn {
            x: 2729.,
            z: 1385.,
            speed: 36. * 0.44704,
            heading: DVec3::new(0.19, 0., 1.).normalize(),
        },
        Setup::in_weather(SkiPreset::AllMountain, &presets()[0]),
    );
    for _ in 0..12000 {
        sim.step(w, &InputFrame::default());
        assert!(sim.fall().is_none());
        if sim.snapshot().com.z >= 1498. {
            let mph = sim.snapshot().velocity.length() / 0.44704;
            assert!(mph >= 35., "at the sign: {mph} mph");
            return;
        }
    }
    panic!("did not reach the sign");
}

#[test]
fn the_perch_apron_and_sounding_wall_have_a_downhill_exit() {
    let w = snow();
    // Across the toe of the slab, a continuous pitch right out to
    // the west exit. A local minimum can strand a slow skier here.
    for step in 0..6 {
        let d = f64::from(step) * 4.;
        let (x, z) = (2648. - d, 1716. + d);
        assert!(w.height(x, z) > w.height(x - 4., z + 4.), "toe at {x}, {z}");
    }
    // A wall on one side is fine. It must not form a channel with a
    // second steep face on the skier's way back to the Sounding run.
    for step in 0..=8 {
        let z = 664. + 2. * f64::from(step);
        let floor = w.height(2788., z);
        assert!(w.height(2780., z) < floor, "wall at z={z}");
    }
}

#[test]
fn a_straight_approach_to_trestle_can_use_either_ski() {
    use crate::rails::trial::{Entry, attempt};
    let w = snow();
    let i = w
        .rails()
        .iter()
        .position(|r| r.plan.name == "Trestle")
        .unwrap();
    for pace in [0.9, 1., 1.1] {
        for aside in [-0.2, -0.1, 0.1, 0.2] {
            let entry = Entry {
                pace,
                aside,
                ..Entry::default()
            };
            let ride = attempt(w, i, &entry, |_, _| ());
            assert!(
                ride.on.is_some() && ride.fell.is_none() && ride.slid > 0.9 * w.rails()[i].length(),
                "{pace} {aside}: {ride:?}"
            );
        }
    }
}
