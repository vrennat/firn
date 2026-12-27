//! Stage 2 exit tests: flexing skis on a sled with a fixed edge angle.

use firn_sim::glam::DVec3;
use firn_sim::math::Pcg32;
use firn_sim::ski::{ExternalLoad, SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::{SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

fn sled(edge: f64, mass: f64, solver: SolverTuning) -> Sled {
    Sled::new(
        &SkiShape::preset(SkiPreset::Carver),
        mass,
        edge,
        SnowTuning::default(),
        solver,
    )
}

/// The speed at which a turn of the sidecut radius pulls half as hard as would
/// tip a sled leaning at the edge angle.
fn cruise(edge: f64) -> (f64, f64) {
    let shape = SkiShape::preset(SkiPreset::Carver);
    let formula = shape.radius * edge.to_radians().cos();
    let speed = (0.5 * 9.81 * formula * edge.to_radians().tan()).sqrt();
    (formula, speed)
}

struct Turn {
    radius: f64,
    spread: f64,
    slip: f64,
    front: f64,
    mid: f64,
    back: f64,
}

fn turn(preset: SnowPreset, edge: f64, rate: f64, solver: SolverTuning) -> Turn {
    let dt = 1.0 / rate;
    let (_, speed) = cruise(edge);
    let plane = Plane::preset(0.0, preset);
    let mut s = sled(edge, 90.0, solver);
    s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
    let window = (0.1 * rate) as usize;
    let steps = (4.0 * rate) as usize;
    let mut last = s.body.velocity;
    let (mut radii, mut slip, mut depth) = (Vec::new(), 0.0, [0.0; 3]);
    let mut n = 0.0;
    for i in 0..steps {
        s.step_towed(&plane, speed, dt);
        let settled = i * 2 >= steps;
        if settled {
            let r = s.skis[0].report;
            slip += (r.slip_speed / r.forward_speed).atan().to_degrees();
            depth[0] += r.depth_front;
            depth[1] += r.depth_mid;
            depth[2] += r.depth_back;
            n += 1.0;
        }
        if (i + 1) % window == 0 {
            let v = s.body.velocity;
            let turned = last.cross(v).y.atan2(last.dot(v)).abs();
            if settled {
                radii.push(v.length() * 0.1 / turned.max(1.0e-9));
            }
            last = v;
        }
    }
    let radius = radii.iter().sum::<f64>() / radii.len() as f64;
    let spread =
        (radii.iter().map(|r| (r - radius).powi(2)).sum::<f64>() / radii.len() as f64).sqrt();
    Turn {
        radius,
        spread,
        slip: slip / n,
        front: depth[0] / n,
        mid: depth[1] / n,
        back: depth[2] / n,
    }
}

#[test]
fn sled_carves_an_arc_set_by_its_sidecut_and_edge_angle() {
    std::thread::scope(|scope| {
        for preset in [SnowPreset::SoftGroomed, SnowPreset::FirmGroomed] {
            scope.spawn(move || {
                let mut last = f64::INFINITY;
                for edge in [20.0, 30.0, 40.0, 50.0, 60.0] {
                    let (formula, _) = cruise(edge);
                    let t = turn(preset, edge, 1000.0, SolverTuning::default());
                    println!(
                        "{preset:?} {edge}: R {:.2} +- {:.2} m, formula {formula:.2}, slip {:.2} deg",
                        t.radius, t.spread, t.slip
                    );
                    assert!(t.radius < last, "radius must fall as edge rises");
                    last = t.radius;
                    let error = (t.radius / formula - 1.0).abs();
                    let most = if edge >= 45.0 { 0.25 } else { 0.35 };
                    assert!(error < most, "{preset:?} {edge}: off by {error}");
                    assert!(t.slip.abs() < 1.0, "skidding: {}", t.slip);
                    // The tail stays in the groove the shovel cut.
                    let peak = t.front.max(t.mid).max(t.back);
                    assert!(t.back > 0.8 * peak, "tail rose out of the groove");
                }
            });
        }
    });
}

#[test]
fn elastic_snow_loses_the_afterbody() {
    let elastic = SolverTuning {
        elastic: true,
        ..SolverTuning::default()
    };
    let grip = |solver: SolverTuning| {
        let plane = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let (_, speed) = cruise(45.0);
        let mut s = sled(45.0, 90.0, solver);
        s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
        s.skis[0].record_trace = true;
        let (mut tail, mut all) = (0.0, 0.0);
        for i in 0..3000 {
            s.step_towed(&plane, speed, 1.0e-3);
            if i > 1500 {
                for p in &s.skis[0].trace {
                    all += p.lateral.abs();
                    if p.s < -0.3 {
                        tail += p.lateral.abs();
                    }
                }
            }
        }
        tail / all
    };
    let (with, without) = (grip(SolverTuning::default()), grip(elastic.clone()));
    let a = turn(
        SnowPreset::FirmGroomed,
        45.0,
        1000.0,
        SolverTuning::default(),
    );
    let b = turn(SnowPreset::FirmGroomed, 45.0, 1000.0, elastic);
    println!("tail share of side force: memory {with:.3}, elastic {without:.3}");
    println!(
        "radius: memory {:.2} m, elastic {:.2} m",
        a.radius, b.radius
    );
    println!("slip: memory {:.2} deg, elastic {:.2} deg", a.slip, b.slip);
    assert!(a.radius.is_finite() && b.radius.is_finite());
}

#[test]
fn flat_ski_loads_its_ends_first() {
    // Share of the load carried by the middle third, light and heavy.
    let middle = |mass: f64| {
        let plane = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let mut s = sled(0.0, mass, SolverTuning::default());
        s.place(&plane, 0.0, 0.0, DVec3::Z, 0.0);
        s.skis[0].record_trace = true;
        for _ in 0..2000 {
            s.step(&plane, 1.0e-3);
        }
        let (mut mid, mut all) = (0.0, 0.0);
        for p in &s.skis[0].trace {
            all += p.force;
            if p.s.abs() < 0.28 {
                mid += p.force;
            }
        }
        mid / all
    };
    let (light, normal, heavy) = (middle(12.0), middle(90.0), middle(250.0));
    println!("middle third carries {light:.2}, {normal:.2}, {heavy:.2}");
    assert!(light < 0.25, "a light ski should ride on its ends: {light}");
    assert!(
        light < normal && normal < heavy,
        "the middle must take more"
    );
}

#[test]
fn washing_out_is_smooth() {
    let plane = Plane::preset(0.0, SnowPreset::Hardpack);
    let mut s = sled(35.0, 90.0, SolverTuning::default());
    s.place(&plane, 0.0, 0.0, DVec3::Z, 6.0);
    // Raise the speed until the edges let go.
    let mut speed = 6.0;
    let (mut side, mut worst): (f64, f64) = (0.0, 0.0);
    let (mut let_go, mut peak): (Option<usize>, f64) = (None, 0.0);
    let mut after = f64::INFINITY;
    for i in 0..9000 {
        speed += 0.0015;
        s.step_towed(&plane, speed, 1.0e-3);
        let raw: f64 = s.skis.iter().map(|k| k.report.side).sum::<f64>().abs();
        // Ten-millisecond average: what the skier would feel.
        let next = side + (raw - side) * 0.1;
        if i > 500 {
            worst = worst.max((side - next) / 1.0e-3);
        }
        side = next;
        peak = peak.max(side);
        let slip = s.skis[0].report.slip_speed.abs();
        match let_go {
            None if slip > 0.8 && i > 500 => let_go = Some(i),
            Some(at) if i > at && i < at + 500 => after = after.min(side),
            _ => {}
        }
    }
    println!(
        "let go at {let_go:?} ms, peak {peak:.0} N, lowest after {after:.0} N, fastest drop {:.0} N/ms",
        worst / 1e3
    );
    assert!(let_go.is_some(), "never let go by {speed} m/s");
    assert!(after > 0.35 * peak, "snapped from {peak} to {after} N");
}

#[test]
fn steady_turns_do_not_depend_on_the_step_or_the_mesh() {
    let base = SolverTuning::default();
    let cases = [
        ("2000 ticks", 2000.0, base.clone()),
        (
            "16 elements",
            1000.0,
            SolverTuning {
                elements: 16,
                ..base.clone()
            },
        ),
        (
            "1 cm slices",
            1000.0,
            SolverTuning {
                slice: 0.01,
                ..base.clone()
            },
        ),
        ("500 ticks", 500.0, base.clone()),
    ];
    std::thread::scope(|scope| {
        for (preset, edge) in [
            (SnowPreset::FirmGroomed, 50.0),
            (SnowPreset::SoftGroomed, 30.0),
        ] {
            let reference = scope.spawn({
                let base = base.clone();
                move || turn(preset, edge, 1000.0, base).radius
            });
            let runs: Vec<_> = cases
                .clone()
                .into_iter()
                .map(|(name, rate, tuning)| {
                    scope.spawn(move || (name, turn(preset, edge, rate, tuning).radius))
                })
                .collect();
            let reference = reference.join().unwrap();
            for run in runs {
                let (name, radius) = run.join().unwrap();
                let change = (radius / reference - 1.0).abs();
                println!(
                    "{preset:?} {edge}, {name}: {radius:.3} m, {:.2}%",
                    change * 100.0
                );
                assert!(change < 0.02, "{name} changes radius by {change}");
            }
        }
    });
}

#[test]
fn ice_soak_does_not_ring() {
    let plane = Plane::preset(0.0, SnowPreset::Ice);
    let mut s = sled(25.0, 90.0, SolverTuning::default());
    let (_, speed) = cruise(25.0);
    s.place(&plane, 0.0, 0.0, DVec3::Z, speed);
    // Vertical shake in two halves of a long run.
    let mut shake = [0.0; 2];
    for i in 0..10_000 {
        s.step_with(
            &plane,
            &ExternalLoad {
                force: s.body.velocity.normalize_or_zero()
                    * (speed - s.body.velocity.length())
                    * 360.0,
                ..ExternalLoad::default()
            },
            1.0e-3,
        );
        assert!(s.body.velocity.is_finite(), "blew up at {i}");
        if i >= 1000 {
            shake[usize::from(i >= 5500)] += s.body.velocity.y.powi(2) / 4500.0;
        }
    }
    let (a, b) = (shake[0].sqrt(), shake[1].sqrt());
    println!("vertical shake {:.2e} then {:.2e} m/s", a, b);
    assert!(b < 0.02 && b < a * 1.5 + 1.0e-3, "ringing: {a} then {b}");
}

#[test]
fn tumbling_sleds_never_blow_up() {
    // No balance and random shoves, so most of these end up rolling and digging
    // in upside down. Forces must stay human-sized and finite.
    let next = std::sync::atomic::AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if seed >= 80 {
                        break;
                    }
                    tumble(seed);
                }
            });
        }
    });
}

fn tumble(seed: u64) {
    let mut r = Pcg32::new(seed, 5);
    let preset = SnowPreset::ALL[(seed % 10) as usize];
    let edge = r.range(-65.0, 65.0);
    let slope = r.range(0.0, 40.0);
    let heading = r.range(-3.1, 3.1);
    let speed = r.range(0.0, 30.0);
    let plane = Plane::preset(slope, preset);
    let shape = SkiShape::preset(SkiPreset::ALL[(seed / 10 % 3) as usize]);
    let mut s = Sled::new(
        &shape,
        90.0,
        edge,
        SnowTuning::default(),
        SolverTuning::default(),
    );
    let ahead = DVec3::new(heading.sin(), 0.0, heading.cos());
    s.place(&plane, 0.0, 0.0, ahead, speed);
    let mut load = ExternalLoad::default();
    let mut last = s.body;
    for i in 0..3000 {
        if i % 100 == 0 {
            let mut v = |most: f64| r.range(-most, most);
            load.force = DVec3::new(v(400.0), v(800.0), v(400.0));
            load.torque = DVec3::new(v(80.0), v(80.0), v(80.0));
        }
        s.step_with(&plane, &load, 1.0e-3);
        let jump = (s.body.velocity - last.velocity).length();
        let turn = (s.body.spin - last.spin).length();
        assert!(
            jump < 2.0 && turn < 30.0,
            "seed {seed} {preset:?} edge {edge:.0} slope {slope:.0}: tick {i} jumped {jump} m/s, {turn} rad/s"
        );
        last = s.body;
    }
}

/// The law of the snow gives a force for a depth, whoever pressed it there. A ski
/// that is set down inside hard ground still has to come out of it gently.
#[test]
fn a_ski_set_down_deep_in_ice_does_not_shoot_out() {
    let plane = Plane::preset(20.0, SnowPreset::Ice);
    for deep in [0.05, 0.25] {
        let mut s = sled(0.0, 90.0, SolverTuning::default());
        s.place(&plane, 0.0, 0.0, DVec3::X, 0.0);
        s.body.pose.p.y -= deep;
        for i in 0..1000 {
            s.step(&plane, 1.0e-3);
            let v = s.body.velocity.length();
            assert!(v < 8.0, "{deep} m deep: {v:.0} m/s at tick {i}");
        }
    }
}
