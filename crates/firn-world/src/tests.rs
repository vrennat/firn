use super::*;
use firn_sim::{
    math::{Pcg32, TAU},
    snow::{SnowPreset, SnowTuning, SurfaceKind},
    weather::{BasePack, WeatherPreset},
};
use std::sync::OnceLock;

/// The first mountain in winter.
fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut w = World::build(&mountains()[0]).unwrap();
        w.apply_conditions(&winter(), &SnowTuning::default());
        w
    })
}
#[test]
fn continuous_gradient_and_snow() {
    let w = world();
    let mut rng = Pcg32::new(4, 41);
    let mut p = ContactProfile::default();
    let e = 1e-5;
    for i in 0..10000 {
        let mut x = rng.range(2., 3198.);
        let mut z = rng.range(2., 3198.);
        if i % 2 == 0 {
            x = x.round()
        }
        if i % 3 == 0 {
            z = z.round()
        }
        if i < 4 {
            x = if i % 2 == 0 { 0. } else { 3200. };
            z = if i < 2 { 0. } else { 3200. };
        }
        let s = w.surface(x, z);
        for (dx, dz, g) in [(e, 0., s.dhdx), (0., e, s.dhdz)] {
            let a = w.surface(x - dx, z - dz);
            let b = w.surface(x + dx, z + dz);
            assert!(
                ((b.height - a.height) / (2. * e) - g).abs() < 0.0001,
                "{x},{z}"
            );
            assert!((a.normal() - b.normal()).length() < 0.0003, "seam {x},{z}");
        }
        w.profile(x, z, &mut p);
        assert_eq!(p.surface, w.appearance(x, z));
        assert!((p.depth - p.surface.depth as f64).abs() < 1e-5);
    }
    assert!((1..=1536).contains(&w.archetype_count()));
    assert_eq!(w.appearance(2850., 100.).dominant(), SurfaceKind::Groomed);
    let rock = w
        .land
        .iter()
        .position(|m| m.slope.to_degrees() >= 66.)
        .unwrap();
    let (m, n) = (w.side.m(), w.posts());
    let x = (rock % m * 4) as f64;
    let z = (rock / m * 4) as f64;
    assert_eq!(w.appearance(x, z).dominant(), SurfaceKind::Rock);
    assert_eq!(
        w.height(x, z),
        w.ground()[rock / m * 2 * n + rock % m * 2] as f64
    );
    assert!(w.horizon(800., 1460., 0.) > 0.2);
    assert_eq!(w.horizon(800., 1460., 0.), w.horizon(800., 1460., TAU));
}
#[test]
fn drainage_and_targets() {
    let w = world();
    let pit = [1., 1., 1., 1., 0., 1., 1., 1., 1.];
    assert_eq!(generate::downstream(&pit, 3, 4).0, 4);
    let n = w.posts();
    for j in 1..n - 1 {
        for i in 1..n - 1 {
            let k = j * n + i;
            assert_ne!(generate::downstream(w.ground(), n, k).0, k, "pit {i} {j}");
        }
    }
    let targets: stats::Targets = ron::from_str(TARGETS).unwrap();
    let error = targets.error(w.statistics());
    assert!(error.values().iter().all(|&v| v <= 1.), "{error:?}");
    let min = w.ground().iter().copied().fold(f32::MAX, f32::min);
    let max = w.ground().iter().copied().fold(f32::MIN, f32::max);
    assert!((1100.0..1300.).contains(&(max - min)));
}
#[test]
fn piste() {
    let w = world();
    let mut normal = 0;
    let mut last: Option<(f64, f64)> = None;
    let mut steep = 0f64;
    let mut bins = [[0; 3]; 8];
    for z in (100..=3180).step_by(4) {
        let xs: Vec<_> = (2576..3200)
            .step_by(4)
            .filter(|&x| w.piste(x as f64, z as f64))
            .collect();
        assert!((8..=12).contains(&xs.len()), "piste width at {z}");
        let x = (xs[0] + xs[xs.len() - 1]) as f64 * 0.5;
        let p = w.surface(x, z as f64);
        let angle = p.dhdx.hypot(p.dhdz).atan().to_degrees();
        steep = steep.max(angle);
        bins[z / 400][if angle < 10. {
            0
        } else if angle <= 28. {
            1
        } else {
            2
        }] += 1;
        if (10.0..=28.).contains(&angle) {
            normal += 1
        }
        if let Some((prev, y)) = last {
            assert!(
                (x - prev).abs() <= 4. && p.height < y,
                "{x},{z} {prev},{y} {p:?}"
            )
        }
        last = Some((x, p.height))
    }
    println!("{normal} of 771 samples, peak {steep}, {bins:?}");
    assert!(normal > 690 && (28.0..35.).contains(&steep))
}
#[test]
fn drop_lines() {
    let w = world();
    assert_eq!(w.drop_points().len(), 6);
    let mut finishes = 0;
    for (i, d) in w.drop_points().iter().enumerate() {
        let mut p = d.position;
        println!("{} {:?} {:?}", d.name, p, d.facing);
        assert!(p.y > 2750. && d.facing.z > 0. && d.facing.y < 0.);
        w.obstacles(p.x, p.z, 35., &mut |_| panic!("blocked drop"));
        let mut v = DVec3::ZERO;
        // A point on the snow with quadratic drag that is drawn towards its line a
        // little further down. Left alone it runs beside the piste for hundreds of
        // metres, and small changes of the ground decide whether it leaves the map.
        let line: Vec<_> = w.mountain().route(i).collect();
        let (mut at, mut astray) = (0, 0_f64);
        for _ in 0..30000 {
            let n = w.surface(p.x, p.z).normal();
            let off = |k: usize| (line[k].0 - p.x).hypot(line[k].1 - p.z);
            let window = at..(at + 60).min(line.len());
            at = window.min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap();
            astray = astray.max(off(at));
            let (x, z) = line[(at + 25).min(line.len() - 1)];
            let ahead = DVec3::new(x - p.x, 0., z - p.z).normalize_or_zero();
            v += 0.02 * (-9.81 * DVec3::Y - 0.005 * v.length() * v + 5. * ahead);
            v -= n * v.dot(n);
            p += v * 0.02;
            assert!(w.bounds().contains(p.x, p.z), "{} left at {p:?}", d.name);
            p.y = w.height(p.x, p.z);
            if p.z >= 3000. && p.y < 1700. {
                finishes += 1;
                break;
            }
        }
        println!("{} ended at {p:?}, {astray} m off its line", d.name);
        assert!(astray < 125., "{} strays {astray} m", d.name);
    }
    assert_eq!(finishes, 6)
}
#[test]
fn placement() {
    let w = world();
    assert!(w.trees().len() > 1000 && w.rocks().len() > 100);
    for o in w.trees().iter().chain(w.rocks()) {
        assert!(!w.groomed(o.position.x, o.position.z));
        assert_eq!(
            w.side.mask[w.nearest(o.position.x, o.position.z)] & generate::CLEAR,
            0
        )
    }
    let mut rng = Pcg32::new(238, 67);
    for _ in 0..200 {
        let (x, z, r) = (
            rng.range(-50., 3250.),
            rng.range(-50., 3250.),
            rng.range(0., 135.),
        );
        let mut got = vec![];
        w.obstacles(x, z, r, &mut |o| got.push(*o));
        let mut expected: Vec<_> = w
            .trees()
            .iter()
            .chain(w.rocks())
            .chain(&w.props.solids)
            .copied()
            .filter(|o| (o.position.x - x).hypot(o.position.z - z) <= r + o.radius)
            .collect();
        let place = |o: &Obstacle| o.position.to_array().map(f64::to_bits);
        got.sort_by_key(place);
        expected.sort_by_key(place);
        assert_eq!(got, expected)
    }
}
#[test]
fn deterministic_static_cache() {
    let w = world();
    let mut bytes = w.to_bytes();
    let m = w.mountain();
    assert!(World::build(m).unwrap().to_bytes() == bytes);
    let loaded = World::from_bytes(m, &bytes).unwrap();
    assert!(loaded.to_bytes() == bytes);
    assert_eq!(w.trees(), loaded.trees());
    assert_eq!(w.rocks(), loaded.rocks());
    assert_eq!(w.land(3., 832.).slope, loaded.land(3., 832.).slope);
    for n in [0, 9, 150, bytes.len() - 1] {
        assert!(World::from_bytes(m, &bytes[..n]).is_err())
    }
    bytes[9999] ^= 1;
    assert!(World::from_bytes(m, &bytes).is_err());
}

#[test]
fn named_pitches() {
    let w = world();
    let m = w.mountain();
    let mut passed = 0;
    for &stamp in &m.stamps {
        let (x, z, d, lo, hi) = match stamp {
            Stamp::Bowl(x, z, _, d, _) => (x, z, d, 30., 40.),
            Stamp::Couloir(x, z, _, d, _) => (x, z, d, 40., 50.),
            _ => continue,
        };
        let chute = lo == 40.;
        let point = |t: f64| {
            let x = if chute {
                x + 19. * (2.1 * t).sin() + 6. * (6. * t).sin()
            } else {
                x
            };
            let z = z + d * t;
            (x, z, w.height(x, z))
        };
        let mut run = 0.;
        let mut prev = point(-0.5);
        let top = prev.2;
        for i in -49..=0 {
            let p = point(i as f64 * 0.01);
            run += (p.0 - prev.0).hypot(p.1 - prev.1);
            prev = p;
        }
        let angle = ((top - prev.2) / run).atan().to_degrees();
        println!("pitch {x} {angle} in {lo}..{hi}");
        if (lo..=hi).contains(&angle) {
            passed += 1
        }
    }
    assert_eq!(passed, 4);
}

fn winter() -> WeatherPreset {
    WeatherPreset {
        name: "Winter".into(),
        summary: String::new(),
        seed: 3,
        base: vec![BasePack {
            from_elevation: 0.,
            layers: SnowPreset::SettledPowder.column(1.5).layers,
        }],
        hours: vec![],
        reference_elevation: 2000.,
        latitude: 46.,
        day_of_year: 32,
        run_hour: 12.,
        sky: Default::default(),
    }
}

#[test]
fn scheduling_preserves_snow() {
    let mut w = World::from_bytes(world().mountain(), &world().to_bytes()).unwrap();
    w.apply_with_workers(&winter(), &SnowTuning::default(), 1);
    let serial = std::mem::replace(&mut w.snow, snow::Snow::bare(1, &SnowTuning::default()));
    let grid = std::mem::take(&mut w.grid);
    w.grid.resize(grid.len(), Sample::default());
    w.apply_with_workers(&winter(), &SnowTuning::default(), 4);
    assert!(w.snow == serial);
    for (p, q) in w.grid.iter().zip(grid) {
        assert_eq!(p.y.to_bits(), q.y.to_bits());
        assert_eq!(p.amplitude.to_bits(), q.amplitude.to_bits())
    }
}

/// Ridges speed the wind up, lee slopes and trees shelter from it, and nowhere does it
/// change so fast over the ground that a skier would feel a step.
#[test]
fn the_land_shapes_the_wind() {
    let w = world();
    let from = 5.;
    let size = w.mountain().size as f64;
    let at = |i: usize| size * (0.1 + 0.8 * (i as f64 * 0.754_877_666_2).fract());
    let mut seen = [[0., 0.]; 3];
    for i in 0..20_000 {
        let (x, z) = (at(i), at(i * 7 + 3));
        let open = w.openness(x, z, from);
        assert!((0.15..=1.36).contains(&open), "{open} at {x} {z}");
        let step = (w.openness(x + 0.5, z, from) - open).abs();
        assert!(step < 0.12, "{step} within half a metre at {x} {z}");
        let land = w.land(x, z);
        let bearing = (from * 8. / std::f64::consts::TAU).round() as usize % 8;
        let sort = match (land.exposure[bearing], land.tree_density) {
            (_, trees) if trees > 0.5 => 0,
            (..-60, trees) if trees < 0.05 => 1,
            (60.., trees) if trees < 0.05 => 2,
            _ => continue,
        };
        seen[sort][0] += open;
        seen[sort][1] += 1.;
    }
    let [wood, lee, ridge] = seen.map(|[sum, n]| {
        assert!(n > 20., "only {n} places");
        sum / n
    });
    assert!(
        wood < 0.75 && lee < 0.8 && ridge > 1.15,
        "{wood} {lee} {ridge}"
    );
}

#[test]
fn suggested_lines_follow_the_fall_line() {
    let w = world();
    let m = w.mountain();
    for (i, d) in w.drop_points().iter().enumerate() {
        let mut low = d.position.y;
        let mut rise = 0.0_f64;
        let mut previous = d.position;
        for (x, z) in m.route(i) {
            let height = w.height(x, z);
            let step = (previous.x - x).hypot(previous.z - z);
            // Even at a cliff band, the way through stays within 50 degrees.
            assert!(
                previous.y - height <= 50_f64.to_radians().tan() * step,
                "{} crosses a cliff at {x},{z}",
                d.name
            );
            previous = DVec3::new(x, height, z);
            low = low.min(height);
            rise = rise.max(height - low);
        }
        println!("{} max rise {rise}", d.name);
        // Allow short rollers. A sustained climb strands the skier.
        assert!(
            low < 1700. && rise < 4.,
            "{} reaches {low} with a {rise} m climb",
            d.name
        );
    }
}

// Follow both the suggested line and the direction a skier sees at each metre.
fn check_entries(check: impl Fn(&str, f64, SurfacePoint, SurfacePoint)) {
    let w = world();
    let m = w.mountain();
    for (i, d) in w.drop_points().iter().enumerate().take(5) {
        for marked in [false, true] {
            let (mut x, mut z) = (d.position.x, d.position.z);
            let mut route = m.route(i);
            let mut distance = 0.;
            while distance < 400. {
                let s = w.surface(x, z);
                let (u, v) = if marked {
                    route.next().unwrap()
                } else {
                    let n = s.normal().with_y(0.).normalize();
                    (x + n.x, z + n.z)
                };
                check(&d.name, distance, s, w.surface(u, v));
                distance += (u - x).hypot(v - z);
                (x, z) = (u, v);
            }
        }
    }
}

#[test]
fn opening_pitch() {
    check_entries(|name, distance, s, _| {
        let slope = s.normal().y.acos().to_degrees();
        let pitch = if distance <= 100. {
            25.0..=35.
        } else {
            0.0..=50.
        };
        assert!(
            pitch.contains(&slope),
            "{name} at {distance} m: {slope} degrees"
        );
    });
}

#[test]
fn opening_roll() {
    check_entries(|name, distance, a, b| {
        let roll = a.normal().angle_between(b.normal()).to_degrees();
        assert!(roll < 2., "{name} at {distance} m: {roll} degree roll");
    });
}

#[test]
fn clear_entries() {
    let w = world();
    let m = w.mountain();
    for (i, d) in w.drop_points().iter().enumerate() {
        for (x, z) in m.route(i).take(400) {
            w.obstacles(x, z, 3., &mut |_| panic!("{} blocked at {x},{z}", d.name));
        }
    }
}

#[test]
fn runs_are_open_to_the_valley() {
    let w = world();
    let m = w.mountain();
    for (i, d) in w.drop_points().iter().enumerate() {
        for (x, z) in m.route(i) {
            w.obstacles(x, z, 12., &mut |_| panic!("{} blocked at {x},{z}", d.name));
        }
    }
}

/// A skier at 20 m/s has to be able to follow the ground all the way down.
#[test]
fn runs_are_even_to_the_valley() {
    let w = world();
    let m = w.mountain();
    for (i, d) in w.drop_points().iter().enumerate() {
        let path: Vec<_> = m.route(i).collect();
        let pitch = |k: usize| {
            let ((a, b), (c, e)) = (path[k - 3], path[k + 3]);
            let fall = w.height(a, b) - w.height(c, e);
            (fall / (c - a).hypot(e - b)).atan().to_degrees()
        };
        for k in 3..path.len() - 15 {
            let (x, z) = path[k];
            let bend = (pitch(k + 12) - pitch(k)).abs();
            assert!(bend < 9., "{} bends {bend} degrees at {x},{z}", d.name);
            // A jump may take up one side. The middle and the other stay open.
            let slope = |side: f64| w.surface(x + side, z).normal().y.acos().to_degrees();
            let slope = slope(0.).max(slope(-12.).min(slope(12.)));
            assert!(slope < 47., "{}: {slope} degrees at {x},{z}", d.name);
        }
    }
}

#[test]
fn jumps_keep_their_lips_under_snow() {
    let w = world();
    let m = w.mountain();
    for line in 0..6 {
        assert!(m.jumps().iter().filter(|j| j.line == line).count() >= 5);
    }
    for jump in m.jumps() {
        let ((x, z), (dx, dz)) = m.lip(jump);
        let pitch = |a: f64, b: f64| {
            let y = |d: f64| w.height(x + dx * d, z + dz * d);
            ((y(a) - y(b)) / (b - a)).atan().to_degrees()
        };
        let edge = pitch(0., 4.) - pitch(-4., 0.);
        assert!(edge > 10., "{jump:?} breaks over by only {edge} degrees");
        w.obstacles(x + dx * 25., z + dz * 25., 8., &mut |_| {
            panic!("{jump:?} lands on something")
        });
    }
}

/// A small park on stored ground, unlike the first mountain in every way the
/// format allows. It is not in the game.
const PARK: &str = r#"(
    name: "Dummy Park",
    about: "A plain slope to the west",
    credit: "Drawn by a test",
    kind: Park,
    size: 640,
    heights: (900, 1100),
    seed: 5,
    sun: 90,
    trees: (full: 1040, none: 1060, density: 0.5),
    ground: Stored((rain: 0, slides: 0)),
    relief: Some((detail: 0.1, ridge: 0, rock: 0)),
    drops: [
        (name: "West", note: "Groomed", at: (560, 320), line: [(400, 330), (60, 320)],
         run: Some((width: 20, bank: 0, even: 20, groomed: true))),
        (name: "Back", note: "Uphill on the map", at: (500, 560), line: [(300, 500), (60, 80)]),
    ],
    ways: [(path: [(480, 120), (320, 60), (80, 60)], run: (width: 8, bank: 0, even: 10, clear: Some(30)))],
    jumps: [(line: 0, at: 200, side: 0, width: 6, height: 2, ramp: 15, lip: Kicker)],
)"#;

/// Heights that fall evenly from the east side to the west side.
fn slope(side: usize) -> Vec<u8> {
    (0..side * side)
        .flat_map(|k| ((k % side * 65535 / (side - 1)) as u16).to_le_bytes())
        .collect()
}

fn park() -> Arc<Mountain> {
    Arc::new(Mountain::parse("dummy", PARK, &slope(81)).unwrap())
}

#[test]
fn a_place_can_have_its_own_size_ground_and_directions() {
    let m = park();
    let mut w = World::build(&m).unwrap();
    w.apply_conditions(&winter(), &SnowTuning::default());
    assert_eq!((w.size(), w.posts()), (640., 321));
    let b = w.bounds();
    assert_eq!((b.max_x, b.max_z), (640., 640.));
    // The stored heights came through, away from the shaped run.
    for (x, z) in [(80., 160.), (320., 160.), (560., 160.)] {
        let y = w.ground()[z as usize / 2 * 321 + x as usize / 2] as f64;
        assert!((y - (900. + 200. * x / 640.)).abs() < 2., "{y} at {x},{z}");
    }
    let [west, back] = w.drop_points() else {
        panic!("two drops")
    };
    assert!(west.facing.x < -0.9 && back.position.x == 500.);
    for (i, d) in w.drop_points().iter().enumerate() {
        let (x, z) = m.route(i).last().unwrap();
        assert!(w.height(x, z) < d.position.y - 100., "{} goes down", d.name);
    }
    // Groomed where the run says so, and the groomer drove along it.
    assert!(w.groomed(300., 326.) && w.piste(300., 326.) && !w.groomed(300., 400.));
    let (dx, dz) = m.grain(300., 330.);
    assert!(dx < -0.99 && dz.abs() < 0.1);
    assert_eq!(w.appearance(300., 326.).dominant(), SurfaceKind::Groomed);
    // Nothing stands near the way without a drop.
    w.obstacles(260., 60., 27., &mut |_| panic!("blocked way"));
    // Trees keep to this place's own tree line.
    assert!(!w.trees().is_empty());
    assert!(w.trees().iter().all(|t| t.position.y < 1062.));
    // The number of stored posts does not matter.
    let fine = Mountain::parse("fine", PARK, &slope(161)).unwrap();
    let fine = World::build(&Arc::new(fine)).unwrap();
    let off = fine.ground().iter().zip(w.ground());
    assert!(off.map(|(a, b)| (a - b).abs()).fold(0., f32::max) < 1.);
    // The jump stands on the line, across its own direction.
    let ((x, z), (dx, dz)) = m.lip(&m.jumps()[0]);
    assert!(w.height(x, z) - w.height(x + 6. * dx, z + 6. * dz) > 3.);
    let mut near = 0;
    w.obstacles(x, z, 900., &mut |_| near += 1);
    assert_eq!(near, w.trees().len() + w.rocks().len());
}

/// A step in the hill becomes one even way down, with its ends in place.
#[test]
fn a_line_can_keep_between_two_falls() {
    // Nearly level to the east, then 160 m down in 200 m, then nearly level again.
    let step: Vec<u8> = (0..81 * 81)
        .flat_map(|k| {
            let x = f64::from(k % 81) * 8.;
            let y = 0.2 * (x / 640.) + 0.8 * ((x - 300.) / 200.).clamp(0., 1.);
            ((y * 65535.) as u16).to_le_bytes()
        })
        .collect();
    let falls = |run: &str| {
        let text = PARK.replacen("even: 20, groomed: true", run, 1);
        let m = Arc::new(Mountain::parse("dummy", &text, &step).unwrap());
        let w = World::build(&m).unwrap();
        let path: Vec<_> = m.route(0).collect();
        let heights: Vec<_> = path.iter().map(|p| w.height(p.0, p.1)).collect();
        let fall = |k: usize| ((heights[k] - heights[k + 10]) / 10.).atan().to_degrees();
        // Away from the kicker at 200 m and from where the shaped floor ends.
        let falls = (20..path.len() - 130).filter(|k| !(170..230).contains(k));
        let (low, high) = falls
            .map(fall)
            .fold((90f64, 0f64), |(low, high), f| (low.min(f), high.max(f)));
        (low, high, heights[0], heights[heights.len() - 1])
    };
    let (_, steep, start, end) = falls("even: 20");
    assert!(steep > 34., "the step falls {steep} degrees");
    let (low, high, top, bottom) = falls("even: 20, pitch: Some((8, 28))");
    assert!(low > 5. && high < 31., "falls {low} to {high} degrees");
    assert!((top - start).abs() < 3. && (bottom - end).abs() < 3.);
}

#[test]
fn a_ridge_can_be_built_at_another_size() {
    let text = r#"(
        name: "Little Ridge", about: "Half as long", kind: Mountain,
        size: 1600, heights: (1000, 1500), seed: 9,
        trees: (full: 1200, none: 1300),
        ground: Ridge((
            crest: [(0, 180), (800, 150), (1600, 200)],
            crown: [(0, 1400), (800, 1480), (1600, 1380)],
            face: [(0, 1450), (500, 1200), (1000, 1040), (1550, 1000)],
            shoulder: [(0, 1420), (700, 1150), (1600, 1002)],
            piste_path: [(1400, 0), (1420, 1600)],
            lines: [(width: 150, relief: 40, path: [(500, 150), (520, 1500)])],
            valley: 1000,
        )),
        drops: [(name: "Only", note: "Down", at: (520, 200), line: [(520, 1400)])],
        stamps: [Bowl(520, 400, 150, 200, 20), Piste(1400, 60, 15, 40, 0.05)],
    )"#;
    let m = Arc::new(Mountain::parse("little", text, &[]).unwrap());
    let w = World::build(&m).unwrap();
    let (low, high) = range(&w);
    assert!((985.0..1015.).contains(&low) && (1440.0..1540.).contains(&high));
    assert!(w.piste(m.piste_x(800.).unwrap(), 800.) && w.height(520., 1400.) < 1080.);
}

fn range(w: &World) -> (f32, f32) {
    let heights = w.ground().iter();
    heights.fold((f32::MAX, f32::MIN), |(a, b), &y| (a.min(y), b.max(y)))
}

/// The sun of a place turns its warm and cold sides, not its wind.
#[test]
fn the_sun_can_stand_elsewhere() {
    let corn = &firn_sim::weather::presets()[1];
    let snow = |sun: &str| {
        let text = PARK.replace("sun: 90", sun);
        let m = Arc::new(Mountain::parse("dummy", &text, &slope(81)).unwrap());
        let mut w = World::build(&m).unwrap();
        w.apply_conditions(corn, &SnowTuning::default());
        w.appearance(320., 200.)
    };
    // This slope faces west: in the sun when that is turned round to the west,
    // in the shade all day when it is turned to the east.
    let (sunny, shady) = (snow("sun: 90"), snow("sun: -90"));
    println!("{sunny:?}\n{shady:?}");
    assert!(sunny.depth < shady.depth - 0.01);
}

#[test]
fn saved_worlds_are_only_used_for_what_they_were_made_from() {
    let m = park();
    let bytes = World::build(&m).unwrap().to_bytes();
    assert!(is_current(&m, &bytes) && World::from_bytes(&m, &bytes).is_ok());
    let other = |text: &str, heights: &[u8]| {
        let m = Arc::new(Mountain::parse("dummy", text, heights).unwrap());
        assert!(!is_current(&m, &bytes) && World::from_bytes(&m, &bytes).is_err());
    };
    other(&PARK.replace("height: 2,", "height: 3,"), &slope(81));
    let mut dug = slope(81);
    dug[4000] ^= 1;
    other(PARK, &dug);
    assert!(!is_current(&mountains()[0], &bytes));
}

#[test]
fn mistakes_in_a_place_are_named() {
    let error = |from: &str, to: &str| {
        let text = PARK.replacen(from, to, 1);
        assert_ne!(text, PARK, "{from}");
        Mountain::parse("dummy", &text, &slope(81)).err().unwrap()
    };
    assert!(error("size: 640", "size: 650").contains("size"));
    let odd = Mountain::parse("dummy", PARK, &slope(81)[2..])
        .err()
        .unwrap();
    assert!(odd.contains("dummy.heights has 6560 posts"));
    assert!(error("(60, 80)", "(60, -80)").contains("\"Back\""));
    assert!(error("line: 0", "line: 2").contains("beside a line"));
    assert!(error("seed: 5", "sed: 5").contains("sed"));
    assert!(error("(900, 1100)", "(1100, 900)").contains("heights"));
    let pitch = "even: 20, pitch: Some((30, 10))";
    assert!(error("even: 20", pitch).contains("\"West\""));
}

/// A line with a `pitch` keeps to it on the finished mountain: no hidden step, no
/// climb, and nothing to hit on it, whatever detail and scenery add.
fn check_graded(w: &World, drop: usize) {
    let m = w.mountain();
    let Some((low, high)) = m.drops[drop].run.and_then(|r| r.pitch) else {
        return;
    };
    let name = format!("{}: {}", m.id, m.drops[drop].name);
    let path: Vec<_> = m.route(drop).collect();
    let y: Vec<_> = path.iter().map(|p| w.height(p.0, p.1)).collect();
    let run = m.drops[drop].run.unwrap();
    let mut wrong = std::collections::BTreeSet::new();
    // The first metres turn from the start onto the line.
    for k in (30..path.len() - 20).step_by(5) {
        let (x, z) = path[k];
        // The floor, less what a post of the grid is off.
        let open = run.floor(k as f64).0 - 4.;
        w.obstacles(x, z, open, &mut |o| {
            let at = o.position;
            wrong.insert(format!("something stands at {:.0}, {:.0}", at.x, at.z));
        });
        let fall = ((y[k] - y[k + 20]) / 20.).atan().to_degrees();
        if fall > high + 8. || fall < low - 9. {
            wrong.insert(format!("it falls {fall:.0} degrees at {k} m"));
        }
    }
    assert!(wrong.is_empty(), "{name}: {wrong:#?}");
}

/// What holds for every mountain and park, whatever its shape.
#[test]
fn every_place_is_sound() {
    for m in mountains() {
        let mut w = World::build(m).unwrap();
        w.apply_conditions(&winter(), &SnowTuning::default());
        scenery::check_contacts(&w);
        let (low, high) = range(&w);
        let (from, to) = m.heights;
        assert!(
            (f64::from(low) - from).abs() < 25. && (f64::from(high) - to).abs() < 25.,
            "{}: heights should be ({low}, {high})",
            m.id
        );
        for (i, d) in w.drop_points().iter().enumerate() {
            let at = d.position;
            let blocked = |_: &Obstacle| panic!("{}: {} is blocked", m.id, d.name);
            w.obstacles(at.x, at.z, 20., &mut { blocked });
            let (x, z) = m.route(i).last().unwrap();
            let fall = at.y - w.height(x, z);
            assert!(fall > 20., "{}: {} falls {fall} m", m.id, d.name);
        }
        for i in 0..m.drops.len() {
            check_graded(&w, i);
        }
        let old = format!("run `cargo xtask world {}` for a new picture of it", m.id);
        let small = m.miniature().expect(&old);
        let off = (0..small.heights.len()).map(|k| {
            let (x, z) = ((k % small.across) as f64, (k / small.across) as f64);
            (w.height(x * small.step, z * small.step) - f64::from(small.heights[k])).abs()
        });
        let off = off.sum::<f64>() / small.heights.len() as f64;
        assert!(off < 3., "{old}: it is off by {off} m");
    }
}

#[test]
fn every_place_file_is_in_the_game() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/mountains");
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        let id = path.file_stem().unwrap().to_str().unwrap();
        assert!(mountain(id).is_some(), "{id} is missing in mountain.rs");
    }
}

#[test]
fn dynamic_park_and_mountain_features() {
    // Boot and Hip lips break cleanly over the slope and keep their edges under snow.
    let text = PARK.replace(
        "jumps: [(line: 0, at: 200, side: 0, width: 6, height: 2, ramp: 15, lip: Kicker)],",
        "jumps: [\
            (line: 0, at: 180, side: 10, width: 6, height: 2.0, ramp: 16, lip: Boot),\
            (line: 0, at: 280, side: -10, width: 6, height: 1.8, ramp: 16, lip: Hip),\
        ],",
    );
    let m = Arc::new(Mountain::parse("dyn", &text, &slope(81)).unwrap());
    let mut w = World::build(&m).unwrap();
    w.apply_conditions(&winter(), &SnowTuning::default());
    for jump in m.jumps() {
        let ((x, z), (dx, dz)) = m.lip(jump);
        let pitch = |a: f64, b: f64| {
            let y = |d: f64| w.height(x + dx * d, z + dz * d);
            ((y(a) - y(b)) / (b - a)).atan().to_degrees()
        };
        let edge = pitch(0., 4.) - pitch(-4., 0.);
        assert!(edge > 10., "{jump:?} breaks over by only {edge} degrees");
    }

    // Sweeping corners shift the lane's centerline smoothly and carry into the next feature.
    let park = World::build(mountain("park").unwrap()).unwrap();
    let slope_style = park
        .park()
        .unwrap()
        .tracks()
        .iter()
        .find(|t| t.plan.name == "Slopestyle")
        .expect("Slopestyle lane");
    let hip = slope_style
        .features()
        .iter()
        .find(|f| f.name == "Slopestyle hip")
        .unwrap();
    let gap = slope_style
        .features()
        .iter()
        .find(|f| f.name == "Slopestyle gap")
        .unwrap();
    assert!(slope_style.middle(hip.at) < slope_style.plan.x - 3.0);
    assert!(slope_style.middle(gap.at) > slope_style.plan.x + 3.0);

    // Standalone rails stay above the settled snow surface after applying weather.
    let mut hm = World::build(mountain("halfmoon").unwrap()).unwrap();
    hm.apply_conditions(&winter(), &SnowTuning::default());
    assert!(!hm.rails().is_empty());
    for rail in hm.rails() {
        let p = rail.at(rail.length() * 0.5).p;
        let high = p.y - hm.surface(p.x, p.z).height;
        assert!(
            (0.1..2.0).contains(&high),
            "rail {} buried or floating ({high:.2} m) after apply_conditions",
            rail.plan.name
        );
    }
}

mod scenery;
