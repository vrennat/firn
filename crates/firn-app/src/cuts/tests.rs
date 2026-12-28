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

#[test]
fn a_loaded_ski_rolls_across_the_base_between_transmitted_positions() {
    // Three 20 Hz intervals on a groomer. The low edge cuts 1.6 mm,
    // the other lifts clear and comes back down between samples.
    let ski = SkiPreset::Powder;
    let sample = |i: i32| {
        let d = 150 - i * 100;
        Groove {
            at: [100, i * 900],
            heading: 16384,
            edges: [(16 + d.min(0)) as i16, (16 - d.max(0)) as i16],
            pressure: 6,
            hardness: 176,
            ..Default::default()
        }
    };
    let paths = [0, 1, 2].map(|i| Strip {
        skis: ski,
        from: sample(i),
        to: sample(i + 1),
    });
    let bands: Vec<_> = paths.iter().flat_map(Strip::bands).collect();
    let shallowest = bands
        .iter()
        .map(|b| b.depth[0].max(b.depth[1]))
        .fold(1., f32::min);
    eprintln!("{} bands, shallowest cut {shallowest:.5}", bands.len());
    assert!(shallowest > 0.0015);
    assert!(bands.len() <= 48);
    assert!(bands.windows(2).all(|p| {
        let step = |b: &Band| (b.depth[0] - b.depth[1]) / (2. * b.half_width);
        (step(&p[0]) - step(&p[1])).abs() < 0.019
    }));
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

/// Cuts of a skier in turns.
pub fn some() -> Vec<Cut> {
    let links = Plan::Links {
        stick: 0.6,
        across: 0.8,
    };
    run(Lane::Groomed, SkiPreset::AllMountain, links, 3.).1
}

#[test]
fn a_guest_skis_into_a_skid_without_a_square_step_in_the_track() {
    // The ski is pointing down X at 16 m/s. Lateral speed goes from
    // zero through 6.4 m/s to zero again over two 50 ms cuts.
    let mark = |x, z, slip| Groove {
        at: [x, z],
        edges: [40, 6],
        slip,
        ..Default::default()
    };
    let a = mark(0, 0, 0);
    let b = mark(800, -160, 64);
    let c = mark(1600, -320, 0);
    let strip = |from, to| Strip {
        skis: SkiPreset::AllMountain,
        from,
        to,
    };
    let widths = |s: Strip| s.bands().map(|b| b.half_width).collect::<Vec<_>>();
    let enter = widths(strip(a, b));
    let leave = widths(strip(b, c));
    assert!(
        enter[0] < 0.06 && *enter.last().unwrap() > 0.20,
        "{enter:?}"
    );
    assert!(
        leave.last().unwrap() < &0.06 && leave[0] > 0.20,
        "{leave:?}"
    );
    let joined = [enter, leave].concat();
    assert!(
        joined.windows(2).all(|w| (w[0] - w[1]).abs() < 0.045),
        "{joined:?}"
    );
    let straight = widths(strip(a, mark(800, 0, 0)));
    assert!(straight.iter().all(|&w| w < 0.06));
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
    for ski in SkiPreset::ALL {
        for strip in strips(&cuts, ski) {
            let code = strip.code();
            assert_eq!(Strip::from_code(&code), Some(strip));
            assert_eq!(Strip::from_code(&code[2..]), None);
            assert_eq!(Strip::from_code(&format!("g{}", &code[1..])), None);
        }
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
