//! What stands beside the marked lines, and what it may not do.
use super::*;
use crate::scenery::*;
use glam::DVec2;

/// Room that anything solid leaves on either side of a line, m.
const CLEAR: f64 = 12.;

/// Every marked line of a place with its name, a point every metre.
fn lines(m: &Mountain) -> Vec<(String, Vec<DVec2>)> {
    let drops = (0..m.drops.len()).map(|i| {
        let line = m.route(i).map(DVec2::from).collect();
        (m.drops[i].name.clone(), line)
    });
    let ways = m.ways.iter().enumerate().map(|(i, way)| {
        let line = crate::mountain::metres(way.path[0], &way.path);
        (format!("way {i}"), line.map(DVec2::from).collect())
    });
    drops.chain(ways).collect()
}

/// A place in winter.
pub(super) fn built(m: &Arc<Mountain>) -> World {
    let mut w = World::build(m).unwrap();
    w.apply_with_workers(&winter(), &SnowTuning::default(), 1);
    w
}

/// The park on a plain slope with this scenery.
fn furnished(scenery: &str) -> World {
    let text = PARK.trim_end().strip_suffix(')').unwrap();
    let text = format!("{text}scenery: ({scenery}))");
    built(&Arc::new(
        Mountain::parse("dummy", &text, &slope(81)).unwrap(),
    ))
}
fn all_solids(w: &World) -> Vec<Obstacle> {
    let mut all = vec![];
    w.props.solids(0., 0., 9e9, &mut |o| all.push(*o));
    all
}
fn level(p: DVec3) -> DVec2 {
    DVec2::new(p.x, p.z)
}
/// Sample the ends and intervening span. As for the ropes, anything
/// with more than six metres of headroom over the snow is clear.
pub(super) fn low_points(w: &World, c: Contact) -> impl Iterator<Item = DVec3> + '_ {
    let [a, b] = c.axis;
    let steps = level(a).distance(level(b)).ceil().max(1.) as usize;
    (0..=steps)
        .map(move |i| a.lerp(b, i as f64 / steps as f64))
        .filter(move |p| p.y - c.radius - w.height(p.x, p.z) <= 6.)
}

#[test]
fn a_barrier_is_only_clear_when_its_lower_edge_clears_the_run() {
    let w = built(&park());
    let snow = DVec3::new(320., w.height(320., 320.), 320.);
    let barrier = |bottom| Contact {
        kind: firn_sim::terrain::ContactKind::Barrier,
        axis: [snow + DVec3::Y * 9., snow + DVec3::Y * bottom],
        radius: 0.25,
    };
    assert!(low_points(&w, barrier(6.26)).next().is_none());
    assert!(low_points(&w, barrier(6.25)).next().is_some());
    assert!(low_points(&w, barrier(1.5)).next().is_some());
}

/// Solid things too close to a line, or where a jump starts or lands.
fn blocking(w: &World) -> Vec<String> {
    let m = w.mountain();
    let mut found = vec![];
    let lines = lines(m);
    let mut solids = all_solids(w);
    // Project solid spans onto the clearance strip as well as their posts.
    // Include low-hanging ends and the centres of long spans.
    for t in &w.props.things {
        if granite::shapes(t.model) != 0 {
            // The vertical sides enclose every cut, including the shelf.
            granite::blocks(t.model, t.variant as usize, &mut |planes| {
                let mut ring = planes
                    .iter()
                    .filter(|p| p.normal.y == 0.)
                    .map(|p| t.point(p.point));
                let start = ring.next().unwrap();
                let mut a = start;
                for b in ring.chain([start]) {
                    let steps = a.distance(b).ceil().max(1.) as usize;
                    for i in 0..steps {
                        solids.push(Obstacle {
                            position: a.lerp(b, i as f64 / steps as f64),
                            kind: ObstacleKind::Rock,
                            radius: 0.,
                            height: 0.,
                            variant: Obstacle::PART,
                        });
                    }
                    a = b;
                }
            });
        }
        t.contacts(|c| {
            if c.kind != firn_sim::terrain::ContactKind::Barrier {
                return;
            }
            for p in low_points(w, c) {
                solids.push(Obstacle {
                    kind: ObstacleKind::Rock,
                    position: p,
                    radius: c.radius,
                    height: 0.,
                    variant: Obstacle::PART,
                });
            }
        });
    }
    // Finding a lip walks the route from the start. Do it once per jump.
    let lips: Vec<_> = m.jumps().iter().map(|jump| (jump, m.lip(jump))).collect();
    for o in solids {
        let at = level(o.position);
        for (name, line) in &lines {
            // Samples are a metre apart. A block farther away than its length
            // plus the clearance radius cannot contain a hit.
            let reach = CLEAR + o.radius;
            for (block, points) in line.chunks(32).enumerate() {
                if points[0].distance_squared(at) > (32. + reach).powi(2) {
                    continue;
                }
                if let Some(i) = points
                    .iter()
                    .position(|p| p.distance_squared(at) < reach * reach)
                {
                    found.push(format!(
                        "{} m from {name} at {} m: {o:?}",
                        points[i].distance(at) - o.radius,
                        32 * block + i
                    ));
                    break;
                }
            }
        }
        for &(jump, ((x, z), dir)) in &lips {
            let (from, dir) = (at - DVec2::new(x, z), DVec2::from(dir));
            let (run, side) = (from.dot(dir), from.perp_dot(dir).abs());
            if (-40.0..70.).contains(&run) && side - o.radius < 1.3 * jump.width {
                found.push(format!("in the way of {jump:?}, {run:.0} m past it: {o:?}"));
            }
        }
    }
    found
}

pub(super) fn check_clearance_probe() {
    // The check finds a boulder in the middle of the run and one behind a jump.
    let bad =
        furnished("places: [(what: Crag, at: By(1, 150, 3)), (what: Crag, at: By(0, 240, 1))]");
    let found = blocking(&bad).join("\n");
    assert!(found.contains("from Back") && found.contains("in the way of"));
}

pub(super) fn check_scenery(w: &World) {
    let place = w.mountain();
    let found = blocking(w);
    assert!(found.is_empty(), "{}: {found:#?}", place.id);
    // A tree that can be hit must also be drawn.
    let (mid, far) = (w.size() * 0.5, w.size());
    let key = |o: &Obstacle| (o.position.to_array().map(f64::to_bits), o.variant);
    let (mut solid, mut drawn) = (vec![], vec![]);
    w.obstacles(mid, mid, far, &mut |o| {
        if o.is_whole() {
            solid.push(key(o))
        }
    });
    w.forest(mid, mid, far, &mut |o| drawn.push(key(o)));
    solid.sort_unstable();
    drawn.sort_unstable();
    let lost = solid.iter().filter(|k| drawn.binary_search(k).is_err());
    assert_eq!(lost.count(), 0, "of {} on {}", solid.len(), place.id);
    assert_eq!(solid.len(), drawn.len(), "{}", place.id);
    // Snow lies around a tree and does not lift it.
    for o in w.props.solids.iter().filter(|o| o.is_whole()) {
        let near = crate::weights(o.position.x, o.position.z, 2., w.posts());
        let ground = near.map(|(k, share)| f64::from(w.ground()[k]) * share);
        assert!(o.position.y < ground.iter().sum::<f64>() + 1e-6, "{o:?}");
    }
}

#[test]
fn a_scattered_log_clears_the_last_metres_of_a_run() {
    // Another seed throws the logs elsewhere. Their roots reach farther than one
    // sample of the scenery grid.
    let mut m = home().as_ref().clone();
    m.seed = u64::from(u32::MAX);
    let found = blocking(&built(&Arc::new(m)));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn the_gondola_cable_touches_each_roller_on_both_sides() {
    let rope = &world().ropes()[0];
    let up = rope.along();
    let along = DVec3::new(up.x, 0., up.y);
    for sign in [-1., 1.] {
        let offset = DVec3::new(-up.y, 0., up.x) * (sign * Rope::GAUGE);
        let mut wire = rope.cable(sign);
        // The cable continues past the last position of the grip and
        // into the housing, with the same elevation at either station.
        let lead = wire.next().unwrap() - (rope.posts[0] + offset);
        assert!((-2.2..-1.6).contains(&lead.dot(along)) && lead.y == 0.);
        for post in &rope.posts {
            assert!(wire.any(|p| p == *post + offset), "skipped {post}");
        }
        let end = wire.next().unwrap() - (*rope.posts.last().unwrap() + offset);
        assert!(end.abs_diff_eq(-lead, 1e-8));
        assert!(wire.next().is_none());
    }
}

#[test]
fn bell_house_staggers_cabins_and_their_passengers_together() {
    let w = world();
    let bell = DVec2::new(2688., 3594.);
    let mut starts = Vec::new();
    for rope in w.ropes() {
        let rides: Vec<_> = rope.ascents().collect();
        let bell_line = level(rope.posts[0]).distance(bell) < 105.;
        let spacing = if bell_line { 148. } else { 74. };
        assert_eq!(rides.len(), (rope.length() / spacing) as usize);
        if bell_line {
            starts.push(rides[0].start);
        }
        let up = rope.along();
        let arm = DVec3::new(-up.y, 0., up.x) * Rope::GAUGE;
        let middle = rope.point(rope.length() * 0.5);
        assert_eq!(rope.carriers(0.).count(), 2 * rides.len());
        for (i, ride) in rides.into_iter().enumerate() {
            let time = (ride.start + ride.end) * 0.5;
            let mut pair = rope.carriers(time).skip(2 * i);
            for offset in [arm, -arm] {
                assert!(pair.next().unwrap().position.distance(middle + offset) < 1e-7);
            }
        }
    }
    starts.sort_by(f64::total_cmp);
    assert_eq!(starts.len(), 7);
    assert!(starts.array_windows().all(|[a, b]| b - a > 3.));
}

#[test]
fn station_contacts_leave_the_cabin_lanes_open() {
    let station = Thing::new(Model::Station, DVec3::ZERO, DVec2::Y, 1., 0);
    // Upright cabin including its swing and the nose behind the grip.
    let clear = |x: f64, z: f64, r: f64| z + r < -1.35 || x.abs() + r + 1.2 < Rope::GAUGE;
    for &part in station.model.solids() {
        if let Solid::Post(x, z, radius, _) = part {
            assert!(clear(x, z, radius), "{part:?}");
        }
    }
    station.contacts(|c| {
        for p in c.axis {
            assert!(clear(p.x, p.z, c.radius), "{c:?}");
        }
    });
}

#[test]
fn alderhorn_keeps_every_surveyed_tower_clear_of_its_neighbours() {
    let w = world();
    for (i, (lift, rope)) in w.mountain().scenery.lifts.iter().zip(w.ropes()).enumerate() {
        assert_eq!(rope.posts.len(), lift.towers + 2, "lift {i}");
        let towers = &rope.posts[1..=lift.towers];
        for pair in towers.windows(2) {
            let span = level(pair[0]).distance(level(pair[1]));
            assert!(span >= 35., "lift {i} spans only {span} m");
        }
    }
}

#[test]
fn lifts_pass_over_a_skiers_head() {
    let w = world();
    check_lifts(w);
    check_departures(w);
    check_platforms(w);
}

fn check_platforms(w: &World) {
    for (index, rope) in w.ropes().iter().enumerate() {
        let up = rope.along();
        let across = DVec2::new(-up.y, up.x);
        let length = rope.length();
        // Behind the last tower the line can plunge into the upper
        // drive. Even the steepest chord must clear the roof shoulder
        // (1.15 m along the cabin plus yaw, 2.22 m below the grip).
        let tower = rope.posts[rope.posts.len() - 2];
        let line: Vec<_> = rope.cable(0.).skip_while(|p| *p != tower).collect();
        assert!(line.len() >= 3, "missing last tower on lift {index}");
        for &[a, b] in line.array_windows() {
            let grade = (b.y - a.y).abs() / level(a).distance(level(b));
            assert!(grade * 1.152 + 0.03 < 2.22, "lift {index} grade {grade}");
        }
        for top in [false, true] {
            let at = |d| rope.point(if top { length - d } else { d });
            let station = at(0.);
            let mut drive = None;
            w.things(station.x, station.z, 1., &mut |t| {
                if (t.model == Model::Station || t.model.has_platforms())
                    && level(t.position).distance(level(station)) < 1e-6
                {
                    drive = Some(t.point(DVec3::Y * 4.6).y);
                }
            });
            assert!((drive.unwrap() - station.y).abs() < 1e-6);
            for i in 0..=64 {
                let d = f64::from(i) * 0.25;
                let p = at(d);
                for side in [-1., 1.] {
                    let centre = level(p) + across * (side * Rope::GAUGE);
                    for yaw in [-0.05, 0.05] {
                        let front = (up + across * yaw).normalize();
                        let right = (across - up * yaw).normalize();
                        // Both corners of the bevel at the floor, sill and body.
                        for (x, z, drop) in [
                            (0.78, 0.61, 4.45),
                            (0.48, 0.91, 4.45),
                            (0.96, 0.83, 4.28),
                            (0.70, 1.09, 4.28),
                            (1.10, 1.10, 3.72),
                            (0.95, 1.25, 3.72),
                        ] {
                            for dx in [-x, x] {
                                for dz in [-z, z] {
                                    let q = centre + right * dx + front * dz;
                                    let gap = p.y - drop - w.height(q.x, q.y);
                                    assert!(gap > 0., "lift {index} top={top} at {d} m: {gap} m");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn check_departures(w: &World) {
    for (index, rope) in w.ropes().iter().enumerate() {
        let start = rope.posts[0];
        let span = rope.posts[1] - start;
        let run = level(span).length();
        let id = &w.mountain().id;
        assert!(
            run >= 5. && span.y <= run,
            "{id} line {index} climbs {} m in {run} m at the station",
            span.y
        );
        // The cabin is upright as the hanger climbs. Check the uphill edge
        // of its floor on both wires from the end of the platform.
        let up = rope.along();
        let across = DVec2::new(-up.y, up.x);
        for at in 6..30 {
            let p = rope.point(f64::from(at));
            for side in [-Rope::GAUGE, Rope::GAUGE] {
                for corner in [-0.8, 0.8] {
                    let q = level(p) + up + across * (side + corner);
                    let gap = p.y - 4.6 - w.surface(q.x, q.y).height;
                    assert!(gap > 0., "{id} line {index} floor gap {gap} m at {at} m");
                }
            }
        }
        // The village line crosses a finish just beyond its first tower.
        // Allow for the gable and lantern above the bottom of the truss.
        for at in 30..120 {
            let p = rope.point(f64::from(at));
            for side in [-Rope::GAUGE, Rope::GAUGE] {
                let q = p + DVec3::new(across.x, 0., across.y) * side;
                for goal in w.finishes() {
                    if goal.signed_along(q).abs() < 2.
                        && goal.lateral(q).abs() < goal.half_width + 1.8
                    {
                        let gap = p.y - 4.6 - goal.beam_y - 5.;
                        assert!(gap > 0., "{id} line {index} finish gap {gap} m at {at} m");
                    }
                }
            }
        }
    }
}

pub(super) fn check_lifts(w: &World) {
    assert!(w.ropes().len() >= 2);
    let mut low = vec![];
    let lines = lines(w.mountain());
    for (index, rope) in w.ropes().iter().enumerate() {
        // The floor of a cabin hangs 4.6 m under the rope.
        let hangs = 4.6;
        let across = DVec2::new(-rope.along().y, rope.along().x) * Rope::GAUGE;
        for at in (30..rope.length() as usize - 30).step_by(3) {
            let p = rope.point(at as f64);
            for side in [-1., 1.] {
                let q = level(p) + across * side;
                let room = p.y - hangs - w.surface(q.x, q.y).height;
                let on_line = lines
                    .iter()
                    .any(|l| l.1.iter().any(|p| p.distance(q) < 12.));
                let least = if on_line { 5. } else { 3. };
                if room < least {
                    low.push(format!(
                        "{} line {index} hangs {room:.1} m over the snow at {q}, {at} m up",
                        w.mountain().id
                    ));
                }
            }
        }
    }
    assert!(low.is_empty(), "{low:#?}");
}

#[test]
fn mistakes_in_the_scenery_are_named() {
    let error = |scenery: &str| {
        let text = PARK.trim_end().strip_suffix(')').unwrap();
        let text = format!("{text}scenery: ({scenery}))");
        Mountain::parse("dummy", &text, &slope(81)).err().unwrap()
    };
    assert!(error("places: [(what: Barn, at: By(7, 10, 20))]").contains("Barn"));
    assert!(
        error("rows: [(what: Pole, line: 0, from: 10, to: 9000, every: 20, sides: [9])]")
            .contains("Pole")
    );
    assert!(error("places: [(what: Castle, at: At(9, 9))]").contains("Castle"));
    assert!(error("shapes:[Moguls(By(0,70,9),-10,6,0.7)]").contains("Moguls"));
    assert!(error("shapes:[Rollers(At(200,90),4,0,6,1)]").contains("Rollers"));
}

#[test]
fn bump_lines_change_the_ski_surface_and_leave_a_clear_way_past() {
    let plain = furnished("");
    let shaped =
        furnished("shapes: [Moguls(By(0,100,10),88,7,0.8), Rollers(By(0,340,10),5,16,7,0.9)]");
    for at in [100, 340] {
        let (p, down) = Spot::By(0, at, 10.).find(shaped.mountain());
        let delta = |q: DVec2| shaped.height(q.x, q.y) - plain.height(q.x, q.y);
        let mut crests = 0;
        let mut above = false;
        let mut bank_change = 0_f64;
        for i in -40..=40 {
            let q = p + down * i as f64;
            let left = delta(q - down.perp() * 2.);
            let right = delta(q + down.perp() * 2.);
            let high = if at == 100 {
                left - right > 0.15
            } else {
                delta(q) > 0.5
            };
            crests += usize::from(high && !above);
            above = high;
            // The graded ground on both banks must be untouched. Wind
            // and fill spread a little loose snow across adjacent cells.
            for sign in [-1., 1.] {
                let b = q + down.perp() * (sign * 13.);
                for (k, _) in crate::weights(b.x, b.y, 2., plain.side.n()) {
                    assert_eq!(plain.side.ground[k], shaped.side.ground[k]);
                }
                // Beyond the fill stencil, verify the snow surface too.
                let far = q + down.perp() * (sign * 34.);
                bank_change = bank_change.max(delta(far).abs());
            }
            // Check the ski contact normal between posts.
            let x = q.x + 1.3;
            let z = q.y + 1.3;
            let point = shaped.surface(x, z);
            let slope = (shaped.height(x + 0.01, z) - shaped.height(x - 0.01, z)) / 0.02;
            assert!((point.dhdx - slope).abs() < 0.005);
        }
        assert!(bank_change < 0.01, "bank shifted by {bank_change} m");
        if at == 100 {
            assert!(crests >= 6, "only {crests} staggered mounds");
        } else {
            assert_eq!(crests, 5);
        }
    }
}

#[test]
fn refuge_deck_supports_the_skiers_path() {
    let w = world();
    let house = w
        .props
        .things
        .iter()
        .find(|t| t.model == Model::Refuge)
        .unwrap();
    let on = house.point(DVec3::new(0., 0.23, 7.4));
    assert!(w.props.deck(on.x, on.z).is_some());
    let blocked = |x, z| {
        let p = house.point(DVec3::new(x, 0.6, z));
        let mut hit = false;
        w.props.solids(p.x, p.z, 0.1, &mut |o| {
            hit |= o.kind == ObstacleKind::Tree && o.position.y + o.height >= p.y;
        });
        hit
    };
    assert!(blocked(0., 10.2) && blocked(3.6, 7.8));
    assert!(!blocked(0., 7.4) && !blocked(6., 7.4));
    let off = house.point(DVec3::new(6.3, 0., 7.4));
    assert!(w.props.deck(off.x, off.z).is_none());
    for x in [-5.9, 0., 5.9] {
        for z in [4.5, 7.4, 10.2] {
            let deck = house.point(DVec3::new(x, 0.23, z));
            let ground = w.height(deck.x, deck.z);
            assert!(ground >= deck.y - 1e-5, "{deck:?} over {ground}");
        }
    }

    use firn_sim::{sim::Sim, snapshot::SkierMode};
    let start = house.point(DVec3::new(-4., 0.23, 6.2));
    let heading = (house.point(DVec3::new(4., 0.23, 6.2)) - start).normalize();
    let mut sim = Sim::new(
        w,
        Spawn {
            x: start.x,
            z: start.z,
            heading,
            speed: 8.,
        },
        Default::default(),
    );
    for _ in 0..1000 {
        sim.step(w, &Default::default());
        let s = sim.snapshot();
        assert_eq!(s.mode, SkierMode::Skiing);
        for ski in &s.skis {
            assert!(ski.pose.p.y > start.y - 0.04);
        }
    }
    assert!((sim.snapshot().com - start).dot(heading) > 6.);
}

/// Sample the live spatial queries for solids and smaller props on each map.
/// An unrelated collider in the same cell does not count.
pub(super) fn check_contacts(w: &World) {
    for expected in w
        .props
        .solids
        .iter()
        .chain(w.trees())
        .chain(w.rocks())
        .step_by(97)
    {
        let p = expected.position;
        let mut found = 0;
        w.obstacles(p.x, p.z, 0., &mut |o| {
            found += usize::from(std::ptr::eq(o, expected))
        });
        assert_eq!(found, 1, "{}: {expected:?}", w.mountain().id);
    }
    for t in w.props.things.iter().step_by(17) {
        if t.model == Model::PerchRock {
            let mut faces = 0;
            w.rock_faces(t.position, t.size * 2., &mut |_| faces += 1);
            assert!(faces > 0);
            continue;
        }
        let mut covered = false;
        t.contacts(|expected| {
            for p in expected.axis {
                let mut found = false;
                w.contacts(p.x, p.z, 0., 0., &mut |c| found |= c == expected);
                assert!(found, "{}: {t:?} lost {expected:?}", w.mountain().id);
            }
            covered = true;
        });
        let soft = t.model == Model::Dwarf && t.size < 2.;
        if !covered || (!soft && !t.model.solids().is_empty()) {
            covered = false;
            if granite::shapes(t.model) != 0 {
                w.rock_blocks(t.position.x, t.position.z, 0., &mut |planes| {
                    covered |= planes.iter().any(|p| {
                        p.normal.y == 0. && level(p.point).distance(level(t.position)) <= t.size
                    });
                });
                assert!(covered, "missing granite {t:?}");
                continue;
            }
            let plain = t.model.solids().first().map(|solid| match solid {
                Solid::Ball(x, _, z, _) | Solid::Post(x, z, _, _) => (*x, *z),
            });
            let p = match plain {
                Some((x, z)) => t.point(DVec3::new(x, 0., z)),
                None => t.position,
            };
            w.props.solids(p.x, p.z, 0., &mut |o| {
                covered |= level(p).distance(level(o.position)) < 1e-6;
            });
        }
        assert!(covered, "{}: {t:?} has no collider", w.mountain().id);
    }
}

#[test]
fn old_pine_blocks_the_elbow_but_leaves_the_air_above_its_foot_clear() {
    use firn_sim::sim::Sim;
    let w = furnished("places: [(what: OldPine, at: At(490, 324), size: 10, turn: 90)]");
    let tree = &w.props.things[0];
    let crosses = |across, lift| {
        let p = tree.point(DVec3::X * across);
        let spawn = Spawn {
            x: p.x + 3.,
            z: p.z,
            heading: DVec3::NEG_X,
            speed: 18.,
        };
        let mut sim = Sim::new(&w, spawn, Default::default());
        let s = &mut sim.skier;
        for body in [&mut s.upper, &mut s.pelvis].into_iter().chain(&mut s.feet) {
            body.pose.p.y += lift;
        }
        for _ in 0..900 {
            sim.step(&w, &Default::default());
            if sim.fall().is_some() {
                return false;
            }
            if sim.snapshot().com.x < p.x - 3. {
                return true;
            }
        }
        panic!("stopped near the trunk");
    };
    assert_eq!(
        [
            crosses(0., 0.),
            crosses(0.12, 3.),
            crosses(0.24, 6.4),
            crosses(0., 6.4)
        ],
        [false, false, false, true],
        "crossing the foot, elbow, upper trunk and the gap"
    );
}

#[test]
fn birch_has_three_separate_stems_above_the_fork() {
    use firn_sim::terrain::ContactKind;
    for variant in 0..3 {
        let t = Thing::new(Model::Birch, DVec3::ZERO, DVec2::X, 10., variant);
        let [Solid::Post(_, _, _, h)] = t.model.solids() else {
            panic!("missing birch foot")
        };
        assert!(*h < 0.5);
        for (y, clear) in [(5., 0.20), (6., 0.35)] {
            let mut stems = vec![];
            t.contacts(|c| {
                let [a, b] = c.axis;
                if c.kind == ContactKind::Barrier && (a.y..b.y).contains(&y) {
                    let p = level(a.lerp(b, (y - a.y) / (b.y - a.y)));
                    let gap = p.length() - c.radius;
                    eprintln!("birch {variant} height {y} gap {gap:.3}");
                    assert!(gap > clear);
                    stems.push(p);
                }
            });
            assert_eq!(stems.len(), 3);
            for (i, p) in stems.iter().enumerate() {
                assert!(stems[..i].iter().all(|q| p.distance(*q) > 0.4));
            }
        }
    }
}

#[test]
fn hit_spans_and_spires_but_leave_space_above_and_below() {
    use firn_sim::{sim::Sim, snapshot::SimEvent};
    // Aim beyond the lamp stems and above the bases of the spires.
    for (model, size, across, lift) in [
        (Model::Sign, 1., -0.78, 0.45),
        (Model::Lantern, 1., 0.66, 0.9),
        (Model::PaperLantern, 1., 0.55, 0.45),
        (Model::Needle, 24., 0., 17.),
        (Model::Chalk, 24., 0., 17.),
        (Model::Fin, 8., 0.18, 5.),
        (Model::Serac, 8., 0., 6.5),
        (Model::Serac, 8., -0.06, 7.6),
        (Model::Log, 1.5, 0.4, 0.74),
        (Model::Log, 1.5, -3.78, 0.),
        (Model::Hut, 1., -4.7, 5.6),
        (Model::Chalet, 1., 4.95, 3.1),
        (Model::Church, 1., -7., 22.4),
        (Model::Mast, 1., 2.2, 0.),
        (Model::Cross, 1., 0.8, 2.8),
        (Model::Station, 1., 0., 3.8),
        (Model::GondolaTower, 1., 2.8, 17.),
        (Model::Floodlight, 1., 1., 8.7),
        (Model::Groomer, 1., 2.15, 0.),
    ] {
        // Approach the balcony along the front of the house. The other
        // runs cross the model from front to back.
        let (turn, axis, approach) = match model {
            Model::Chalet => (0, DVec3::Z, 7.),
            Model::Church | Model::Hut | Model::Serac | Model::Groomer => (90, DVec3::X, 6.),
            _ => (90, DVec3::X, 3.),
        };
        let w = furnished(&format!(
            "places: [(what: {model:?}, at: At(490, 324), size: {size}, turn: {turn})]"
        ));
        let t = &w.props.things[0];
        // Aim through the high tooth. The saddle is lower than a skier
        // passing five metres above the snow, and the cuts are mirrored.
        let across = if model == Model::Fin {
            assert_eq!(t.size, size);
            if (t.variant as usize).is_multiple_of(granite::shapes(model)) {
                -across
            } else {
                across
            }
        } else {
            across
        };
        let p = t.point(axis * across);
        let outcome = |height, start| {
            let spawn = Spawn {
                x: p.x + start,
                z: p.z,
                heading: DVec3::NEG_X,
                speed: 18.,
            };
            let mut sim = Sim::new(&w, spawn, Default::default());
            let s = &mut sim.skier;
            for body in [&mut s.upper, &mut s.pelvis].into_iter().chain(&mut s.feet) {
                body.pose.p.y += height;
            }
            let mut knocked = false;
            for _ in 0..900 {
                sim.step(&w, &Default::default());
                knocked |= sim
                    .snapshot()
                    .events
                    .iter()
                    .any(|event| matches!(event, SimEvent::ObstacleHit { rock: false, .. }));
                if sim.fall().is_some() || sim.snapshot().com.x < p.x - approach {
                    return (sim.fall().is_some(), knocked);
                }
            }
            panic!("stopped near {model:?}");
        };
        let (fell, knocked) = outcome(lift, approach);
        if model == Model::Hut {
            assert!(knocked && !fell, "the flag should give way");
        } else {
            assert!(fell, "passed through {model:?} at {lift} m");
        }
        let (clear, start) = match model {
            // This slope leaves just 1.3 m under the uphill corner of
            // the balcony. Ski out from the middle, where there's room.
            Model::Chalet => {
                assert!(outcome(0., approach).0);
                (0., 1.)
            }
            Model::Station | Model::GondolaTower | Model::Floodlight => (0., approach),
            Model::Needle | Model::Chalk | Model::Fin | Model::Serac => (size * 1.2, approach),
            _ => (lift + 4., approach),
        };
        assert_eq!(
            outcome(clear, start),
            (false, false),
            "hit empty space near {model:?}"
        );
    }
}

#[test]
fn getting_up_avoids_the_roots_of_a_fallen_log() {
    use firn_sim::{
        crash::{CrashStart, Ragdoll},
        sim::Sim,
    };
    let w = furnished("places: [(what: Log, at: At(490, 324), size: 2)]");
    let p = w.props.things[0].point(DVec3::new(-3.65, 0.25, 0.7));
    let sim = Sim::new(
        &w,
        Spawn {
            x: p.x,
            z: p.z,
            heading: DVec3::NEG_X,
            speed: 0.,
        },
        Default::default(),
    );
    let s = sim.skier;
    let fall = Ragdoll::from_skier(&CrashStart {
        upper: s.upper,
        pelvis: s.pelvis,
        feet: s.feet,
        attached: [true; 2],
        seed: 0,
    });
    let spawn = fall.place(&w, 0.).unwrap();
    assert!(
        (spawn.x - p.x).abs() > 0.4 || (spawn.z - p.z).abs() > 1.,
        "standing among the roots: {spawn:?} at {p:?}"
    );
}

#[test]
fn the_leaning_serac_catches_its_outer_corner_only_on_the_wider_mesh() {
    let places = (0..12)
        .map(|i| {
            format!(
                "(what: Serac, at: At({}, 324), size: 8, turn: 90)",
                318 + 20 * i
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let w = furnished(&format!("places: [{places}]"));
    let mut seen = [false; 2];
    for t in &w.props.things {
        let shape = (t.variant % 2) as usize;
        seen[shape] = true;
        let hits = |x| {
            let p = t.point(DVec3::new(x, 0., 0.173));
            let mut hit = false;
            w.props.solids(p.x, p.z, 0., &mut |o| {
                hit |= p.distance(o.position) < o.radius;
            });
            hit
        };
        assert_eq!(hits(0.625), shape == 1);
        assert!(!hits(0.665));
    }
    assert_eq!(seen, [true; 2]);
}

/// On a slope only what is below the foot goes down. The rest of a wire stays
/// where it is drawn.
#[test]
fn the_wires_of_a_mast_are_hit_where_they_are_drawn() {
    let wires = |root| {
        let mut mast = Thing::new(Model::Mast, DVec3::ZERO, DVec2::Y, 1.4, 0);
        mast.root = root;
        let mut above = Vec::new();
        mast.contacts(|c| {
            if c.axis[0].y.min(c.axis[1].y) > -1e-9 {
                above.push(c.axis);
            }
        });
        above
    };
    let level = wires(0.);
    assert_eq!(level.len(), 3);
    assert_eq!(level, wires(12.));
}

#[test]
fn station_rails_stop_a_skier_on_both_sides_but_leave_the_doors_open() {
    let w = world();
    let mut terminal = None;
    w.things(2768., 3588., 1., &mut |t| {
        if t.model == Model::Station {
            terminal = Some(*t);
        }
    });
    let station = terminal.unwrap();
    let solid = |x, y, z| {
        let p = station.point(DVec3::new(x, y, z));
        let mut found = false;
        w.contacts(p.x, p.z, 0.001, 90.979, &mut |c| {
            let [a, b] = c.axis;
            let d = b - a;
            let u = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
            found |= c.kind == firn_sim::terrain::ContactKind::Barrier
                && (a + u * d).distance(p) <= c.radius;
        });
        found
    };
    for x in [-1.51, 1.51] {
        for end in [-1., 1.] {
            for z in [0.84, 1.09, 1.45, 2.60] {
                assert!(solid(x, 1.23, end * z), "handrail at {x}, {end} * {z}");
            }
            for y in [0.3, 0.74, 1.21] {
                assert!(solid(x, y, end * 0.84));
                assert!(!solid(x, y, end * 0.70));
                assert!(!solid(0., y, end * 1.72));
            }
            assert!(!solid(x, 1.4, end * 1.72));
        }
    }
}

#[test]
fn west_dock_leaves_the_gates_and_the_swept_cabins_clear() {
    let t = Thing::new(Model::WestDock, DVec3::ZERO, DVec2::Y, 1., 0);
    let mut pieces = vec![];
    t.contacts(|c| {
        // Each strip must clear the cabin even with yaw and a 1:1 lead.
        assert!(
            c.axis.iter().all(|p| p.z + c.radius < -1.305)
                || c.axis.iter().all(|p| p.x.abs() + c.radius < 2.2375)
                || (c.axis[0].x * c.axis[1].x > 0.
                    && c.axis.iter().all(|p| p.x.abs() - c.radius > 4.5625))
                || c.axis
                    .iter()
                    .all(|p| p.y - c.radius > 5.285 + (p.z + c.radius).max(0.)),
            "{c:?}"
        );
        pieces.push(c);
    });
    let blocked = |x, y, z| {
        let point = DVec3::new(x, y, z);
        pieces.iter().any(|c| {
            let [a, b] = c.axis;
            let d = b - a;
            let q = (point - a).dot(d) / d.length_squared().max(1e-8);
            point.distance(a + d * q.clamp(0., 1.)) <= c.radius + 0.04
        })
    };
    for i in -160..=40 {
        let z = f64::from(i) * 0.1;
        for x in [-1.54, 0., 1.54] {
            assert!(!blocked(x, 0.25, z) && !blocked(x, 1.8, z));
        }
    }
    for side in [-1., 1.] {
        assert!(!blocked(side * 1.64, 1.22, 0.));
        assert!(blocked(side * 1.64, 1.22, 1.6));
        assert!(blocked(side * 5.35, 0.25, 1.55));
        assert!(blocked(
            side * 5.35,
            (0.32 + dock::support(2.6)) * 0.5,
            2.075
        ));
        assert!(!blocked(side * 5.35, 2.86, 1.55));
    }
    assert!(blocked(0., 4.44, 0.));
    assert!(!blocked(0., 6.5, 0.) && !blocked(5.35, 6.5, 1.55));
    assert!(blocked(-3.6, 1., -8.) && blocked(3.6, 1.4, -8.));
    assert!(blocked(3., 0.45, -7.6) && !blocked(-3.6, 0.45, -7.6));
    assert!(blocked(1.60, 1., -11.));
    for z in [-15.5, -7., 0., 3.75] {
        assert!(blocked(1., dock::ceiling(z) + 0.37, z));
    }
}

#[test]
fn west_dock_stands_on_a_lift_with_two_walkable_platforms() {
    let w = furnished(
        "lifts:[(from:(32,112),to:(32,22),height:15,towers:2,from_station:WestDock,to_station:WestDock)],",
    );
    check_platforms(&w);
    let mut found = false;
    w.things(32., 112., 1., &mut |t| {
        if t.model != Model::WestDock {
            return;
        }
        found = true;
        for side in [-1., 1.] {
            let at = t.point(DVec3::new(side * 1.78, 0.30, 0.));
            assert!((w.props.deck(at.x, at.z).unwrap() - at.y).abs() < 1e-9);
            assert!((w.surface(at.x, at.z).height - at.y).abs() < 0.01);
            assert!(w.snow_bed(at.x, at.z).height < at.y - 0.1);
        }
        assert!(w.props.deck(t.position.x, t.position.z).is_none());
    });
    assert!(found);
}

#[test]
fn west_dock_can_be_skied_right_through_in_both_directions() {
    use firn_sim::{sim::Sim, snapshot::SkierMode};
    let w =
        furnished("lifts:[(from:(32,112),to:(32,22),height:15,towers:2,from_station:WestDock)],");
    for (z, heading) in [(129., DVec3::NEG_Z), (107., DVec3::Z)] {
        let mut sim = Sim::new(
            &w,
            Spawn {
                x: 32.,
                z,
                heading,
                speed: 22.,
            },
            Default::default(),
        );
        for _ in 0..1150 {
            sim.step(&w, &Default::default());
            assert_eq!(sim.snapshot().mode, SkierMode::Skiing);
        }
        assert!((sim.snapshot().com.z - z) * heading.z > 21.);
    }
}

#[test]
fn gondola_ladder_catches_a_ski_beyond_the_mast() {
    let tower = Thing::new(Model::GondolaTower, DVec3::ZERO, DVec2::Y, 1., 0);
    let mut rung = false;
    let mut rail = false;
    tower.contacts(|c| {
        let [a, b] = c.axis;
        if a.z > 0.75 && a.y < 3. {
            rung |= a.x < 0. && b.x > 0. && a.y == 2.6;
            rail |= a.x == b.x && b.y == 15.8;
        }
    });
    assert!(rung && rail);
}

#[test]
fn folded_stations_leave_the_ski_lane_and_swept_carriers_clear() {
    for (model, s) in [
        (Model::EastDock, &head::EAST_DOCK),
        (Model::Icehouse, &head::ICEHOUSE),
        (Model::Sugarhouse, &head::SUGARHOUSE),
        (Model::Crowbar, &head::CROWBAR),
    ] {
        let t = Thing::new(model, DVec3::ZERO, DVec2::Y, 1., 0);
        let mut pieces = vec![];
        t.contacts(|c| {
            assert!(
                c.axis.iter().all(|p| p.z + c.radius < -1.305)
                    || c.axis.iter().all(|p| p.x.abs() + c.radius < 2.2375)
                    || (c.axis[0].x * c.axis[1].x > 0.
                        && c.axis.iter().all(|p| p.x.abs() - c.radius > 4.5625))
                    || c.axis
                        .iter()
                        .all(|p| p.y - c.radius > 5.285 + (p.z + c.radius).max(0.)),
                "{c:?}"
            );
            pieces.push(c);
        });
        let blocked = |x, y, z| {
            let p = DVec3::new(x, y, z);
            pieces.iter().any(|c| {
                let [a, b] = c.axis;
                let d = b - a;
                let t = (p - a).dot(d) / d.length_squared().max(1e-12);
                p.distance(a + d * t.clamp(0., 1.)) <= c.radius + 0.04
            })
        };
        for i in -130..=50 {
            let z = f64::from(i) * 0.1;
            for x in [-1.54, 0., 1.54] {
                assert!(!blocked(x, 0.10, z) && !blocked(x, 1.80, z));
            }
        }
        let Some(s) = &s.room else {
            for i in -180..=0 {
                assert!(!blocked(f64::from(i) * 0.1, 1., -5.5));
            }
            continue;
        };
        for i in 0..=100 {
            let x = 2.76 + (s.room_width - 0.32) * f64::from(i) / 100.;
            assert!(blocked(x, 1.55, -6.), "front wall at {x}");
        }
        assert!(blocked(5.8, 0.45, -5.58) && !blocked(3.8, 1., -5.6));
        assert!(blocked(0., 4.44, 0.) && !blocked(0., 3.95, 0.));
        assert!(blocked(0., 7.10, -3.));
        let end = s.room_edge();
        assert!(blocked(end, 1., -7.));
        assert!(blocked(end - 1., s.room_roof(end - 1.) + 0.15, -7.));
    }
}

#[test]
fn crowbar_hut_stops_at_the_closed_leaf_and_glass_but_leaves_the_approach_clear() {
    let hut = Thing::new(Model::CrowbarHut, DVec3::ZERO, DVec2::Y, 1., 0);
    let hit = |p: DVec3| {
        let mut hit = false;
        hut.contacts(|c| {
            let [a, b] = c.axis;
            let d = b - a;
            let t = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
            hit |= (p - a - t * d).length() <= c.radius + 0.04;
        });
        hit
    };
    let p = DVec3::new;
    assert!(hit(p(-1., 1., 1.63)) && hit(p(1., 1.34, 1.69)));
    assert!(hit(p(-1.86, 4.3, 0.)) && !hit(p(1., 3.3, 0.)));
    for i in 0..=20 {
        let z = 1.85 + f64::from(i) * 0.1;
        for x in [-1.3, -1., -0.7] {
            assert!(!hit(p(x, 0.1, z)) && !hit(p(x, 1.8, z)));
        }
    }
}
