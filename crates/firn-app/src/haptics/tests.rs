use firn_sim::math::Pose;
use firn_sim::snapshot::{SimEvent, SkiSnap, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use glam::{DQuat, DVec3};

use super::config::HapticsConfig;
use super::mix::{HapticFrame, HapticMix};
use super::sink::{HapticsController, HapticsSink};

fn base_ski(surface: SurfaceKind, hardness: f64) -> SkiSnap {
    SkiSnap {
        attached: true,
        load: 650.0,
        side_force: 0.0,
        slip_speed: 0.0,
        slip_angle: 0.0,
        edge_angle: 0.35,
        sinkage: 0.01,
        grip_used: 0.3,
        spray_rate: 0.0,
        surface,
        hardness,
        ..SkiSnap::default()
    }
}

fn snap_with_skis(left: SkiSnap, right: SkiSnap, speed: f64) -> Snapshot {
    Snapshot {
        tick: 1,
        time: 1.0,
        mode: SkierMode::Skiing,
        pelvis: Pose::new(DVec3::new(0.0, 1.0, 0.0), DQuat::IDENTITY),
        com: DVec3::new(0.0, 1.0, 0.0),
        velocity: DVec3::new(0.0, 0.0, speed),
        skis: [left, right],
        ..Snapshot::default()
    }
}

#[test]
fn mix_is_silent_in_the_air_and_respects_strength_zero() {
    let cfg = HapticsConfig::default();
    let mut mix = HapticMix::new();

    // First build up strong carving rumble on snow.
    let mut ski = base_ski(SurfaceKind::Ice, 0.95);
    ski.side_force = 750.0;
    ski.slip_speed = 2.0;
    ski.grip_used = 0.92;
    let on_snow = snap_with_skis(ski, ski, 18.0);
    let mut active = HapticFrame::ZERO;
    for _ in 0..15 {
        active = mix.step(&on_snow, 1.0 / 60.0, &cfg, Some(1.0));
    }
    assert!(
        active.mean() > 0.1,
        "expected strong rumble on ice before takeoff"
    );

    // Takeoff event + Airborne mode -> immediate silence!
    let mut air = on_snow.clone();
    air.mode = SkierMode::Airborne;
    air.events = vec![SimEvent::Takeoff];
    let frame_air = mix.step(&air, 1.0 / 60.0, &cfg, Some(1.0));
    assert_eq!(
        frame_air,
        HapticFrame::ZERO,
        "airborne mode must be completely silent"
    );

    // Zero strength silences even intense snow + impacts.
    let mut crash = on_snow;
    crash.events = vec![SimEvent::Crash { energy: 8000.0 }];
    let muted = mix.step(&crash, 1.0 / 60.0, &cfg, Some(0.0));
    assert_eq!(muted, HapticFrame::ZERO);
}

/// Fake hardware device for deterministic lifecycle tests (hot-plug, sleep/wake, pause, focus).
#[derive(Default)]
struct FakeHapticDevice {
    connected: bool,
    engine_interrupted: bool,
    recovered_count: usize,
    stop_count: usize,
    set_count: usize,
    last_sent: HapticFrame,
}

impl HapticsSink for FakeHapticDevice {
    fn set(&mut self, frame: HapticFrame) {
        if !self.connected || self.engine_interrupted {
            return;
        }
        self.set_count += 1;
        self.last_sent = frame;
    }

    fn stop(&mut self) {
        self.stop_count += 1;
        self.last_sent = HapticFrame::ZERO;
    }

    fn on_resume(&mut self) {
        if self.connected {
            self.engine_interrupted = false;
            self.recovered_count += 1;
        }
    }

    fn poll(&mut self) {}

    fn is_connected(&self) -> bool {
        self.connected
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn device_name(&self) -> Option<&str> {
        self.connected.then_some("DualSense Wireless Controller")
    }
}

#[test]
fn sink_lifecycle_handles_hotplug_pause_focus_and_sleep_recovery() {
    let cfg = HapticsConfig::default();
    let fake = FakeHapticDevice::default();
    let mut ctrl = HapticsController::new(fake, cfg);

    let mut ski = base_ski(SurfaceKind::Powder, 0.15);
    ski.side_force = 600.0;
    ski.sinkage = 0.24;
    let snap = snap_with_skis(ski, ski, 15.0);

    // 1. No controller connected: no crash, zero frames sent to hardware.
    ctrl.update(&snap, 1.0 / 60.0);
    assert!(!ctrl.sink().is_connected());
    assert_eq!(ctrl.sink().set_count, 0);

    // 2. Controller appears mid-run -> begins receiving rumble.
    ctrl.sink_mut().connected = true;
    for _ in 0..8 {
        ctrl.update(&snap, 1.0 / 60.0);
    }
    assert!(ctrl.sink().set_count >= 8);
    assert!(ctrl.sink().last_sent.left.low > 0.1);

    // 3. Game pauses -> stops immediately and stays silent.
    ctrl.set_paused(true);
    assert_eq!(ctrl.sink().last_sent, HapticFrame::ZERO);
    let sends_before = ctrl.sink().set_count;
    ctrl.update(&snap, 1.0 / 60.0);
    assert_eq!(ctrl.sink().set_count, sends_before);

    // 4. Unpause recovers engine and resumes rumble.
    ctrl.set_paused(false);
    assert_eq!(ctrl.sink().recovered_count, 1);
    for _ in 0..6 {
        ctrl.update(&snap, 1.0 / 60.0);
    }
    assert!(ctrl.sink().last_sent.left.low > 0.1);

    // 5. App loses focus / sleeps -> engine interrupted and stopped; regains focus -> recovers!
    ctrl.sink_mut().engine_interrupted = true;
    ctrl.set_focused(false);
    assert_eq!(ctrl.sink().last_sent, HapticFrame::ZERO);
    ctrl.set_focused(true);
    assert!(!ctrl.sink().engine_interrupted);
    assert_eq!(ctrl.sink().recovered_count, 2);
    ctrl.update(&snap, 1.0 / 60.0);
    assert!(ctrl.sink().last_sent.left.low > 0.05);

    // 6. Controller vanishes mid-run -> no panic, clean silence.
    ctrl.sink_mut().connected = false;
    assert_eq!(ctrl.update(&snap, 1.0 / 60.0), HapticFrame::ZERO);
}

#[test]
fn the_ski_that_lands_first_takes_the_heavier_hit() {
    let cfg = HapticsConfig::default();
    let mut s = Snapshot {
        events: vec![SimEvent::Landing { speed: 6. }],
        ..Snapshot::default()
    };
    for i in 0..2 {
        s.skis[i].load = 900.;
        s.skis[1 - i].load = 0.;
        let frame = HapticMix::new().step(&s, 1. / 60., &cfg, None);
        let sides = [frame.left, frame.right];
        assert!(sides[i].low > 1.5 * sides[1 - i].low);
        assert!(sides[1 - i].low > 0.);
    }
}
