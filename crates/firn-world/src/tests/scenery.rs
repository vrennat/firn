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
/// Solid things too close to a line, or where a jump starts or lands.
fn blocking(w: &World) -> Vec<String> {
    let m = w.mountain();
    let mut found = vec![];
    let lines = lines(m);
    let mut solids = all_solids(w);
    // Project solid spans onto the clearance strip as well as their posts.
    // Include low-hanging ends and the centres of long spans.
    for t in &w.props.things {
        t.contacts(|c| {
            if c.kind != firn_sim::terrain::ContactKind::Barrier {
                return;
            }
            let [a, b] = c.axis;
            let steps = level(a).distance(level(b)).ceil().max(1.) as usize;
            for i in 0..=steps {
                let p = a.lerp(b, i as f64 / steps as f64);
                // As for the ropes, six metres of headroom over a run is clear.
                let room = p.y - c.radius - w.height(p.x, p.z);
                if room > 6. {
                    continue;
                }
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
    // Snow lies around a tree and does not lift it. Playtest, 2026-12-27: "the tree hieght
    // doesn't really make sense with snow pack does it?"
    for o in w.props.solids.iter().filter(|o| o.is_whole()) {
        let near = crate::weights(o.position.x, o.position.z, 2., w.posts());
        let ground = near.map(|(k, share)| f64::from(w.ground()[k]) * share);
        assert!(o.position.y < ground.iter().sum::<f64>() + 1e-6, "{o:?}");
    }
}

#[test]
fn a_scattered_log_clears_the_last_metres_of_a_run() {
    // This Expedition seed used to put a root 9.2 m from the end of Chalk
    // Flute, three metres past the last sample on the scenery grid.
    let mut m = mountains()[0].as_ref().clone();
    m.seed = u64::from(u32::MAX);
    let (x, z) = m.route(4).last().unwrap();
    let w = built(&Arc::new(m));
    w.props.solids(x, z, CLEAR, &mut |o| {
        panic!("solid at the finish: {o:?}");
    });
    w.contacts(x, z, CLEAR, 0., &mut |c| {
        assert_ne!(c.kind, firn_sim::terrain::ContactKind::Barrier, "{c:?}");
    });
}

#[test]
fn skis_clear_obstacles_on_the_way_to_mountain_rails() {
    use crate::rails::trial::{Entry, attempt};
    for (place_id, rail_name) in [
        ("firn", "Bellwether log"),
        ("firn", "Apron table"),
        ("paperwood", "Birch log"),
    ] {
        let mut w = World::build(mountain(place_id).unwrap()).unwrap();
        w.apply_conditions(&firn_sim::weather::presets()[0], &SnowTuning::default());
        let index = w
            .rails()
            .iter()
            .position(|r| r.plan.name == rail_name)
            .unwrap();
        let ride = attempt(&w, index, &Entry::default(), |_, _| {});
        assert!(ride.fell.is_none(), "{place_id}/{rail_name}: {ride:?}");
        assert!(
            ride.slid > 0.9 * w.rails()[index].length(),
            "{place_id}/{rail_name}: {ride:?}"
        );
    }
}

#[test]
fn a_pop_to_either_side_of_a_mountain_rail_finds_only_snow() {
    for id in ["firn", "stormglass", "paperwood"] {
        let w = World::build(mountain(id).unwrap()).unwrap();
        for rail in w.rails() {
            let mut s = -10.0;
            while s < rail.length() + 20.0 {
                let p = rail.at(s).p;
                let name = &rail.plan.name;
                w.obstacles(p.x, p.z, 4.0, &mut |o| {
                    panic!("{id}/{name}: {o:?} stands beside it at {s} m");
                });
                w.contacts(p.x, p.z, 4.0, 0.0, &mut |c| {
                    panic!("{id}/{name}: {c:?} beside it at {s} m");
                });
                s += 1.0;
            }
        }
    }
}

#[test]
fn lifts_pass_over_a_skiers_head() {
    check_lifts(world());
    check_lifts(&built(crate::mountain(crate::HOME).unwrap()));
}

pub(super) fn check_lifts(w: &World) {
    assert!(w.ropes().len() >= 2);
    let mut low = vec![];
    let lines = lines(w.mountain());
    for (index, rope) in w.ropes().iter().enumerate() {
        // The seats of a chair hang 3 m under the rope, the floor of a cabin 4.6 m.
        let hangs = match rope.kind {
            LiftKind::Disused => 3.,
            LiftKind::Gondola => 4.6,
        };
        let across = DVec2::new(-rope.along().y, rope.along().x) * rope.gauge();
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
                        "{} line {index} {:?} hangs {room:.1} m over the snow at {q}, {at} m up",
                        w.mountain().id,
                        rope.kind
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
    // Mount Firn, Kestrel Comb, run 6a2d5 at 54.37 s.
    assert!(w.props.deck(1535.672, 1250.383).is_some());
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
            let p = match t.model.solids().first() {
                Some(Solid::Ball(x, _, z, _) | Solid::Post(x, z, _, _)) => {
                    t.point(DVec3::new(*x, 0., *z))
                }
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
fn hit_spans_and_spires_but_leave_space_above_and_below() {
    use firn_sim::{sim::Sim, snapshot::SimEvent};
    // The Cinderbank fence is 1.5 times normal size. Aim between its
    // posts, beyond the lamp stems and above the bases of the spires.
    for (model, size, across, lift) in [
        (Model::SlatFence, 1.5, 0.35, 0.),
        (Model::SnowBridge, 1., 1.5, 0.),
        (Model::Sign, 1., -0.78, 0.45),
        (Model::Lantern, 1., 0.66, 0.9),
        (Model::PaperLantern, 1., 0.55, 0.45),
        (Model::Needle, 24., 0., 17.),
        (Model::Chalk, 24., 0., 17.),
        (Model::Fin, 8., 0., 6.2),
        (Model::Serac, 8., 0., 6.5),
        (Model::Serac, 8., -0.06, 7.6),
        (Model::Log, 1.5, 0.4, 0.74),
        (Model::Log, 1.5, -3.78, 0.),
        (Model::Hut, 1., -4.7, 5.6),
        (Model::Chalet, 1., 4.95, 3.1),
        (Model::Church, 1., -7., 22.4),
        (Model::Mast, 1., 2.2, 0.),
        (Model::Bell, 1., 0., 2.3),
        (Model::Cross, 1., 0.8, 2.8),
        (Model::Footbridge, 1., 0., 2.4),
        (Model::FallenChair, 1., 1.4, 0.),
        (Model::Station, 1., 0., 3.8),
        (Model::Pylon, 1., 1.85, 9.),
        (Model::GondolaTower, 1., 2.8, 17.),
        (Model::Floodlight, 1., 1., 8.7),
    ] {
        // Approach the balcony along the front of the house. The other
        // runs cross the model from front to back.
        let (turn, axis, approach) = match model {
            Model::Chalet => (0, DVec3::Z, 7.),
            Model::Church | Model::Hut | Model::Serac => (90, DVec3::X, 6.),
            _ => (90, DVec3::X, 3.),
        };
        let w = furnished(&format!(
            "places: [(what: {model:?}, at: At(490, 324), size: {size}, turn: {turn})]"
        ));
        let t = &w.props.things[0];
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
            Model::Station | Model::Pylon | Model::GondolaTower | Model::Floodlight => {
                (0., approach)
            }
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
fn getting_up_avoids_the_arm_of_a_fallen_chair() {
    use firn_sim::{
        crash::{CrashStart, Ragdoll},
        sim::Sim,
    };
    let w = furnished("places: [(what: FallenChair, at: At(490, 324), turn: 90)]");
    let p = w.props.things[0].point(DVec3::new(1.85, 0.42, 0.));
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
        "standing inside the arm: {spawn:?} at {p:?}"
    );
}
