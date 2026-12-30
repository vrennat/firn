use crate::settings::SkiControls;
use firn_sim::math::Pose;
use firn_sim::snapshot::{SimEvent, SkiSnap, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use glam::{DQuat, DVec3};

use super::config::HapticsConfig;
use super::mix::{HapticFrame, HapticMix};
use super::sink::{HapticsController, HapticsSink};
use super::triggers::TriggerFeel;

#[test]
fn a_light_ski_rolls_through_the_transfer_without_switching_off() {
    use TriggerFeel::*;
    let cfg = HapticsConfig::default();
    for hz in [30, 60, 120, 240] {
        let mut mixer = HapticMix::new();
        mixer.set_triggers(true, 1.);
        let ice = base_ski(SurfaceKind::Ice, 0.98);
        let mut s = snap_with_skis(ice, ice, 19.6);
        let mut read = |newtons| {
            s.skis[1].load = newtons;
            mixer.step(&s, 1. / hz as f32, &cfg, Some(0.85)).triggers
        };
        // The inside boot is still resting on the snow. A brief dip
        // below 25 N should not reset the filtered pull in that hand.
        for _ in 0..hz / 2 {
            read(300.);
        }
        let last = read(82.);
        let next = read(16.);
        assert_eq!(last[0], next[0]);
        let (Firm(a), Firm(b)) = (last[1], next[1]) else {
            panic!("{hz} Hz: {last:?} -> {next:?}");
        };
        assert!(
            a[1] >= b[1] && a[1] - b[1] <= 0.101,
            "{hz} Hz: {last:?} -> {next:?}"
        );
        // Lose contact entirely, and resistance must release immediately.
        assert_eq!(read(0.)[1], Loose);
        for _ in 0..hz {
            assert_eq!(read(7.)[1], Loose);
        }
    }
}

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
fn rock_contact_rumbles_in_the_loaded_boot_without_slip() {
    let cfg = HapticsConfig::default();
    let rock = base_ski(SurfaceKind::Rock, 1.);
    let ice = base_ski(SurfaceKind::Ice, 1.);
    let mut snap = snap_with_skis(rock, ice, 25.);
    let read = |snap: &Snapshot| HapticMix::new().step(snap, 1. / 60., &cfg, Some(1.));
    let loaded = read(&snap);
    assert!(loaded.left.low > 0.08 && loaded.left.high > 0.12);
    assert_eq!(loaded.right, super::mix::SideRumble::ZERO);

    snap.skis[0].load = 80.;
    let light = read(&snap);
    assert!(light.left.high > 0. && light.left.high < loaded.left.high);
    snap.skis[0].load = 0.;
    assert_eq!(read(&snap).left, super::mix::SideRumble::ZERO);
    snap.skis[0] = rock;
    snap.velocity = DVec3::ZERO;
    assert_eq!(read(&snap).left, super::mix::SideRumble::ZERO);
    snap.velocity = 25. * DVec3::Z;
    snap.mode = SkierMode::Airborne;
    assert!(read(&snap).is_silent());
}

#[test]
fn a_rut_pulls_only_the_loaded_finger_then_lets_go() {
    let cfg = HapticsConfig::default();
    let snow = base_ski(SurfaceKind::Powder, 0.2);
    let mut snap = snap_with_skis(snow, snow, 16.);
    for hz in [30, 60, 120] {
        for ski in 0..2 {
            let mut mix = HapticMix::new();
            mix.set_triggers(true, 1.);
            let mut sample = |s: &Snapshot| mix.step(s, 1. / hz as f32, &cfg, Some(1.));
            for _ in 0..hz {
                sample(&snap);
            }
            let before = sample(&snap);
            snap.events.push(SimEvent::TrackCatch {
                ski,
                strength: 0.85,
            });
            let hit = sample(&snap);
            let low = [hit.left.low, hit.right.low];
            assert!(low[ski] > low[1 - ski] + 0.18);
            assert_eq!(hit.triggers[1 - ski], before.triggers[1 - ski]);
            let [a, b] = hit.triggers.map(|x| match x {
                TriggerFeel::Firm(p) => p[1],
                _ => panic!("missing contact"),
            });
            assert!([a, b][ski] > [a, b][1 - ski] + 0.16);
            snap.events.clear();
            for _ in 0..hz / 8 {
                sample(&snap);
            }
            let after = sample(&snap);
            assert_eq!(after.triggers, before.triggers);
            assert!((after.left.low - after.right.low).abs() < 0.01);
        }
    }
}

#[test]
fn packed_snow_skids_add_texture_without_changing_the_load_signal() {
    let cfg = HapticsConfig::default();
    for hz in [30, 60, 120, 240] {
        let mut mix = HapticMix::new();
        let mut ski = base_ski(SurfaceKind::Powder, 0.52);
        ski.side_force = 240.;
        let mut s = snap_with_skis(ski, ski, 18.);
        s.skis[1].slip_speed = -1.4;
        let mut frame = HapticFrame::ZERO;
        for _ in 0..hz / 2 {
            frame = mix.step(&s, 1. / hz as f32, &cfg, Some(0.85));
        }
        assert!(
            frame.right.high > frame.left.high + 0.035,
            "{hz} Hz: {frame:?}"
        );
        assert!((frame.left.low - frame.right.low).abs() < 0.001);
    }
}

#[test]
fn each_trigger_reports_support_bite_washout_and_release() {
    use TriggerFeel::*;
    let cfg = HapticsConfig::default();
    let firm = |feel| match feel {
        Firm(pair) => pair,
        _ => panic!("expected support, got {feel:?}"),
    };
    for hz in [30, 60, 120] {
        let mut mix = HapticMix::new();
        mix.set_triggers(true, 1.);
        let mut step = |s: &Snapshot| mix.step(s, 1. / hz as f32, &cfg, Some(1.)).triggers;
        let ice = base_ski(SurfaceKind::Ice, 0.98);
        let mut s = snap_with_skis(ice, ice, 15.);
        s.skis[0].load = 140.;
        for _ in 0..hz / 2 {
            step(&s);
        }
        let load = step(&s);
        assert!(firm(load[0])[1] + 0.3 < firm(load[1])[1]);
        s.skis[1].side_force = 230.;
        s.skis[1].grip_used = 0.98;
        for _ in 0..hz / 4 {
            step(&s);
        }
        let warning = step(&s);
        assert_eq!(warning[0], load[0]);
        assert!(firm(warning[1])[0] > firm(load[1])[0] + 0.15);
        for (slip, buzz) in [(2.8, false), (-3.1, true), (2.5, true), (1.8, false)] {
            s.skis[1].slip_speed = slip;
            let felt = step(&s);
            assert_eq!(felt[0], load[0]);
            assert_eq!(matches!(felt[1], Shake(..)), buzz);
        }
        s.skis[1].load = 0.;
        assert_eq!(step(&s), [load[0], Loose]);
        s.skis.swap(0, 1);
        s.skis[1].slip_speed = 5.;
        assert!(matches!(step(&s), [Loose, Shake(..)]));
        s.skis[1].attached = false;
        assert_eq!(step(&s), [Loose; 2]);
        s.skis = [ice; 2];
        for _ in 0..hz / 3 {
            step(&s);
        }
        s.events.push(SimEvent::CrustBreak { ski: 0 });
        let crust = step(&s);
        assert!(firm(crust[0])[0] > firm(crust[1])[0] + 0.25);
        s.events.clear();
        for _ in 0..hz / 8 {
            step(&s);
        }
        let after = step(&s);
        assert_eq!(after[0], after[1]);
        s.skis[0].hardness = 0.08;
        s.skis[0].slip_speed = 5.;
        s.skis[0].sinkage = 0.2;
        for _ in 0..hz / 3 {
            step(&s);
        }
        let powder = step(&s);
        assert!(firm(powder[0])[1] + 0.14 < firm(powder[1])[1]);
        s.grind.on = true;
        s.grind.load = [0., 600.];
        assert!(matches!(step(&s), [Loose, Firm(_)]));
        s.grind.on = false;
        for mode in [SkierMode::Airborne, SkierMode::Crashed] {
            s.mode = mode;
            assert_eq!(step(&s), [Loose; 2]);
        }
    }
}

#[test]
fn trigger_comfort_and_layout_survive_pause_focus_and_hotplug() {
    use TriggerFeel::*;
    let fake = FakeHapticDevice {
        connected: true,
        ..Default::default()
    };
    let mut ctrl = HapticsController::new(fake, HapticsConfig::default());
    let mut ice = base_ski(SurfaceKind::Ice, 0.98);
    ice.slip_speed = 4.;
    let s = snap_with_skis(SkiSnap::default(), ice, 18.);
    let active = |c: &mut HapticsController<FakeHapticDevice>| {
        assert!(matches!(c.update(&s, 0.02).triggers, [Loose, Shake(..)]));
    };
    for layout in [SkiControls::Classic, SkiControls::TwoFeet] {
        ctrl.set_triggers(layout, false, 1.);
        assert!(matches!(
            ctrl.update(&s, 0.02).triggers,
            [Shake(..), Firm(_)]
        ));
    }
    ctrl.set_triggers(SkiControls::TriggerTurns, false, 1.);
    assert!(matches!(ctrl.update(&s, 0.02).triggers, [Shake(..), Loose]));
    ctrl.set_triggers(SkiControls::TriggerTurns, true, 1.);
    active(&mut ctrl);
    ctrl.set_focused(false);
    assert!(ctrl.sink().last_sent.is_silent());
    ctrl.set_focused(true);
    active(&mut ctrl);
    ctrl.set_paused(true);
    assert!(ctrl.sink().last_sent.is_silent());
    ctrl.set_paused(false);
    active(&mut ctrl);
    ctrl.sink_mut().connected = false;
    assert!(ctrl.update(&s, 0.02).is_silent());
    ctrl.sink_mut().connected = true;
    active(&mut ctrl);
    ctrl.set_triggers(SkiControls::TwoFeet, false, 0.);
    let grip = ctrl.update(&s, 0.02);
    assert_eq!(grip.triggers, [Loose; 2]);
    assert!(grip.mean() > 0.);
    ctrl.set_paused(true);
    ctrl.set_paused(false);
    assert_eq!(ctrl.update(&s, 0.02).triggers, [Loose; 2]);
    ctrl.set_triggers(SkiControls::Classic, false, 1.);
    assert!(matches!(
        ctrl.update(&s, 0.02).triggers,
        [Shake(..), Firm(_)]
    ));
    ctrl.set_triggers(SkiControls::TriggerTurns, true, 1.);
    ctrl.set_strength(0.);
    assert!(ctrl.sink().last_sent.is_silent());
    ctrl.set_strength(0.5);
    active(&mut ctrl);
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_carve_cannot_keep_buzzing_through_pause_map_and_title() {
    use crate::game::{GameSession, Screen, UiCommand};
    use crate::settings::UserSettings;
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(UiCommand::DropTestHill);
    assert!(game.wants_active_haptics());
    let mut ctrl = HapticsController::new(
        FakeHapticDevice {
            connected: true,
            ..Default::default()
        },
        HapticsConfig::default(),
    );
    ctrl.set_triggers(SkiControls::TwoFeet, false, 1.);
    let ski = base_ski(SurfaceKind::Ice, 0.96);
    let mut s = snap_with_skis(ski, ski, 20.);
    s.skis[1].slip_speed = 5.;
    for _ in 0..30 {
        ctrl.update(&s, 1. / 60.);
    }
    assert!(!ctrl.sink().last_sent.is_silent());
    let count = ctrl.sink().set_count;
    for (command, screen) in [
        (UiCommand::Pause, Screen::Pause),
        (UiCommand::EnterMountainMap, Screen::MountainMap),
        (UiCommand::Back, Screen::Pause),
        (UiCommand::QuitToTitle, Screen::Title),
    ] {
        game.apply_command(command);
        assert_eq!(game.screen, screen);
        ctrl.set_paused(!game.wants_active_haptics());
        for _ in 0..60 {
            // Even a stale snapshot with chatter should never restart a motor.
            ctrl.update(&s, 1. / 60.);
            assert!(ctrl.sink().last_sent.is_silent());
        }
        assert_eq!(ctrl.sink().set_count, count);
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

#[test]
fn glide_along_the_groomer_is_quiet_until_the_skis_cross_the_ribs() {
    let cfg = HapticsConfig::from_ron(super::DEFAULT_HAPTICS_RON).unwrap();
    for hz in [30, 60, 120, 240] {
        let mut mix = HapticMix::new();
        let dt = 1. / hz as f32;
        let mut ski = base_ski(SurfaceKind::Groomed, 0.55);
        ski.load = 420.;
        ski.edge_angle = 0.;
        ski.slip_speed = 0.12;
        ski.side_force = 2.;
        let straight = snap_with_skis(ski, ski, 23.);
        let mut peak = 0_f32;
        for _ in 0..hz {
            let f = mix.step(&straight, dt, &cfg, None);
            peak = peak.max(f.left.high).max(f.right.high);
        }
        assert!(peak < 0.005, "{hz} Hz straight glide reached {peak}");
        ski.slip_speed = 1.6;
        let across = snap_with_skis(ski, ski, 23.);
        let mut peak = 0_f32;
        for _ in 0..hz {
            let f = mix.step(&across, dt, &cfg, None);
            peak = peak.max(f.left.high).max(f.right.high);
        }
        assert!(peak > 0.02, "{hz} Hz crossing the ribs reached only {peak}");
        for _ in 0..hz / 2 {
            mix.step(&straight, dt, &cfg, None);
        }
        let f = mix.step(&straight, dt, &cfg, None);
        assert!(f.left.high < 0.005 && f.right.high < 0.005);
    }
}
