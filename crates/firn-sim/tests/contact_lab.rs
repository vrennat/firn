//! Stage 1 exit tests: the contact laboratory (SPEC section 16).

use firn_sim::glam::DVec3;
use firn_sim::math::{G, Pcg32};
use firn_sim::ski::{ExternalLoad, SkiPreset, SkiShape, Sled, SolverTuning};
use firn_sim::snow::contact::{Ground, StripLaw, strip};
use firn_sim::snow::{ContactProfile, SnowPreset, SnowTuning};
use firn_sim::test_hill::Plane;

/// Seconds per tick.
const DT: f64 = 1.0e-3;

fn sled(edge: f64, mass: f64) -> Sled {
    Sled::new(
        &SkiShape::preset(SkiPreset::Carver),
        mass,
        edge,
        SnowTuning::default(),
        SolverTuning::default(),
    )
}

fn law(t: &SnowTuning) -> StripLaw {
    StripLaw {
        r_u: t.r_u,
        debris_k: t.debris_k,
        crust: None,
    }
}

fn profile(preset: SnowPreset) -> ContactProfile {
    ContactProfile::from_column(&preset.column(1.5), &SnowTuning::default())
}

/// Snow that has left the tiles but still exists.
fn loose_mass(s: &Sled) -> f64 {
    s.spray.airborne_mass() + s.skis.iter().map(|k| k.pending_mass()).sum::<f64>()
}

#[test]
fn glide_matches_the_hand_calculation() {
    for preset in [
        SnowPreset::FirmGroomed,
        SnowPreset::Hardpack,
        SnowPreset::Ice,
    ] {
        let plane = Plane::preset(12.0, preset);
        let mut s = sled(0.0, 90.0);
        s.place(&plane, 0.0, 0.0, DVec3::Z, 5.0);
        for _ in 0..500 {
            s.step(&plane, DT);
        }
        let v0 = s.body.velocity.length();
        for _ in 0..1000 {
            s.step(&plane, DT);
        }
        let measured = s.body.velocity.length() - v0;
        let mu = plane.profile.mu;
        let expected = G * (plane.slope.sin() - mu * plane.slope.cos());
        let error = (measured / expected - 1.0).abs();
        println!("{preset:?}: {measured:.4} m/s2, expected {expected:.4}");
        assert!(error < 0.01, "{preset:?} off by {:.2}%", error * 100.0);
    }
}

#[test]
fn a_plate_sinks_to_the_curve_and_stops_at_the_lock_limit() {
    let t = SnowTuning::default();
    for preset in SnowPreset::ALL {
        let p = profile(preset);
        if p.crust_break > 0.0 {
            continue; // Covered by the crust test.
        }
        for pressure in [2.0e3, 8.0e3, 2.5e4] {
            // A 10 cm by 1 m plate pressed down slowly through a stiff damper.
            let force = pressure * 0.1;
            let (mut d, mut pack) = (0.0, 0.0);
            for _ in 0..200_000 {
                let ground = Ground { pack, loose: 0.0 };
                let load = strip(&p, &law(&t), ground, d, d, 0.1);
                let step = (force - load.force) / (p.loading(d).slope * 0.1 * 20.0);
                d += step;
                pack = f64::max(pack, d);
                if step.abs() < 1.0e-12 {
                    break;
                }
            }
            let expected = p.depth_at(pressure);
            assert!(
                (d - expected).abs() < 0.01 * expected + 1.0e-7,
                "{preset:?} at {pressure} Pa: {d} not {expected}"
            );
            // The snow under the ski can compress no further than its lock strain.
            assert!(d < 1.5, "{preset:?} sank through the snow");
        }
        let deep = p.depth_at(1.0e6);
        assert!(deep <= 1.5 + 1.0, "{preset:?} has no lock limit: {deep}");
    }
}

#[test]
fn load_cycle_leaves_the_expected_residual_and_reloads_on_the_same_line() {
    let t = SnowTuning::default();
    for preset in [
        SnowPreset::ColdPowder,
        SnowPreset::SoftGroomed,
        SnowPreset::FirmGroomed,
        SnowPreset::Ice,
    ] {
        let p = profile(preset);
        let deepest = p.depth_at(2.0e4);
        let top = p.loading(deepest);
        let ground = Ground {
            pack: deepest,
            loose: 0.0,
        };
        let press = |d: f64| strip(&p, &law(&t), ground, d, d, 0.1).force / 0.1;
        // Unload until nothing is carried.
        let (mut lo, mut hi) = (0.0, deepest);
        for _ in 0..80 {
            let mid = 0.5 * (lo + hi);
            if press(mid) > 0.0 { hi = mid } else { lo = mid }
        }
        let residual = deepest - top.p / (t.r_u * top.slope);
        assert!(
            (hi / residual - 1.0).abs() < 0.02,
            "{preset:?}: {hi} not {residual}"
        );
        // Reload halfway: still on the stiff line.
        let half = 0.5 * (hi + deepest);
        assert!(
            (press(half) / (0.5 * top.p) - 1.0).abs() < 0.02,
            "{preset:?} reload"
        );
        // Past the old depth the first curve takes over again.
        let past = deepest * 1.1;
        assert!(
            (press(past) / p.pressure(past) - 1.0).abs() < 0.02,
            "{preset:?} rejoin"
        );
    }
}

#[test]
fn random_load_cycles_never_give_energy_back() {
    // Shove a sled about with 10,000 random loads on several snows. Mechanical
    // energy may never exceed what it started with plus the work done on it.
    for (k, preset) in [
        SnowPreset::ColdPowder,
        SnowPreset::SoftGroomed,
        SnowPreset::Hardpack,
        SnowPreset::Ice,
    ]
    .into_iter()
    .enumerate()
    {
        let plane = Plane::preset(0.0, preset);
        let mut rng = Pcg32::new(7 + k as u64, 11);
        let mut r = || rng.unit() * 2.0 - 1.0;
        let mut s = sled(15.0, 90.0);
        s.place(&plane, 0.0, 0.0, DVec3::Z, 3.0);
        let energy = |s: &Sled| s.body.kinetic() + s.body.mass * G * s.body.com().y;
        let start = energy(&s);
        let mut work = 0.0;
        let mut worst = f64::NEG_INFINITY;
        let mut load = ExternalLoad::default();
        for i in 0..10_000 {
            if i % 25 == 0 {
                load.force = DVec3::new(300.0 * r(), 1200.0 * r(), 300.0 * r());
                load.torque = DVec3::new(60.0 * r(), 60.0 * r(), 60.0 * r());
            }
            s.step_with(&plane, &load, DT);
            // Work over the tick. The implicit step uses the end velocity.
            work += (load.force.dot(s.body.velocity) + load.torque.dot(s.body.spin)) * DT;
            assert!(s.body.velocity.is_finite(), "{preset:?} blew up at {i}");
            worst = worst.max(energy(&s) - start - work);
        }
        println!("{preset:?}: worst excess {worst:.4} J of {work:.0} J put in");
        assert!(worst < 0.5, "{preset:?} gained {worst} J");
    }
}

#[test]
fn a_resting_ski_is_still_and_an_edged_ski_holds_a_slope() {
    for preset in [
        SnowPreset::ColdPowder,
        SnowPreset::FirmGroomed,
        SnowPreset::Ice,
    ] {
        let flat = Plane::preset(0.0, preset);
        let mut s = sled(0.0, 90.0);
        s.place(&flat, 0.0, 0.0, DVec3::Z, 0.0);
        let mut fastest: f64 = 0.0;
        for i in 0..5000 {
            // Set down over a second, not dropped.
            let held = f64::max(1.0 - f64::from(i) * DT, 0.0);
            let load = ExternalLoad {
                force: DVec3::Y * s.body.mass * G * held,
                ..ExternalLoad::default()
            };
            s.step_with(&flat, &load, DT);
            if i >= 3000 {
                fastest = fastest.max(s.body.velocity.length());
            }
        }
        println!("{preset:?}: resting speed {:.2e} m/s", fastest);
        assert!(fastest < 1.0e-3, "{preset:?} creeps at {fastest}");
    }
    // Across a 20 degree slope, uphill edges in, base level.
    let slope = Plane::preset(20.0, SnowPreset::FirmGroomed);
    let mut s = sled(-20.0, 90.0);
    s.place(&slope, 0.0, 0.0, DVec3::X, 0.0);
    for _ in 0..500 {
        s.step(&slope, DT);
    }
    let from = s.body.pose.p;
    for _ in 0..10_000 {
        s.step(&slope, DT);
    }
    let slipped = (s.body.pose.p - from).length();
    println!("edged ski slipped {:.2} mm in 10 s", slipped * 1e3);
    assert!(slipped < 0.01, "slipped {slipped} m");
}

#[test]
fn mass_is_conserved() {
    for preset in [
        SnowPreset::ColdPowder,
        SnowPreset::SettledPowder,
        SnowPreset::SoftGroomed,
        SnowPreset::Slush,
    ] {
        let plane = Plane::preset(15.0, preset);
        let mut s = sled(35.0, 90.0);
        s.place(&plane, 0.0, 0.0, DVec3::new(0.5, 0.0, 1.0), 9.0);
        let mut thrown = 0.0;
        for _ in 0..4000 {
            s.step(&plane, DT);
            thrown += s.skis.iter().map(|k| k.report.spray_rate * DT).sum::<f64>();
        }
        let net = s.tiles.net_mass() + loose_mass(&s);
        println!("{preset:?}: moved {thrown:.2} kg, net {net:.2e} kg");
        assert!(thrown > 0.05, "{preset:?} moved no snow");
        assert!(
            net.abs() < 1.0e-6 * thrown.max(1.0),
            "{preset:?} lost {net} kg"
        );
    }
}

#[test]
fn extra_solver_passes_do_not_change_the_snow() {
    let plane = Plane::preset(8.0, SnowPreset::SoftGroomed);
    let run = |min_iterations: usize| {
        let mut s = sled(35.0, 90.0);
        s.solver.min_iterations = min_iterations;
        s.solver.balance = 1.0e-9;
        s.place(&plane, 0.0, 0.0, DVec3::Z, 8.0);
        for _ in 0..400 {
            s.step(&plane, DT);
        }
        s
    };
    let (a, b) = (run(1), run(8));
    let moved = (a.body.pose.p - b.body.pose.p).length();
    let mut worst: f64 = 0.0;
    for (key, tile) in a.tiles.tiles() {
        let other = b.tiles.tile(key).expect("same tiles");
        for (x, y) in tile.cells.iter().zip(&other.cells) {
            worst = worst.max(f64::from((x.packed - y.packed).abs()));
        }
    }
    println!("path differs by {moved:.2e} m, snow by {worst:.2e} m");
    assert!(moved < 1.0e-5 && worst < 1.0e-5, "{moved} {worst}");
}

#[test]
fn an_edge_holds_to_its_limit_then_cuts() {
    // Ice, where the limit comes before the ski can ride up out of its groove.
    let plane = Plane::preset(0.0, SnowPreset::Ice);
    let mut s = sled(45.0, 90.0);
    s.place(&plane, 0.0, 0.0, DVec3::Z, 0.0);
    for _ in 0..800 {
        s.step(&plane, DT);
    }
    for ski in &mut s.skis {
        ski.record_trace = true;
    }
    // Right edges are down. Push out of the turn, to the left, at snow level so
    // the sled does not tip.
    let shove = |s: &mut Sled, push: f64| {
        let lever = DVec3::new(0.0, -s.body.com().y, 0.0);
        let force = DVec3::X * push;
        let load = ExternalLoad {
            force,
            torque: lever.cross(force),
            ..ExternalLoad::default()
        };
        s.step_with(&plane, &load, DT);
    };
    let (mut push, mut held_at, mut capacity) = (0.0, 0.0, 0.0);
    for _ in 0..8000 {
        push += 0.1;
        shove(&mut s, push);
        if s.body.velocity.x.abs() > 0.02 {
            break;
        }
        held_at = push;
        capacity = s.skis.iter().map(|k| k.report.side_limit).sum::<f64>();
    }
    println!("held {held_at:.0} N of {capacity:.0} N");
    assert!(held_at > 100.0, "let go at only {held_at} N");
    // A flexing ski lets go slice by slice, so the whole holds a little less than
    // the sum of its slices. Each slice is checked against its own limit below.
    assert!(
        (held_at / capacity - 1.0).abs() < 0.08,
        "{held_at} of {capacity}"
    );
    // Now it slides, cutting at the limit, slice by slice.
    let mut checked = 0;
    for _ in 0..300 {
        shove(&mut s, push);
        for p in s.skis.iter().flat_map(|k| &k.trace).filter(|p| p.failed) {
            let ratio = p.lateral.abs() / p.capacity;
            assert!(ratio < 1.001 && ratio > 0.97, "cut at {ratio} of the limit");
            checked += 1;
        }
    }
    assert!(checked > 100, "never cut");
}

#[test]
fn crust_carries_a_light_ski_and_breaks_under_a_heavy_one() {
    let plane = Plane::preset(0.0, SnowPreset::Crust);
    let depth = |mass: f64| {
        let mut s = sled(0.0, mass);
        s.place(&plane, 0.0, 0.0, DVec3::Z, 0.0);
        let mut broke = false;
        for _ in 0..3000 {
            s.step(&plane, DT);
            broke |= s.skis.iter().any(|k| k.report.crust_broke);
        }
        let d = s.skis[0].report.depth_mid;
        // Taking the load away must not mend it.
        let mended = !s.tiles.cell(s.body.pose.p.x + 0.35, s.body.pose.p.z).broken;
        (d, broke, mended)
    };
    let (light, broke, _) = depth(60.0);
    println!("light {:.1} mm, broke {broke}", light * 1e3);
    assert!(light < 0.005 && !broke, "light ski sank {light}");
    let (heavy, broke, mended) = depth(600.0);
    println!("heavy {:.1} mm, broke {broke}", heavy * 1e3);
    assert!(
        broke && !mended && heavy > 0.02,
        "heavy ski: {heavy} {broke}"
    );
}

#[test]
fn a_mirrored_set_up_gives_a_mirrored_result() {
    let plane = Plane::preset(10.0, SnowPreset::SoftGroomed);
    let run = |edge: f64| {
        let mut s = sled(edge, 90.0);
        s.place(&plane, 0.0, 0.0, DVec3::Z, 7.0);
        for _ in 0..2000 {
            s.step(&plane, DT);
        }
        s.body.pose.p
    };
    let (right, left) = (run(30.0), run(-30.0));
    let gap = (right - DVec3::new(-left.x, left.y, left.z)).length();
    println!("mirror gap {gap:.2e} m, turned {:.2} m", right.x);
    assert!(right.x < -1.0, "positive edge must turn right (toward -X)");
    assert!(gap < 1.0e-5, "mirror gap {gap}");
}
