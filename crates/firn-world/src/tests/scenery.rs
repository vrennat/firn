//! What stands beside the marked lines, and what it may not do.
use super::*;
use crate::{generate::CARVED, scenery::*};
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
/// A place in winter. The first mountain is built only once.
fn built(m: &Arc<Mountain>) -> World {
    let mut w = World::build(m).unwrap();
    w.apply_conditions(&winter(), &SnowTuning::default());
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
    for o in all_solids(w) {
        let at = level(o.position);
        for (name, line) in &lines {
            if !line.iter().step_by(16).any(|p| p.distance(at) < 40.) {
                continue;
            }
            let near = line.iter().map(|p| p.distance(at)).enumerate();
            let (k, d) = near.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            if d - o.radius < CLEAR {
                found.push(format!("{:.1} m from {name} at {k} m: {o:?}", d - o.radius));
            }
        }
        for jump in m.jumps() {
            let ((x, z), dir) = m.lip(jump);
            let (from, dir) = (at - DVec2::new(x, z), DVec2::from(dir));
            let (run, side) = (from.dot(dir), from.perp_dot(dir).abs());
            if (-40.0..70.).contains(&run) && side - o.radius < 1.3 * jump.width {
                found.push(format!("in the way of {jump:?}, {run:.0} m past it: {o:?}"));
            }
        }
    }
    found
}

#[test]
fn nothing_solid_stands_on_a_line_or_at_a_jump() {
    // The check finds a boulder in the middle of the run and one behind a jump.
    let bad =
        furnished("places: [(what: Crag, at: By(1, 150, 3)), (what: Crag, at: By(0, 240, 1))]");
    let found = blocking(&bad).join("\n");
    assert!(found.contains("from Back") && found.contains("in the way of"));
    let found = blocking(world());
    assert!(found.is_empty(), "{:#?}", found);
    for m in &mountains()[1..] {
        let found = blocking(&built(m));
        assert!(found.is_empty(), "{}: {found:#?}", m.id);
    }
}

#[test]
fn floodlights_stand_clear_and_cover_the_park_approaches() {
    for id in ["halfmoon", "sidetrack", "park"] {
        let m = mountain(id).unwrap();
        let w = built(m);
        let mut lamps = Vec::new();
        w.things(0., 0., 2. * w.size(), &mut |t| {
            if t.model == Model::Floodlight {
                lamps.push(level(t.position));
            }
        });
        assert!(!lamps.is_empty(), "{id}");
        for (i, drop) in m.drops.iter().enumerate() {
            // The bowl, banks and natural snow lines are lit by the headlamp.
            if matches!(
                drop.name.as_str(),
                "Banks" | "Old Riverbed" | "Cliffs and Wind Lips"
            ) {
                continue;
            }
            let limit = if id == "halfmoon" { 48. } else { 38. };
            for p in m.route(i).take(360).map(DVec2::from) {
                assert!(
                    lamps.iter().any(|at| at.distance(p) < limit),
                    "gap on {} at {p}",
                    drop.name
                );
            }
        }
        for lamp in &lamps {
            w.things(lamp.x, lamp.y, 3., &mut |t| {
                assert_eq!(*lamp, level(t.position), "mast overlaps {t:?} in {id}");
            });
            if let Some(park) = w.park() {
                for track in park.tracks() {
                    let away = (track.middle(lamp.y) - lamp.x).abs() - track.plan.half;
                    assert!(
                        away > 1.,
                        "{lamp} only {away} m outside {} in {id}",
                        track.plan.name
                    );
                }
            }
        }
    }
}

#[test]
fn lifts_pass_over_a_skiers_head() {
    let w = world();
    assert!(w.ropes().len() >= 2);
    let mut low = vec![];
    let lines = lines(w.mountain());
    for rope in w.ropes() {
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
                        "{:?} hangs {room:.1} m over the snow at {q}, {at} m up",
                        rope.kind
                    ));
                }
            }
        }
    }
    assert!(low.is_empty(), "{low:#?}");
}

#[test]
fn everything_stands_on_the_snow() {
    let mut w = furnished(
        "places: [(what: Refuge, at: At(200, 200), size: 1.5), (what: Crag, at: At(300, 200), sink: 1)],
         plumes: [(what: Steam, at: At(100, 200), height: 1)]",
    );
    let check = |w: &World| {
        let (mut houses, mut smoke) = (vec![], vec![]);
        w.things(320., 320., 900., &mut |t| houses.push(*t));
        assert_eq!(houses.len(), 2);
        for t in &houses {
            let snow = w.height(t.position.x, t.position.z);
            assert!((t.position.y - snow).abs() < 1e-9);
        }
        for (plume, foot) in w.plumes() {
            let over = foot.y - w.height(foot.x, foot.z);
            match plume.what {
                Haze::Smoke => smoke.push(foot.y - houses[0].position.y),
                _ => assert!(over.abs() < 1e-9),
            }
        }
        // One fire, and its smoke comes out of the chimney.
        assert_eq!(smoke.len(), 1);
        assert!((smoke[0] - 1.5 * 11.4).abs() < 1e-9);
        houses[0].position.y
    };
    let winter = check(&w);
    w.apply_conditions(&firn_sim::weather::presets()[1], &SnowTuning::default());
    assert_ne!(check(&w), winter, "other snow, other height");
}

#[test]
fn a_boulder_can_be_hit_where_it_is_drawn() {
    let w = furnished("places: [(what: Crag, at: At(300, 200), size: 5)]");
    let mut hit = vec![];
    w.obstacles(300., 200., 3., &mut |o| hit.push(*o));
    assert!(!hit.is_empty() && hit.iter().all(|o| !o.is_whole()));
    let top = |o: &Obstacle| o.position.y + o.radius;
    let top = hit.iter().map(top).fold(f64::MIN, f64::max) - w.height(300., 200.);
    assert!((3.0..6.).contains(&top), "{top} m high");
    // Whatever is asked for, the search in cells finds what a plain search finds.
    let w = world();
    let all = all_solids(w);
    assert!(all.len() > 1000);
    let mut rng = Pcg32::new(12, 34);
    for _ in 0..60 {
        let (x, z, r) = (
            rng.range(0., 3200.),
            rng.range(0., 3200.),
            rng.range(0., 60.),
        );
        let near = |o: &&Obstacle| level(o.position).distance(DVec2::new(x, z)) <= r + o.radius;
        let mut got = 0;
        w.props.solids(x, z, r, &mut |_| got += 1);
        assert_eq!(got, all.iter().filter(near).count(), "{x} {z} {r}");
    }
}

#[test]
fn strewn_things_keep_to_their_rule() {
    let w = furnished(
        "scatter: [
            (what: [(Snag, 1)], per_hectare: 80, size: (4, 6), height: (960, 1020), off_line: (20, 60)),
            (what: [(Bush, 1)], per_hectare: 80, size: (1, 2), groups: (40, 0.3)),
        ]",
    );
    let lines = lines(w.mountain());
    // The way asks for 30 m of its own, and gets them although the rule says 20.
    let way = &lines.last().unwrap().1;
    let (mut snags, mut bushes) = (0, 0);
    w.things(320., 320., 900., &mut |t| {
        if t.model == Model::Bush {
            bushes += 1;
            return;
        }
        snags += 1;
        let off = lines.iter().flat_map(|l| &l.1);
        let off = off.map(|p| p.distance(level(t.position)));
        let off = off.fold(f64::MAX, f64::min);
        assert!((18.0..62.).contains(&off), "{off} m from a line");
        let off = way.iter().map(|p| p.distance(level(t.position)));
        let off = off.fold(f64::MAX, f64::min);
        assert!(off > 29., "{off} m from the way");
        assert!((4.0..=6.).contains(&t.size));
        // The edge of a rule wanders up and down by some metres.
        assert!((920.0..1060.).contains(&t.position.y));
        assert!(!w.groomed(t.position.x, t.position.z));
    });
    // 80 to a hectare would be 3277 on the whole place.
    // 183 are left of them: the rule's strip and heights, less the rooms at the two
    // starts (44) and what the way keeps clear (24).
    assert!((150..300).contains(&snags), "{snags} snags");
    assert!((200..1000).contains(&bushes), "{bushes} bushes");
}

#[test]
fn a_start_is_open() {
    let w = furnished("scatter: [(what: [(Crag, 1)], per_hectare: 60, size: (1, 2))]");
    let lines = lines(w.mountain());
    let starts: Vec<_> = w
        .mountain()
        .drops
        .iter()
        .map(|d| DVec2::from(d.at))
        .collect();
    let (mut beside, mut further) = (0, 0);
    w.things(320., 320., 900., &mut |t| {
        let at = level(t.position);
        let off = lines.iter().flat_map(|l| &l.1).map(|p| p.distance(at));
        let off = off.fold(f64::MAX, f64::min);
        if starts.iter().any(|s| s.distance(at) < 200.) {
            assert!(off > 58., "a rock {off:.0} m from a line, at a start");
            beside += 1;
        } else if off < 58. {
            further += 1;
        }
    });
    assert!(beside > 3 && further > 20, "{beside} and {further} rocks");
}

#[test]
fn drawing_the_forest_asks_for_whole_trees_and_rocks() {
    let scenery = "scatter: [(what: [(Crag, 1)], per_hectare: 30, size: (1, 4))]";
    let w = furnished(scenery);
    let (mut all, mut forest) = (vec![], vec![]);
    w.obstacles(320., 320., 300., &mut |o| all.push(*o));
    w.forest(320., 320., 300., &mut |o| forest.push(*o));
    let whole: Vec<_> = all.iter().filter(|o| o.is_whole()).copied().collect();
    assert!(!forest.is_empty() && forest == whole);
    assert!(all.len() > whole.len(), "no crag to leave out");
}

/// The steepest step in the snow across a rib, in degrees.
fn edge(w: &World) -> f64 {
    let y = |z: usize| w.height(320., z as f64);
    let steps = (170..230).map(|z| (y(z + 1) - y(z)).atan().to_degrees().abs());
    steps.fold(0., f64::max)
}
#[test]
fn a_rib_keeps_its_edge_under_new_snow() {
    let shape = "shapes: [Rib(At(320, 200), 120, 8, 4, 90)]";
    let w = furnished(shape);
    let kept = w.side.mask.iter().filter(|&&m| m & CARVED != 0).count();
    assert!(kept > 20 && edge(&w) > 28., "{} degrees", edge(&w));
    // Without the mark the wind fills it in.
    let mut plain = World::build(w.mountain()).unwrap();
    plain.side.mask.iter_mut().for_each(|m| *m &= !CARVED);
    plain.apply_conditions(&winter(), &SnowTuning::default());
    assert!(edge(&plain) < edge(&w) - 4., "{} degrees", edge(&plain));
}

#[test]
fn the_same_place_is_furnished_the_same_way() {
    let list = |w: &World| {
        let mut all = vec![];
        w.things(320., 320., 900., &mut |t| {
            all.push((t.model, t.position.to_array(), t.size, t.variant))
        });
        all
    };
    let scenery = "drifts: 1, scatter: [(what: [(Crag, 1)], per_hectare: 30, size: (1, 4))]";
    let (a, b) = (list(&furnished(scenery)), list(&furnished(scenery)));
    assert!(!a.is_empty() && a == b);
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
}

/// A wood that is hit but not drawn is a row of invisible walls.
#[test]
fn every_tree_that_can_be_hit_is_drawn() {
    for place in crate::mountains() {
        let w = World::build(place).unwrap();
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
    }
}

#[test]
fn small_bent_firs_give_way_and_tall_ones_do_not() {
    let w = furnished("scatter: [(what:[(Dwarf,1)],per_hectare:60,size:(1.2,3.6))]");
    let (mut small, mut tall) = (0, 0);
    w.props.things(0., 0., 9e9, &mut |t| {
        let mut stops = false;
        let at = t.position;
        w.props.solids(at.x, at.z, 0.01, &mut |_| stops = true);
        assert_eq!(stops, t.size >= 2., "a fir of {:.1} m", t.size);
        *(if stops { &mut tall } else { &mut small }) += 1;
    });
    assert!(small > 5 && tall > 5, "{small} small and {tall} tall");
}

#[test]
fn icefall_front_blocks_a_skier_at_snow_level() {
    let w = world();
    let mut tested = 0;
    for ice in w.props.things.iter().filter(|t| t.model == Model::Icefall) {
        for i in -6..=6 {
            let x = f64::from(i) / 10.;
            // Centre of the lower column, in the model's local coordinates.
            let z = 0.25 + 0.13 * (1. - (x / 0.75).powi(2));
            let mut p = ice.point(DVec3::new(x, 0., z));
            p.y = w.height(p.x, p.z) + 0.85;
            if p.y > ice.position.y + 0.75 * ice.size {
                continue;
            }
            let mut inside = false;
            w.props.solids(p.x, p.z, 0.2, &mut |o| {
                inside |= o.kind == ObstacleKind::Rock && p.distance(o.position) <= o.radius + 0.2;
            });
            assert!(inside, "gap in ice at {p:?}, column x={x}");
            tested += 1;
        }
    }
    assert!(tested >= 13);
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
}

#[test]
fn ski_across_the_refuge_deck_between_the_house_and_tables() {
    use firn_sim::{sim::Sim, snapshot::SkierMode};
    let w = world();
    let house = w
        .props
        .things
        .iter()
        .find(|t| t.model == Model::Refuge)
        .unwrap();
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
