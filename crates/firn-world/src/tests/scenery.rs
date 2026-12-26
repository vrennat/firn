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
    for o in solids {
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

#[test]
fn skiing_through_small_props_has_a_response() {
    use firn_sim::{
        input::InputFrame,
        sim::{Setup, Sim, Spawn},
        snapshot::SimEvent,
    };
    let mut missed = vec![];
    for (model, size) in [
        (Model::Bush, 0.6),
        (Model::Straw, 0.3),
        (Model::Sapling, 0.5),
        (Model::Dwarf, 1.2),
        (Model::Pole, 1.0),
        (Model::Lumps, 0.12),
        (Model::Crag, 0.8),
    ] {
        let w = furnished(&format!(
            "places: [(what: {model:?}, at: At(490, 324), size: {size})]"
        ));
        let spawn = Spawn {
            x: 496.,
            z: 324.,
            heading: DVec3::NEG_X,
            speed: 10.,
        };
        let mut sim = Sim::new(&w, spawn, Setup::default());
        let mut brushed = false;
        for _ in 0..600 {
            sim.step(&w, &InputFrame::default());
            brushed |= sim.snapshot().events.iter().any(|e| match model {
                Model::Pole => matches!(e, SimEvent::ObstacleHit { rock: false, .. }),
                Model::Lumps => matches!(e, SimEvent::CrustBreak { .. }),
                _ => matches!(e, SimEvent::BranchBrush { intensity, .. } if *intensity > 0.),
            });
            if sim.fall().is_some() || sim.snapshot().com.x < 487. {
                break;
            }
        }
        assert_eq!(sim.fall().is_some(), model == Model::Crag, "{model:?}");
        if !brushed && sim.fall().is_none() {
            missed.push(model);
        }
    }
    assert!(missed.is_empty(), "passed through {missed:?}");
}

#[test]
fn every_scenery_model_has_a_collider() {
    // The drop has no markers, courses or lift here. An isolated prop can't
    // accidentally borrow a neighbouring tree's collider.
    let present = |w: &World| {
        let mut found = false;
        w.props.solids(490., 324., 12., &mut |_| found = true);
        w.contacts(490., 324., 12., 0., &mut |_| found = true);
        found
    };
    assert!(!present(&furnished("places: []")));
    for model in Model::ALL {
        let w = furnished(&format!("places: [(what: {model:?}, at: At(490, 324))]"));
        assert!(present(&w), "no response for {model:?}");
    }
}

#[test]
fn marker_poles_and_moving_lift_seats_have_contacts() {
    use firn_sim::terrain::ContactKind;
    let w = world();
    let mut count = 0;
    for m in w.markers() {
        let mut pole = false;
        w.contacts(m.x, m.z, 0., 0., &mut |c| {
            pole |= c.kind == ContactKind::Marker
                && c.axis[0].y == w.height(m.x, m.z)
                && c.axis[1].y - c.axis[0].y > 2.;
        });
        assert!(pole, "{m:?}");
        count += 1;
    }
    assert!(count > 0);
    for rope in w.ropes() {
        for time in [0., 17.3] {
            let t = rope.carriers(time).nth(3).unwrap();
            let mut body = false;
            w.contacts(t.position.x, t.position.z, 0.1, time, &mut |c| {
                if c.kind == ContactKind::Barrier && c.radius > 0.2 {
                    body |= c.axis[0].y < t.position.y - 2. && c.axis[0].y > t.position.y - 4.;
                }
            });
            assert!(body, "missing {:?} at {time} s", t.model);
        }
    }
}

#[test]
fn small_contacts_follow_the_model_after_snow_changes() {
    let mut w = furnished(
        "places: [
        (what: Bush, at: At(320, 228)),
        (what: Lumps, at: At(352, 224), size: 0.34),
        (what: Dwarf, at: At(384, 224), size: 1.8),
        (what: Straw, at: At(416, 224)),
        (what: Sapling, at: At(448, 224)),
        (what: Pole, at: At(480, 224)),
    ]",
    );
    let check = |w: &World| {
        for t in &w.props.things {
            let mut expected = vec![];
            t.contacts(|c| expected.push(c));
            let parts = match t.model {
                Model::Lumps => 7,
                Model::Dwarf => 2,
                _ => 1,
            };
            assert_eq!(expected.len(), parts);
            for c in expected {
                // What bends for the skier is found again by any of its contacts.
                let middle = c.axis[0].midpoint(c.axis[1]);
                assert_eq!(w.foot(middle), Some(t.position), "{c:?}");
                for p in c.axis {
                    let mut found = 0;
                    w.contacts(p.x, p.z, 0., 0., &mut |got| found += usize::from(got == c));
                    assert_eq!(found, 1, "missing or stale {c:?}");
                }
            }
        }
    };
    check(&w);
    w.apply_conditions(&firn_sim::weather::presets()[1], &SnowTuning::default());
    check(&w);
}

#[test]
fn a_skier_can_miss_or_clear_a_shrub() {
    use firn_sim::{sim::Sim, snapshot::SimEvent};
    let w = furnished("places: [(what: Bush, at: At(490, 324), size: 0.8)]");
    for (offset, lift) in [(2., 0.), (0., 2.)] {
        let spawn = Spawn {
            x: 492.,
            z: 324. + offset,
            heading: DVec3::NEG_X,
            speed: 16.,
        };
        let mut sim = Sim::new(&w, spawn, Default::default());
        let s = &mut sim.skier;
        for body in [&mut s.upper, &mut s.pelvis].into_iter().chain(&mut s.feet) {
            body.pose.p.y += lift;
        }
        for _ in 0..270 {
            sim.step(&w, &Default::default());
            assert!(sim.fall().is_none());
            assert!(
                !sim.snapshot()
                    .events
                    .iter()
                    .any(|e| matches!(e, SimEvent::BranchBrush { .. }))
            );
        }
        assert!(sim.snapshot().com.x < 489.);
    }
}

/// Check the live spatial queries for every placed prop on the snowy map.
/// An unrelated collider in the same cell does not count.
pub(super) fn check_contacts(w: &World) {
    for expected in w.props.solids.iter().chain(w.trees()).chain(w.rocks()) {
        let p = expected.position;
        let mut found = 0;
        w.obstacles(p.x, p.z, 0., &mut |o| {
            found += usize::from(std::ptr::eq(o, expected));
        });
        assert_eq!(found, 1, "{}: {expected:?}", w.mountain().id);
    }
    let mut shapes = 0;
    for t in &w.props.things {
        let mut covered = false;
        t.contacts(|expected| {
            for p in expected.axis {
                let mut found = false;
                w.contacts(p.x, p.z, 0., 0., &mut |c| found |= c == expected);
                assert!(found, "{}: {t:?} lost {expected:?}", w.mountain().id);
            }
            shapes += 1;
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
    println!(
        "{}: {} props, {shapes} contact capsules",
        w.mountain().id,
        w.props.things.len()
    );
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
