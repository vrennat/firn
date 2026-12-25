use super::*;
use crate::ride::Change;
use firn_sim::{
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    snow::{Cell, TILE_CELLS, TileKey},
    test_hill::Lane,
};

fn ride(lane: Lane, ski: SkiPreset) -> Ride {
    let setup = Setup {
        ski,
        ..Default::default()
    };
    let mut ride = Ride::real_test_hill(lane, setup, Default::default(), Default::default());
    ride.restart(Some(Spawn {
        x: lane.centre(),
        z: 45.,
        heading: DVec3::Z,
        speed: 10.,
    }));
    ride
}

/// A run and the cuts it made.
fn run(lane: Lane, ski: SkiPreset, plan: Plan, seconds: f64) -> (Ride, Vec<Cut>) {
    let mut ride = ride(lane, ski);
    let mut pilot = Pilot::new(plan, 7);
    let mut recorder = Recorder::default();
    for _ in 0..(seconds * 60.) as usize {
        let drive = |r: &Ride| pilot.drive(r.sim().unwrap(), &*r.hill);
        ride.advance_driven(1. / 60., drive, |_| {});
        recorder.look(&ride, false);
    }
    let tiles = &ride.sim().unwrap().tiles;
    recorder.settle(tiles, u64::MAX, None, ski);
    (ride, recorder.cuts.into())
}

fn strips(cuts: &[Cut], ski: SkiPreset) -> Vec<Strip> {
    let before = std::iter::once(None).chain(cuts.iter().copied().map(Some));
    cuts.iter()
        .zip(before)
        .flat_map(|(c, b)| c.since(b, ski))
        .collect()
}

pub fn cells(tiles: &SnowTiles) -> std::collections::BTreeMap<(i32, i32), Cell> {
    let mut out = std::collections::BTreeMap::new();
    let n = TILE_CELLS as i32;
    for (key, tile) in tiles.tiles() {
        let TileKey { x, z } = key;
        for (i, c) in tile.cells.iter().enumerate() {
            if *c != Cell::default() {
                out.insert((x * n + i as i32 % n, z * n + i as i32 / n), *c);
            }
        }
    }
    out
}

/// How far the packed snow of two is apart in each cell where one of them has more
/// than `least`, m. The edge of a track may fall on the next cell, so what counts is
/// how far a depth is outside of those around the same place in the other snow.
pub fn unlike(tiles: [&SnowTiles; 2], least: f32) -> Vec<f64> {
    let all = tiles.map(cells);
    let deep = |i: usize, x, z| all[i].get(&(x, z)).map_or(0., |c| c.packed);
    let outside = |i: usize, (x, z): (i32, i32)| {
        let own = deep(i, x, z);
        let around = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b)));
        let around = around.map(|(a, b)| deep(1 - i, x + a, z + b));
        let (low, high) = around.fold((f32::MAX, 0_f32), |(l, h), v| (l.min(v), h.max(v)));
        f64::from((low - own).max(own - high).max(0.))
    };
    let keys: std::collections::BTreeSet<_> = all[0].keys().chain(all[1].keys()).collect();
    (keys
        .into_iter()
        .filter(|k| deep(0, k.0, k.1).max(deep(1, k.0, k.1)) > least))
    .map(|k| outside(0, *k).max(outside(1, *k)))
    .collect()
}

/// The snow of the one who skied against the snow of the one who got the cuts.
#[test]
fn a_track_that_was_sent_is_the_track_that_was_skied() {
    let links = Plan::Links {
        stick: 0.6,
        across: 0.8,
    };
    let cases = [
        ("glide", Lane::Groomed, Plan::Glide),
        ("links", Lane::Groomed, links),
        ("links", Lane::Powder, links),
        ("links", Lane::Ice, links),
        ("stop", Lane::Groomed, Plan::Stop),
        ("stop", Lane::Powder, Plan::Stop),
        ("random", Lane::Groomed, Plan::Random),
        ("random", Lane::Powder, Plan::Random),
    ];
    for (name, lane, plan) in cases {
        let ski = SkiPreset::AllMountain;
        let (ride, cuts) = run(lane, ski, plan, 10.);
        let real = &ride.sim().unwrap().tiles;
        let mut sent = SnowTiles::default();
        let strips = strips(&cuts, ski);
        let began = std::time::Instant::now();
        strips.iter().for_each(|s| s.press(&mut sent, &*ride.hill));
        let each = began.elapsed().as_secs_f64() * 1e6 / strips.len() as f64;
        let (a, b) = (cells(real), cells(&sent));
        let deep = a.values().map(|c| c.packed).fold(0., f32::max);
        let shallow = 0.1 * deep;
        let all: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
        let cell = |m: &std::collections::BTreeMap<(i32, i32), Cell>, k| {
            m.get(k).copied().unwrap_or_default()
        };
        let mut off = vec![];
        let (mut missed, mut extra, mut pressed) = (0, 0, 0);
        for k in all {
            let (a, b) = (cell(&a, k), cell(&b, k));
            if a.packed.max(b.packed) <= shallow {
                continue;
            }
            pressed += 1;
            missed += usize::from(b.packed <= 0.);
            extra += usize::from(a.packed <= 0.);
            off.push(f64::from((a.packed - b.packed).abs()));
        }
        off.sort_by(f64::total_cmp);
        let at = |share: f64| off[((off.len() - 1) as f64 * share) as usize] * 1e3;
        let loose = |m: &std::collections::BTreeMap<_, Cell>| {
            m.values().map(|c| f64::from(c.loose)).sum::<f64>() * CELL * CELL
        };
        let mut most = 0_f64;
        for s in &strips {
            let cap = deepest(&*ride.hill, s.to.at());
            let own = f64::from(*s.to.pressed.iter().max().unwrap()) * FINE;
            most = most.max(own / cap);
        }
        let mut near = unlike([real, &sent], shallow);
        near.sort_by(f64::total_cmp);
        let near = |share: f64| near[((near.len() - 1) as f64 * share) as usize] * 1e3;
        println!(
            "  with the cells around: {:.1}/{:.1}/{:.1} mm",
            near(0.5),
            near(0.9),
            near(0.99)
        );
        println!(
            "{name} {lane:?}: {} cuts, {pressed} cells, deepest {:.0} mm, off {:.1}/{:.1}/{:.1} mm \
             (median/90 %/99 %), missed {:.1} %, extra {:.1} %, loose {:.3} and {:.3} m3, \
             {:.2} of the most, {each:.0} us each",
            cuts.len(),
            deep * 1e3,
            at(0.5),
            at(0.9),
            at(0.99),
            missed as f64 / pressed as f64 * 100.,
            extra as f64 / pressed as f64 * 100.,
            loose(&a),
            loose(&b),
            most,
        );
        // A few mm on firm snow, and the walls of a trench within a cell in powder.
        let (some, many) = if lane == Lane::Powder {
            (3., 40.)
        } else {
            (2., 4.)
        };
        assert!(near(0.5) < some && near(0.9) < many, "{name} {lane:?}");
        assert!((missed as f64) < 0.05 * pressed as f64, "{name} {lane:?}");
        assert!(most < 1., "{name} {lane:?}: a real track is cut short");
    }
}

/// Cuts of a skier in turns.
pub fn some() -> Vec<Cut> {
    let links = Plan::Links {
        stick: 0.6,
        across: 0.8,
    };
    run(Lane::Groomed, SkiPreset::AllMountain, links, 3.).1
}

/// One ski that went from `a` to `b` in the firm snow of the Test Hill.
pub fn line(a: DVec3, b: DVec3) -> Vec<Strip> {
    let way = (b - a).xz();
    let groove = |p: DVec3| Groove {
        at: [(p.x * 1e3) as i32, (p.z * 1e3) as i32],
        heading: (way.y.atan2(way.x) / std::f64::consts::TAU * 65_536.) as i32 as u16,
        edges: [200; 2],
        pressed: [200; 5],
        ..Default::default()
    };
    vec![Strip {
        skis: SkiPreset::AllMountain,
        from: groove(a),
        to: groove(b),
    }]
}

#[test]
fn a_cut_is_the_same_after_every_way_it_takes() {
    let cuts = some();
    let mut bytes = vec![];
    cuts.iter().for_each(|c| c.put(&mut bytes));
    let mut rest = &bytes[..];
    let read: Vec<_> = std::iter::from_fn(|| Cut::take(&mut rest)).collect();
    assert!(rest.is_empty() && read == cuts && cuts.len() > 40);
    for strip in strips(&cuts, SkiPreset::Powder) {
        let code = strip.code();
        assert_eq!(Strip::from_code(&code), Some(strip));
        assert_eq!(Strip::from_code(&code[2..]), None);
        assert_eq!(Strip::from_code(&format!("g{}", &code[1..])), None);
    }
    // What a skier here makes is within what is let in.
    let hill = ride(Lane::Groomed, SkiPreset::AllMountain).hill;
    for cut in &cuts {
        let mut held = *cut;
        held.hold(&*hill);
        assert_eq!(held, *cut);
    }
}

#[test]
fn tracks_never_join_over_a_gap_or_a_restart() {
    let mut r = ride(Lane::Groomed, SkiPreset::AllMountain);
    let mut recorder = Recorder::default();
    let go = |r: &mut Ride, recorder: &mut Recorder, jumped: bool| {
        for i in 0..90 {
            r.advance_driven(1. / 60., |_| Default::default(), |_| {});
            recorder.look(r, jumped && i == 0);
        }
    };
    go(&mut r, &mut recorder, false);
    // Only three metres on, where a line would look like a stride.
    let mut to = r.sim().unwrap().here();
    to.z += 3.;
    r.restart(Some(to));
    go(&mut r, &mut recorder, true);
    let cuts: Vec<Cut> = recorder.cuts.into();
    assert_eq!(cuts.iter().filter(|c| c.fresh).count(), 2);
    let ski = SkiPreset::AllMountain;
    let all = strips(&cuts, ski);
    let lone = all.iter().filter(|s| s.from == s.to).count();
    assert!(lone == 4 && all.len() > 60, "{lone} of {}", all.len());
    // A cut missing in between leaves a gap, and the two skis stay apart.
    let mut gap = cuts[10];
    gap.skis = [None; 2];
    assert!(cuts[11].since(Some(gap), ski).all(|s| s.from == s.to));
    let mut one = cuts[10];
    one.skis[0] = None;
    let next: Vec<_> = cuts[11].since(Some(one), ski).collect();
    assert!(next[0].from == next[0].to && next[1].from != next[1].to);
}

/// A track that comes late does not change the snow the player stands on.
#[test]
fn no_cut_lands_under_the_own_skis() {
    let ski = SkiPreset::AllMountain;
    let cuts = run(Lane::Groomed, ski, Plan::Glide, 4.).1;
    let mut own = ride(Lane::Groomed, ski);
    // The whole track runs under the skis and ahead of them.
    own.follow(strips(&cuts, ski).into_iter().map(|s| (s, true)));
    let (mut waited, mut pressed) = (0, 0);
    for _ in 0..600 {
        let boots = own.snapshot().boots;
        own.advance_driven(0.001, |_| Default::default(), |_| {});
        for (_, change) in own.pressed() {
            let Change::Track(strip) = change else {
                panic!("nobody cleared anything");
            };
            pressed += 1;
            for (g, boot) in [strip.from, strip.to].iter().zip([boots; 2]) {
                for boot in boot {
                    let far = g.at().distance(boot.p.xz());
                    assert!(far > 1.4, "{far} m from a boot");
                }
            }
        }
        waited += usize::from(own.pressed().is_empty());
    }
    assert!(waited > 20 && pressed > 20, "{waited} {pressed}");
    // It comes once the player is past it.
    for _ in 0..600 {
        own.advance_driven(1. / 60., |_| Default::default(), |_| {});
    }
    assert_eq!(own.room(), 512);
}

/// Whether more robots fall where twelve others have skied before. Takes minutes.
#[test]
#[ignore = "a measurement"]
fn falls_on_a_tracked_slope() {
    let links = Plan::Links {
        stick: 0.6,
        across: 0.8,
    };
    let ski = SkiPreset::AllMountain;
    for lane in [Lane::Groomed, Lane::Powder] {
        let tracks: Vec<Strip> = (0..12)
            .flat_map(|i| {
                let mut other = ride(lane, ski);
                let mut to = other.sim().unwrap().here();
                (to.x, to.speed) = (to.x + (f64::from(i) - 5.5) * 0.8, 9.);
                other.restart(Some(to));
                let mut pilot = Pilot::new(links, 100 + i as u64);
                let mut recorder = Recorder::default();
                for _ in 0..25 * 60 {
                    let drive = |r: &Ride| pilot.drive(r.sim().unwrap(), &*r.hill);
                    other.advance_driven(1. / 60., drive, |_| {});
                    recorder.look(&other, false);
                }
                strips(&Vec::from(recorder.cuts), ski)
            })
            .collect();
        for plan in [links, Plan::Random, Plan::Glide] {
            let mut fell = [0; 2];
            let mut speed = [0.; 2];
            for (way, fell) in fell.iter_mut().enumerate() {
                for seed in 0..40 {
                    let mut own = ride(lane, ski);
                    if way == 1 {
                        tracks.iter().for_each(|t| own.press(t));
                    }
                    let mut pilot = Pilot::new(plan, seed);
                    let mut down = false;
                    for _ in 0..15 * 60 {
                        let drive = |r: &Ride| pilot.drive(r.sim().unwrap(), &*r.hill);
                        own.advance_driven(1. / 60., drive, |s| {
                            down |= s.mode == SkierMode::Crashed;
                        });
                    }
                    *fell += usize::from(down);
                    speed[way] += (own.snapshot().com.z - 45.) / 15. / 40.;
                }
            }
            println!(
                "{lane:?} {plan:?}: {} of 40 fell on clean snow, {} on {} pieces of track; \
                 {:.1} and {:.1} m/s down the hill",
                fell[0],
                fell[1],
                tracks.len(),
                speed[0],
                speed[1]
            );
        }
    }
}

#[test]
fn a_received_footprint_respects_local_limits() {
    use firn_sim::test_hill::TestHill;

    let hill = TestHill::default();
    let mut tiles = SnowTiles::default();
    let at = DVec2::new(60., 45.);
    let limit = deepest(&hill, at);

    let mut cut = Cut {
        fresh: true,
        skis: [
            Some(Groove {
                at: [60_000, 45_000],
                pressed: [u16::MAX, 0, u16::MAX, u16::MAX, u16::MAX],
                broken: true,
                ..Default::default()
            }),
            None,
        ],
    };

    cut.hold(&hill);
    for strip in cut.since(None, SkiPreset::AllMountain) {
        strip.press(&mut tiles, &hill);
    }

    let peak = cells(&tiles)
        .values()
        .map(|c| c.packed)
        .fold(0f32, f32::max);
    let origin_changed = tiles.cell(0., 0.) != Cell::default();

    let mut edge = cut;
    edge.skis[0].as_mut().unwrap().at = [-19_990, 45_000];
    edge.hold(&hill);
    for strip in edge.since(None, SkiPreset::AllMountain) {
        strip.press(&mut tiles, &hill);
    }

    let outside = cells(&tiles).keys().any(|&(x, z)| {
        !hill
            .bounds()
            .contains((f64::from(x) + 0.5) * CELL, (f64::from(z) + 0.5) * CELL)
    });

    assert!(
        f64::from(peak) <= limit + 0.0001 && !origin_changed && !outside,
        "peak={peak}, limit={limit}, origin={origin_changed}, \
         outside={outside}"
    );
}

#[test]
fn a_damaged_log_cannot_request_a_giant_strip() {
    let bad = Strip {
        skis: SkiPreset::Powder,
        from: Groove {
            at: [0, i32::MIN],
            pressed: [100; 5],
            ..Default::default()
        },
        to: Groove {
            at: [0, i32::MAX],
            pressed: [100; 5],
            ..Default::default()
        },
    };

    let code = bad.code();
    assert_eq!(code.len(), 110);
    assert!(Strip::from_code(&code).is_none());
}

/// One tick never has the work of several long slides.
#[test]
fn a_long_slide_makes_the_next_one_wait() {
    let far = DVec3::new(Lane::Groomed.centre(), 0., 90.);
    let mut wide = line(far, far + DVec3::X * 4.9).remove(0);
    for g in [&mut wide.from, &mut wide.to] {
        g.heading = 16_384;
    }
    assert!(wide.sound() && wide.steps() > 100, "{}", wide.steps());
    let mut own = ride(Lane::Groomed, SkiPreset::AllMountain);
    let began = std::time::Instant::now();
    wide.press(&mut SnowTiles::default(), &*own.hill);
    println!("{} steps, {:?}", wide.steps(), began.elapsed());
    own.follow([(wide, true); 3]);
    let when: Vec<u32> = (0..60)
        .filter(|_| {
            own.advance(0.001, Default::default());
            !own.pressed().is_empty()
        })
        .collect();
    let wait = wide.steps() / 12;
    assert_eq!(when, [0, wait + 1, 2 * wait + 2]);
}

fn footprint(x_mm: i32, ski: SkiPreset) -> SnowTiles {
    let hill = firn_sim::test_hill::TestHill::default();
    let mut cut = Cut {
        fresh: true,
        skis: [
            Some(Groove {
                at: [x_mm, 45_000],
                heading: 16_384,
                pressed: [u16::MAX; 5],
                ..Default::default()
            }),
            None,
        ],
    };

    cut.hold(&hill);
    let mut tiles = SnowTiles::default();

    for strip in cut.since(None, ski) {
        strip.press(&mut tiles, &hill);
    }

    tiles
}

#[test]
fn footprint_obeys_the_snow_under_each_edge() {
    let hill = firn_sim::test_hill::TestHill::default();
    let tiles = footprint(240_010, SkiPreset::Powder);

    assert!(!cells(&tiles).is_empty());

    for ((x, z), cell) in cells(&tiles) {
        let p = DVec2::new(f64::from(x) + 0.5, f64::from(z) + 0.5) * CELL;

        if p.x < 240. {
            let limit = deepest(&hill, p);
            assert!(
                f64::from(cell.packed) <= limit + 0.0001,
                "groomed cell {p:?}: packed {}, limit {limit}",
                cell.packed
            );
        }
    }
}

#[test]
fn maximum_map_coordinate_cannot_write_an_outside_cell() {
    let hill = firn_sim::test_hill::TestHill::default();
    let tiles = footprint(340_000, SkiPreset::AllMountain);

    for ((x, z), _) in cells(&tiles) {
        let p = DVec2::new(f64::from(x) + 0.5, f64::from(z) + 0.5) * CELL;

        assert!(
            hill.bounds().contains(p.x, p.y),
            "received footprint changed outside cell {p:?}"
        );
    }
}
