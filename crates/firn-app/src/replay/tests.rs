use firn_sim::demo::DemoSim;
use firn_sim::grind::GrindSnap;
use firn_sim::math::Pose;
use firn_sim::skier::{Grab, TrickSnap};
use firn_sim::snapshot::{RAGDOLL_BODIES, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::{ContactProfile, SurfaceDesc};
use firn_sim::terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint, Terrain};
use firn_sim::test_hill::{Lane, TestHill};
use glam::{DQuat, DVec3};

use super::buffer::ReplayBuffer;
use super::config::ReplayConfig;
use super::director::{
    CameraSide, Director, HighlightKind, ShotKind, has_clear_los, horizontal_travel,
    point_clear_of_obstacles, skier_chest_world,
};
use super::player::{
    ReplayPlayer, enter_free_orbit, exit_free_orbit, next_shot, orbit_camera, prev_shot, scrub,
    toggle_pause, toggle_slow_motion,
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
    let small_cap = 2 * 1024 * 1024; // 2 MiB tight cap
    let cfg = ReplayConfig {
        duration_s: 20.0,
        sample_hz: 120,
        hard_memory_cap_bytes: small_cap,
        ..ReplayConfig::default()
    };
    let buf = ReplayBuffer::new(&cfg);
    let mem = buf.memory_usage();
    assert!(
        mem.total_bytes <= small_cap,
        "allocated {} bytes > cap {} bytes",
        mem.total_bytes,
        small_cap
    );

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
            let d0 = (sampled.snapshot.com - pair[0].snapshot.com).length();
            let d1 = (sampled.snapshot.com - pair[1].snapshot.com).length();
            assert!(
                d0.min(d1) < 1e-6,
                "position smeared across cut: d0={d0}, d1={d1}"
            );
        }
    }
}

#[test]
fn director_enforces_shot_rules_on_test_hill() {
    let hill = TestHill::default();
    let cfg = ReplayConfig::default();
    let buf = record_demo_run(&hill, Lane::Powder, 14.0, &cfg);
    let clip = buf.freeze_clip();
    let director = Director::new(cfg.director.clone());
    let plan = director.plan(&clip, &hill);

    assert!(
        plan.shots.len() >= 3,
        "expected multiple shots over 14 s clip, got {}",
        plan.shots.len()
    );
    assert!(
        !director.analyze_highlights(&clip, &hill).is_empty(),
        "expected detected highlights"
    );
    assert!(plan.slow_mo.is_some(), "expected slow-motion peak ramp");

    // Verify slow-mo ramp curve smoothness and bounds.
    let ramp = plan.slow_mo.unwrap();
    assert!((ramp.speed_at(ramp.peak_time) - ramp.min_scale).abs() < 1e-6);
    assert!((ramp.speed_at(0.0) - 1.0).abs() < 1e-6);

    // 1. Every shot >= 1.2 s.
    for shot in &plan.shots {
        assert!(
            shot.duration() >= 1.2 - 1e-6,
            "shot {} too short: {} s",
            shot.index,
            shot.duration()
        );
        assert!(
            shot.verified_los,
            "shot {} ({:?}) failed LOS verification",
            shot.index, shot.kind
        );
        // Verify sampled eye-to-chest sightline and actual travel-side geometry
        // (preserving intentional Center and HelicopterOrbit exceptions).
        let sample_t = match shot.kind {
            ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow => {
                shot.params.anchor_time
            }
            _ => 0.5 * (shot.start_time + shot.end_time),
        };
        let snap = clip.sample_snapshot(sample_t).unwrap().snapshot;
        let cam = director.evaluate_ideal_camera(shot, sample_t, &snap, &hill);
        if shot.kind != ShotKind::Helmet {
            assert!(
                has_clear_los(
                    cam.position,
                    skier_chest_world(&snap),
                    cfg.director.los_terrain_margin_m,
                    cfg.director.los_step_m,
                    &hill,
                ),
                "shot {} ({:?}) lacks actual LOS at t={sample_t:.2}",
                shot.index,
                shot.kind
            );
        }
        if shot.entry_side != CameraSide::Center && shot.kind != ShotKind::HelicopterOrbit {
            let left = DVec3::Y.cross(horizontal_travel(&snap));
            let lateral = (cam.position - snap.pelvis.p).dot(left);
            assert!(
                lateral * shot.entry_side.sign() > 0.0,
                "shot {} ({:?}) expected {:?} side, got lateral={lateral:.2}",
                shot.index,
                shot.kind,
                shot.entry_side
            );
        }
    }

    // 2. 180-degree rule: no hard cut across travel axis.
    let mut established_side: Option<CameraSide> = None;
    for shot in &plan.shots {
        if shot.entry_side != CameraSide::Center
            && let Some(prev_side) = established_side
        {
            assert_eq!(
                shot.entry_side, prev_side,
                "180-degree violation at cut into shot {} ({:?}): {:?} -> {:?}",
                shot.index, shot.kind, prev_side, shot.entry_side
            );
        }
        if shot.exit_side != CameraSide::Center {
            established_side = Some(shot.exit_side);
        }
    }

    // 3. Step ReplayPlayer at 60 Hz across the entire clip: check clearance, obstacles, and kinematic bounds.
    let mut player = ReplayPlayer::new(clip, &hill, cfg.clone());
    player.set_reduced_motion(true);
    let dt = 1.0 / 60.0;
    let mut prev_pos: Option<DVec3> = None;
    let mut prev_vel: Option<DVec3> = None;
    let mut prev_rot: Option<DQuat> = None;

    for _ in 0..900 {
        let frame = player.step(dt, &hill).expect("frame");
        let ground = hill.height(frame.camera_position.x, frame.camera_position.z);
        assert!(
            frame.camera_position.y >= ground + 0.18,
            "camera clipped terrain at t={:.2} shot={:?}: y={:.2}, g={:.2}",
            frame.replay_time,
            frame.shot_kind,
            frame.camera_position.y,
            ground
        );
        assert!(
            point_clear_of_obstacles(frame.camera_position, 0.25, &hill),
            "camera inside obstacle at t={:.2}",
            frame.replay_time
        );
        if !frame.cut {
            if let Some(pp) = prev_pos {
                let vel = (frame.camera_position - pp) / dt;
                assert!(
                    vel.length() <= cfg.director.max_camera_speed_ms + 1.5,
                    "camera speed {:.2} exceeded bound",
                    vel.length()
                );
                if let Some(pv) = prev_vel {
                    let accel = (vel - pv) / dt;
                    assert!(
                        accel.length() <= cfg.director.max_camera_accel_ms2 + 8.0,
                        "camera accel {:.2} exceeded bound",
                        accel.length()
                    );
                }
                prev_vel = Some(vel);
            }
            if let Some(pr) = prev_rot {
                let dot = pr.dot(frame.camera_orientation).abs().clamp(0.0, 1.0);
                let ang_rate = 2.0 * dot.acos() / dt;
                assert!(
                    ang_rate <= cfg.director.max_turn_rate_rad_s + 0.35,
                    "turn rate {:.2} rad/s exceeded bound",
                    ang_rate
                );
            }
        } else {
            prev_vel = None;
        }
        prev_pos = Some(frame.camera_position);
        prev_rot = Some(frame.camera_orientation);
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
fn director_detects_close_passes_and_avoids_dense_trees_and_rocks() {
    let base = TestHill::default();
    let cx = Lane::Groomed.centre();
    let mut obstacles = Vec::new();
    // DemoSim oscillates over x in [cx, cx + 9.6]; flank both sides tightly (~1.4 m clearance)
    // plus outer glade trees so camera angles must navigate around real obstacles.
    for i in 0..16 {
        let z = 40.0 + i as f64 * 12.0;
        for &offset in &[-4.8, -1.8, 11.4, 14.8] {
            let x = cx + offset;
            let y = base.height(x, z);
            let rock = (i + (offset > 0.0) as usize).is_multiple_of(4);
            obstacles.push(Obstacle {
                kind: if rock {
                    ObstacleKind::Rock
                } else {
                    ObstacleKind::Tree
                },
                position: DVec3::new(x, y + if rock { 0.6 } else { 0.0 }, z),
                radius: if rock { 1.2 } else { 0.35 },
                height: 11.0,
                variant: i as u32,
            });
        }
    }
    let forest = ForestHill { base, obstacles };
    let cfg = ReplayConfig::default();
    let mut sim = DemoSim::new(cx, 35.0, 14.0);
    let mut buf = ReplayBuffer::new(&cfg);
    for _ in 0..9_000 {
        sim.step(&forest);
        let thrown = sim.spray.drain_new();
        let marks = sim.marks.drain();
        buf.record(sim.snapshot(), &thrown, &marks);
    }
    let clip = buf.freeze_clip();
    let director = Director::new(cfg.director.clone());
    let plan = director.plan(&clip, &forest);

    assert!(
        director
            .analyze_highlights(&clip, &forest)
            .iter()
            .any(|h| h.kind == HighlightKind::ClosePass),
        "expected ClosePass highlight near flanking trees/rocks"
    );

    for shot in &plan.shots {
        assert!(
            shot.verified_los,
            "shot {:?} must keep clear LOS",
            shot.kind
        );
        let mid = 0.5 * (shot.start_time + shot.end_time);
        let snap = clip.sample_snapshot(mid).unwrap().snapshot;
        let cam = director.evaluate_ideal_camera(shot, mid, &snap, &forest);
        assert!(point_clear_of_obstacles(
            cam.position,
            cfg.director.obstacle_clearance_m,
            &forest
        ));
        if shot.kind != super::director::ShotKind::Helmet {
            assert!(has_clear_los(
                cam.position,
                snap.upper.p,
                cfg.director.los_terrain_margin_m,
                cfg.director.los_step_m,
                &forest
            ));
        }
    }
}

#[test]
fn player_controls_and_reduced_motion_work() {
    let hill = TestHill::default();
    let cfg = ReplayConfig::default();
    let buf = record_demo_run(&hill, Lane::Groomed, 10.0, &cfg);
    let clip = buf.freeze_clip();
    let mut player = ReplayPlayer::new(clip.clone(), &hill, cfg.clone());

    let f0 = player.step(1.0 / 60.0, &hill).unwrap();
    assert!(f0.cut, "first frame must signal a cut");

    // Pause freezes replay_time.
    toggle_pause(&mut player);
    let t_paused = player.replay_time();
    let fp = player.step(0.1, &hill).unwrap();
    assert_eq!(fp.playback_speed, 0.0);
    assert!((fp.replay_time - t_paused).abs() < 1e-9);

    // Play resumes; manual slow motion sets exact speed.
    toggle_pause(&mut player);
    toggle_slow_motion(&mut player);
    let slow = cfg.director.slow_mo_scale;
    let fs = player.step(0.04, &hill).unwrap();
    assert!((fs.playback_speed - slow).abs() < 1e-9);
    assert!((fs.replay_time - (t_paused + 0.04 * slow)).abs() < 1e-6);

    // Scrub jumps cleanly with cut flag.
    scrub(&mut player, 5.5);
    let f_scrub = player.step(0.0, &hill).unwrap();
    assert!(f_scrub.cut);
    assert!((f_scrub.replay_time - 5.5).abs() < 1e-6);

    // Next & previous shot jump between planned shots.
    let shot = |p: &ReplayPlayer| p.plan().shot_index_at(p.replay_time());
    let s_before = shot(&player);
    next_shot(&mut player);
    let f_next = player.step(0.0, &hill).unwrap();
    assert!(f_next.cut);
    if player.plan().shots.len() > 1 {
        assert_ne!(shot(&player), s_before);
    }
    prev_shot(&mut player);
    let f_prev = player.step(0.0, &hill).unwrap();
    assert!(f_prev.cut);

    // Free orbit responds to input and keeps clearance above terrain.
    enter_free_orbit(&mut player);
    orbit_camera(&mut player, 0.5, 0.2, 2.0);
    let f_orb = player.step(1.0 / 60.0, &hill).unwrap();
    assert!(f_orb.free_orbit);
    assert!(
        f_orb.camera_position.y
            >= hill.height(f_orb.camera_position.x, f_orb.camera_position.z) + 0.3
    );
    exit_free_orbit(&mut player);
    let f_back = player.step(1.0 / 60.0, &hill).unwrap();
    assert!(!f_back.free_orbit);
    assert!(f_back.cut);

    // Reduced motion removes handheld sway completely while paused on a static shot.
    let mut p_on = ReplayPlayer::new(clip.clone(), &hill, cfg.clone());
    let mut p_off = ReplayPlayer::new(clip, &hill, cfg);
    p_on.set_reduced_motion(true);
    p_off.set_reduced_motion(false);
    toggle_pause(&mut p_on);
    toggle_pause(&mut p_off);
    let a0 = p_on.step(0.0, &hill).unwrap();
    let b0 = p_off.step(0.0, &hill).unwrap();
    let a1 = p_on.step(0.05, &hill).unwrap();
    let b1 = p_off.step(0.05, &hill).unwrap();
    assert!(
        (a1.camera_position - a0.camera_position).length() < 1e-9,
        "reduced motion must disable handheld sway"
    );
    assert!(
        (b1.camera_position - b0.camera_position).length() > 1e-4,
        "normal mode should have subtle handheld sway"
    );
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
fn tiny_budget_does_not_exceed_or_inflate_configured_cap() {
    for bytes in [0, 4096, 12288, 32768] {
        let mut buf = ReplayBuffer::new(&ReplayConfig {
            hard_memory_cap_bytes: bytes,
            ..Default::default()
        });
        buf.record(&Snapshot::default(), &[], &[]);
        assert!(buf.memory_usage().total_bytes <= bytes);
    }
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
    for _ in 0..24 {
        orbit_camera(&mut p, std::f64::consts::PI / 12.0, -2., 100.);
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

#[test]
fn record_marks_span_spreads_timestamps_and_stays_under_cap() {
    let cfg = ReplayConfig::default();
    let mut buf = ReplayBuffer::new(&cfg);
    let mem_before = buf.memory_usage();
    assert!(mem_before.total_bytes <= cfg.hard_memory_cap_bytes);
    assert!(mem_before.mark_capacity >= 32_768);

    let mut s = Snapshot {
        tick: 1,
        time: 0.0,
        mode: SkierMode::Skiing,
        ..Snapshot::default()
    };
    buf.record(&s, &[], &[]);
    let t0 = buf.record_time();
    s.tick = 17;
    s.time = 0.016;
    buf.record(&s, &[], &[]);
    let t1 = buf.record_time();

    let marks: Vec<_> = (0..4)
        .map(|i| firn_sim::snow::SkiMark {
            position: DVec3::new(0.0, 0.0, i as f64 * 0.2),
            along: DVec3::Z,
            across: DVec3::X,
            half_width: 0.05,
            length: 0.1,
            depth: [0.02, 0.0],
            pressure: 40_000.0,
            ..Default::default()
        })
        .collect();
    buf.record_marks_span(t0, &marks);

    let clip = buf.freeze_clip();
    assert_eq!(clip.marks.len(), 4);
    assert!(clip.marks[0].record_time > t0);
    assert!((clip.marks[3].record_time - t1).abs() < 1e-12);
    assert!(
        clip.marks
            .windows(2)
            .all(|w| w[1].record_time > w[0].record_time)
    );
    assert_eq!(buf.memory_usage(), mem_before);
}

#[test]
fn blocking_terrain_fallback_reports_actual_los() {
    let base = TestHill::default();
    let cfg = ReplayConfig::default();
    let clip = record_demo_run(&base, Lane::Groomed, 3.0, &cfg).freeze_clip();
    let mid = clip
        .sample_snapshot(0.5 * (clip.start_time() + clip.end_time()))
        .unwrap()
        .snapshot;
    // Giant enclosing rock invalidates every candidate's obstacle clearance so
    // choose_shot falls back to HelicopterOrbit with a genuinely blocked sightline.
    let blocked = ForestHill {
        base,
        obstacles: vec![Obstacle {
            kind: ObstacleKind::Rock,
            position: mid.pelvis.p,
            radius: 400.0,
            height: 400.0,
            variant: 0,
        }],
    };
    let director = Director::new(cfg.director.clone());
    let plan = director.plan(&clip, &blocked);
    assert!(!plan.shots.is_empty());
    for shot in &plan.shots {
        assert_eq!(shot.kind, ShotKind::HelicopterOrbit);
        assert!(
            !shot.verified_los,
            "fallback shot must report actual blocked LOS instead of hardcoding true"
        );
    }
}
