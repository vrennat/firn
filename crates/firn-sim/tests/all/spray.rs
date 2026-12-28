//! The renderer consumes the same ski edges and release velocities as the
//! snow mass ledger. Exercise the real solver on a sloping, deforming surface.

use firn_sim::glam::DVec3;
use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::{SkiPreset, SkiShape, Sled};
use firn_sim::snow::SnowPreset;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::Plane;

#[test]
fn powder_leaves_the_loaded_edge_above_the_surface_then_settles() {
    let hill = Plane::preset(25., SnowPreset::ColdPowder);
    let n = hill.surface(0., 0.).normal();
    let mut sled = Sled::new(
        &SkiShape::preset(SkiPreset::Powder),
        90.,
        20.,
        Default::default(),
        Default::default(),
    );
    sled.place(&hill, 0., 0., DVec3::Z, 12.);
    let mut last = Vec::new();
    let mut thrown = 0.;
    let mut connected = 0;
    let mut peak = 0_f64;
    for _ in 0..1200 {
        sled.step(&hill, TICK);
        let batch = sled.spray.drain_new();
        if batch.is_empty() {
            continue;
        }
        let mut edges = Vec::new();
        for shot in batch {
            let p = shot.parcel;
            for point in [p.position, shot.edge[0], shot.edge[1]] {
                let gap = point.y - hill.height(point.x, point.z);
                assert!((0.0..0.12).contains(&gap), "release height {gap} m");
            }
            let up = p.velocity.dot(n);
            assert!((0.0..=5.).contains(&up) && up > 0.);
            assert!(
                shot.edge[0].distance(shot.edge[1]) < 0.9,
                "tail and tip overlap"
            );
            if last.contains(&shot.previous_edge) {
                connected += 1;
            }
            edges.push(shot.edge);
            thrown += p.mass;
        }
        last = edges;
        peak = peak.max(sled.spray.airborne_mass());
    }
    assert!(connected > 25, "only {connected} continuous strips");
    assert!(peak > 0.1, "powder never became airborne");
    for _ in 0..1500 {
        sled.spray.step(&hill, &mut sled.tiles, DVec3::ZERO, TICK);
    }
    let queued: f64 = sled.skis.iter().map(|ski| ski.pending_mass()).sum();
    let net = sled.tiles.net_mass() + queued;
    assert!(sled.spray.parcels.is_empty());
    assert!(net.abs() < 1e-6 * thrown, "moved {thrown} kg, net {net} kg");
}

#[test]
fn only_a_small_share_of_loose_powder_rides_the_leading_edge() {
    let measure = |preset, speed| {
        let hill = Plane::preset(24., preset);
        let n = hill.surface(0., 0.).normal();
        let mut sled = Sled::new(
            &SkiShape::preset(SkiPreset::Powder),
            90.,
            0.,
            Default::default(),
            Default::default(),
        );
        sled.place(&hill, 0., 0., DVec3::Z, speed);
        let mut fast = [0.; 2];
        let mut total = 0.;
        let mut peak = 0usize;
        for _ in 0..700 {
            sled.step_towed(&hill, speed, TICK);
            peak = peak.max(sled.spray.parcels.len());
            let along = sled.body.pose.forward().reject_from(n).normalize();
            for shot in sled.spray.drain_new() {
                let p = shot.parcel;
                total += p.mass;
                if p.velocity.dot(along) > speed * 0.72 {
                    let local = p.position - sled.body.pose.p;
                    assert!(local.dot(along) > 0.42 && p.velocity.dot(n) > 0.);
                    fast[usize::from(local.dot(n.cross(along)) > 0.)] += p.mass;
                }
            }
        }
        println!(
            "{preset:?} {speed} m/s, {total:.3} kg, leading left/right {fast:.3?}, peak {peak} parcels"
        );
        (total, fast)
    };
    let (total, fast) = measure(SnowPreset::ColdPowder, 16.);
    let (_, firm) = measure(SnowPreset::FirmGroomed, 16.);
    let (_, slow) = measure(SnowPreset::ColdPowder, 3.);
    assert!(fast.iter().all(|kg| *kg > 0.));
    assert!((0.01..0.31).contains(&((fast[0] + fast[1]) / total)));
    assert_eq!(firm, [0.; 2]);
    assert_eq!(slow, [0.; 2]);
}

#[test]
fn the_same_spray_is_drawn_at_any_frame_rate() {
    let hill = Plane::preset(20., SnowPreset::ColdPowder);
    let run = |frame_ticks| {
        let spawn = Spawn {
            heading: DVec3::Z,
            speed: 10.,
            ..Spawn::default()
        };
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        let mut shots = Vec::new();
        for tick in 1..=500 {
            sim.step(&hill, &InputFrame::default());
            if tick % frame_ticks == 0 {
                let now = sim.snapshot().time;
                shots.extend(
                    sim.spray
                        .drain_timed(now)
                        .map(|(at, shot)| ((at / TICK).round() as u64, shot)),
                );
            }
        }
        shots
    };
    let fine = run(1);
    assert!(fine.windows(2).any(|pair| pair[0].0 == pair[1].0));
    assert!(fine.windows(2).any(|pair| pair[0].0 < pair[1].0));
    assert_eq!(fine, run(50));
}

#[test]
fn returning_to_a_pin_leaves_pending_snow_at_the_old_footprint() {
    let hill = Plane::preset(20., SnowPreset::ColdPowder);
    let spawn = Spawn {
        heading: DVec3::Z,
        speed: 10.,
        ..Spawn::default()
    };
    let mut sim = Sim::new(&hill, spawn, Setup::default());
    let pending = |sim: &Sim| sim.skier.skis.iter().map(|s| s.pending_mass()).sum::<f64>();
    for _ in 0..503 {
        sim.step(&hill, &InputFrame::default());
    }
    assert!(pending(&sim) > 0.001);
    sim.restart(&hill, Spawn { x: 100., ..spawn });
    assert_eq!(pending(&sim), 0.);
    let net = sim.tiles.net_mass() + sim.spray.airborne_mass();
    assert!(net.abs() < 1e-5, "lost snow at restart, net {net} kg");
    sim.clear_tracks();
    assert_eq!(sim.tiles.net_mass(), 0.);
    assert_eq!(sim.spray.airborne_mass(), 0.);
}

#[test]
fn a_hard_stop_throws_a_low_fan_on_the_downhill_side() {
    let hill = Plane::preset(20., SnowPreset::FirmGroomed);
    let n = hill.surface(0., 0.).normal();
    let downhill = DVec3::Z.reject_from(n).normalize();
    let throw = |left| {
        let spawn = Spawn {
            heading: DVec3::Z,
            speed: 16.,
            ..Spawn::default()
        };
        let mut sim = Sim::new(&hill, spawn, Setup::default());
        let input = InputFrame::from_axes(left, 0., 0., left, Default::default());
        let mut mass = 0.;
        let mut momentum = DVec3::ZERO;
        let glide = InputFrame::default();
        for tick in 0..1600 {
            sim.step(&hill, if tick < 500 { &glide } else { &input });
            for shot in sim.spray.drain_new() {
                if tick >= 1100 {
                    let p = shot.parcel;
                    mass += p.mass;
                    momentum += p.velocity * p.mass;
                }
            }
        }
        assert!(mass > 0.);
        let v = momentum / mass;
        println!(
            "LT {left}, {mass:.4} kg, {:.2} m/s up, {:.2} m/s down the hill",
            v.dot(n),
            v.dot(downhill)
        );
        (mass, v)
    };
    let (light, straight) = throw(0.);
    let (heavy, stop) = throw(1.);
    assert!(heavy > 5. * light);
    assert!(stop.dot(downhill) > 5.);
    assert!(straight.dot(n) < 1.2);
    // Enough lift to clear the boots, below waist height on packed snow.
    assert!((2.3..3.8).contains(&stop.dot(n)));
}
