//! Plays every Firn haptic effect in turn on a connected controller, or states
//! plainly if no haptics-capable controller is connected.
//!
//! Run with: `cargo run -p firn-app --example haptics_demo`

use std::thread;
use std::time::Duration;

use firn_app::haptics::{HapticFrame, HapticMix, HapticsConfig, default_sink};
use firn_sim::math::Pose;
use firn_sim::snapshot::{SimEvent, SkiSnap, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use glam::{DQuat, DVec3};

fn base_ski(surface: SurfaceKind, hardness: f64) -> SkiSnap {
    SkiSnap {
        attached: true,
        load: 720.0,
        side_force: 0.0,
        slip_speed: 0.0,
        slip_angle: 0.0,
        edge_angle: 0.3,
        sinkage: 0.01,
        grip_used: 0.25,
        spray_rate: 0.0,
        surface,
        hardness,
        ..SkiSnap::default()
    }
}

fn make_snap(left: SkiSnap, right: SkiSnap, speed: f64, mode: SkierMode) -> Snapshot {
    Snapshot {
        tick: 1,
        time: 0.0,
        mode,
        pelvis: Pose::new(DVec3::new(0.0, 1.0, 0.0), DQuat::IDENTITY),
        com: DVec3::new(0.0, 1.0, 0.0),
        velocity: DVec3::new(0.0, 0.0, speed),
        skis: [left, right],
        ..Snapshot::default()
    }
}

fn run_effect(
    label: &str,
    duration_s: f32,
    connected: bool,
    sink: &mut dyn firn_app::haptics::HapticsSink,
    cfg: &HapticsConfig,
    mut build_snap: impl FnMut(f32, usize) -> Snapshot,
) {
    let mut mix = HapticMix::new();
    let hz = 60usize;
    let dt = 1.0 / hz as f32;
    let frames = (duration_s * hz as f32).round() as usize;
    let mut peak_l = (0.0f32, 0.0f32);
    let mut peak_r = (0.0f32, 0.0f32);

    if connected {
        println!("-> Playing: {label} ({duration_s:.1} s)");
    }
    for f in 0..frames {
        let u = f as f32 / frames.max(1) as f32;
        let snap = build_snap(u, f);
        let out = mix.step(&snap, dt, cfg, Some(1.0));
        peak_l.0 = peak_l.0.max(out.left.low);
        peak_l.1 = peak_l.1.max(out.left.high);
        peak_r.0 = peak_r.0.max(out.right.low);
        peak_r.1 = peak_r.1.max(out.right.high);
        if connected {
            sink.poll();
            sink.set(out);
            thread::sleep(Duration::from_millis(16));
        }
    }
    if connected {
        sink.set(HapticFrame::ZERO);
        thread::sleep(Duration::from_millis(350));
    }
    println!(
        "  {label:<28} peak L(low={:.2}, high={:.2})  R(low={:.2}, high={:.2})",
        peak_l.0, peak_l.1, peak_r.0, peak_r.1
    );
}

fn main() {
    let cfg = HapticsConfig::load_or_default("data/haptics.ron");
    let mut sink = default_sink();
    sink.poll();

    let connected = sink.is_connected();
    if connected {
        println!(
            "Controller connected via '{}' ({}). Playing each haptic cue in turn...",
            sink.backend_name(),
            sink.device_name().unwrap_or("Unknown controller")
        );
    } else {
        println!(
            "No haptics-capable controller is connected (backend: '{}').",
            sink.backend_name()
        );
        println!(
            "Connect a controller (DualSense / Xbox / Switch Pro) and re-run to feel the effects."
        );
        println!("Dry-run mix preview (peak L/R low/high intensities):");
    }

    // 1. Left ski edge bite ramp.
    run_effect(
        "Left ski carve bite",
        1.1,
        connected,
        &mut *sink,
        &cfg,
        |u, _| {
            let mut l = base_ski(SurfaceKind::Groomed, 0.72);
            l.side_force = f64::from(100.0 + 750.0 * u);
            let mut r = base_ski(SurfaceKind::Groomed, 0.72);
            r.load = 0.0;
            make_snap(l, r, 16.0, SkierMode::Skiing)
        },
    );

    // 2. Right ski edge bite ramp.
    run_effect(
        "Right ski carve bite",
        1.1,
        connected,
        &mut *sink,
        &cfg,
        |u, _| {
            let mut l = base_ski(SurfaceKind::Groomed, 0.72);
            l.load = 0.0;
            let mut r = base_ski(SurfaceKind::Groomed, 0.72);
            r.side_force = f64::from(100.0 + 750.0 * u);
            make_snap(l, r, 16.0, SkierMode::Skiing)
        },
    );

    // 3. Corduroy buzz tied to speed over 25 mm ribs.
    run_effect(
        "Corduroy buzz (speed ramp)",
        1.2,
        connected,
        &mut *sink,
        &cfg,
        |u, _| {
            let s = base_ski(SurfaceKind::Groomed, 0.68);
            make_snap(s, s, f64::from(5.0 + 17.0 * u), SkierMode::Skiing)
        },
    );

    // 4. Ice chatter.
    run_effect("Ice chatter", 1.1, connected, &mut *sink, &cfg, |_, _| {
        let mut s = base_ski(SurfaceKind::Ice, 0.96);
        s.side_force = 520.0;
        s.slip_speed = 1.9;
        make_snap(s, s, 18.0, SkierMode::Skiing)
    });

    // 5. Grip-limit warning flutter right before washout.
    run_effect(
        "Grip warning flutter",
        1.1,
        connected,
        &mut *sink,
        &cfg,
        |u, _| {
            let mut s = base_ski(SurfaceKind::WindPack, 0.65);
            s.side_force = 650.0;
            s.grip_used = f64::from(0.72 + 0.27 * u);
            make_snap(s, s, 17.0, SkierMode::Skiing)
        },
    );

    // 6. Deep powder swell.
    run_effect(
        "Deep powder swell",
        1.3,
        connected,
        &mut *sink,
        &cfg,
        |u, _| {
            let mut s = base_ski(SurfaceKind::Powder, 0.12);
            s.sinkage = f64::from(0.10 + 0.22 * (u * std::f32::consts::PI).sin());
            s.load = 820.0;
            make_snap(s, s, 14.0, SkierMode::Skiing)
        },
    );

    // 7. Breakable crust under left ski, then right ski.
    run_effect(
        "Crust break (L then R)",
        1.0,
        connected,
        &mut *sink,
        &cfg,
        |_, f| {
            let mut s = base_ski(SurfaceKind::Crust, 0.6);
            s.load = 0.0;
            let mut snap = make_snap(s, s, 12.0, SkierMode::Skiing);
            if f == 4 {
                snap.events.push(SimEvent::CrustBreak { ski: 0 });
            } else if f == 32 {
                snap.events.push(SimEvent::CrustBreak { ski: 1 });
            }
            snap
        },
    );

    // 8. Takeoff silence -> Landing thump.
    run_effect(
        "Takeoff silence + Landing",
        1.1,
        connected,
        &mut *sink,
        &cfg,
        |_, f| {
            let s = base_ski(SurfaceKind::Groomed, 0.72);
            let mode = if f < 34 {
                SkierMode::Airborne
            } else {
                SkierMode::Skiing
            };
            let mut snap = make_snap(s, s, 16.0, mode);
            if f == 0 {
                snap.events.push(SimEvent::Takeoff);
            } else if f == 34 {
                snap.events.push(SimEvent::Landing { speed: 6.8 });
            }
            snap
        },
    );

    // 9. Tree hit (left) + Rock hit (right).
    run_effect(
        "Tree (L) & Rock (R) hits",
        1.0,
        connected,
        &mut *sink,
        &cfg,
        |_, f| {
            let mut s = base_ski(SurfaceKind::Groomed, 0.6);
            s.load = 0.0;
            let mut snap = make_snap(s, s, 14.0, SkierMode::Skiing);
            if f == 4 {
                snap.events.push(SimEvent::ObstacleHit {
                    position: DVec3::new(1.5, 1.0, 0.0), // +X is left
                    speed: 11.0,
                    rock: false,
                });
            } else if f == 34 {
                snap.events.push(SimEvent::ObstacleHit {
                    position: DVec3::new(-1.5, 1.0, 0.0), // -X is right
                    speed: 12.5,
                    rock: true,
                });
            }
            snap
        },
    );

    // 10. Crash sequence.
    run_effect(
        "Crash + binding release",
        1.0,
        connected,
        &mut *sink,
        &cfg,
        |_, f| {
            let mut s = base_ski(SurfaceKind::Powder, 0.2);
            s.load = 0.0;
            let mut snap = make_snap(s, s, 10.0, SkierMode::Crashed);
            if f == 2 {
                snap.events.push(SimEvent::Crash { energy: 5200.0 });
                snap.events.push(SimEvent::BindingRelease { ski: 0 });
            } else if f == 20 {
                snap.events.push(SimEvent::BodyImpact {
                    position: DVec3::new(-0.8, 0.5, 0.0),
                    speed: 7.5,
                });
            }
            snap
        },
    );

    sink.stop();
    println!("Done.");
}
