//! Checks that came out of the independent review of stages 1 and 2: the force
//! a ski reports is the force that moved the body, work is accounted for, and
//! snow memory is exact.

use firn_sim::glam::{DQuat, DVec3};
use firn_sim::math::{G, Pose};
use firn_sim::ski::{Body, SkiPreset, SkiShape, Sled, SolverTuning, free_flight};
use firn_sim::snow::{ContactProfile, SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

const DT: f64 = 1.0e-3;

fn sled(preset: SkiPreset, edge: f64) -> Sled {
    Sled::new(
        &SkiShape::preset(preset),
        90.0,
        edge,
        SnowTuning::default(),
        SolverTuning::default(),
    )
}

fn momentum(b: &Body) -> (DVec3, DVec3) {
    let q = b.pose.q;
    (
        b.velocity * b.mass,
        q * (b.inertia * (q.conjugate() * b.spin)),
    )
}

/// Newton's third law, tick by tick, through glides, hits, reversals and air.
#[test]
fn reported_forces_are_the_forces_that_act() {
    let cases = [
        (SnowPreset::ColdPowder, 0.0, DVec3::Z * 12.0),
        (SnowPreset::ColdPowder, 0.0, DVec3::Z * -12.0),
        (SnowPreset::ColdPowder, 10.0, DVec3::new(0.0, -2.0, 0.0)),
        (SnowPreset::FirmGroomed, 45.0, DVec3::Z * 8.0),
        (SnowPreset::Ice, 0.0, DVec3::new(1.0, -1.0, 8.0)),
    ];
    for (snow, edge, velocity) in cases {
        let plane = Plane::preset(0.0, snow);
        let mut s = sled(SkiPreset::Carver, edge);
        s.place(&plane, 0.0, 0.0, DVec3::Z, 0.0);
        s.body.velocity = velocity;
        let (mut worst, mut worst_turn, mut largest) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..800 {
            if i == 500 {
                s.body.pose.p.y += 1.0;
            }
            let before = momentum(&s.body);
            let com = s.body.com();
            s.step(&plane, DT);
            let after = momentum(&s.body);
            let force: DVec3 = s.skis.iter().map(|k| k.report.force).sum();
            let gap = (after.0 - before.0) / DT + DVec3::Y * G * s.body.mass - force;
            let torque: DVec3 = s
                .skis
                .iter()
                .map(|k| {
                    let boot = s.body.pose.point(k.mount.p);
                    k.report.torque + (boot - s.body.com()).cross(k.report.force)
                })
                .sum();
            let turn = (after.1 - before.1) / DT - torque;
            let _ = com;
            largest = largest.max(force.length());
            worst = worst.max(gap.length());
            worst_turn = worst_turn.max(turn.length() / (20.0 + force.length()));
            if i > 500 && s.skis.iter().all(|k| !k.report.contact) {
                assert!(force.length() < 1.0e-9, "{snow:?}: force in the air");
            }
        }
        println!("{snow:?} {edge}: gap {worst:.2e} N of {largest:.0}, turning {worst_turn:.3} m");
        assert!(worst < 1.0e-6 * largest, "{snow:?} {edge}: {worst} N");
        // Half a tick of travel is the most the lever arm can be out by.
        assert!(worst_turn < 0.02, "{snow:?} {edge}: {worst_turn} m");
    }
}

/// With nothing pushing it, a sled on snow never gains energy, whichever way
/// it slides and turns. Checked over every 50 ms window, not only from the
/// start, so an early loss cannot hide a later gain.
#[test]
fn snow_never_gives_energy_back() {
    let mut worst = 0.0f64;
    for preset in [
        SnowPreset::ColdPowder,
        SnowPreset::SoftGroomed,
        SnowPreset::FirmGroomed,
        SnowPreset::Ice,
    ] {
        for (edge, speed) in [
            (0.0, 6.0),
            (20.0, 8.0),
            (45.0, 8.0),
            (45.0, -6.0),
            (60.0, 12.0),
        ] {
            let plane = Plane::preset(0.0, preset);
            let mut s = sled(SkiPreset::Carver, edge);
            s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
            let energy = |s: &Sled| s.body.kinetic() + s.body.mass * G * s.body.com().y;
            let mut history = Vec::new();
            for _ in 0..3000 {
                s.step(&plane, DT);
                history.push(energy(&s));
            }
            // Skip the drop onto the snow, where the ski's own bend stores energy.
            for w in history[300..].windows(50) {
                let gain = w[49] - w[0];
                worst = worst.max(gain);
                assert!(
                    gain < 1.0 + 0.002 * w[0].abs(),
                    "{preset:?} edge {edge} at {speed}: gained {gain} J of {}",
                    w[0]
                );
            }
        }
    }
    println!("largest gain in 50 ms: {worst:.3} J");
}

#[test]
fn pressing_work_is_the_integral_of_pressure() {
    for preset in SnowPreset::ALL {
        for depth in [0.1, 0.4, 1.5] {
            let p = ContactProfile::from_column(&preset.column(depth), &SnowTuning::default());
            for d in [0.0007, 0.02, 0.0712, 0.3156, 0.9] {
                let n = 4000;
                let sum: f64 = (0..n)
                    .map(|i| p.pressure(d * (f64::from(i) + 0.5) / f64::from(n)))
                    .sum::<f64>()
                    * d
                    / f64::from(n);
                let w = p.loading(d).work;
                assert!(
                    (w / sum - 1.0).abs() < 2.0e-3,
                    "{preset:?} {depth} m at {d}: {w} against {sum}"
                );
            }
        }
    }
}

/// A ski just over the snow still feels a berm under one side of it.
#[test]
fn a_berm_under_either_edge_is_felt() {
    for side in [-1.0, 1.0] {
        let plane = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let mut s = sled(SkiPreset::Powder, 0.0);
        s.place(&plane, 0.0, 0.0, DVec3::Z, 0.0);
        s.body.pose.p.y += 0.004;
        // Loose snow under the outer third of the left ski.
        for i in -10..10 {
            let x = s.skis[0].mount.p.x + side * 0.045;
            s.tiles.deposit(
                x,
                f64::from(i) * 0.05,
                0.05 * 0.05 * 0.02 * 200.0,
                0.03,
                200.0,
            );
        }
        s.body.velocity = DVec3::ZERO;
        s.step(&plane, 1.0e-4);
        assert!(s.skis[0].report.load > 0.0, "berm on side {side} not felt");
    }
}

#[test]
fn a_tumbling_body_keeps_its_energy() {
    let mut b = Body {
        pose: Pose::new(DVec3::ZERO, DQuat::IDENTITY),
        velocity: DVec3::ZERO,
        spin: DVec3::splat(10.0),
        mass: 90.0,
        inertia: DVec3::new(9.0, 10.8, 4.5),
        centre: DVec3::new(0.0, 0.25, 0.0),
    };
    let energy = |b: &Body| {
        let w = b.pose.q.conjugate() * b.spin;
        0.5 * w.dot(b.inertia * w)
    };
    let (e, l) = (energy(&b), momentum(&b).1);
    for _ in 0..5000 {
        free_flight(&mut b, DVec3::ZERO, DVec3::ZERO, DT);
    }
    assert!((energy(&b) / e - 1.0).abs() < 1.0e-4);
    assert!((momentum(&b).1 - l).length() < 1.0e-9 * l.length());
}
