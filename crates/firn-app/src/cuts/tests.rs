use super::*;
use firn_sim::{
    math::Pcg32,
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    snow::{CELL, Cell, TILE_CELLS, TileKey},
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
    (ride, recorder.cuts)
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
        strips.iter().for_each(|s| s.press(&mut sent));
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
    }
}
