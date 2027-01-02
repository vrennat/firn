use firn_sim::demo::DemoSim;
use firn_sim::grind::GrindSnap;
use firn_sim::math::Pose;
use firn_sim::skier::{Grab, TrickSnap};
use firn_sim::snapshot::{RAGDOLL_BODIES, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::{ContactProfile, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain};
use firn_sim::test_hill::{Lane, TestHill};
use glam::{DQuat, DVec2, DVec3};

use super::buffer::ReplayBuffer;
use super::config::ReplayConfig;
use super::director::point_clear_of_obstacles;
use super::player::{
    ReplayPlayer, enter_free_orbit, orbit_camera, toggle_pause, toggle_slow_motion,
};

fn record_demo_run(hill: &TestHill, lane: Lane, seconds: f64, cfg: &ReplayConfig) -> ReplayBuffer {
    let mut sim = DemoSim::new(lane.centre(), 30.0, 14.0);
    let mut buf = ReplayBuffer::new(cfg);
    let ticks = (seconds * 1000.0) as usize;
    for _ in 0..ticks {
        sim.step(hill);
        let thrown = sim.spray.drain_new();
        let marks = sim.marks.drain();
        buf.record(sim.snapshot(), &thrown, &marks);
    }
    buf
}

#[test]
fn buffer_respects_hard_memory_cap_and_rolling_window() {
    for bytes in [0, 4096, 12288, 32768, 2 * 1024 * 1024] {
        let mut buf = ReplayBuffer::new(&ReplayConfig {
            hard_memory_cap_bytes: bytes,
            ..Default::default()
        });
        buf.record(&Snapshot::default(), &[], &[]);
        assert!(buf.memory_usage().total_bytes <= bytes);
    }

    // Default config must also stay under its 24 MiB cap while holding full 20 s at 120 Hz.
    let def_cfg = ReplayConfig::default();
    let mut def_buf = ReplayBuffer::new(&def_cfg);
    let def_mem = def_buf.memory_usage();
    assert!(def_mem.total_bytes <= def_cfg.hard_memory_cap_bytes);
    assert!(def_mem.snapshot_capacity >= 2400);

    // Record 24 s (> 20 s window) and confirm ring rolls cleanly without growing capacity.
    let hill = TestHill::default();
    let mut sim = DemoSim::new(Lane::Powder.centre(), 25.0, 13.0);
    for _ in 0..24_000 {
        sim.step(&hill);
        let thrown = sim.spray.drain_new();
        let marks = sim.marks.drain();
        def_buf.record(sim.snapshot(), &thrown, &marks);
    }
    let after_mem = def_buf.memory_usage();
    assert_eq!(
        def_mem, after_mem,
        "ring capacities must not change in steady state"
    );
    let (t0, t1) = def_buf.time_range().expect("non-empty time range");
    assert!(
        (t1 - t0) <= def_cfg.duration_s + 0.05,
        "window exceeded 20 s: {}",
        t1 - t0
    );
    assert!((t1 - t0) >= 19.5, "window too short: {}", t1 - t0);
    assert!(def_buf.spray_count() > 0);
    assert!(def_buf.mark_count() > 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_skiing_rewinds_a_minute_at_the_recorded_pose_rate() {
    let cfg = ReplayConfig::from_ron(super::DEFAULT_REPLAY_RON).unwrap();
    let mut tape = ReplayBuffer::for_skiing(&cfg);
    let limit = tape.memory_usage();
    assert_eq!(limit.allocated_bytes, 0);
    assert!(limit.total_bytes <= 36 * 1024 * 1024);

    let hill = TestHill::default();
    let mut sim = DemoSim::new(Lane::Powder.centre(), 25.0, 13.0);
    for _ in 0..67_000 {
        sim.step(&hill);
        let thrown = sim.spray.drain_new();
        let marks = sim.marks.drain();
        tape.record(sim.snapshot(), &thrown, &marks);
    }
    let clip = tape.freeze_through(sim.snapshot());
    let start = clip.start_time();
    let end = clip.end_time();
    assert!((59.98..=60.0 + 1e-9).contains(&(end - start)));
    assert!(start > 6.9);
    assert!(clip.snapshots.len() >= 7_199);
    assert_eq!(
        clip.sample_snapshot(end).unwrap().snapshot.time,
        sim.snapshot().time
    );
    let early_mark = clip.marks.first().expect("recorded a powder track");
    let late_mark = clip.marks.last().unwrap();
    assert!((early_mark.record_time - start).abs() < 0.02);
    assert!((late_mark.record_time - end).abs() < 0.02);
    assert!(!clip.spray.is_empty());
    assert!(tape.memory_usage().allocated_bytes <= limit.total_bytes);

    let mut player = ReplayPlayer::new(clip, &hill, cfg);
    super::scrub(&mut player, end);
    let late = player.step(0., &hill).unwrap();
    super::scrub(&mut player, start);
    let early = player.step(0., &hill).unwrap();
    assert!(early.cut);
    assert!((late.snapshot.time - early.snapshot.time - 60.).abs() < 0.02);
    assert_eq!(early.replay_time, start);
}

#[test]
fn a_replay_keeps_the_slide_and_the_grab() {
    let mut buf = ReplayBuffer::new(&ReplayConfig {
        sample_hz: 60,
        ..ReplayConfig::default()
    });
    let mut last = Snapshot::default();
    for i in 0..60 {
        last = Snapshot {
            tick: i + 1,
            time: i as f64 / 60.0,
            mode: SkierMode::Skiing,
            grind: GrindSnap {
                on: true,
                stance: 1.0,
                yaw: 0.7,
                ..GrindSnap::default()
            },
            trick: TrickSnap {
                on: true,
                grab: Some(Grab::Mute),
                ..TrickSnap::default()
            },
            ..Snapshot::default()
        };
        buf.record(&last, &[], &[]);
    }
    let clip = buf.freeze_through(&last);
    let (from, to) = (clip.start_time(), clip.end_time());
    for at in [from, 0.5 * (from + to), 0.5 * (from + to) + 0.004, to] {
        let got = clip.sample_snapshot(at).unwrap().snapshot;
        assert_eq!((got.grind, got.trick), (last.grind, last.trick), "at {at}");
    }
}

#[test]
fn buffer_does_not_smear_across_restart_teleport_or_crash() {
    let cfg = ReplayConfig {
        sample_hz: 60,
        ..ReplayConfig::default()
    };
    let mut buf = ReplayBuffer::new(&cfg);

    // 1. Normal ski frames at x=0..10.
    for i in 0..30 {
        let t = i as f64 / 60.0;
        let mut s = Snapshot {
            tick: i as u64 + 1,
            time: t,
            mode: SkierMode::Skiing,
            com: DVec3::new(0.0, 100.0, t * 10.0),
            pelvis: Pose::new(DVec3::new(0.0, 100.0, t * 10.0), DQuat::IDENTITY),
            velocity: DVec3::new(0.0, 0.0, 10.0),
            ..Snapshot::default()
        };
        s.control.tuck = t;
        if i == 15 {
            // Sudden teleport 200 m east!
            s.com = DVec3::new(200.0, 100.0, 50.0);
            s.pelvis.p = s.com;
        }
        buf.record(&s, &[], &[]);
    }

    // 2. Crash start into ragdoll.
    let mut crash = Snapshot {
        tick: 31,
        time: 0.52,
        mode: SkierMode::Crashed,
        com: DVec3::new(200.0, 99.5, 50.5),
        pelvis: Pose::new(DVec3::new(200.0, 99.5, 50.5), DQuat::IDENTITY),
        events: vec![SimEvent::Crash { energy: 5000.0 }],
        ..Snapshot::default()
    };
    for r in 0..RAGDOLL_BODIES {
        crash.ragdoll[r] = Pose::new(
            DVec3::new(200.0, 99.5 + 0.05 * r as f64, 50.5),
            DQuat::IDENTITY,
        );
    }
    buf.record(&crash, &[], &[]);

    // 3. Restart back at origin with time reset to 0.0!
    let restart = Snapshot {
        tick: 1,
        time: 0.0,
        mode: SkierMode::Skiing,
        com: DVec3::new(0.0, 220.0, 0.0),
        pelvis: Pose::new(DVec3::new(0.0, 220.0, 0.0), DQuat::IDENTITY),
        events: vec![SimEvent::Restart],
        ..Snapshot::default()
    };
    buf.record(&restart, &[], &[]);

    let clip = buf.freeze_clip();
    // Sweep across every midpoint between adjacent slots: if segment differs, com must NEVER lie halfway.
    for pair in clip.snapshots.windows(2) {
        if pair[0].segment_id != pair[1].segment_id {
            let mid = 0.5 * (pair[0].record_time + pair[1].record_time);
            let sampled = clip.sample_snapshot(mid).expect("sample cut");
            assert_eq!(sampled.snapshot.control, pair[0].snapshot.control);
            let d0 = (sampled.snapshot.com - pair[0].snapshot.com).length();
            let d1 = (sampled.snapshot.com - pair[1].snapshot.com).length();
            assert!(
                d0.min(d1) < 1e-6,
                "position smeared across cut: d0={d0}, d1={d1}"
            );
        }
    }
}

/// Dense forest hill with trees right along the skier's path to stress obstacle avoidance & LOS.
struct ForestHill {
    base: TestHill,
    obstacles: Vec<Obstacle>,
}

impl Terrain for ForestHill {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        self.base.surface(x, z)
    }
    fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
        self.base.profile(x, z, out);
    }
    fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
        self.base.appearance(x, z)
    }
    fn obstacles(&self, x: f64, z: f64, radius: f64, visit: &mut dyn FnMut(&Obstacle)) {
        self.base.obstacles(x, z, radius, visit);
        for o in &self.obstacles {
            let (dx, dz) = (o.position.x - x, o.position.z - z);
            let r = radius + o.radius;
            if dx * dx + dz * dz <= r * r {
                visit(o);
            }
        }
    }
    fn bounds(&self) -> Bounds {
        self.base.bounds()
    }
}

#[test]
fn short_loop_preserves_time_and_delivers_each_event_once() {
    let hill = TestHill::default();
    let config = ReplayConfig::default();
    let mut buf = ReplayBuffer::new(&config);
    for i in 0..=3 {
        let mut snap = Snapshot {
            time: f64::from(i) * 0.01,
            ..Default::default()
        };
        if i == 1 {
            snap.events.push(SimEvent::PolePush);
        }
        buf.record(&snap, &[], &[]);
    }
    let mut config = config;
    config.director.slow_mo_scale = 1.0;
    let mut p = ReplayPlayer::new(buf.freeze_clip(), &hill, config);
    p.set_reduced_motion(true);
    toggle_slow_motion(&mut p);
    let first = p.step(0.015, &hill).unwrap();
    assert_eq!(first.snapshot.events, [SimEvent::PolePush]);
    toggle_pause(&mut p);
    let still = p.step(0.02, &hill).unwrap();
    assert!(still.snapshot.events.is_empty());
    assert_eq!(first.camera_position, still.camera_position);
    toggle_pause(&mut p);
    let second = p.step(0.02, &hill).unwrap();
    assert!((second.replay_time - 0.005).abs() < 1e-9);
    assert!(second.cut);
}

#[test]
fn orbit_avoids_tree_at_requested_eye() {
    let mut hill = ForestHill {
        base: TestHill::default(),
        obstacles: vec![],
    };
    let cfg = ReplayConfig::default();
    let clip = record_demo_run(&hill.base, Lane::Groomed, 0.3, &cfg).freeze_clip();
    let mut player = ReplayPlayer::new(clip, &hill, cfg.clone());
    enter_free_orbit(&mut player);
    let eye = player.step(0.0, &hill).unwrap().camera_position;
    hill.obstacles.push(Obstacle {
        kind: ObstacleKind::Tree,
        position: eye - DVec3::Y * 2.0,
        height: 10.0,
        radius: 0.4,
        variant: 0,
    });
    let frame = player.step(0.0, &hill).unwrap();
    assert!(point_clear_of_obstacles(
        frame.camera_position,
        cfg.director.obstacle_clearance_m,
        &hill
    ));
}

#[test]
fn free_orbit_stays_in_radius_above_uphill_snow() {
    let hill = TestHill::default();
    let cfg = ReplayConfig::default();
    let mut sim = DemoSim::new(Lane::Groomed.centre(), 375.0, 14.0);
    let mut buffer = ReplayBuffer::new(&cfg);
    for _ in 0..20 {
        sim.step(&hill);
        buffer.record(sim.snapshot(), &[], &[]);
    }
    let clip = buffer.freeze_clip();
    let mut p = ReplayPlayer::new(clip, &hill, cfg.clone());
    enter_free_orbit(&mut p);
    for _ in 0..48 {
        orbit_camera(&mut p, DVec2::new(1., -1.), DVec2::ZERO, 1., 0.1);
        let frame = p.step(0.0, &hill).unwrap();
        let target = super::director::skier_chest_world(&frame.snapshot);
        let eye = frame.camera_position;
        assert!(eye.y >= hill.height(eye.x, eye.z) + cfg.director.min_ground_clearance_m - 1e-9);
        assert!(
            eye.distance(target) <= cfg.free_orbit.max_distance_m + 1e-9,
            "{}",
            eye.distance(target)
        );
    }
}

#[test]
fn a_frame_crossing_a_crash_keeps_each_spray_batch_in_its_shot() {
    let mut buf = ReplayBuffer::new(&ReplayConfig::default());
    let mut snap = Snapshot {
        mode: SkierMode::Skiing,
        time: 10.,
        ..Snapshot::default()
    };
    buf.record(&snap, &[], &[]);
    snap.time += 0.012;
    snap.mode = SkierMode::Crashed;
    buf.record(&snap, &[], &[]);
    snap.time += 0.004;
    buf.record(&snap, &[], &[]);

    let snow = super::buffer::TimedThrown::default().thrown;
    buf.record_spray(&[
        (10.005, snow),
        (10.005, snow),
        (10.012, snow),
        (10.016, snow),
    ]);
    let clip = buf.freeze_clip();
    assert_eq!(clip.spray.len(), 4);
    for (item, (ms, segment)) in clip
        .spray
        .iter()
        .zip([(5., 0), (5., 0), (12., 1), (16., 1)])
    {
        assert!((item.record_time * 1000. - ms).abs() < 1e-9);
        assert_eq!(item.segment_id, segment);
    }
}

/// A fast traverse, a jump and two bends. The ideal shot can look fine even
/// when the camera that actually gets drawn has fallen several metres behind.
fn fast_line(hill: &dyn Terrain, lane: Lane) -> super::buffer::ReplayClip {
    jump_line(hill, lane, 3., 4.6)
}

fn jump_line(hill: &dyn Terrain, lane: Lane, launch: f64, land: f64) -> super::buffer::ReplayClip {
    let mut buffer = ReplayBuffer::new(&ReplayConfig::default());
    let position = |t: f64| {
        let x = lane.centre() + (t * 1.4).sin() * 6.;
        let z = 55. + 32. * t;
        let jump = (4.9 * (t - launch) * (land - t)).max(0.);
        DVec3::new(x, hill.height(x, z) + 0.85 + jump, z)
    };
    for tick in 0..=1320 {
        let time = tick as f64 / 120.;
        let com = position(time);
        let velocity = (position(time + 0.001) - com) * 1000.;
        let heading = DQuat::from_rotation_y(velocity.x.atan2(velocity.z));
        let mut snap = Snapshot {
            time,
            tick,
            com,
            velocity,
            mode: if (launch..land).contains(&time) {
                SkierMode::Airborne
            } else {
                SkierMode::Skiing
            },
            upper: Pose::new(com + DVec3::Y * 0.32, heading),
            pelvis: Pose::new(com, heading),
            ..Default::default()
        };
        for (i, x) in [0.18, -0.18].into_iter().enumerate() {
            snap.boots[i] = Pose::new(com + DVec3::new(x, -0.75, 0.), heading);
            snap.skis[i].pose = Pose::new(com + DVec3::new(x, -0.84, 0.), heading);
        }
        buffer.record(&snap, &[], &[]);
    }
    buffer.freeze_clip()
}

#[test]
fn director_holds_a_long_jump_from_the_lip_through_touchdown() {
    use super::{ShotKind, director::Director};
    let hill = TestHill::default();
    for (launch, land) in [(2.85, 6.57), (6.8, 10.5)] {
        let clip = jump_line(&hill, Lane::Groomed, launch, land);
        let plan = Director::default().plan(&clip, &hill);
        let shot = plan
            .shots
            .iter()
            .find(|s| s.start_time <= launch - 0.3 && s.end_time >= land + 0.3)
            .unwrap_or_else(|| panic!("jump {launch}–{land} split across {:?}", plan.shots));
        assert!(!matches!(shot.kind, ShotKind::SkiTip | ShotKind::Helmet));
        assert!(shot.verified_los);
    }
}

#[test]
fn director_opens_above_windblown_snow_on_a_distant_pan() {
    use super::{ShotKind, director::Director};
    let hill = TestHill::default();
    let mut clip = jump_line(&hill, Lane::Groomed, 12., 13.);
    for frame in &mut clip.snapshots {
        if (6.85..7.).contains(&frame.record_time) {
            frame.snapshot.skis[0].spray_rate = 80.;
        }
    }
    let mut director = Director::default();
    let calm = director.plan(&clip, &hill);
    director.air.mean = DVec3::X * 14.;
    let windy = director.plan(&clip, &hill);
    assert_eq!(windy.shots.len(), calm.shots.len());
    let mut checked = 0;
    for (shot, original) in windy.shots.iter().zip(&calm.shots) {
        assert_eq!(
            (shot.kind, shot.start_time, shot.end_time),
            (original.kind, original.start_time, original.end_time)
        );
        if !matches!(
            shot.kind,
            ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow
        ) {
            assert_eq!(shot.params.anchor_pos, original.params.anchor_pos);
            continue;
        }
        let frame = clip.sample_snapshot(shot.start_time).unwrap();
        let eye = director
            .evaluate_ideal_camera(shot, shot.start_time, &frame.snapshot, &hill)
            .position;
        if eye.distance(frame.snapshot.com) > 32. {
            checked += 1;
            assert!(shot.verified_los);
            assert!(shot.params.anchor_pos.y > original.params.anchor_pos.y);
            assert!(
                eye.y - hill.height(eye.x, eye.z) >= 2.,
                "{:?} opened at {:.2} m",
                shot.kind,
                eye.y - hill.height(eye.x, eye.z)
            );
        }
    }
    assert!(checked > 0);
}

#[test]
fn director_keeps_a_short_slide_in_one_shot_between_impact_and_recovery() {
    use super::director::Director;
    let hill = TestHill::default();
    let mut buffer = ReplayBuffer::new(&ReplayConfig::default());
    for frame in fast_line(&hill, Lane::Groomed).snapshots {
        let mut snap = frame.snapshot;
        if (4.6..8.325).contains(&snap.time) {
            snap.mode = SkierMode::Crashed;
        }
        buffer.record(&snap, &[], &[]);
    }
    let clip = buffer.freeze_clip();
    let plan = Director::default().plan(&clip, &hill);
    let shot = &plan.shots[plan.shot_index_at(5.)];
    assert!((shot.start_time - 4.6).abs() < 1e-6);
    assert!((shot.end_time - 8.325).abs() < 1e-6);
    assert!(shot.verified_los);
}

#[test]
fn a_director_helmet_cut_clears_the_jacket_and_orbit_shows_the_skier_again() {
    use super::{ShotKind, director::Director};
    use crate::camera::View;

    let hill = TestHill::default();
    let clip = fast_line(&hill, Lane::Groomed);
    let director = Director::default();
    let mut shot = director.plan(&clip, &hill).shots.remove(0);
    // Exercise the mounted shot regardless of which cut the planner prefers.
    shot.kind = ShotKind::Helmet;
    shot.params.height_m = 0.44;
    shot.params.ahead_m = 0.22;
    shot.params.aperture = shot.kind.aperture();
    let mut player = ReplayPlayer::new(clip, &hill, ReplayConfig::default());
    let mut frame = player.step(0., &hill).unwrap();
    let s = &mut frame.snapshot;
    s.velocity = DVec3::new(0., -4., 20.);
    s.upper.q = DQuat::from_rotation_y(3.1) * DQuat::from_rotation_x(0.65);
    let cam = director.evaluate_ideal_camera(&shot, frame.replay_time, s, &hill);
    assert!(cam.position.z > s.upper.p.z + 0.18);
    frame.camera_position = cam.position;
    frame.camera_orientation = cam.orientation;
    frame.shot_kind = shot.kind;
    let view = View::from_replay(&frame);
    assert!(view.direction.z > 0.65);
    assert_eq!(view.shot.worn, 1.);
    assert_eq!(cam.aperture, 0.);
    frame.free_orbit = true;
    assert_eq!(View::from_replay(&frame).shot.worn, 0.);
    frame.free_orbit = false;
    frame.shot_kind = ShotKind::SkiTip;
    assert_eq!(View::from_replay(&frame).shot.worn, 0.);
}

#[test]
fn director_keeps_a_fast_skier_in_shot_through_takeoff_and_landing() {
    use super::director::{has_clear_los, project_point, skier_chest_world};
    let hill = TestHill::default();
    let clip = fast_line(&hill, Lane::Groomed);
    for hz in [30, 60, 240] {
        let mut player = ReplayPlayer::new(clip.clone(), &hill, ReplayConfig::default());
        let mut previous = 0.;
        loop {
            let f = player.step(1. / f64::from(hz), &hill).unwrap();
            if f.replay_time < previous {
                break;
            }
            previous = f.replay_time;
            let s = &f.snapshot;
            let chest = skier_chest_world(s);
            let eye = f.camera_position;
            let depth = (chest - eye).dot(f.camera_orientation * DVec3::Z);
            assert!((f64::from(f.focus_distance) - depth).abs() < 1e-4);
            // A centred dot on the far side of the course is hard to follow.
            // Check the field of view used by the renderer, including its limits.
            let lens = crate::camera::View::from_replay(&f).fov.to_radians();
            let height = 2. * eye.distance(chest) * (lens * 0.5).tan();
            assert!(
                height < 17.,
                "{hz} Hz {:?} at {previous} shows {height:.1} m",
                f.shot_kind
            );
            assert!(
                has_clear_los(eye, chest, 0.02, 0.35, &hill),
                "{hz} Hz {:?} at {previous}",
                f.shot_kind
            );
            for point in [chest, chest + DVec3::Y * 0.46, s.boots[0].p, s.boots[1].p] {
                let projected = project_point(point, eye, f.camera_orientation, lens, 16. / 9.);
                assert!(
                    projected.is_some_and(|(x, y, _)| x.abs() < 0.94 && y.abs() < 0.94),
                    "{hz} Hz {:?} at {previous} projects to {projected:?}",
                    f.shot_kind
                );
            }
        }
    }
}

#[test]
fn director_framing_survives_portrait_and_ultrawide_resizes() {
    use crate::camera::View;
    use firn_sim::snapshot::SKI_NODES;

    let hill = TestHill::default();
    let mut clip = fast_line(&hill, Lane::Groomed);
    for slot in &mut clip.snapshots {
        for ski in &mut slot.snapshot.skis {
            ski.attached = true;
            ski.nodes[0].s = -0.82;
            ski.nodes[SKI_NODES - 1].s = 1.;
        }
    }
    let mut player = ReplayPlayer::new(clip, &hill, ReplayConfig::default());
    let mut corrected = false;
    for _ in 0..900 {
        let f = player.step(1. / 60., &hill).unwrap();
        if f.shot_kind == super::ShotKind::Helmet {
            continue;
        }
        let s = &f.snapshot;
        for aspect in [9. / 16., 32. / 9., 16. / 9.] {
            player.set_aspect(aspect);
            let still = player.step(0., &hill).unwrap();
            assert!(!still.cut);
            assert_eq!(still.shot_kind, f.shot_kind);
            assert_eq!(still.replay_time, f.replay_time);
            let view = View::from_replay(&still);
            let check = |point| {
                let (u, v) = view.project_uv(point, aspect as f32).unwrap();
                assert!(
                    (0.08..=0.92).contains(&u) && (0.08..=0.92).contains(&v),
                    "{aspect} {:?} at {} projects to {u}, {v}",
                    f.shot_kind,
                    f.replay_time
                );
            };
            check(s.upper.p);
            check(s.upper.p + DVec3::Y * 0.46);
            for (boot, ski) in s.boots.iter().zip(&s.skis) {
                check(boot.p);
                check(ski.pose.point(-DVec3::Z * 0.82));
                check(ski.pose.point(DVec3::Z));
            }
            if aspect == 9. / 16. {
                corrected |= still.camera_orientation != f.camera_orientation
                    || still.fov_y_rad != f.fov_y_rad;
            } else if aspect == 16. / 9. {
                assert_eq!(still.camera_position, f.camera_position);
                assert_eq!(still.camera_orientation, f.camera_orientation);
                assert_eq!(still.fov_y_rad, f.fov_y_rad);
            }
        }
    }
    assert!(corrected, "exercise at least one portrait correction");
}

#[test]
fn panned_orbit_framing_keeps_focus_on_the_skier() {
    let hill = TestHill::default();
    let clip = fast_line(&hill, Lane::Groomed);
    let mut player = ReplayPlayer::new(clip, &hill, ReplayConfig::default());
    enter_free_orbit(&mut player);
    orbit_camera(&mut player, DVec2::ZERO, DVec2::X, 0., 0.6);
    orbit_camera(&mut player, DVec2::X, DVec2::ZERO, 0., 0.6);
    let f = player.step(0., &hill).unwrap();
    let view = crate::camera::View::from_replay(&f);
    let chest = super::director::skier_chest_world(&f.snapshot);
    let pivot = chest + player.orbit_pan().unwrap();
    assert!(view.direction.dot((pivot - view.eye).normalize()) > 0.99999);
    let depth = (chest - view.eye).dot(view.direction);
    assert!((depth - pivot.distance(view.eye)).abs() > 1.);
    assert!((depth - f64::from(f.focus_distance)).abs() < 1e-5);
    player.set_aspect(9. / 16.);
    let portrait = player.step(0., &hill).unwrap();
    assert_eq!(portrait.camera_position, f.camera_position);
    assert_eq!(portrait.camera_orientation, f.camera_orientation);
    assert_eq!(portrait.fov_y_rad, f.fov_y_rad);
}

#[test]
fn free_orbit_preserves_the_bearing_across_a_turn_and_a_seek() {
    use super::director::{horizontal_travel, skier_chest_world};
    let hill = TestHill::default();
    let mut p = ReplayPlayer::new(
        fast_line(&hill, Lane::Groomed),
        &hill,
        ReplayConfig::default(),
    );
    let start = p.clip().start_time();
    let first = p.step(0., &hill).unwrap().snapshot;
    let arm = DVec3::new(2., 6., 3.);
    p.orbit_from(skier_chest_world(&first) + arm, 0.9);
    toggle_pause(&mut p);
    super::player::scrub(&mut p, start + 2.2);
    let f = p.step(0., &hill).unwrap();
    assert!(horizontal_travel(&first).dot(horizontal_travel(&f.snapshot)) < 0.9);
    assert!((f.camera_position - skier_chest_world(&f.snapshot)).distance(arm) < 1e-6);
    toggle_pause(&mut p);
    for _ in 0..75 {
        let f = p.step(1. / 60., &hill).unwrap();
        assert!((f.camera_position - skier_chest_world(&f.snapshot)).distance(arm) < 1e-6);
    }
}

#[test]
fn orbit_lifts_on_the_first_reverse_input_and_stays_level_overhead() {
    let hill = TestHill::default();
    let mut p = ReplayPlayer::new(
        fast_line(&hill, Lane::Groomed),
        &hill,
        ReplayConfig::default(),
    );
    toggle_pause(&mut p);
    enter_free_orbit(&mut p);
    let mut tilt = |y: f64| {
        orbit_camera(&mut p, DVec2::Y * y, DVec2::ZERO, 0., 1. / 60.);
        p.step(0., &hill).unwrap()
    };
    for _ in 0..150 {
        tilt(-1.);
    }
    let eye = tilt(-1.).camera_position;
    assert!(
        (eye.y
            - hill.height(eye.x, eye.z)
            - ReplayConfig::default().director.min_ground_clearance_m)
            .abs()
            < 0.003
    );
    let raised = tilt(1.).camera_position;
    assert!(raised.y > eye.y + 0.05);
    for _ in 0..150 {
        let q = tilt(1.).camera_orientation;
        let right = (q * DVec3::Z).cross(DVec3::Y).normalize();
        assert!(right.dot(q * DVec3::Y).abs() < 1e-7);
    }
    assert!((tilt(1.).camera_orientation * DVec3::Z).y < -0.995);
}

#[test]
fn director_rejects_a_sightline_that_only_clears_the_torso() {
    use super::director::{has_clear_los, skier_chest_world};
    let mut hill = ForestHill {
        base: TestHill::default(),
        obstacles: vec![],
    };
    let clip = fast_line(&hill, Lane::Groomed);
    let opening = |h: &ForestHill| {
        ReplayPlayer::new(clip.clone(), h, ReplayConfig::default())
            .step(0., h)
            .unwrap()
    };
    let first = opening(&hill);
    let skier = &first.snapshot;
    let chest = skier_chest_world(skier);
    let boots = (skier.boots[0].p + skier.boots[1].p) * 0.5;
    let knees = skier.com.lerp(boots, 0.5);
    let point = first.camera_position.lerp(knees, 0.4);
    let base = hill.height(point.x, point.z);
    hill.obstacles.push(Obstacle {
        position: point.with_y(base),
        height: point.y - base,
        kind: ObstacleKind::Tree,
        radius: 0.15,
        variant: 0,
    });
    let clear = |eye, target| has_clear_los(eye, target, 0.02, 0.35, &hill);
    assert!(clear(first.camera_position, chest));
    assert!(!clear(first.camera_position, knees));
    let next = opening(&hill);
    assert!(clear(next.camera_position, chest));
    assert!(clear(next.camera_position, knees));
}

#[test]
fn long_lens_clears_a_lip_flag_for_the_whole_shot() {
    use super::director::{CameraSide, Director, ShotKind};
    let ground = firn_sim::test_hill::Plane::preset(0., firn_sim::snow::SnowPreset::FirmGroomed);
    let clip = fast_line(&ground, Lane::Groomed);
    let director = Director::default();
    let mut shot = director.plan(&clip, &ground).shots.remove(0);
    shot.kind = ShotKind::LongLensFollow;
    shot.entry_side = CameraSide::Left;
    shot.end_time = 1.;
    shot.params.lateral_m = 9.;
    shot.params.ahead_m = 8.5;
    shot.params.height_m = 2.6;
    let t = 0.45;
    let snap = clip.sample_snapshot(t).unwrap().snapshot;
    let eye = |s| {
        director
            .evaluate_ideal_camera(s, t, &snap, &ground)
            .position
    };
    let boots = snap.boots[0].p.midpoint(snap.boots[1].p);
    let post = boots.lerp(eye(&shot), 0.55).with_y(0.);
    let at_post = |s| boots.lerp(eye(s), 0.55).y;
    assert!((1.56..2.26).contains(&at_post(&shot)));

    let mut clear = shot.clone();
    director.clear_lip_flags(&mut clear, &clip, &ground, &[post - DVec3::X * 12.]);
    assert_eq!(clear, shot);
    director.clear_lip_flags(&mut clear, &clip, &ground, &[post]);
    assert!(at_post(&clear) > 2.26);
    assert!(clear.verified_los);
    assert_eq!(clear.params.lateral_m, shot.params.lateral_m);
    assert_eq!(clear.params.ahead_m, shot.params.ahead_m);
    assert_eq!(clear.start_time, shot.start_time);
    assert_eq!(clear.end_time, shot.end_time);
}

#[test]
fn long_lens_keeps_its_elevation_along_a_banked_gully() {
    let hill = TestHill::default();
    let clip = fast_line(&hill, Lane::Gully);
    let plan = super::director::Director::default().plan(&clip, &hill);
    let mut p = ReplayPlayer::new(clip, &hill, ReplayConfig::default());
    let mut checked = 0;
    for _ in 0..1100 {
        let f = p.step(1. / 144., &hill).unwrap();
        if f.shot_kind == super::ShotKind::LongLensFollow {
            let shot = &plan.shots[plan.shot_index_at(f.replay_time)];
            let eye = f.camera_position;
            let clearance = eye.y - hill.height(eye.x, eye.z);
            assert!(
                clearance >= shot.params.height_m - 1e-5,
                "long lens at {} dipped to {clearance:.2} m",
                f.replay_time
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn replay_eases_the_balance_controller_but_keeps_discrete_actions() {
    use firn_sim::snapshot::ControlSnap;

    let mut buf = ReplayBuffer::new(&ReplayConfig::default());
    let mut s = Snapshot::default();
    s.control.edge_target = -1.;
    s.control.leg_extension = [0.25, 1.];
    s.control.stroke = 1.99;
    s.control.pole = -18.;
    s.control.draw = -1.;
    s.trick.turned = [6.27, -6.27];
    buf.record(&s, &[], &[]);

    s.tick = 10;
    s.time = 0.010;
    s.control = ControlSnap {
        edge_target: 0.1,
        stance: -1.,
        leg_extension: [0.75, 0.],
        effort: 0.5,
        tuck: 1.,
        pole: 0.,
        stroke: 0.,
        stick: -0.5,
        draw: 1.,
        side: 1.,
    };
    s.trick.turned = [0.01, -0.01];
    s.trick.grab = Some(Grab::Mute);
    s.events.push(SimEvent::PolePush);
    buf.record(&s, &[], &[]);
    s.tick = 20;
    s.time = 0.020;
    s.events.clear();
    s.mode = SkierMode::Airborne;
    s.control.tuck = 0.;
    buf.record(&s, &[], &[]);
    let clip = buf.freeze_clip();

    let at = |time| clip.sample_snapshot(time).unwrap().snapshot;
    let quarter = at(0.0025);
    let next = &clip.snapshots[1].snapshot;
    assert_eq!(
        quarter.control,
        ControlSnap {
            edge_target: -0.725,
            stance: -0.25,
            leg_extension: [0.375, 0.75],
            effort: 0.125,
            tuck: 0.25,
            stick: -0.125,
            ..next.control
        }
    );
    assert_eq!(quarter.trick, next.trick);
    assert!(quarter.events.is_empty());
    assert_eq!(at(0.015), *next, "hold the last pose until takeoff");
    for slot in &clip.snapshots {
        assert_eq!(at(slot.record_time), slot.snapshot);
    }
}

#[test]
fn a_tuck_advances_at_display_rate_without_anticipating_the_push() {
    let hill = TestHill::default();
    for speed in [0.3, 1.] {
        let mut config = ReplayConfig::default();
        config.director.slow_mo_scale = speed;
        let mut buf = ReplayBuffer::new(&config);
        // 120 Hz on a millisecond clock gives both 8 and 9 ms intervals.
        for i in 0..=200 {
            let mut s = Snapshot {
                tick: i,
                time: i as f64 / 1000.,
                ..Default::default()
            };
            s.control.tuck = s.time * 5.;
            if i == 47 {
                s.events.push(SimEvent::PolePush);
            }
            buf.record(&s, &[], &[]);
        }
        let mut player = ReplayPlayer::new(buf.freeze_clip(), &hill, config);
        toggle_slow_motion(&mut player);
        for _ in 0..11 {
            let before = player.replay_time();
            let frame = player.step(1. / 60., &hill).unwrap();
            let now = frame.replay_time;
            assert!((frame.snapshot.control.tuck - now * 5.).abs() < 1e-9);
            assert_eq!(
                frame.snapshot.events.contains(&SimEvent::PolePush),
                before < 0.047 && now >= 0.047
            );
        }
    }
}

#[test]
fn slow_orbit_reaches_the_last_real_tick_before_liftoff_and_touchdown() {
    let hill = TestHill::default();
    let cfg = ReplayConfig::default();
    let mut buf = ReplayBuffer::new(&cfg);
    // Both transitions fall several milliseconds after a scheduled sample.
    for i in 0..=80 {
        let mut s = Snapshot {
            tick: i,
            time: i as f64 * 0.001,
            ..Default::default()
        };
        s.upper.p = DVec3::new(20. * s.time, 100., 0.);
        s.com = s.upper.p;
        if (8..25).contains(&i) {
            s.mode = SkierMode::Airborne;
            s.trick.grab = Some(Grab::Mute);
        }
        if i == 8 {
            s.events.push(SimEvent::Takeoff);
        }
        if i == 25 {
            s.events.push(SimEvent::Landing { speed: 8. });
        }
        buf.record(&s, &[], &[]);
    }
    let clip = buf.freeze_clip();
    // Keep the real pre-contact pose right up to the impact, even on a seek.
    for ms in [24, 7] {
        let s = clip
            .sample_snapshot((ms as f64 + 0.5) * 0.001)
            .unwrap()
            .snapshot;
        assert_eq!(s.tick, ms);
        assert_eq!(s.trick.grab.is_some(), ms == 24);
    }
    let mut p = ReplayPlayer::new(clip, &hill, cfg);
    enter_free_orbit(&mut p);
    toggle_slow_motion(&mut p);
    let start = p.step(0., &hill).unwrap().camera_position;
    let mut events = Vec::new();
    for i in 1..=7 {
        let f = p.step(1. / 60., &hill).unwrap();
        let x = 0.1 * f64::from(i);
        assert!((f.camera_position.x - start.x - x).abs() < 1e-9, "{i}");
        assert!((f.snapshot.upper.p.x - x).abs() < 1e-9);
        events.extend(f.snapshot.events);
    }
    assert_eq!(events, [SimEvent::Takeoff, SimEvent::Landing { speed: 8. }]);
    // Stepping in either direction is a seek. Catching up as playback
    // crosses both transitions must still emit both impulses exactly once.
    super::player::scrub(&mut p, 0.025);
    for (forward, tick) in [(false, 24), (true, 25)] {
        p.step_sample(forward);
        let frame = p.step(0., &hill).unwrap();
        assert_eq!(frame.snapshot.tick, tick);
        assert!(frame.snapshot.events.is_empty());
    }
    super::player::scrub(&mut p, 0.);
    toggle_pause(&mut p);
    let caught = p.step(0.1, &hill).unwrap();
    assert_eq!(caught.snapshot.events, events);
    assert!(p.step(0.01, &hill).unwrap().snapshot.events.is_empty());
}

#[test]
fn frequent_jumps_keep_the_full_window_within_the_recording_budget() {
    let cfg = ReplayConfig::default();
    let mut buf = ReplayBuffer::new(&cfg);
    let budget = buf.memory_usage();
    let mut snap = Snapshot::default();
    // A new mode every 163 ms, out of step with the 120 Hz recorder.
    for i in 0..=25_000 {
        snap.time = f64::from(i) * 0.001;
        snap.mode = if i / 163 % 2 == 0 {
            SkierMode::Skiing
        } else {
            SkierMode::Airborne
        };
        buf.record(&snap, &[], &[]);
    }
    let (start, end) = buf.time_range().unwrap();
    assert!(end - start >= cfg.duration_s - 0.01);
    assert_eq!(budget, buf.memory_usage());
    assert!(budget.total_bytes <= cfg.hard_memory_cap_bytes);
    let clip = buf.freeze_clip();
    for pair in clip.snapshots.windows(2) {
        let dt = pair[1].record_time - pair[0].record_time;
        assert!(dt > 0.);
        if pair[0].snapshot.mode != pair[1].snapshot.mode {
            assert!((dt - 0.001).abs() < 1e-9);
        }
    }
}

#[test]
fn a_second_mode_change_cannot_reuse_a_pose_from_before_clear() {
    let mut tape = ReplayBuffer::new(&ReplayConfig::default());
    let record = |tape: &mut ReplayBuffer, tick, time, x, mode| {
        let s = Snapshot {
            tick,
            time,
            com: DVec3::new(x, 1., 0.),
            mode,
            ..Default::default()
        };
        tape.record(&s, &[], &[]);
    };
    use SkierMode::{Airborne, Skiing};
    // Leave a different run's 9 ms pose in the second physical ring slot.
    record(&mut tape, 8000, 8., 0., Skiing);
    record(&mut tape, 8009, 8.009, 50., Skiing);
    tape.clear();

    record(&mut tape, 1000, 1., 0., Skiing);
    record(&mut tape, 1003, 1.003, 0.03, Skiing);
    // Saving the skipped 3 ms pose consumes that second slot. The landing
    // follows immediately, without another skipped tick to replace it.
    record(&mut tape, 1005, 1.005, 0.05, Airborne);
    record(&mut tape, 1010, 1.010, 0.10, Skiing);
    let clip = tape.freeze_clip();
    let ticks: Vec<_> = clip.snapshots.iter().map(|s| s.snapshot.tick).collect();
    assert_eq!(ticks, [1000, 1003, 1005, 1010]);
    assert!(clip.snapshots.iter().all(|s| s.segment_id == 0));
}
