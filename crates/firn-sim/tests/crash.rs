use firn_sim::{
    crash::{
        CrashStart, CrashTuning, Ragdoll, press,
        trial::{Case, Cause, Seen, cases},
    },
    glam::{DQuat, DVec3},
    input::{Buttons, InputFrame},
    math::{G, Pcg32, Pose},
    sim::{Setup, Sim, Spawn, TICK},
    ski::Body,
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::{BODY, ContactProfile, SkiMark, SnowPreset, SnowTiles, Spray, SurfaceDesc},
    terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain},
    test_hill::{LANES, Plane, TestHill},
};

fn start(p: DVec3, q: DQuat, v: DVec3, spin: DVec3) -> CrashStart {
    let body = |x, y, z, mass, r2| {
        let d = q * DVec3::new(x, y, z);
        Body {
            pose: Pose::new(p + d, q),
            velocity: v + spin.cross(d - q * DVec3::Y),
            spin,
            mass,
            inertia: DVec3::splat(mass * r2),
            centre: DVec3::ZERO,
        }
    };
    CrashStart {
        pelvis: body(0., 0.91, -0.12, 18., 0.024),
        upper: body(0., 1.29, 0.02, 40., 0.09),
        feet: [
            body(0.18, 0., 0., 14.5, 0.08),
            body(-0.18, 0., 0., 14.5, 0.08),
        ],
        attached: [true; 2],
        seed: 726,
    }
}

fn momentum(bodies: &[Body]) -> (f64, DVec3, DVec3) {
    let mut p = DVec3::ZERO;
    let mut l = DVec3::ZERO;
    let mut m = 0.;
    for b in bodies {
        let q = b.pose.q;
        p += b.velocity * b.mass;
        l += b.com().cross(b.velocity * b.mass) + q * (b.inertia * (q.conjugate() * b.spin));
        m += b.mass;
    }
    (m, p, l)
}

#[test]
fn transfer_preserves_both_momenta() {
    let mut s = start(
        DVec3::new(19., 5., -4.),
        DQuat::from_rotation_z(0.34),
        DVec3::new(4., -5., 32.),
        DVec3::new(2., 1., 3.),
    );
    s.upper.inertia = DVec3::new(2., 3., 5.);
    s.feet[0].centre = DVec3::Y * 0.21;
    s.feet[1].velocity.z -= 2.;
    s.upper.spin.x += 3.;
    let (mass, p, l) = momentum(&[s.upper, s.pelvis, s.feet[0], s.feet[1]]);
    let rag = Ragdoll::from_skier(&s);
    let (m, u, w) = momentum(rag.bodies());
    assert_eq!(m, mass);
    assert!((p - u).length() < 1e-9);
    assert!((l - w).length() < 1e-8);
}

/// Flashover, 45.3 s. One ski ran away fore/aft while the other still
/// carried weight. The seat cleared the ground until after both legs split.
#[test]
fn a_grounded_split_cannot_spring_back_into_a_turn() {
    let hill = Plane::preset(12., SnowPreset::Ice);
    let n = hill.surface(0., 0.).normal();
    let forward = DVec3::Z.reject_from(n).normalize();
    let falls = |gap: f64, height: f64, lift: f64, speed: f64| {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                speed,
                heading: DVec3::Z,
                ..Default::default()
            },
            Setup::default(),
        );
        for _ in 0..300 {
            sim.step(&hill, &InputFrame::default());
        }
        let s = &mut sim.skier;
        let seat = (s.pelvis.pose.p - (s.ankle(0) + s.ankle(1)) * 0.5).dot(n);
        for (i, side) in [1.0, -1.0].into_iter().enumerate() {
            s.feet[i].pose.p += forward * (gap * 0.5 * side) + n * lift;
        }
        s.pelvis.pose.p += n * (height - seat + lift);
        s.upper.pose.p += n * (height - seat + lift);
        sim.step(&hill, &InputFrame::default());
        sim.fall().is_some()
    };
    assert!(!falls(0.14, 0.22, 0., 22.), "low carve");
    assert!(!falls(1.30, 0.43, 0., 22.), "still upright");
    assert!(!falls(1.30, 0.22, 2., 22.), "airborne");
    assert!(!falls(1.30, 0.22, 0., 0.), "stepping");
    assert!(falls(1.30, 0.22, 0., 22.), "seated split");
    assert!(falls(-1.30, 0.22, 0., 22.), "mirrored split");
}

struct Field<'a> {
    base: &'a dyn Terrain,
    objects: Vec<Obstacle>,
}
impl Terrain for Field<'_> {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.base.surface(x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.base.profile(x, z, out)
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.base.appearance(x, z)
    }
    fn bounds(&self) -> Bounds {
        self.base.bounds()
    }
    fn obstacles(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.base.obstacles(x, z, r, visit);
        for o in &self.objects {
            if (x - o.position.x).abs() < o.radius + r && (z - o.position.z).abs() < o.radius + r {
                visit(o)
            }
        }
    }
}

fn mass_error(r: &Ragdoll, tiles: &SnowTiles, spray: &Spray) -> f64 {
    (tiles.net_mass() + spray.airborne_mass()).abs() / r.displaced_mass().max(1e-12)
}

fn trial(id: usize, hill: &TestHill) -> (usize, f64, bool) {
    let mut rng = Pcg32::new(id as u64, 987);
    let plane = Plane::preset(
        if id.is_multiple_of(40) {
            45.
        } else if id.is_multiple_of(8) {
            rng.range(22., 44.)
        } else {
            rng.range(0., 3.)
        },
        SnowPreset::ALL[id % 10],
    );
    let base: &dyn Terrain = if id % 10 == 9 && id % 100 != 89 {
        hill
    } else {
        &plane
    };
    let x = LANES[(id / 10) % 8].centre() + rng.range(-4., 4.);
    let z = rng.range(30., 510.);
    let s = base.surface(x, z);
    let q = DQuat::from_rotation_arc(DVec3::Y, s.normal());
    let p = DVec3::new(x, s.height + rng.range(0.5, 12.), z);
    let v = q * DQuat::from_rotation_y(rng.range(-0.55, 0.55)) * DVec3::Z * rng.range(0., 45.);
    let mut input = start(
        p,
        q * DQuat::from_rotation_z(rng.range(-0.8, 0.8)),
        v,
        DVec3::new(rng.range(-9., 9.), rng.range(-4., 4.), rng.range(-5., 5.)),
    );
    input.seed = id as u64;
    input.attached = [id % 6 != 1, id % 7 != 1];
    let mut field = Field {
        base,
        objects: Vec::new(),
    };
    if id.is_multiple_of(3) {
        for k in 0..6 {
            let at = p + v * rng.range(0.25, 2.) + DVec3::X * rng.range(-1., 1.);
            field.objects.push(Obstacle {
                kind: if k % 2 == 0 {
                    ObstacleKind::Tree
                } else {
                    ObstacleKind::Rock
                },
                position: DVec3::new(at.x, base.height(at.x, at.z), at.z),
                radius: rng.range(0.09, 0.8),
                height: 10.,
                variant: 0,
            });
        }
    }
    let mut tiles = SnowTiles::new(96);
    let mut spray = Spray::default();
    let mut r = Ragdoll::from_skier(&input);
    let mut previous = r.mechanical_energy();
    let mut ticks = 0;
    let dt = 0.001;
    let mut releases = 0;
    while !r.finished() {
        r.step(&field, &mut tiles, &mut spray, dt, |e| {
            if matches!(e, SimEvent::BindingRelease { .. }) {
                releases += 1
            }
        });
        ticks += 1;
        let e = r.mechanical_energy() - r.motor_work();
        assert!(
            e.is_finite() && e <= previous + 1e-6 && e.abs() < 5e6,
            "{id}@{ticks} {previous} -> {e}"
        );
        previous = e;
        assert!(
            r.limit_error() < 0.01,
            "{id}@{ticks} error {}",
            r.limit_error()
        );
        assert!(
            r.bodies().iter().all(|b| b.pose.p.is_finite()
                && b.pose.q.is_normalized()
                && b.spin.is_finite()
                && b.velocity.is_finite()),
            "{id}@{ticks}"
        );
        assert!(ticks < 61000);
    }
    assert!(r.motor_work() <= r.time() * CrashTuning::default().motor_power + 1e-6);
    let err = mass_error(&r, &tiles, &spray);
    assert!(err < 1e-6, "{id} {err:e} ({} kg)", r.displaced_mass());
    for p in [r.bodies()[3].pose.p, r.boot(0).p, r.boot(1).p] {
        let mut profile = plane.profile.clone();
        base.profile(p.x, p.z, &mut profile);
        if profile.loading(0.).slope > 1e6 {
            assert!(
                p.y >= base.height(p.x, p.z) - 0.001,
                "{id}@{ticks} buried {p:?}"
            );
        }
    }
    if !r.at_rest() {
        let b = r.bodies()[0];
        let up = base.surface(b.pose.p.x, b.pose.p.z).normal();
        let slope = up.cross(DVec3::Y).length() / up.y;
        let t = CrashTuning::default();
        let mu = if base.appearance(b.pose.p.x, b.pose.p.z).dominant()
            == firn_sim::snow::SurfaceKind::Ice
        {
            t.ice_friction
        } else {
            t.friction
        };
        // Still sliding when time ran out is honest only where friction could
        // not have stopped a body that came in this fast.
        let brakes: f64 = G * (mu - slope) / (1.0 + slope * slope).sqrt();
        let came_in = v.length() + (2.0f64 * G * 12.0).sqrt();
        assert!(
            brakes * r.time() < came_in && b.velocity.length() > 0.1,
            "{id} timeout slope {slope} mu {mu} v {:?} skis {:?}",
            b.velocity,
            r.attached()
        );
    }
    (releases, err, r.at_rest())
}

#[test]
fn thousand_crashes() {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        thread,
        time::Instant,
    };
    let start = Instant::now();
    let hill = TestHill::default();
    let next = AtomicUsize::new(0);
    let n = thread::available_parallelism().unwrap().get().min(10);
    let data = thread::scope(|scope| {
        let workers: Vec<_> = (0..n)
            .map(|_| {
                scope.spawn(|| {
                    let mut data = Vec::new();
                    loop {
                        let id = next.fetch_add(1, Ordering::Relaxed);
                        if id >= 1000 {
                            break;
                        }
                        data.push(trial(id, &hill));
                    }
                    data
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(data.len(), 1000);
    let releases: usize = data.iter().map(|x| x.0).sum();
    assert!(releases > 0);
    eprintln!(
        "{n} threads, {:?}, {} asleep, {releases} releases, worst relative snow error {:e}",
        start.elapsed(),
        data.iter().filter(|x| x.2).count(),
        data.iter().map(|x| x.1).fold(0., f64::max)
    );
}

fn launch(side: f64) -> CrashStart {
    start(
        DVec3::Y * 0.42,
        DQuat::from_rotation_z(0.18 * side) * DQuat::from_rotation_x(0.25),
        DVec3::new(side, -1., 19.),
        DVec3::new(5., 0.8 * side, -side),
    )
}

#[test]
fn mirror_and_replay() {
    let plane = Plane::preset(0., SnowPreset::FirmGroomed);
    let run = |side| {
        let mut r = Ragdoll::from_skier(&launch(side));
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut trace = Vec::new();
        for _ in 0..1800 {
            r.step(&plane, &mut tiles, &mut spray, 0.001, |_| {});
            trace.push(*r.bodies());
        }
        (trace, tiles, spray)
    };
    let a = run(1.);
    let replay = run(1.);
    assert!(a == replay);
    let bits = |b: &Body| {
        (
            b.pose.p.to_array().map(f64::to_bits),
            b.pose.q.to_array().map(f64::to_bits),
            b.velocity.to_array().map(f64::to_bits),
            b.spin.to_array().map(f64::to_bits),
        )
    };
    for (original, repeat) in a.0.iter().flatten().zip(replay.0.iter().flatten()) {
        assert_eq!(bits(original), bits(repeat));
    }
    let b = run(-1.);
    for (tick, (left, right)) in a.0.iter().zip(&b.0).enumerate() {
        for (i, j) in [0, 1, 2, 3, 7, 8, 9, 4, 5, 6, 12, 13, 10, 11, 14, 16, 15]
            .into_iter()
            .enumerate()
        {
            let reflect = DVec3::new(-1., 1., 1.);
            let delta = left[i].pose.p * reflect - right[j].pose.p;
            assert!(delta.length() == 0., "{}ms {i} {delta:?}", tick);
            assert!((left[i].spin * reflect + right[j].spin).length() < 1e-5);
        }
    }
}

#[test]
fn slide_order_and_brake() {
    let run = |surface| {
        let mut input = launch(1.);
        input.attached[0] = false;
        let mut r = Ragdoll::from_skier(&input);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let ground = Plane::preset(0., surface);
        let mut hit = false;
        let mut thrown = 0.;
        while !r.finished() {
            r.step(&ground, &mut tiles, &mut spray, 0.001, |event| {
                hit |= matches!(event, SimEvent::BodyImpact { .. })
            });
            for p in spray.drain_new() {
                thrown += p.parcel.mass;
            }
            spray.step(&ground, &mut tiles, DVec3::ZERO, 0.001);
        }
        assert!(hit && r.at_rest());
        assert!(
            r.bodies()[15].pose.p.z > 3.,
            "{surface:?} {:?}",
            r.bodies()[15].pose.p
        );
        assert_eq!(r.bodies()[15].velocity, DVec3::ZERO);
        assert!(mass_error(&r, &tiles, &spray) < 1e-6);
        (r.bodies()[0].pose.p.z, thrown)
    };
    let (powder, cloud) = run(SnowPreset::ColdPowder);
    let (groomed, dust) = run(SnowPreset::FirmGroomed);
    let (ice, _) = run(SnowPreset::Ice);
    assert!(
        powder < groomed && groomed < ice,
        "{powder} {groomed} {ice}"
    );
    assert!(cloud > dust && cloud > 0.);
}

#[test]
fn impact_at_45_mps() {
    for kind in [ObstacleKind::Tree, ObstacleKind::Rock] {
        let base = Plane::preset(0., SnowPreset::Ice);
        let field = Field {
            base: &base,
            objects: vec![Obstacle {
                position: DVec3::new(0., 1.74, 3.),
                kind,
                radius: 0.11,
                height: 3.,
                variant: 0,
            }],
        };
        let input = start(DVec3::Y * 0.5, DQuat::IDENTITY, DVec3::Z * 45., DVec3::ZERO);
        let mut r = Ragdoll::from_skier(&input);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut fastest: f64 = 0.;
        for _ in 0..40 {
            r.step(&field, &mut tiles, &mut spray, 0.002, |e| {
                if let SimEvent::ObstacleHit { rock, speed, .. } = e {
                    assert_eq!(rock, kind == ObstacleKind::Rock);
                    fastest = fastest.max(speed);
                }
            });
        }
        assert!(fastest > 30.);
        assert!(r.bodies()[2].pose.p.z < 3.);
    }
}

/// Steep ice carries a body far, but never for good. Nobody has to ask.
#[test]
fn steep_ice_slides_far_and_ends() {
    let ground = Plane::preset(45., SnowPreset::Ice);
    let q = DQuat::from_rotation_x(ground.slope);
    let input = start(DVec3::Y, q, q * DVec3::Z * 22., DVec3::X * 4.);
    let mut r = Ragdoll::from_skier(&input);
    let mut tiles = SnowTiles::new(48);
    let mut spray = Spray::default();
    while !r.finished() {
        r.step(&ground, &mut tiles, &mut spray, 0.002, |_| {});
    }
    assert!(r.at_rest(), "still sliding after {} s", r.time());
    assert!(r.bodies()[0].pose.p.length() > 40.);
    let mass = tiles.net_mass();
    assert!(r.displaced_mass() > 0.);
    // Reset at a saved pose. Session snow stays put.
    r = Ragdoll::from_skier(&input);
    assert_eq!(r.time(), 0.);
    assert!(!r.finished());
    assert_eq!(r.attached(), [true, true]);
    assert_eq!(tiles.net_mass(), mass);
}

#[test]
fn binding_threshold_is_sustained() {
    for rate in [500, 1000, 2000] {
        let ground = Plane::preset(0., SnowPreset::FirmGroomed);
        let mut r = Ragdoll::with_tuning(
            &launch(1.),
            CrashTuning {
                twist_release: 0.,
                lean_release: 0.,
                ..CrashTuning::default()
            },
        );
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut releases = [0; 2];
        for _ in 0..rate {
            r.step(&ground, &mut tiles, &mut spray, 1. / f64::from(rate), |e| {
                if let SimEvent::BindingRelease { ski } = e {
                    releases[ski] += 1;
                }
            });
            if r.time() < 0.015 {
                assert_eq!(releases, [0; 2]);
            }
        }
        assert_eq!(releases, [1; 2]);
    }
}

fn tipped(ground: &Plane, speed: f64, axis: DVec3) -> CrashStart {
    let hill = DQuat::from_rotation_x(ground.slope);
    let mut input = start(
        hill * DVec3::Y * 0.03,
        hill * DQuat::from_axis_angle(axis, 0.85),
        hill * DVec3::Z * speed,
        hill * axis * 2.,
    );
    for (i, x) in [0.18, -0.18].into_iter().enumerate() {
        input.feet[i].pose = Pose::new(hill * DVec3::new(x, 0., 0.), hill);
    }
    input
}

#[test]
fn fall_does_not_launch_or_whip() {
    for axis in [DVec3::X, -DVec3::X, DVec3::Z, -DVec3::Z] {
        let ground = Plane::preset(10., SnowPreset::FirmGroomed);
        let mut rag = Ragdoll::from_skier(&tipped(&ground, 25., axis));
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut snap = firn_sim::snapshot::Snapshot::default();
        rag.write_snapshot(&mut snap);
        let mut last = snap.upper.q;
        let initial = snap.skis.map(|k| k.pose.p - snap.com);
        let up = ground.surface(0., 0.).normal();
        let start = snap.upper.up().dot(up);
        let mut turns = 0.;
        let mut peak = 0_f64;
        let mut height = 0_f64;
        let mut thrown = 0.;
        let mut hands = [6, 9].map(|i| snap.ragdoll[i].p - snap.com);
        for tick in 1..=4000 {
            rag.step(&ground, &mut tiles, &mut spray, 0.001, |_| {});
            rag.write_snapshot(&mut snap);
            for p in spray.drain_new() {
                assert!(p.parcel.velocity.length() < 20.);
                thrown += p.parcel.mass;
            }
            if tick == 25 {
                for (i, p) in initial.into_iter().enumerate() {
                    assert!((snap.skis[i].pose.p - snap.com).distance(p) < 0.22);
                }
            }
            if tick == 350 {
                assert!(snap.upper.up().dot(up) < start);
                assert!(snap.upper.up().dot(axis.cross(up)) > 0.5);
            }
            turns += last.angle_between(snap.upper.q).abs() / std::f64::consts::TAU;
            last = snap.upper.q;
            height = height.max(snap.com.y - ground.height(snap.com.x, snap.com.z));
            if tick % 25 == 0 {
                let now = [6, 9].map(|i| snap.ragdoll[i].p - snap.com);
                for i in 0..2 {
                    peak = peak.max(now[i].distance(hands[i]) / 0.025);
                }
                hands = now;
            }
            if rag.finished() {
                break;
            }
        }
        assert!(thrown > 0. && rag.displaced_mass() > thrown);
        assert!(
            height < 1.3 && peak < 9. && turns < 3.,
            "{axis} {height} m, {peak} m/s, {turns} turns"
        );
    }
}

#[test]
fn fall_slows_on_snow() {
    for preset in [
        SnowPreset::FirmGroomed,
        SnowPreset::ColdPowder,
        SnowPreset::Ice,
    ] {
        for speed in [15., 25.] {
            let ground = Plane::preset(30., preset);
            let mut rag = Ragdoll::from_skier(&tipped(&ground, speed, DVec3::Z));
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            let mut snap = firn_sim::snapshot::Snapshot::default();
            let mut slowest = speed;
            while !rag.finished() {
                rag.step(&ground, &mut tiles, &mut spray, 0.001, |_| {});
                rag.write_snapshot(&mut snap);
                // It may drop off a bump, but never picks up speed along the hill.
                let v = snap.velocity.with_y(0.).length();
                slowest = slowest.min(v);
                assert!(
                    v < slowest + 0.5,
                    "{preset:?} {}s {slowest} -> {v}",
                    rag.time()
                );
                let longest = match preset {
                    SnowPreset::ColdPowder => 4.,
                    SnowPreset::FirmGroomed => 6.,
                    _ => 8.,
                };
                assert!(rag.time() < longest, "{preset:?} {speed} {v}");
            }
            assert!(rag.at_rest());
        }
    }
}

#[test]
fn fall_ski_brake_stops_on_a_slope() {
    let ground = Plane::preset(30., SnowPreset::FirmGroomed);
    let mut input = tipped(&ground, 25., DVec3::Z);
    input.attached[0] = false;
    let mut rag = Ragdoll::from_skier(&input);
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    let mut last = rag.bodies()[15].pose.p;
    let mut travel = 0.;
    for _ in 0..3000 {
        rag.step(&ground, &mut tiles, &mut spray, 0.001, |_| {});
        let p = rag.bodies()[15].pose.p;
        travel += p.distance(last);
        last = p;
    }
    assert!((3.0..20.0).contains(&travel), "{travel}");
    assert!(rag.bodies()[15].velocity.length() < 0.1);
}

/// Played back, a blow in every step of a scrape is not a scrape but a tone.
#[test]
fn a_scrape_is_not_a_blow_in_every_step() {
    let ground = Plane::preset(40., SnowPreset::ColdPowder);
    let at = DVec3::new(0.3, ground.height(0.3, 3.), 3.);
    let field = Field {
        base: &ground,
        objects: vec![Obstacle {
            kind: ObstacleKind::Tree,
            position: at,
            radius: 0.8,
            height: 12.,
            variant: 0,
        }],
    };
    for speed in [12., 20., 30.] {
        for axis in [DVec3::X, -DVec3::X, DVec3::Z, -DVec3::Z] {
            let mut rag = Ragdoll::from_skier(&tipped(&ground, speed, axis));
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            let (mut hits, mut thumps) = (Vec::new(), Vec::new());
            for tick in 0..3000 {
                rag.step(&field, &mut tiles, &mut spray, 0.001, |e| match e {
                    SimEvent::ObstacleHit { .. } => hits.push(tick),
                    SimEvent::BodyImpact { .. } => thumps.push(tick),
                    _ => {}
                });
            }
            assert!(!hits.is_empty(), "{speed} m/s, {axis}: missed the tree");
            assert!(!thumps.is_empty(), "{speed} m/s, {axis}: never landed");
            println!(
                "{speed} {axis}: {} hits, {} thumps",
                hits.len(),
                thumps.len()
            );
            for ticks in [&hits, &thumps] {
                let busiest = ticks
                    .iter()
                    .map(|&t| ticks.iter().filter(|&&u| (t..t + 100).contains(&u)).count())
                    .max();
                assert!(
                    busiest <= Some(5),
                    "{speed} m/s, {axis}: {busiest:?} blows in a tenth of a second"
                );
            }
        }
    }
}

/// Skis a fall to its end. `ask` presses the button to get up then, s. Infinite is a
/// skier who gets up alone.
fn ski_out(case: &Case, ask: f64, mut each: impl FnMut(&Sim)) -> Seen {
    let ground = case.ground();
    let spawn = Spawn {
        x: 40.,
        z: 0.,
        heading: DVec3::X,
        speed: 0.,
    };
    let mut sim = Sim::new(&ground, spawn, Setup::default());
    sim.falls.get_up = ask.is_infinite();
    sim.topple(&case.start);
    let mut seen = Seen::default();
    for tick in 0..14_000 {
        let mut input = InputFrame::default();
        if (ask..ask + 0.1).contains(&(f64::from(tick) * TICK)) {
            input.buttons = Buttons::POLE_PUSH;
        }
        sim.step(&ground, &input);
        each(&sim);
        if tick % 8 == 7 || sim.fall().is_none() {
            seen.note(sim.snapshot(), &ground, &sim.tiles);
        }
        if sim.fall().is_none() {
            break;
        }
    }
    seen
}

/// Runs `check` on every fall of the bench, on all cores.
fn every_fall(check: impl Fn(&Case) + Sync) {
    let all = cases();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for part in 0..threads {
            let (all, check) = (&all, &check);
            scope.spawn(move || all.iter().skip(part).step_by(threads).for_each(check));
        }
    });
}

#[test]
fn a_fall_never_bends_what_does_not_bend_and_always_ends() {
    every_fall(|case| {
        let seen = ski_out(case, f64::INFINITY, |sim| {
            // The solver keeps its own, narrower limits until the skier rises.
            let fall = sim.fall().filter(|f| f.rising() == 0.);
            assert!(fall.is_none_or(|f| f.limit_error() < 0.02), "{}", case.name);
        });
        let name = &case.name;
        assert!(seen.up_again, "{name}: still down after {} s", seen.time);
        assert!(
            seen.bent < 8.,
            "{name}: {:.0} degrees, {:?}",
            seen.bent,
            seen.worst
        );
        assert!(
            seen.inside < 0.13,
            "{name}: limbs {:.2} m inside",
            seen.inside
        );
        assert!(seen.inside_share < 0.08, "{name}: {}", seen.inside_share);
        assert!(
            seen.pierced < 0.14 && seen.pierced_share < 0.12,
            "{name}: ski {:.2} m inside",
            seen.pierced
        );
        let deep = if case.snow == SnowPreset::ColdPowder {
            0.40
        } else {
            0.22
        };
        assert!(seen.buried < deep, "{name}: {:.2} m under", seen.buried);
        // Falling off a rock is the only way to get faster.
        let gain = if case.cause == Cause::Rock { 5. } else { 3.5 };
        assert!(seen.gain < gain, "{name}: won {:.1} m/s", seen.gain);
    });
}

/// The instrument has to see what the tests above say is not there.
#[test]
fn the_bench_sees_a_broken_body() {
    let case = &cases()[0];
    let ground = case.ground();
    let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
    sim.topple(&case.start);
    sim.step(&ground, &InputFrame::default());
    let whole = sim.snapshot().clone();
    let look = |s: &Snapshot| {
        let mut seen = Seen::default();
        seen.note(s, &ground, &sim.tiles);
        seen
    };
    let fine = look(&whole);
    let mut s = whole.clone();
    s.ragdoll[11].q = s.ragdoll[10].q * DQuat::from_rotation_x(-1.);
    assert!(look(&s).bent > fine.bent.max(20.));
    let mut s = whole.clone();
    s.ragdoll[13].p = s.ragdoll[11].p;
    assert!(look(&s).inside > fine.inside + 0.05);
    let mut s = whole.clone();
    s.skis[0].pose.p = s.ragdoll[2].p;
    assert!(look(&s).pierced > fine.pierced + 0.05);
    let mut s = whole;
    s.ragdoll[3].p.y -= 2.;
    assert!(look(&s).buried > fine.buried + 0.5);
}

#[test]
fn an_early_press_gets_the_skier_up_as_soon_as_it_can() {
    every_fall(|case| {
        let alone = ski_out(case, f64::INFINITY, |_| {});
        let asked = ski_out(case, 0.3, |_| {});
        assert!(
            asked.up_again && asked.time < alone.time + 0.5,
            "{}: {:.2} s, alone {:.2}",
            case.name,
            asked.time,
            alone.time
        );
        // Even who falls at 130 km/h on ice can go on after four and a half seconds.
        let soon = 2.5 + asked.entry / 18.;
        assert!(asked.time < soon, "{}: {:.2} s", case.name, asked.time);
    });
}

/// Playtest: "you don't get up until you hit x to get up". Who falls still steers and
/// holds the triggers, and that asks for nothing.
#[test]
fn nobody_gets_up_before_they_press() {
    let all = cases();
    for case in all.iter().step_by(all.len() / 12) {
        let ground = case.ground();
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        // Held since before the fall.
        let push = InputFrame::from_axes(0., 0., 1., 0., Buttons::POLE_PUSH);
        sim.step(&ground, &push);
        sim.topple(&case.start);
        for tick in 0..9000 {
            let t = f64::from(tick) * TICK;
            let steer = if (t * 1.5).fract() < 0.5 { 1. } else { -1. };
            let mut input =
                InputFrame::from_axes(steer, -steer, 1., 0.5 + 0.5 * steer, Buttons::default());
            if tick < 1000 {
                input.buttons = Buttons::POLE_PUSH;
            }
            sim.step(&ground, &input);
            assert!(sim.fall().is_some(), "{}: up after {t:.2} s", case.name);
        }
        let mut after = 0;
        while sim.fall().is_some() {
            sim.step(&ground, &push);
            after += 1;
            assert!(after < 2500, "{}: does not get up", case.name);
        }
    }
}

#[test]
fn a_slow_slip_is_soon_over_with_both_skis_on() {
    let slips: Vec<_> = (cases().into_iter())
        .filter(|c| c.cause == Cause::Slip)
        .collect();
    assert!(slips.len() > 20);
    for case in &slips {
        let mut lost = 0;
        let seen = ski_out(case, f64::INFINITY, |sim| {
            lost = lost.max(sim.snapshot().skis.iter().filter(|k| !k.attached).count());
        });
        assert!(seen.time < 2., "{}: {:.2} s", case.name, seen.time);
        assert_eq!(lost, 0, "{}", case.name);
    }
}

/// Getting up is no push: the skier is never faster at the end of it than at
/// the beginning, and stands on the snow, clear of what they ran into.
#[test]
fn getting_up_ends_in_the_open_and_pushes_nobody() {
    every_fall(|case| {
        let mut before = f64::MAX;
        let mut last = Snapshot::default();
        ski_out(case, f64::INFINITY, |sim| {
            let s = sim.snapshot();
            let flat = s.velocity.with_y(0.).length();
            if s.mode == SkierMode::Crashed && s.rise == 0. {
                before = flat;
            } else if s.mode != SkierMode::Crashed {
                assert!(flat < before + 0.2, "{}: {before} -> {flat}", case.name);
                assert!(s.events.contains(&SimEvent::BackUp));
                // What is drawn does not jump.
                let moved = (s.pelvis.p - last.pelvis.p).length();
                assert!(moved < 0.05, "{}: hips jump {moved} m", case.name);
            }
            last = s.clone();
        });
        for o in &case.solid {
            let up = o.position.y - case.ground().height(o.position.x, o.position.z);
            let r = match o.kind {
                ObstacleKind::Tree => o.radius,
                ObstacleKind::Rock => (o.radius * o.radius - up * up).max(0.).sqrt(),
            };
            let gap = (last.com - o.position).with_y(0.).length() - r;
            assert!(gap > 0.2, "{}: stands {gap} m from it", case.name);
        }
    });
}

#[test]
fn getting_up_clears_the_shoulder_of_an_exposed_rock() {
    let plane = Plane::preset(0., SnowPreset::FirmGroomed);
    let p = DVec3::new(0., plane.height(0., 20.), 20.);
    let rag = Ragdoll::from_skier(&start(p, DQuat::IDENTITY, DVec3::ZERO, DVec3::ZERO));
    // The bottom barely touches the snow. Its full width is at hip height.
    let rock = Obstacle {
        kind: ObstacleKind::Rock,
        position: p + DVec3::new(0.76, 0.8, 0.45),
        radius: 0.8,
        height: 0.,
        variant: 1,
    };
    let hill = Field {
        base: &plane,
        objects: vec![rock],
    };
    let up = rag.place(&hill, 0.).unwrap();
    let offset = rock.position.with_y(0.) - DVec3::new(up.x, 0., up.z);
    let along = offset.dot(up.heading).clamp(0., 4.);
    let clearance = (offset - up.heading * along).length() - rock.radius;
    assert!(clearance > 0.3, "only {clearance:.2} m to the rock");
}

#[test]
fn a_tap_on_restart_does_not_wait_for_the_fall() {
    let case = &cases()[12];
    let ground = case.ground();
    let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
    sim.topple(&case.start);
    let tap = InputFrame {
        buttons: Buttons::RESTART,
        ..Default::default()
    };
    for _ in 0..200 {
        sim.step(&ground, &InputFrame::default());
    }
    assert!(sim.fall().is_some());
    sim.step(&ground, &tap);
    assert!(sim.fall().is_none());
    assert!(sim.snapshot().events.contains(&SimEvent::Restart));
    // Holding on does not do it again.
    let mut again = 0;
    for _ in 0..1000 {
        sim.step(&ground, &tap);
        let events = &sim.snapshot().events;
        again += usize::from(events.contains(&SimEvent::Restart));
    }
    assert_eq!(again, 0);
}

/// A fall on level snow: what it did to the snow, and its marks with the body
/// that left each.
fn marked(snow: SnowPreset) -> (SnowTiles, Vec<(SkiMark, Body)>) {
    let plane = Plane::preset(0., snow);
    let mut rag = Ragdoll::from_skier(&launch(1.));
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    let mut marks = Vec::new();
    for _ in 0..4000 {
        rag.step(&plane, &mut tiles, &mut spray, 0.001, |_| {});
        for m in rag.marks() {
            marks.push((m, rag.bodies()[usize::from(m.ski - BODY)]));
        }
    }
    (tiles, marks)
}

#[test]
fn a_fallen_body_marks_the_snow_where_it_touches_it() {
    for (snow, deepest) in [
        (SnowPreset::ColdPowder, 0.48),
        (SnowPreset::FirmGroomed, 0.1),
        (SnowPreset::Ice, 0.02),
    ] {
        let (_, marks) = marked(snow);
        let mut parts = [0; 17];
        for (m, body) in &marks {
            let ski = m.ski >= BODY + 15;
            let at = m.position + m.along * f64::from(m.length) * 0.5;
            let away = (at - body.pose.p).with_y(0.).length();
            assert!(away < if ski { 1. } else { 0.45 }, "{snow:?} {away} {m:?}");
            assert!(m.depth[0] > 0. && m.depth[0] <= deepest, "{snow:?} {m:?}");
            assert!(m.length < 0.6, "{m:?}");
            parts[usize::from(m.ski - BODY)] += 1;
        }
        let limbs = parts[..15].iter().filter(|n| **n > 0).count();
        assert!(
            limbs >= 8 && parts[15] + parts[16] > 0,
            "{snow:?} {parts:?}"
        );
        let again = marked(snow).1;
        assert!(marks.iter().map(|m| m.0).eq(again.iter().map(|m| m.0)));
    }
}

#[test]
fn the_marks_of_a_fall_dig_the_same_trough_again() {
    let (tiles, marks) = marked(SnowPreset::ColdPowder);
    let mut copy = SnowTiles::default();
    for (m, _) in &marks {
        press(&mut copy, m);
    }
    let [mut dug, mut found, mut extra] = [0; 3];
    for x in -400..400 {
        for z in -400..400 {
            let p = DVec3::new(f64::from(x), 0., f64::from(z)) * 0.05;
            let [was, is] = [&tiles, &copy].map(|t| t.cell(p.x, p.z).packed);
            extra += u32::from(is > 0.1 && was < 0.05);
            if was > 0.1 {
                dug += 1;
                found += u32::from(is > was * 0.6);
            }
        }
    }
    assert!(dug > 1000, "{dug}");
    assert!(found * 10 > dug * 8, "{found} of {dug}");
    assert!(extra * 20 < dug, "{extra} beside {dug}");
}

/// The body is kinematic once the hand plants. It can still compact the snow,
/// but neither a lifted glove nor a ski being fetched should gouge a trench.
#[test]
fn getting_up_loads_the_snow_under_the_hands_and_then_the_skis() {
    for snow in [SnowPreset::ColdPowder, SnowPreset::FirmGroomed] {
        let hill = Plane::preset(12., snow);
        let mut start = tipped(&hill, 11., DVec3::Z);
        start.attached = [false; 2];
        let mut sim = Sim::new(&hill, Spawn::default(), Setup::default());
        sim.falls.get_up = true;
        sim.topple(&start);
        let mut hand = false;
        let mut underfoot = [0_f32; 2];
        let mut deepest = 0_f32;
        let mut before = None;
        let mut replay = SnowTiles::default();
        for _ in 0..6000 {
            sim.step(&hill, &InputFrame::default());
            let marks = sim.marks.drain();
            let Some(rag) = sim.fall() else { break };
            if rag.rising() == 0. {
                continue;
            }
            let old = before.get_or_insert_with(|| sim.tiles.clone());
            for mark in marks {
                let part = usize::from(mark.ski - BODY);
                let p = mark.position;
                assert!(mark.length < 0.45 && mark.depth[0] > 0. && mark.depth[0] <= 0.12);
                assert!(rag.bodies()[part].pose.p.distance(p) < 1.15);
                if part >= 15 {
                    assert!(rag.attached()[part - 15], "printed a returning ski");
                    underfoot[part - 15] = underfoot[part - 15].max(mark.depth[0]);
                }
                hand |= matches!(part, 6 | 9);
                press(&mut replay, &mark);
                let packed = sim.tiles.cell(p.x, p.z).packed;
                deepest = deepest.max(packed - old.cell(p.x, p.z).packed);
                assert!(packed >= replay.cell(p.x, p.z).packed);
                if snow == SnowPreset::FirmGroomed {
                    assert!(mark.depth[0] <= 0.0031, "hard snow: {mark:?}");
                }
            }
        }
        assert!(before.is_some() && sim.fall().is_none());
        assert!(deepest > 0., "the rise left no new prints on {snow:?}");
        if snow == SnowPreset::ColdPowder {
            assert!(
                hand && deepest > 0.04 && underfoot.iter().all(|&d| d > 0.03),
                "brace {hand}, deepest {deepest}, skis {underfoot:?}"
            );
        }
    }
}

#[test]
fn hard_snow_returns_a_skip_but_powder_absorbs_the_same_impact() {
    let skip = |snow| {
        let hill = Plane::preset(0., snow);
        let mut input = start(
            DVec3::Y * 0.64,
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::Z * 18. - DVec3::Y * 10.,
            DVec3::ZERO,
        );
        input.attached = [false; 2];
        let mut r = Ragdoll::from_skier(&input);
        let mut tiles = SnowTiles::new(96);
        let mut spray = Spray::default();
        let mut snap = Snapshot::default();
        let mut bottom = f64::MAX;
        let mut rise = 0_f64;
        let mut peak = 0_f64;
        for _ in 0..500 {
            r.step(&hill, &mut tiles, &mut spray, TICK, |_| {});
            r.write_snapshot(&mut snap);
            bottom = bottom.min(snap.com.y);
            rise = rise.max(snap.com.y - bottom);
            peak = peak.max(snap.velocity.y);
        }
        (rise, peak)
    };
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Ice] {
        let (rise, peak) = skip(snow);
        assert!((0.07..0.35).contains(&rise), "{snow:?} rose {rise} m");
        assert!((0.75..2.3).contains(&peak), "{snow:?} left at {peak} m/s");
    }
    let (rise, peak) = skip(SnowPreset::ColdPowder);
    assert!(rise < 0.05 && peak < 0.5, "powder {rise} m, {peak} m/s");
}
