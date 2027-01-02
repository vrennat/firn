use firn_sim::{
    crash::{
        CrashStart, CrashTuning, Ragdoll, press,
        trial::{Case, Cause, Seen, cases},
    },
    glam::{DMat3, DQuat, DVec3},
    input::{Buttons, InputFrame},
    math::{Pcg32, Pose},
    sim::{Setup, Sim, Spawn, TICK},
    ski::{Body, SkiPreset, SkiShape},
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::{
        BODY, ContactProfile, SkiMark, SnowColumn, SnowPreset, SnowTiles, SnowTuning, Spray,
        SurfaceDesc,
    },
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

#[test]
fn a_twisting_fall_does_not_wind_the_chest_past_its_stop() {
    let hill = Plane::preset(20., SnowPreset::FirmGroomed);
    for side in [-1., 1.] {
        let mut input = start(DVec3::Y * 5., DQuat::IDENTITY, DVec3::Z * 22., DVec3::ZERO);
        input.upper.pose.q = DQuat::from_rotation_y(1.22 * side) * DQuat::from_rotation_x(-0.34);
        let mut rag = Ragdoll::from_skier(&input);
        let (_, incoming, angular) =
            momentum(&[input.pelvis, input.upper, input.feet[0], input.feet[1]]);
        let (_, outgoing, carried) = momentum(rag.bodies());
        assert!(incoming.distance(outgoing) < 1e-8);
        assert!(angular.distance(carried) < 1e-8);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        for tick in 0..180 {
            let b = rag.bodies();
            for i in [1, 2] {
                let twist =
                    firn_sim::crash::trial::bend(&b[i - 1].pose, &b[i].pose, 1.)[2].to_degrees();
                assert!(twist.abs() <= 25., "{tick} {i} {twist}");
            }
            rag.step(&hill, &mut tiles, &mut spray, 0.001, |_| {});
        }
    }
}

/// Trip the fall detector on a live, loaded pair of skis. A step of the
/// solver has already happened when the fall starts, so compare with its
/// output rather than the previous tick's published pose.
#[test]
fn transfer_keeps_the_last_loaded_stance() {
    let hill = Plane::preset(18., SnowPreset::FirmGroomed);
    for ski in SkiPreset::ALL {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::Z,
                speed: 18.,
                ..Default::default()
            },
            Setup {
                ski,
                ..Default::default()
            },
        );
        for _ in 0..300 {
            sim.step(&hill, &InputFrame::default());
        }
        assert!(sim.fall().is_none());
        sim.falls.hip_height = 2.;
        sim.step(&hill, &InputFrame::default());
        let start = sim.toppled().unwrap();
        let s = sim.snapshot();
        for i in 0..2 {
            let foot = start.feet[i];
            let b = &sim.fall().unwrap().bodies()[15 + i];
            let pose = foot.pose;
            assert_eq!(b.pose, pose, "{ski:?} ski {i}");
            assert_eq!(s.skis[i].pose, pose);
            assert_eq!(s.boots[i].p, sim.skier.ankle(i));
            assert_eq!(s.boots[i].q, pose.q);
            assert_eq!(b.spin, foot.spin);
            assert!(b.velocity_at(pose.p).distance(foot.velocity_at(pose.p)) < 1e-9);
            let board = &sim.skier.skis[i];
            let nodes = &s.skis[i].nodes;
            for (k, node) in nodes.iter().enumerate() {
                let z =
                    board.shape.tail() + board.shape.length * k as f64 / (nodes.len() - 1) as f64;
                assert_eq!(node.s, z);
                assert_eq!((node.height, node.twist), board.deflection(z));
            }
        }
        assert_eq!(s.pelvis, start.pelvis.pose);
        assert_eq!(s.upper, start.upper.pose);
        assert!(s.com.distance(sim.skier.com()) < 1e-9);
        assert!(s.velocity.distance(sim.skier.velocity()) < 1e-9);
    }
}

/// Counts hips above the snow as under it, so that a plain glide shows how
/// long they may stay there and at which speed.
#[test]
fn hips_dragged_through_the_snow_are_a_fall_only_after_a_moment_and_at_speed() {
    let hill = Plane::preset(18., SnowPreset::ColdPowder);
    for (heading, speed, falls) in [(DVec3::Z, 14., true), (DVec3::Z, 5., false)] {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading,
                speed,
                ..Default::default()
            },
            Setup::default(),
        );
        sim.falls.hip_under[0] = -3.;
        for _ in 0..100 {
            sim.step(&hill, &InputFrame::default());
        }
        assert!(sim.fall().is_none(), "a brush at {speed} m/s");
        for _ in 0..60 {
            sim.step(&hill, &InputFrame::default());
        }
        assert_eq!(sim.fall().is_some(), falls, "{speed} m/s");
    }
}

#[test]
fn a_recorded_fall_does_not_borrow_bend_from_the_previous_turn() {
    let hill = Plane::preset(18., SnowPreset::FirmGroomed);
    let spawn = Spawn {
        speed: 18.,
        heading: DVec3::Z,
        ..Default::default()
    };
    let mut warm = Sim::new(&hill, spawn, Setup::default());
    let mut cold = Sim::new(&hill, spawn, Setup::default());
    for _ in 0..300 {
        warm.step(&hill, &InputFrame::default());
    }
    assert_ne!(warm.snapshot().skis[0].nodes, cold.snapshot().skis[0].nodes);
    let fall = start(DVec3::Y * 8., DQuat::IDENTITY, DVec3::Z * 12., DVec3::X);
    for sim in [&mut warm, &mut cold] {
        sim.topple(&fall);
    }
    for _ in 0..100 {
        warm.step(&hill, &InputFrame::default());
        cold.step(&hill, &InputFrame::default());
        for i in 0..2 {
            assert_eq!(warm.snapshot().skis[i].nodes, cold.snapshot().skis[i].nodes);
        }
    }
}

#[test]
fn a_split_with_one_ski_across_the_hill_keeps_one_hinged_knee() {
    for (i, side) in [1., -1.].into_iter().enumerate() {
        let mut input = start(
            DVec3::new(20., 3., -4.),
            DQuat::IDENTITY,
            DVec3::new(0., -4., 19.),
            DVec3::Y * 2.,
        );
        input.feet[i].pose.q = DQuat::from_rotation_y(side * 1.48);
        input.feet[i].pose.p.z += 0.38;
        let mut rag = Ragdoll::from_skier(&input);
        let hill = Plane::preset(0., SnowPreset::FirmGroomed);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let leg = 10 + 2 * i;
        for tick in 0..=165 {
            let b = rag.bodies();
            let thigh = b[leg].pose;
            let shin = b[leg + 1].pose;
            let bend = firn_sim::crash::trial::bend(&thigh, &shin, side);
            assert!(bend[1].abs() + bend[2].abs() < 1e-6, "{tick}: {bend:?}");
            assert!((0.049..2.401).contains(&bend[0]));
            if tick == 0 {
                assert_eq!(b[15 + i].pose, input.feet[i].pose);
                let knee = thigh.point(DVec3::NEG_Y * 0.215);
                assert!(knee.distance(shin.point(DVec3::Y * 0.215)) < 1e-8);
                let hip = firn_sim::crash::trial::bend(&b[0].pose, &thigh, side);
                assert!(hip[2].abs().to_degrees() < 50., "{hip:?}");
            }
            rag.step(&hill, &mut tiles, &mut spray, 0.001, |_| {});
        }
    }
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

#[test]
fn a_head_impact_loads_the_chest_before_the_neck_hits_its_stop() {
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    for side in [-1., 1.] {
        let entry = start(
            DVec3::new(7., 1.2, 10.),
            DQuat::IDENTITY,
            DVec3::Z * 22.,
            DVec3::ZERO,
        );
        let mut rag = Ragdoll::from_skier(&entry);
        let head = rag.bodies()[3].pose.p;
        let field = Field {
            base: &hill,
            objects: vec![Obstacle {
                kind: ObstacleKind::Rock,
                position: head + DVec3::new(0.04 * side, -0.03, 0.75),
                radius: 0.13,
                height: 0.,
                variant: 0,
            }],
        };
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut hit = false;
        let mut fastest: f64 = 0.;
        let mut chest: f64 = 0.;
        let neck = |r: &Ragdoll| r.bodies()[2].pose.q.conjugate() * r.bodies()[3].pose.q;
        for _ in 0..90 {
            let before = neck(&rag);
            rag.step(&field, &mut tiles, &mut spray, TICK, |e| {
                if let SimEvent::ObstacleHit { speed, .. } = e {
                    hit |= speed > 14.;
                }
            });
            fastest = fastest.max(before.angle_between(neck(&rag)) / TICK);
            chest = chest.max(rag.bodies()[2].spin.length());
            assert!(rag.limit_error() < 0.01);
        }
        assert!(hit && chest > 3.);
        assert!(fastest < 32., "neck reached {fastest:.1} rad/s");
    }
}

#[test]
fn a_buried_edge_loads_the_leg_instead_of_kicking_the_binding_up() {
    let hill = Plane::preset(0., SnowPreset::Ice);
    let mut entry = start(
        DVec3::new(6., 0.02, 8.),
        DQuat::IDENTITY,
        DVec3::new(0., -2., 17.),
        DVec3::ZERO,
    );
    // The last loaded beam flexed against the snow. Its relaxed tip
    // would already be well below the surface.
    for foot in &mut entry.feet {
        foot.pose.q = DQuat::from_rotation_x(0.30);
    }
    let mut rag = Ragdoll::from_skier(&entry);
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    for tick in 1..=180 {
        let before = rag.bodies()[15];
        rag.step(&hill, &mut tiles, &mut spray, TICK, |_| {});
        let ski = rag.bodies()[15];
        let moved = (ski.pose.p - before.pose.p).y;
        assert!(moved.abs() < 0.02, "step {tick}, moved {moved:.3} m");
    }
    let mut s = Snapshot::default();
    rag.write_snapshot(&mut s);
    let ski = &s.skis[0];
    for node in ski.nodes {
        let y = ski.pose.point(DVec3::new(0., node.height, node.s)).y;
        assert!(y > -0.03, "edge still {y:.3} m down");
    }
}

#[test]
fn an_already_caught_shovel_takes_the_hit_without_popping_the_boot() {
    let plane = Plane::preset(0., SnowPreset::FirmGroomed);
    let entry = start(
        DVec3::new(5., 0.18, 5.),
        DQuat::IDENTITY,
        DVec3::new(0., -6., 13.),
        DVec3::ZERO,
    );
    let start = entry.feet[0].pose.p;
    let field = Field {
        base: &plane,
        objects: vec![Obstacle {
            kind: ObstacleKind::Rock,
            position: start + DVec3::new(0., -0.074, 0.53),
            radius: 0.18,
            height: 0.,
            variant: 0,
        }],
    };
    let mut rag = Ragdoll::from_skier(&entry);
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    let mut hit = false;
    let mut last = start;
    for tick in 0..100 {
        rag.step(&field, &mut tiles, &mut spray, TICK, |event| {
            if let SimEvent::ObstacleHit { speed, .. } = event {
                hit |= speed > 3.;
            }
        });
        let now = rag.bodies()[15].pose.p;
        let moved = now.distance(last);
        assert!(moved < 0.03, "ski moved {moved:.3} m on step {tick}");
        last = now;
    }
    assert!(hit);
    let ski = rag.bodies()[15].pose;
    let rock = field.objects[0];
    let local = ski.inv_point(rock.position);
    assert!(local.truncate().length() > rock.radius, "{local:?}");
}

fn mass_error(r: &Ragdoll, tiles: &SnowTiles, spray: &Spray) -> f64 {
    (tiles.net_mass() + spray.airborne_mass()).abs() / r.displaced_mass().max(1e-12)
}

fn trial(id: usize, hill: &TestHill) -> usize {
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
    releases
}

#[test]
fn crash_energy_and_joint_limits() {
    let hill = TestHill::default();
    // Steep ice, obstacles and loose bindings.
    let seeds = [0, 1, 3, 8, 9, 16, 40, 509, 879];
    let releases: usize = seeds.into_iter().map(|id| trial(id, &hill)).sum();
    assert!(releases > 0);
}

/// A face too steep to stand on, 700 m high, that runs out onto a slope of 15 degrees.
struct Face(Plane);

impl Terrain for Face {
    fn surface(&self, _: f64, z: f64) -> SurfacePoint {
        // The slope eases off over the last 60 m.
        let [steep, gentle] = [70_f64, 15.].map(|d| d.to_radians().tan());
        let (bend, end) = (60., 250.);
        let past = (z - end).clamp(0., bend);
        SurfacePoint {
            height: -steep * z.min(end) - steep * past
                + (steep - gentle) * past * past / (2. * bend)
                - gentle * (z - end - bend).max(0.),
            dhdx: 0.,
            dhdz: -(steep + (gentle - steep) * past / bend),
        }
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.0.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.0.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.0.bounds()
    }
}

/// From a slide and from a drop longer than the time limit of a fall. The skier comes
/// to rest below the face, and the snow there stops them no harder than after a short fall.
#[test]
fn a_fall_goes_all_the_way_down_a_long_face() {
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Crust, SnowPreset::Ice] {
        for drop in [0.5, 400.] {
            let face = Face(Plane::preset(60., snow));
            let s = face.surface(0., 1.);
            let mut r = Ragdoll::from_skier(&start(
                DVec3::new(0., s.height + drop, 1.),
                DQuat::from_rotation_arc(DVec3::Y, s.normal()),
                DVec3::new(0., 0., 3.),
                DVec3::new(6., 1., 2.),
            ));
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            let mut ticks = 0;
            while !r.finished() {
                let before = r.bodies()[0].pose.p;
                r.step(&face, &mut tiles, &mut spray, 0.001, |_| {});
                let b = r.bodies()[0];
                assert!(b.velocity.length() < 1. || b.pose.p != before, "{ticks} ms");
                ticks += 1;
                assert!(
                    ticks < 90_000,
                    "{snow:?}, {drop} m: still at {:?}",
                    b.velocity
                );
            }
            let end = r.bodies()[0].pose.p;
            let up = face.surface(end.x, end.z).normal().y;
            println!("{snow:?}, {drop} m: {ticks} ms, z {:.0}", end.z);
            assert!(
                up > 0.6,
                "{snow:?}, {drop} m: left on the face at {end}, {up:.2}"
            );
        }
    }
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
fn a_released_boot_leaves_from_its_binding_and_follows_the_shin() {
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    let mut entry = launch(1.);
    entry.feet[1].pose.q *= DQuat::from_rotation_y(0.93);
    let mut rag = Ragdoll::with_tuning(
        &entry,
        CrashTuning {
            twist_release: 0.,
            lean_release: 0.,
            ..CrashTuning::default()
        },
    );
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    let mut boot = rag.boot(1);
    for tick in 1..=185 {
        let held = rag.attached()[1];
        rag.step(&hill, &mut tiles, &mut spray, TICK, |_| {});
        let next = rag.boot(1);
        if held {
            // The instant it opens, neither side has moved apart yet.
            let ski = rag.bodies()[16].pose;
            assert!(ski.point(firn_sim::skier::ANKLE).distance(next.p) < 1e-8);
            assert!(ski.q.dot(next.q).abs() > 1. - 1e-10);
        }
        assert!(next.q.angle_between(boot.q) < 0.08, "step {tick}");
        assert!(next.p.distance(boot.p) < 0.045, "step {tick}");
        boot = next;
    }
    assert!(!rag.attached()[1]);
    let shin = rag.bodies()[13].pose;
    assert!(shin.point(-DVec3::Y * 0.215).distance(boot.p) < 1e-8);
    assert!(shin.q.dot(boot.q).abs() > 1. - 1e-10);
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
fn released_skis_keep_their_profile_through_both_heel_clicks() {
    let hill = Plane::preset(12., SnowPreset::FirmGroomed);
    for ski in [
        SkiPreset::UltraCompact,
        SkiPreset::TwinTip,
        SkiPreset::FlatTail,
    ] {
        let shape = SkiShape::preset(ski);
        let mut sim = Sim::new(
            &hill,
            Spawn::default(),
            Setup {
                ski,
                ..Default::default()
            },
        );
        let mut release = tipped(&hill, 11., DVec3::Z);
        release.attached = [false; 2];
        sim.falls.get_up = true;
        sim.topple(&release);
        let mut clicks = [0; 2];
        let mut up = false;
        for _ in 0..6000 {
            sim.step(&hill, &InputFrame::default());
            let s = sim.snapshot();
            for foot in &s.skis {
                assert_eq!(foot.preset, Some(ski));
                let tail = foot.nodes.first().unwrap();
                let tip = foot.nodes.last().unwrap();
                assert!((tail.s - shape.tail()).abs() < 1e-9);
                assert!((tip.s - shape.tip()).abs() < 1e-9);
                if !foot.attached {
                    assert!((tail.height - shape.base(tail.s)).abs() < 1e-9);
                    assert!((tip.height - shape.base(tip.s)).abs() < 1e-9);
                }
            }
            for event in &s.events {
                if let SimEvent::BindingLatch { ski } = event {
                    clicks[*ski] += 1;
                }
            }
            if s.events.contains(&SimEvent::BackUp) {
                assert!(s.skis.iter().all(|foot| foot.attached));
                up = true;
                break;
            }
        }
        assert!(up, "{ski:?} did not get back up");
        assert_eq!(clicks, [1, 1], "{ski:?}");
    }
}

#[test]
fn fall_does_not_launch_or_whip() {
    for axis in [DVec3::X, -DVec3::Z] {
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
fn detached_skis_keep_their_approach_speed_in_free_flight() {
    let ground = Plane::preset(0., SnowPreset::FirmGroomed);
    let fly = |rotation| {
        let mut input = start(DVec3::Y * 8., rotation, DVec3::Z * 30., DVec3::ZERO);
        input.attached = [false; 2];
        let mut rag = Ragdoll::from_skier(&input);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut previous = rag.bodies()[15].velocity.z;
        for _ in 0..100 {
            rag.step(&ground, &mut tiles, &mut spray, 0.001, |_| {});
            let now = rag.bodies()[15].velocity.z;
            assert!((previous - now).abs() < 0.1, "{previous} -> {now}");
            previous = now;
        }
        previous
    };
    let flat = fly(DQuat::IDENTITY);
    let broadside = fly(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2));
    assert!(
        flat > 29. && broadside > 23. && broadside < flat - 1.,
        "{flat} {broadside}"
    );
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

#[test]
fn a_loose_ski_on_its_end_falls_over_on_steep_rock_and_slides_on() {
    let bare = SnowColumn::default();
    let ground = Plane::new(73., &bare, &SnowTuning::default());
    let n = ground.surface(0., 0.).normal();
    let down = DVec3::X.cross(n);
    for speed in [0., 8.] {
        for lean in [-0.45, 0.45] {
            let mut input = tipped(&ground, speed, DVec3::Z);
            input.attached[0] = false;
            let end = (down * lean - n).normalize();
            let side = DVec3::X;
            let turn = DMat3::from_cols(side, end.cross(side), end);
            let ski = &mut input.feet[0];
            ski.pose = Pose::new(side * 2. + n, DQuat::from_mat3(&turn));
            ski.velocity = down * speed;
            ski.spin = DVec3::ZERO;
            let mut rag = Ragdoll::from_skier(&input);
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            for _ in 0..1500 {
                rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
            }
            let ski = &rag.bodies()[15];
            let upright = ski.pose.forward().dot(n).abs();
            let speed = ski.velocity.length();
            assert!(
                upright < 0.5 && speed > 2.,
                "{upright} upright, {speed} m/s"
            );
        }
    }
}

#[test]
fn loose_skis_slide_farther_down_steep_snow_and_always_stop() {
    for snow in SnowPreset::ALL {
        let [gentle, steep] = [5., 55.].map(|pitch| {
            let ground = Plane::preset(pitch, snow);
            let mut input = tipped(&ground, 25., DVec3::Z);
            input.attached = [false; 2];
            let mut rag = Ragdoll::from_skier(&input);
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            let from = [15, 16].map(|i| rag.bodies()[i].pose.p);
            for _ in 0..12_000 {
                rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
            }
            [0, 1].map(|i| {
                let ski = &rag.bodies()[15 + i];
                let speed = ski.velocity.length();
                assert!(speed < 0.1, "{speed} m/s on {pitch} degrees of {snow:?}");
                ski.pose.p.distance(from[i])
            })
        });
        for i in 0..2 {
            assert!(
                steep[i] > 1.3 * gentle[i] && steep[i] < 30.,
                "{snow:?}: {} m, {} m",
                gentle[i],
                steep[i]
            );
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

#[test]
fn a_fall_never_bends_what_does_not_bend_and_always_ends() {
    let all = cases();
    for (i, cause) in Cause::ALL.into_iter().enumerate() {
        // Use opposite ends of the speed range and alternate the side of impact.
        let mut candidates = all.iter().filter(|c| c.cause == cause);
        let case = if i % 2 == 0 {
            candidates.next_back()
        } else {
            candidates.next()
        }
        .unwrap();
        let mut before = f64::MAX;
        let mut last = Snapshot::default();
        let seen = ski_out(case, f64::INFINITY, |sim| {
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
            if cause == Cause::Slip {
                assert!(s.skis.iter().all(|k| k.attached), "{}", case.name);
            }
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
        for o in &case.solid {
            let up = o.position.y - case.ground().height(o.position.x, o.position.z);
            let r = match o.kind {
                ObstacleKind::Tree => o.radius,
                ObstacleKind::Rock => (o.radius * o.radius - up * up).max(0.).sqrt(),
            };
            let gap = (last.com - o.position).with_y(0.).length() - r;
            assert!(gap > 0.2, "{}: stands {gap} m from it", case.name);
        }
        if cause == Cause::Slip {
            assert!(seen.time < 2., "{name}: {:.2} s", seen.time);
        }
        if matches!(cause, Cause::Landing | Cause::Tree | Cause::Slip) {
            let asked = ski_out(case, 0.3, |_| {});
            assert!(asked.up_again && asked.time < seen.time + 0.5, "{name}");
            assert!(
                asked.time < 2.5 + asked.entry / 18.,
                "{name}: {:.2} s",
                asked.time
            );
        }
    }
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

/// Playtest: "you don't get up until you hit x to get up". Who falls still steers and
/// holds the triggers, and that asks for nothing.
#[test]
fn nobody_gets_up_before_they_press() {
    let all = cases();
    for case in [all.first().unwrap(), all.last().unwrap()] {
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
fn a_skier_on_their_back_lets_the_free_boot_and_the_ski_drop() {
    let ground = Plane::preset(17., SnowPreset::Crust);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    for (free, roll, tilt) in [(0, 0.35, -2.1), (1, -0.35, -2.1), (0, 0., -1.5)] {
        let mut fall = start(
            normal * 1.4,
            hill * DQuat::from_rotation_z(roll) * DQuat::from_rotation_x(tilt),
            normal * -9.,
            DVec3::ZERO,
        );
        fall.attached[free] = false;
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&fall);
        for _ in 0..8000 {
            sim.step(&ground, &InputFrame::default());
            if sim.fall().unwrap().finished() {
                break;
            }
        }
        let rag = sim.fall().unwrap();
        assert!(rag.at_rest());
        assert_eq!(rag.attached(), fall.attached);
        let ankle = rag.boot(free).p.dot(normal);
        assert!(ankle < 0.18, "free ankle {free} held {ankle:.3} m up");
        // A tip or tail can prop up the other knee. The whole ski
        // shouldn't still be hanging in the air when the skier stops.
        let ski = &sim.snapshot().skis[1 - free];
        let lowest = ski.nodes.iter().fold(f64::INFINITY, |low, node| {
            let p = ski.pose.point(DVec3::new(0., node.height, node.s));
            low.min(p.dot(normal))
        });
        assert!(lowest < 0.10, "ski stopped {lowest:.3} m above the snow");
    }
}

/// A soft drop onto the back in powder with both skis on, until it is over.
fn dropped_in_powder(pack: bool, roll: f64, tilt: f64) -> (Ragdoll, f64) {
    let ground = Plane::preset(5., SnowPreset::ColdPowder);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    let entry = start(
        normal * 1.4,
        hill * DQuat::from_rotation_z(roll) * DQuat::from_rotation_x(tilt),
        normal * -6.,
        DVec3::ZERO,
    );
    let mut rag = Ragdoll::from_skier(&entry).wearing(pack);
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    for _ in 0..12500 {
        rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
        if rag.finished() {
            break;
        }
    }
    let high = rag.boot(0).p.dot(normal).max(rag.boot(1).p.dot(normal));
    (rag, high)
}

/// Dropped on the head and shoulders, nobody stays there with the boots in the air.
#[test]
fn a_skier_standing_on_the_shoulders_goes_over() {
    for snow in [SnowPreset::ColdPowder, SnowPreset::Crust, SnowPreset::Ice] {
        for (roll, tilt) in [(0., -3.0), (0.05, -3.0), (-0.1, -3.1), (0., -3.2)] {
            let ground = Plane::preset(5., snow);
            let hill = DQuat::from_rotation_x(ground.slope);
            let normal = hill * DVec3::Y;
            let entry = start(
                normal * 1.4,
                hill * DQuat::from_rotation_z(roll) * DQuat::from_rotation_x(tilt),
                normal * -6.,
                DVec3::ZERO,
            );
            let mut rag = Ragdoll::from_skier(&entry);
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            while !rag.finished() && rag.time() < 12.5 {
                rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
            }
            let b = rag.bodies();
            let up = (b[2].pose.p - b[0].pose.p).normalize().dot(normal);
            let case = format!("{snow:?}, roll {roll}, tilt {tilt}");
            assert!(up > -0.5, "{case}: left on the shoulders, {up:.2}");
            assert!(
                rag.at_rest() && rag.time() < 8.,
                "{case}: {:.1} s",
                rag.time()
            );
        }
    }
}

/// With a backpack: the chest slides off it for over ten seconds, and the
/// cutoff must leave the legs that long to come down.
#[test]
fn a_skier_with_a_pack_unfolding_both_skis_in_powder_does_not_freeze_mid_drop() {
    let (rag, high) = dropped_in_powder(true, 0.1, -2.8);
    assert_eq!(rag.attached(), [true; 2]);
    assert!(high < 0.18, "stopped with a boot {high:.3} m up");
    assert!(rag.at_rest());
}

#[test]
#[ignore = "a planted ski holds the boot up in powder"]
fn a_skier_without_a_pack_lays_both_boots_down_in_powder() {
    let high = [
        (0.1, -2.8),
        (0.1, -2.5),
        (-0.1, -2.8),
        (0.3, -2.8),
        (-0.3, -2.3),
        (0., -3.0),
    ]
    .map(|(roll, tilt)| dropped_in_powder(false, roll, tilt).1);
    assert!(high.iter().all(|h| *h < 0.18), "boots up {high:.2?} m");
}

#[test]
fn a_side_slide_ends_without_locking_the_elbows() {
    let ground = Plane::preset(16., SnowPreset::Ice);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    for roll in [-0.7, 0.7] {
        let entry = start(
            normal * 0.87,
            hill * DQuat::from_rotation_z(roll)
                * DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2),
            hill * DVec3::new(0., -3., 11.),
            DVec3::ZERO,
        );
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&entry);
        for _ in 0..8000 {
            sim.step(&ground, &InputFrame::default());
            if sim.fall().unwrap().finished() {
                break;
            }
        }
        let rag = sim.fall().unwrap();
        assert!(rag.at_rest());
        let b = rag.bodies();
        for i in [4, 7] {
            let bend = b[i].pose.q.angle_between(b[i + 1].pose.q);
            let height = (b[i + 2].pose.p - b[2].pose.p).dot(normal);
            assert!(
                bend > 0.30,
                "roll {roll}, arm {i} straightened to {bend:.3} rad"
            );
            assert!(
                height < 0.27,
                "roll {roll}, glove held {height:.3} m above chest"
            );
        }
    }
}

#[test]
fn a_long_slide_brings_the_free_arm_in_before_stopping() {
    let ground = Plane::preset(11., SnowPreset::Ice);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    for roll in [-0.52, 0.52] {
        let entry = start(
            normal * 0.87,
            hill * DQuat::from_rotation_z(roll) * DQuat::from_rotation_x(-1.42),
            hill * DVec3::new(0., -4., 17.),
            DVec3::ZERO,
        );
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&entry);
        let mut sliding = 0;
        let mut seen = Seen::default();
        for tick in 1..=8000 {
            sim.step(&ground, &InputFrame::default());
            let rag = sim.fall().unwrap();
            let b = rag.bodies();
            let left = b[2].pose.left().dot(normal);
            // The high glove must pass clear of the supporting elbow.
            if tick >= 1500 && tick % 8 == 0 {
                seen.note(sim.snapshot(), &ground, &sim.tiles);
            }
            if rag.time() > 1.5 && sim.snapshot().velocity.length() > 3. && left.abs() > 0.4 {
                let high = if left > 0. { 6 } else { 9 };
                let gap = (b[high].pose.p - b[2].pose.p).dot(normal);
                assert!(gap < 0.32, "held glove {gap:.3} m above chest");
                sliding += 1;
            }
            if rag.finished() {
                break;
            }
        }
        assert!(sliding > 500);
        assert!(seen.inside < 0.01, "limb overlap {:.3} m", seen.inside);
        let rag = sim.fall().unwrap();
        assert!(rag.at_rest());
        for hand in [6, 9] {
            let height = rag.bodies()[hand].pose.p.dot(normal);
            assert!(
                (0.035..0.14).contains(&height),
                "glove {hand} at {height:.3} m"
            );
        }
    }
}

#[test]
fn a_hand_cannot_fold_through_the_opposite_arm_in_powder() {
    let all = cases();
    for name in ["Landing-ColdPowder-36-38-l", "Landing-ColdPowder-36-38-r"] {
        let case = all.iter().find(|case| case.name == name).unwrap();
        let ground = case.ground();
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&case.start);
        let mut seen = Seen::default();
        for tick in 0..8000 {
            sim.step(&ground, &InputFrame::default());
            if tick % 8 == 0 {
                seen.note(sim.snapshot(), &ground, &sim.tiles);
            }
            if sim.fall().unwrap().finished() {
                break;
            }
        }
        assert!(sim.fall().unwrap().at_rest());
        assert!(seen.inside < 0.01, "{name} overlap {:.3} m", seen.inside);
    }
}

#[test]
fn a_light_glove_settles_before_sleep_and_stays_put_until_the_press() {
    let all = cases();
    for name in [
        "Edge-ColdPowder-13-21-l",
        "Tree-Ice-33-37-r",
        "Tree-Ice-14-19-r",
        "LowSide-Ice-7-10-l",
    ] {
        let case = all.iter().find(|case| case.name == name).unwrap();
        let ground = case.ground();
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&case.start);
        let idle = InputFrame::default();
        let n = ground.surface(0., 0.).normal();
        let mut gloves = [DVec3::ZERO; 2];
        for _ in 0..8000 {
            sim.step(&ground, &idle);
            let rag = sim.fall().unwrap();
            if rag.at_rest() {
                break;
            }
            gloves = [6, 9].map(|i| rag.bodies()[i].velocity);
        }
        assert!(sim.fall().unwrap().at_rest());
        let rest = sim.snapshot().ragdoll;
        for (i, v) in [6, 9].into_iter().zip(gloves) {
            let speed = v.length();
            let drop = -v.dot(n);
            assert!(speed < 0.3, "{name} froze a moving glove at {speed:.3} m/s");
            assert!(drop < 0.15, "{name} froze a falling glove at {drop:.3} m/s");
            // In these falls nothing supports a glove a whole forearm
            // above the chest, even if its velocity has already gone to zero.
            let high = (rest[i].p - rest[2].p).dot(n);
            assert!(
                high < 0.27,
                "{name} left a glove {high:.3} m above the chest"
            );
        }
        for _ in 0..1000 {
            sim.step(&ground, &idle);
            assert_eq!(sim.snapshot().ragdoll, rest);
        }
        let ask = InputFrame::from_axes(0., 0., 0., 0., Buttons::POLE_PUSH);
        sim.step(&ground, &ask);
        sim.step(&ground, &idle);
        assert!(sim.snapshot().rise > 0.);
        for (old, new) in rest.into_iter().zip(sim.snapshot().ragdoll) {
            assert!(old.p.distance(new.p) < 0.015, "{name}: jumped on rising");
        }
    }
}

#[test]
fn a_tucked_hand_clears_the_hip_on_the_way_up() {
    let case = cases()
        .into_iter()
        .find(|c| c.name == "Tips-FirmGroomed-7-9-l")
        .unwrap();
    let mut rested = false;
    let seen = ski_out(&case, 4., |sim| {
        rested |= sim.fall().is_some_and(Ragdoll::at_rest);
    });
    assert!(rested && seen.up_again);
    assert!(seen.inside < 0.01, "limb overlap {:.3} m", seen.inside);
}

fn distance_to_ski_section(p: DVec3, shape: &SkiShape) -> f64 {
    let z = p.z.clamp(shape.tail(), shape.tip());
    let base = shape.base(z);
    let dx = (p.x.abs() - shape.half_width(z)).max(0.);
    let dy = p.y - p.y.clamp(base, base + shape.thickness(z));
    DVec3::new(dx, dy, p.z - z).length()
}

#[test]
fn bracing_beside_a_tipped_ski_leaves_the_forearm_clear() {
    for name in [
        "Edge-ColdPowder-7-11-l",
        "Edge-ColdPowder-8-14-r",
        "Edge-ColdPowder-13-21-l",
        "Edge-ColdPowder-13-21-r",
    ] {
        let case = cases().into_iter().find(|c| c.name == name).unwrap();
        let mut rested = false;
        let mut gap = f64::INFINITY;
        let seen = ski_out(&case, 4., |sim| {
            rested |= sim.fall().is_some_and(Ragdoll::at_rest);
            let s = sim.snapshot();
            if s.rise <= 0. {
                return;
            }
            // The edge of the shovel can catch a glove while the ski's
            // centre line passes well clear. Check the full width and rocker.
            for (ski, board) in s.skis.iter().zip(&sim.skier.skis) {
                assert!(ski.attached);
                for arm in [5, 8] {
                    let forearm = s.ragdoll[arm];
                    for p in [
                        forearm.point(DVec3::Y * 0.10),
                        forearm.p,
                        forearm.point(-DVec3::Y * 0.10),
                        s.ragdoll[arm + 1].p,
                    ] {
                        gap = gap.min(distance_to_ski_section(ski.pose.inv_point(p), &board.shape));
                    }
                }
            }
        });
        assert!(rested && seen.up_again && gap.is_finite(), "{name}");
        assert!(gap > 0.03, "{name} arm to ski {gap:.3} m");
        assert!(
            seen.pierced < 0.02,
            "{name} ski overlap {:.3} m",
            seen.pierced
        );
    }
}

#[test]
fn a_tip_pointing_away_does_not_send_the_hand_around_it() {
    for name in ["Backseat-ColdPowder-9-11-r", "Tree-FirmGroomed-13-20-r"] {
        let case = cases().into_iter().find(|c| c.name == name).unwrap();
        let mut fastest: f64 = 0.;
        let seen = ski_out(&case, 4., |sim| {
            if let Some(rag) = sim.fall().filter(|r| r.rising() > 0.) {
                for hand in [6, 9] {
                    fastest = fastest.max(rag.bodies()[hand].velocity.length());
                }
            }
        });
        assert!(seen.up_again && fastest > 0.);
        assert!(fastest < 6., "{name} hand speed {fastest:.2} m/s");
    }
}

#[test]
fn a_pole_push_carries_the_motion_of_the_falling_hips_into_the_rise() {
    let x = firn_sim::test_hill::Lane::Groomed.centre();
    let z = 60.;
    let trunk = x + 0.1;
    let hill = TestHill::with_obstacles(vec![Obstacle {
        kind: ObstacleKind::Tree,
        position: DVec3::new(trunk, TestHill::default().height(trunk, z + 9.), z + 9.),
        radius: 0.34,
        height: 9.5,
        variant: 1,
    }]);
    let mut sim = Sim::new(
        &hill,
        Spawn {
            x,
            z,
            speed: 8.,
            heading: DVec3::Z,
        },
        Setup::default(),
    );
    let mut hit = None;
    let mut v = DVec3::ZERO;
    let mut w = DVec3::ZERO;
    for _ in 0..3000 {
        let s = sim.snapshot();
        let p = s.pelvis;
        let mut input = InputFrame::default();
        // Push while the hips are sinking and rolling around the caught ski.
        if s.mode == SkierMode::Crashed
            && s.time - *hit.get_or_insert(s.time) >= 0.4
            && v.y < -0.5
            && w.length() > 2.5
        {
            input.buttons = Buttons::POLE_PUSH;
        }
        sim.step(&hill, &input);
        let s = sim.snapshot();
        let next = (s.pelvis.p - p.p) / TICK;
        let spin = (s.pelvis.q * p.q.conjugate()).to_scaled_axis() / TICK;
        if s.rise > 0. {
            assert!(v.y < -0.3 && w.length() > 2.);
            assert!(next.distance(v) < 0.1, "hip velocity {v:?} to {next:?}");
            assert!(spin.distance(w) < 0.25, "hip spin {w:?} to {spin:?}");
            return;
        }
        v = next;
        w = spin;
    }
    panic!("never started to get up");
}

#[test]
fn a_single_inverted_ski_rolls_with_the_shin_on_the_way_up() {
    for name in ["Edge-FirmGroomed-27-27-l", "LowSide-FirmGroomed-8-10-r"] {
        let case = cases().into_iter().find(|c| c.name == name).unwrap();
        let ground = case.ground();
        let mut inverted = false;
        let mut worst = 0_f64;
        let mut pitch = 0_f64;
        let seen = ski_out(&case, 4., |sim| {
            let s = sim.snapshot();
            if s.rise > 0. {
                let fall = sim.fall().unwrap();
                let n = ground.surface(s.com.x, s.com.z).normal();
                inverted |= fall.attached() == [true, false] && s.skis[0].pose.up().dot(n) < -0.4;
                worst = worst.max(fall.limit_error());
                // The attached ski can still be on edge when the other
                // binding arrives, but its tip must no longer dig down.
                if s.rise >= Ragdoll::SKI_RETURN[1] {
                    pitch = pitch.max(s.skis[0].pose.forward().dot(n).abs());
                }
            }
        });
        assert!(inverted && seen.up_again, "{name}");
        // The sole used to roll flat under a nearly horizontal shin,
        // forcing the ankle over 60 degrees past the cuff stop.
        let degrees = 2. * (0.5 * worst).asin().to_degrees();
        assert!(degrees < 20., "{name}: {degrees:.1}° past the limit");
        let tilt = pitch.asin().to_degrees();
        assert!(tilt < 1., "{name}: ski pitched {tilt:.1}° at the step");
        assert!(seen.pierced < 0.02, "{name}: ski crossed the body");
    }
}

#[test]
fn an_inverted_ski_clears_the_ice_as_the_knee_comes_under_the_hips() {
    // The upper ski was still attached when the other boot stepped back
    // in. Pulling both knees down at once dug a tip 33 cm into the ice.
    let fall = cases()
        .into_iter()
        .find(|c| c.name == "LowSide-Ice-22-28-r")
        .unwrap();
    let seen = ski_out(&fall, f64::INFINITY, |_| {});
    assert!(seen.up_again);
    assert!(seen.buried < 0.22, "buried {:.3} m", seen.buried);
    assert!(seen.gain < 3.5, "gained {:.3} m/s", seen.gain);
}

#[test]
fn a_balance_save_stays_on_the_skis_but_a_high_side_needs_a_press() {
    let hill = Plane::preset(10., SnowPreset::FirmGroomed);
    let n = hill.surface(0., 0.).normal();
    let along = DVec3::Z.reject_from(n).normalize();
    let mut lead = Sim::new(
        &hill,
        Spawn {
            heading: DVec3::Z,
            speed: 11.,
            ..Default::default()
        },
        Setup::default(),
    );
    for _ in 0..250 {
        lead.step(&hill, &InputFrame::default());
    }
    let s = &lead.skier;
    let entry = CrashStart {
        pelvis: s.pelvis,
        upper: s.upper,
        feet: s.feet,
        attached: [true; 2],
        seed: 48,
    };
    let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
    for (angle, rate, saved) in [(-0.15, -0.2, true), (1.1, 4., false)] {
        let mut sim = lead.clone();
        let mut fall = entry;
        let lean = DQuat::from_axis_angle(along, angle);
        let roll = along * rate;
        for b in [&mut fall.pelvis, &mut fall.upper] {
            b.pose.p = feet + lean * (b.pose.p - feet);
            b.pose.q = lean * b.pose.q;
            b.velocity += roll.cross(b.com() - feet);
            b.spin += roll;
        }
        sim.falls.get_up = false;
        sim.topple(&fall);
        let mut up = None;
        for tick in 1..=1600 {
            sim.step(&hill, &InputFrame::default());
            let now = sim.snapshot();
            if sim.fall().is_none() {
                up = Some(tick);
                assert!(now.events.contains(&SimEvent::BackUp));
                assert!(now.velocity.length() < s.velocity().length());
                break;
            }
            if saved {
                assert!(now.skis.iter().all(|k| k.attached));
                for side in 0..2 {
                    let ski = now.skis[side].pose;
                    let hand = now.ragdoll[6 + 3 * side].p;
                    assert!(hand.y - hill.height(hand.x, hand.z) > 0.10);
                    if now.rise > 0. {
                        assert!(
                            now.boots[side]
                                .p
                                .distance(ski.point(firn_sim::skier::ANKLE))
                                < 1e-8
                        );
                    }
                }
            } else {
                assert_eq!(now.rise, 0.);
            }
        }
        if saved {
            assert!(matches!(up, Some(400..=750)), "{up:?}");
        } else {
            assert_eq!(up, None);
        }
    }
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

/// A gully down a slope, 2 m deep and hardly wider than the skis are long.
struct Gully(Plane);

impl Terrain for Gully {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let at = self.0.surface(x, z);
        let wall = if x.abs() < 1.2 { 1.7 * x.signum() } else { 0. };
        SurfacePoint {
            height: at.height + 1.7 * x.abs().min(1.2),
            dhdx: at.dhdx + wall,
            ..at
        }
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.0.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.0.appearance(x, z)
    }
    fn obstacles(&self, _x: f64, _z: f64, _r: f64, _visit: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.0.bounds()
    }
}

/// Playtest: "got stuck and glitched here". The skis were set down across a gully,
/// deep in both walls, and the next tick threw the body out at 1,800 m/s.
#[test]
fn getting_up_in_a_narrow_gully_sets_no_ski_into_its_walls() {
    let hill = Gully(Plane::preset(30., SnowPreset::Ice));
    for turn in [-1.4, 0., 1.4] {
        let mut sim = Sim::new(&hill, Spawn::default(), Setup::default());
        sim.falls.get_up = true;
        let p = DVec3::new(0., hill.height(0., 30.) + 0.3, 30.);
        let q = DQuat::from_rotation_y(turn);
        sim.topple(&start(p, q, DVec3::ZERO, DVec3::X));
        let mut up = 0;
        for tick in 0..15_000 {
            sim.step(&hill, &InputFrame::default());
            let s = sim.snapshot();
            up += usize::from(sim.fall().is_none());
            let v = s.velocity.length();
            assert!(v < 15., "turned {turn}: {v:.0} m/s at tick {tick}");
            if up == 500 {
                break;
            }
        }
        assert_eq!(up, 500, "turned {turn}: not on the skis for half a second");
    }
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
                if matches!(part, 11 | 13) && rag.rising() >= 0.48 {
                    let side = (part - 11) / 2;
                    let boot = sim.snapshot().boots[side];
                    let knee = rag.bodies()[part].pose.point(DVec3::Y * 0.14);
                    if !rag.attached()[side] && knee.distance(p) > 0.16 {
                        let sole = boot.point(DVec3::new(0., -0.10, 0.03));
                        assert!(
                            sole.y < hill.height(sole.x, sole.z) + 0.01,
                            "printed a lifted boot at {} on {snow:?}",
                            rag.rising()
                        );
                    }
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
fn a_hard_hit_in_powder_leaves_a_bowl_and_a_burst_but_ice_does_not() {
    let impact = |snow: SnowPreset, closing: f64| {
        let mut column = snow.column(1.5);
        if snow == SnowPreset::WindPacked {
            // A soft wind drift rather than the preset’s hard slab.
            column.layers[0].density = 215.;
            column.layers[0].mass = 1.5 * column.layers[0].density;
        }
        let plane = Plane::new(0., &column, &Default::default());
        let entry = start(
            DVec3::new(2., 2., 2.),
            DQuat::from_rotation_x(1.5),
            DVec3::new(0., -closing, 14.),
            DVec3::ZERO,
        );
        let mut rag = Ragdoll::from_skier(&entry);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        for _ in 0..300 {
            rag.step(&plane, &mut tiles, &mut spray, TICK, |_| {});
            let burst = spray.drain_new();
            if burst.len() >= 24 {
                let p = burst[0].parcel.position;
                let mut bowl = 0;
                for i in -24..=24 {
                    for j in -24..=24 {
                        let c = tiles.cell(p.x + 0.05 * f64::from(i), p.z + 0.05 * f64::from(j));
                        if c.churned && c.packed > 0.04 {
                            bowl += 1;
                        }
                    }
                }
                let lift = burst
                    .iter()
                    .take(24)
                    .map(|b| b.parcel.velocity.y)
                    .fold(0., f64::max);
                assert!(mass_error(&rag, &tiles, &spray) < 1e-5);
                return (bowl, lift);
            }
        }
        panic!("missing impact on {snow:?}");
    };
    let deep = impact(SnowPreset::ColdPowder, 28.);
    let wind = impact(SnowPreset::WindPacked, 28.);
    let light = impact(SnowPreset::ColdPowder, 10.);
    let ice = impact(SnowPreset::Ice, 28.);
    assert!(deep.0 > 160 && deep.1 > 11., "{deep:?}");
    assert!(wind.0 > 100 && wind.1 > 10., "{wind:?}");
    assert!(light.0 < 60 && light.1 <= 9., "{light:?}");
    assert!(ice.0 < 60 && ice.1 <= 9., "{ice:?}");
}

#[test]
fn a_feet_first_slide_lowers_the_upper_boot_without_losing_a_ski() {
    let ground = Plane::preset(12., SnowPreset::FirmGroomed);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    for (yaw, speed) in [(-0.4, 30.), (0.4, 24.)] {
        let entry = start(
            normal * 0.82,
            hill * DQuat::from_rotation_y(yaw)
                * DQuat::from_rotation_x(-1.42)
                * DQuat::from_rotation_y(0.35),
            hill * DVec3::new(0., -3., speed),
            DVec3::ZERO,
        );
        let mean = {
            let spawn = Spawn::default();
            let mut sim = Sim::new(&ground, spawn, Setup::default());
            sim.topple(&entry);
            let mut height = 0.;
            for tick in 0..2250 {
                sim.step(&ground, &InputFrame::default());
                let rag = sim.fall().unwrap();
                assert_eq!(rag.attached(), [true; 2]);
                if tick >= 1250 {
                    let boot = |i| rag.boot(i).p.dot(normal);
                    height += boot(0).max(boot(1));
                    assert!(rag.bodies()[3].pose.p.dot(normal) > 0.2);
                }
            }
            height / 1000.
        };
        assert!(mean < 0.22, "{yaw} rad, upper boot at {mean} m");
    }
}

fn loose_in_powder(pitch: f64, spin: f64) -> (f64, usize, usize) {
    let ground = Plane::preset(48., SnowPreset::ColdPowder);
    let hill = DQuat::from_rotation_x(ground.slope);
    let up = hill * DVec3::Y;
    let mut entry = start(
        up * 0.56,
        hill * DQuat::from_rotation_x(pitch),
        hill * DVec3::new(0., -2., 35.),
        DVec3::X * spin,
    );
    entry.attached = [false; 2];
    let mut rag = Ragdoll::from_skier(&entry);
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    let limit = CrashTuning::default().roll_speed;
    let (mut roll, mut buried, mut pinned) = (0., 0, 0);
    for _ in 0..2700 {
        rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
        let rate = rag.roll_rate();
        roll += rate * TICK;
        buried += usize::from(rag.bodies()[3].pose.p.dot(up) < 0.);
        pinned += usize::from(rate > limit - 0.1);
        if rag.finished() {
            break;
        }
    }
    (roll, buried, pinned)
}

#[test]
fn a_fast_unbound_slide_cuts_through_powder_without_planting_the_head() {
    let (roll, buried, _) = loose_in_powder(-1.4, 0.);
    assert!(buried < 100, "head centre below snow for {buried} ticks");
    assert!(roll < std::f64::consts::TAU, "rotated {roll} radians");
}

#[test]
fn a_spinning_fall_in_powder_does_not_hold_the_angular_speed_limit() {
    let (roll, _, pinned) = loose_in_powder(1.55, 6.);
    assert!(roll > std::f64::consts::TAU, "lost the incoming roll");
    assert!(pinned < 250, "at the roll limit for {pinned} ticks");
}

#[test]
fn a_rolling_body_stops_turning_when_it_stops_sliding() {
    // Lying across the hill and rolling down it like a log, skis gone.
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Corn] {
        let ground = Plane::preset(38., snow);
        let hill = DQuat::from_rotation_x(ground.slope);
        for side in [-1., 1.] {
            for speed in [2., 9.] {
                let mut entry = start(
                    hill * DVec3::Y * 0.3,
                    hill * DQuat::from_rotation_z(side * std::f64::consts::FRAC_PI_2),
                    hill * DVec3::Z * speed,
                    hill * DVec3::X * 6.3,
                );
                entry.attached = [false; 2];
                let mut rag = Ragdoll::from_skier(&entry);
                let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
                let mut turned = 0.;
                for _ in 0..6000 {
                    rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
                    if rag.finished() {
                        break;
                    }
                    // The body without the skis, which lie elsewhere.
                    let body = &rag.bodies()[..firn_sim::snapshot::RAGDOLL_BODIES];
                    let mass: f64 = body.iter().map(|b| b.mass).sum();
                    let slide = body.iter().map(|b| b.velocity * b.mass).sum::<DVec3>() / mass;
                    turned = if slide.length() < 1. {
                        turned + rag.roll_rate() * TICK
                    } else {
                        0.
                    };
                }
                let turned = turned.to_degrees();
                assert!(rag.at_rest(), "{snow:?}, {speed} m/s: never at rest");
                assert!(
                    turned < 45.,
                    "{snow:?}, {speed} m/s: {turned:.0} degrees after the stop"
                );
            }
        }
    }
}

#[test]
fn digging_in_after_both_releases_does_not_start_another_roll() {
    for snow in [SnowPreset::FirmGroomed, SnowPreset::Corn] {
        let mut rolled = Vec::new();
        for pitch in -6..=6 {
            let ground = Plane::preset(47., snow);
            let hill = DQuat::from_rotation_x(ground.slope);
            let mut entry = start(
                hill * DVec3::Y * 0.56,
                hill * DQuat::from_rotation_x(f64::from(pitch) * 0.1),
                hill * DVec3::new(0., -2., 9.),
                DVec3::ZERO,
            );
            entry.attached = [false; 2];
            let mut rag = Ragdoll::from_skier(&entry);
            let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
            let mut roll = 0.;
            for tick in 0..2500 {
                if tick == 500 {
                    rag.ask();
                }
                rag.step(&ground, &mut tiles, &mut spray, TICK, |_| {});
                if tick >= 500 && rag.bodies()[0].velocity.length() < 6. {
                    roll += rag.roll_rate() * TICK;
                }
                if rag.ready(false).is_some() {
                    break;
                }
            }
            assert!(rag.ready(false).is_some(), "{snow:?}, pitch {pitch}");
            if roll > 1. {
                rolled.push((pitch, roll));
            }
        }
        // On a slope this steep one can still go over a shoulder, but not on
        // round.
        assert!(
            rolled.iter().all(|r| r.1 < std::f64::consts::PI),
            "{snow:?} kept rolling at low speed: {rolled:?}"
        );
        assert!(
            rolled.len() <= 2,
            "{snow:?} rolled at low speed: {rolled:?}"
        );
    }
}

#[test]
fn a_fast_slide_after_both_releases_lets_the_back_settle() {
    let ground = Plane::preset(13., SnowPreset::FirmGroomed);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    let mut entry = start(
        normal * 0.82,
        hill * DQuat::from_rotation_x(-1.42),
        hill * DVec3::new(0., -3., 29.),
        DVec3::ZERO,
    );
    entry.attached = [false; 2];
    let mut rag = Ragdoll::from_skier(&entry);
    let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
    let mut low = 0;
    let mut head = 0.;
    let mut samples = 0;
    for tick in 0..1600 {
        rag.step(&ground, &mut tiles, &mut spray, 0.001, |_| {});
        if tick >= 650 && tick % 10 == 0 {
            let pelvis = rag.bodies()[0].pose.p;
            let feet = [rag.boot(0).p, rag.boot(1).p];
            head += rag.bodies()[3].pose.p.dot(normal);
            samples += 1;
            // One boot trails along the surface with the knee unfolded.
            if feet
                .iter()
                .any(|foot| foot.dot(normal) < 0.16 && foot.distance(pelvis) > 0.88)
            {
                low += 1;
            }
        }
    }
    assert!(low * 2 >= samples, "{low}/{samples}");
    let height = head / f64::from(samples);
    assert!((0.15..0.39).contains(&height), "{height}");
}

#[test]
fn only_a_backpack_that_is_worn_holds_the_chest_off_the_ice() {
    let ground = Plane::preset(6., SnowPreset::Ice);
    let hill = DQuat::from_rotation_x(ground.slope);
    let normal = hill * DVec3::Y;
    let entry = start(
        normal * 0.5,
        hill * DQuat::from_rotation_x(-1.5),
        hill * DVec3::new(0., -1., 5.),
        DVec3::ZERO,
    );
    let chest = [false, true].map(|pack| {
        let setup = Setup {
            pack,
            ..Setup::default()
        };
        let mut sim = Sim::new(&ground, Spawn::default(), setup);
        sim.topple(&entry);
        for _ in 0..8000 {
            sim.step(&ground, &InputFrame::default());
            if sim.fall().unwrap().finished() {
                break;
            }
        }
        let rag = sim.fall().unwrap();
        let chest = rag.bodies()[2].pose;
        assert!(
            chest.forward().dot(normal) > 0.5,
            "pack {pack}: not on the back"
        );
        chest.p.dot(normal) - CrashTuning::default().radii[2]
    });
    println!("chest over the ice without and with a pack: {chest:.3?}");
    assert!(
        chest[0] < 0.04,
        "nothing under it, yet {:.3} m up",
        chest[0]
    );
    assert!(chest[1] > 0.06, "{:.3} m into the backpack", chest[1]);
}

/// A powder slope that rolls over into a face too steep to stand on.
struct Brow(Plane);

impl Terrain for Brow {
    fn surface(&self, _: f64, z: f64) -> SurfacePoint {
        let steep = |z: f64| 1.2 + 1.5 * (z / 6.).clamp(0., 1.);
        let past = z.clamp(0., 6.);
        SurfacePoint {
            height: -1.2 * z - 1.5 * (past * past / 12. + (z - 6.).max(0.)),
            dhdx: 0.,
            dhdz: -steep(z),
        }
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.0.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.0.appearance(x, z)
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        self.0.bounds()
    }
}

#[test]
fn a_fast_fall_flies_off_where_a_powder_slope_drops_away() {
    // Skis on, metres before the edge and speed into the snow there.
    for (attached, back, into) in [
        (true, 4., 6.),
        (true, 4., 9.),
        (true, 7., 3.),
        (false, 4., 6.),
    ] {
        let hill = Brow(Plane::preset(50., SnowPreset::ColdPowder));
        let q = DQuat::from_rotation_x(1.2_f64.atan());
        let mut entry = start(
            DVec3::new(0., 1.2 * back, -back) + q * DVec3::Y * 0.1,
            q,
            q * DVec3::new(0., -into, 47.),
            DVec3::ZERO,
        );
        entry.attached = [attached; 2];
        let mut rag = Ragdoll::from_skier(&entry);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let mut clear = 0;
        for _ in 0..900 {
            rag.step(&hill, &mut tiles, &mut spray, TICK, |_| {});
            let hips = rag.bodies()[0].pose.p;
            clear += usize::from(hips.y - hill.height(0., hips.z) > 5.);
        }
        assert!(
            clear > 150,
            "skis {attached}, {back} m, {into} m/s: clear for {clear} ms"
        );
    }
}
