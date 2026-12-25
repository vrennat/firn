use firn_sim::demo::DemoSim;
use firn_sim::math::Pose;
use firn_sim::snapshot::{SimEvent, SkiSnap, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use firn_sim::test_hill::{Lane, TestHill};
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
fn mix_is_monotonic_in_side_load() {
    let cfg = HapticsConfig::default();
    let forces = [0.0, 120.0, 250.0, 450.0, 700.0, 950.0];
    let mut prev_low = -1.0f32;
    let mut prev_high = -1.0f32;

    for &sf in &forces {
        let mut mix = HapticMix::new();
        let mut left = base_ski(SurfaceKind::WindPack, 0.55);
        left.side_force = sf;
        let mut right = base_ski(SurfaceKind::WindPack, 0.55);
        right.side_force = sf;
        let snap = snap_with_skis(left, right, 14.0);
        // Settle smoothing for 10 frames so steady-state intensity is measured cleanly.
        let mut out = HapticFrame::ZERO;
        for _ in 0..10 {
            out = mix.step(&snap, 1.0 / 60.0, &cfg, Some(1.0));
        }
        assert!(
            out.left.low >= prev_low - 1e-5,
            "low not monotonic at {sf} N: {} < {}",
            out.left.low,
            prev_low
        );
        assert!(
            out.left.high >= prev_high - 1e-5,
            "high not monotonic at {sf} N: {} < {}",
            out.left.high,
            prev_high
        );
        prev_low = out.left.low;
        prev_high = out.left.high;
    }
    assert!(prev_low > 0.15, "expected meaningful edge bite at 950 N");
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

#[test]
fn mix_separates_left_and_right_skis_and_events() {
    let cfg = HapticsConfig::default();

    // 1. Only left ski loaded & carving -> left rumbles, right is silent.
    let mut mix_l = HapticMix::new();
    let mut left_loaded = base_ski(SurfaceKind::Powder, 0.15);
    left_loaded.side_force = 650.0;
    left_loaded.sinkage = 0.25;
    let mut right_unloaded = base_ski(SurfaceKind::Powder, 0.15);
    right_unloaded.load = 0.0;
    let snap_l = snap_with_skis(left_loaded, right_unloaded, 14.0);
    let mut out_l = HapticFrame::ZERO;
    for _ in 0..10 {
        out_l = mix_l.step(&snap_l, 1.0 / 60.0, &cfg, Some(1.0));
    }
    assert!(out_l.left.low > 0.15, "left ski should drive left rumble");
    assert_eq!(out_l.right.low, 0.0, "unloaded right ski must stay silent");
    assert_eq!(out_l.right.high, 0.0, "unloaded right ski must stay silent");

    // 2. Crust break on right ski (index 1) fires ONLY on right side.
    let mut mix_c = HapticMix::new();
    let mut quiet_ski = base_ski(SurfaceKind::Crust, 0.6);
    quiet_ski.load = 0.0;
    let mut snap_crust = snap_with_skis(quiet_ski, quiet_ski, 10.0);
    snap_crust.events = vec![SimEvent::CrustBreak { ski: 1 }];
    let out_c = mix_c.step(&snap_crust, 1.0 / 60.0, &cfg, Some(1.0));
    assert!(
        out_c.right.high > 0.4,
        "right crust break should fire on right handle"
    );
    assert_eq!(
        out_c.left.high, 0.0,
        "right crust break must not fire on left handle"
    );

    // 3. Landing thump scales with impact speed.
    let mut mix_soft = HapticMix::new();
    let mut mix_hard = HapticMix::new();
    let mut s_soft = snap_with_skis(quiet_ski, quiet_ski, 12.0);
    s_soft.events = vec![SimEvent::Landing { speed: 1.8 }];
    let mut s_hard = snap_with_skis(quiet_ski, quiet_ski, 12.0);
    s_hard.events = vec![SimEvent::Landing { speed: 9.0 }];
    let f_soft = mix_soft.step(&s_soft, 1.0 / 60.0, &cfg, Some(1.0));
    let f_hard = mix_hard.step(&s_hard, 1.0 / 60.0, &cfg, Some(1.0));
    assert!(
        f_hard.left.low > f_soft.left.low + 0.25,
        "hard landing ({}) must thump much harder than soft landing ({})",
        f_hard.left.low,
        f_soft.left.low
    );

    // 4. Grip warning raises high-frequency alert as grip_used approaches 1.
    let mut mix_safe = HapticMix::new();
    let mut mix_warn = HapticMix::new();
    let mut s_safe = base_ski(SurfaceKind::WindPack, 0.65);
    s_safe.grip_used = 0.50;
    let mut s_warn = base_ski(SurfaceKind::WindPack, 0.65);
    s_warn.grip_used = 0.96;
    let mut out_safe = HapticFrame::ZERO;
    let mut out_warn = HapticFrame::ZERO;
    for _ in 0..12 {
        out_safe = mix_safe.step(
            &snap_with_skis(s_safe, s_safe, 15.0),
            1.0 / 60.0,
            &cfg,
            Some(1.0),
        );
        out_warn = mix_warn.step(
            &snap_with_skis(s_warn, s_warn, 15.0),
            1.0 / 60.0,
            &cfg,
            Some(1.0),
        );
    }
    assert!(
        out_warn.left.high > out_safe.left.high + 0.15,
        "grip warning must raise high-freq alert: warn={} safe={}",
        out_warn.left.high,
        out_safe.left.high
    );
}

#[test]
fn mix_average_stays_under_cap_over_60s_demo_run() {
    let hill = TestHill::default();
    let cfg = HapticsConfig::default();

    for lane in [Lane::Groomed, Lane::Powder, Lane::Ice] {
        let mut sim = DemoSim::new(lane.centre(), 20.0, 14.0);
        let mut mix = HapticMix::new();
        let mut sum = 0.0f64;
        let mut peak = 0.0f32;
        let frames = 60 * 60; // 60 seconds at 60 Hz
        for _ in 0..frames {
            // Advance 16-17 ms per 60 Hz frame, keeping any events emitted in those ticks.
            let mut events = Vec::new();
            for _ in 0..17 {
                sim.step(&hill);
                events.extend_from_slice(&sim.snapshot().events);
            }
            let mut snap = sim.snapshot().clone();
            snap.events = events;
            let frame = mix.step(&snap, 1.0 / 60.0, &cfg, None);
            sum += f64::from(frame.mean());
            peak = peak.max(frame.left.mean().max(frame.right.mean()));
        }
        let avg = (sum / frames as f64) as f32;
        assert!(
            avg <= cfg.average_cap,
            "60 s demo run on {:?} exceeded quiet-language cap: avg={avg:.4} > cap={:.4}",
            lane,
            cfg.average_cap
        );
        assert!(
            peak > 0.08,
            "60 s demo run on {:?} should still have perceptible peaks (peak={peak:.4})",
            lane
        );
    }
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
#[cfg(not(target_arch = "wasm32"))]
fn native_sink_preserves_the_pad_name_used_by_the_prompt_strip() {
    let pad = FakeHapticDevice {
        connected: true,
        ..Default::default()
    };
    assert_eq!(pad.device_name(), Some("DualSense Wireless Controller"));
    let sink: super::PlatformSink = Box::new(pad);
    let ctrl = HapticsController::new(sink, HapticsConfig::default());
    assert_eq!(
        ctrl.sink().device_name(),
        Some("DualSense Wireless Controller")
    );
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

#[cfg(target_os = "macos")]
#[test]
fn macos_sink_constructs_and_polls_safely_without_controller() {
    let mut sink = super::macos::MacOsSink::new();
    sink.poll();
    sink.set(HapticFrame::ZERO);
    sink.on_resume();
    sink.stop();
}

#[test]
fn increasing_rumble_after_mute_resumes_stopped_sink_once() {
    let fake = FakeHapticDevice {
        connected: true,
        ..Default::default()
    };
    let mut ctrl = HapticsController::new(fake, HapticsConfig::default());
    for strength in [0.0, 0.0, 0.5, 0.5] {
        ctrl.set_strength(strength);
    }
    assert_eq!(ctrl.sink().recovered_count, 1);
    assert_eq!(ctrl.sink().stop_count, 1);
}

#[test]
fn grinding_feels_different_on_each_surface_and_follows_the_loaded_foot() {
    use firn_sim::grind::Matter;
    let cfg = HapticsConfig::default();
    let slide = |matter| {
        let mut mix = HapticMix::new();
        let mut s = Snapshot::default();
        s.grind.on = true;
        s.grind.speed = 12.;
        s.grind.load = [680., 120.];
        s.grind.matter = matter;
        let mut frame = HapticFrame::ZERO;
        for _ in 0..30 {
            frame = mix.step(&s, 1. / 60., &cfg, Some(1.));
        }
        assert!(frame.left.high > frame.right.high && frame.left.low > frame.right.low);
        s.grind.on = false;
        s.events = vec![SimEvent::Takeoff];
        assert!(mix.step(&s, 1. / 60., &cfg, Some(1.)).is_silent());
        frame
    };
    let [steel, plastic, wood] = [Matter::Steel, Matter::Plastic, Matter::Wood].map(slide);
    assert!(steel.left.high > plastic.left.high && wood.left.low > plastic.left.low);
    assert_ne!(steel.triggers, wood.triggers);
}

#[test]
fn pressure_builds_in_the_loaded_hand_and_trigger_before_an_edge_breaks_loose() {
    use super::triggers::TriggerFeel;
    let cfg = HapticsConfig::default();
    let ski = base_ski(SurfaceKind::WindPack, 0.6);
    let mut s = snap_with_skis(ski, ski, 14.);
    let mut mix = HapticMix::new();
    let bottom = |frame: HapticFrame, i: usize| match frame.triggers[i] {
        TriggerFeel::Firm([_, bottom]) => bottom,
        other => panic!("{other:?}"),
    };
    let idle = mix.step(&s, 1. / 60., &cfg, Some(1.));
    for i in 0..2 {
        s.skis = [ski; 2];
        s.skis[i].side_force = 420.;
        let mut loaded = idle;
        for _ in 0..15 {
            loaded = mix.step(&s, 1. / 60., &cfg, Some(1.));
        }
        assert!(bottom(loaded, i) > bottom(idle, i) + 0.05);
        let sides = [loaded.left, loaded.right];
        assert!(sides[i].low > sides[1 - i].low + 0.12);
    }
}

#[test]
fn a_sliding_powder_ski_does_not_make_a_planted_ice_ski_chatter() {
    let mut powder = base_ski(SurfaceKind::Powder, 0.1);
    powder.slip_speed = 6.;
    let ice = base_ski(SurfaceKind::Ice, 1.);
    let snap = snap_with_skis(ice, powder, 10.);
    let frame = HapticMix::new().step(&snap, 1. / 60., &HapticsConfig::default(), Some(1.));
    assert!(matches!(
        frame.triggers[0],
        super::triggers::TriggerFeel::Firm(_)
    ));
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

#[test]
fn leaning_into_a_turn_loads_the_outside_hand() {
    use firn_sim::{
        input::InputFrame,
        sim::{Setup, Sim, Spawn},
        snow::SnowPreset,
        test_hill::Plane,
    };
    let cfg = HapticsConfig::from_ron(super::DEFAULT_HAPTICS_RON).unwrap();
    let hill = Plane::preset(18., SnowPreset::FirmGroomed);
    let [left, right] = [-1., 1.].map(|side| {
        let mut sim = Sim::new(
            &hill,
            Spawn {
                heading: DVec3::Z,
                speed: 14.,
                ..Spawn::default()
            },
            Setup::default(),
        );
        let mut mix = HapticMix::new();
        let mut total = [0.; 2];
        let mut resistance = [0.; 2];
        for tick in 0..1800 {
            let input = InputFrame::default().with_body(0., if tick < 500 { 0. } else { side });
            sim.step(&hill, &input);
            if tick % 16 == 0 {
                let frame = mix.step(sim.snapshot(), 0.016, &cfg, Some(1.));
                if tick >= 800 {
                    for (i, hand) in [frame.left, frame.right].into_iter().enumerate() {
                        total[i] += hand.low;
                        if let super::triggers::TriggerFeel::Firm([_, bottom]) = frame.triggers[i] {
                            resistance[i] += bottom;
                        }
                    }
                }
            }
        }
        let outside = usize::from(side < 0.);
        assert!(total[outside] > 2. * total[1 - outside], "{total:?}");
        resistance
    });
    // The brake starts stiffer, so compare each finger across both turns.
    assert!(
        left[1] > right[1] && right[0] > left[0],
        "{left:?} {right:?}"
    );
}
