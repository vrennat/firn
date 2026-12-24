//! The game: window, renderer, character, camera, sound, input and menus.
//! See `SPEC.md` sections 10 to 14.

pub mod audio;
pub mod character;
pub mod haptics;
pub mod mesh;
pub mod replay;

pub use firn_sim;
pub use firn_world;
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
mod controls;
mod game;
mod render;
mod ride;
mod shell;
mod ui;

#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut rest = args.as_slice();
    let drop = match rest {
        [f, tail @ ..] if f == "--test-hill" => {
            rest = tail;
            Some(6)
        }
        [f, n, tail @ ..] if f == "--drop" => {
            rest = tail;
            Some(
                n.parse::<usize>()
                    .ok()
                    .filter(|i| (1..=6).contains(i))
                    .ok_or("expected drop 1..6")?
                    - 1,
            )
        }
        _ => None,
    };
    match rest {
        [] => shell::run(None, drop),
        [flag, n] if flag == "--smoke" => shell::run(
            Some(
                n.parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.)
                    .ok_or("invalid duration")?,
            ),
            drop,
        ),
        [flag, name, rest @ ..] if flag == "--capture" => {
            pollster::block_on(capture::run(name, rest))
        }
        [flag, name, rest @ ..] if flag == "--scenario" => match name.as_str() {
            "shell" => pollster::block_on(shell::run_scenario_shell(rest)),
            other => Err(format!("unknown scenario: {other}")),
        },
        _ => Err(
            "expected --smoke seconds, --capture scene --out dir, or --scenario shell [--out dir] [--size WxH] [--scale S]"
                .into(),
        ),
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod web_runtime {
    use crate::haptics::{HapticFrame, HapticsSink};
    use firn_sim::input::{Buttons, InputFrame};
    use firn_sim::sim::{Recording, Setup, Sim, Spawn};
    use firn_sim::ski::SkiPreset;
    use firn_sim::skier::Assist;
    use firn_sim::snapshot::{SkierMode, Snapshot};
    use firn_sim::snow::SnowPreset;
    use firn_sim::test_hill::{Lane, Plane, TestHill};
    use glam::DVec3;
    use std::cell::RefCell;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = "
export function js_notify_progress(fraction, stage, screen) {
  if (typeof globalThis !== 'undefined' && typeof globalThis.__firnOnProgress === 'function') {
    globalThis.__firnOnProgress(fraction, stage, screen);
  }
}
export function js_report_error(message) {
  if (typeof globalThis !== 'undefined' && typeof globalThis.__firnOnError === 'function') {
    globalThis.__firnOnError(message);
  }
}
export function js_now_ms() {
  if (typeof performance !== 'undefined' && typeof performance.now === 'function') {
    return performance.now();
  }
  return Date.now();
}
export function js_gamepad_rumble(strong, weak, duration_ms) {
  if (typeof navigator === 'undefined' || typeof navigator.getGamepads !== 'function') return false;
  let acted = false;
  try {
    const pads = navigator.getGamepads();
    for (let i = 0; i < pads.length; i++) {
      const gp = pads[i];
      if (!gp || !gp.connected) continue;
      const act = gp.vibrationActuator;
      if (!act) continue;
      if (typeof act.playEffect === 'function') {
        act.playEffect('dual-rumble', {
          startDelay: 0,
          duration: duration_ms,
          strongMagnitude: Math.max(0, Math.min(1, strong)),
          weakMagnitude: Math.max(0, Math.min(1, weak)),
        }).catch(() => {});
        acted = true;
      } else if (typeof act.pulse === 'function') {
        const mag = Math.max(strong, weak);
        act.pulse(Math.max(0, Math.min(1, mag)), duration_ms).catch(() => {});
        acted = true;
      }
    }
  } catch (_) {}
  return acted;
}
export function js_gamepad_stop() {
  if (typeof navigator === 'undefined' || typeof navigator.getGamepads !== 'function') return;
  try {
    const pads = navigator.getGamepads();
    for (let i = 0; i < pads.length; i++) {
      const gp = pads[i];
      if (!gp || !gp.connected || !gp.vibrationActuator) continue;
      const act = gp.vibrationActuator;
      if (typeof act.reset === 'function') {
        act.reset().catch(() => {});
      } else if (typeof act.playEffect === 'function') {
        act.playEffect('dual-rumble', { startDelay: 0, duration: 0, strongMagnitude: 0, weakMagnitude: 0 }).catch(() => {});
      }
    }
  } catch (_) {}
}
export function js_has_rumble_gamepad() {
  if (typeof navigator === 'undefined' || typeof navigator.getGamepads !== 'function') return false;
  try {
    const pads = navigator.getGamepads();
    for (let i = 0; i < pads.length; i++) {
      const gp = pads[i];
      if (gp && gp.connected && gp.vibrationActuator) return true;
    }
  } catch (_) {}
  return false;
}
")]
    extern "C" {
        fn js_notify_progress(fraction: f32, stage: &str, screen: &str);
        fn js_report_error(message: &str);
        fn js_now_ms() -> f64;
        fn js_gamepad_rumble(strong: f64, weak: f64, duration_ms: f64) -> bool;
        fn js_gamepad_stop();
        fn js_has_rumble_gamepad() -> bool;
    }

    pub fn notify_progress(fraction: f32, stage: &str, screen: &str) {
        js_notify_progress(fraction, stage, screen);
    }

    pub fn report_error(message: &str) {
        js_report_error(message);
    }

    /// Browser Gamepad API haptics sink driving `vibrationActuator.playEffect("dual-rumble")`.
    pub struct WebGamepadSink {
        connected: bool,
        last_sent_ms: f64,
        was_active: bool,
    }

    impl WebGamepadSink {
        pub fn new() -> Self {
            Self {
                connected: false,
                last_sent_ms: 0.0,
                was_active: false,
            }
        }
    }

    impl HapticsSink for WebGamepadSink {
        fn set(&mut self, frame: HapticFrame) {
            let strong = f64::from(frame.left.low.max(frame.right.low));
            let weak = f64::from(frame.left.high.max(frame.right.high));
            if strong < 0.01 && weak < 0.01 {
                if self.was_active {
                    self.stop();
                }
                return;
            }
            let now = js_now_ms();
            // Refresh actuator every ~45 ms with an 80 ms envelope to avoid flooding promises.
            if now - self.last_sent_ms < 45.0 && self.was_active {
                return;
            }
            self.last_sent_ms = now;
            self.connected = js_gamepad_rumble(strong, weak, 80.0);
            self.was_active = self.connected;
        }

        fn stop(&mut self) {
            if self.was_active {
                js_gamepad_stop();
                self.was_active = false;
            }
        }

        fn on_resume(&mut self) {
            self.connected = js_has_rumble_gamepad();
        }

        fn poll(&mut self) {
            self.connected = js_has_rumble_gamepad();
        }

        fn is_connected(&self) -> bool {
            self.connected
        }

        fn backend_name(&self) -> &'static str {
            "web-gamepad"
        }
    }

    #[derive(Default)]
    struct WebTelemetry {
        screen: String,
        frames_total: u64,
        ski_frames: u64,
        sim_ms: Vec<f64>,
        frame_ms: Vec<f64>,
        draw_ms: Vec<f64>,
        last_tick: u64,
        last_speed: f64,
        last_com: [f64; 3],
        last_mode: String,
        audio_active: bool,
    }

    thread_local! {
        static TELEMETRY: RefCell<WebTelemetry> = RefCell::new(WebTelemetry::default());
    }

    pub fn record_frame(
        screen: &str,
        sim_ms: f64,
        draw_ms: f64,
        frame_ms: f64,
        snap: &Snapshot,
        audio_active: bool,
    ) {
        TELEMETRY.with(|cell| {
            let mut t = cell.borrow_mut();
            t.screen.clear();
            t.screen.push_str(screen);
            t.frames_total += 1;
            if screen == "Skiing" {
                t.ski_frames += 1;
                if t.sim_ms.len() < 4000 {
                    t.sim_ms.push(sim_ms);
                }
            }
            if screen != "Loading" && t.frame_ms.len() < 4000 {
                t.frame_ms.push(frame_ms);
                t.draw_ms.push(draw_ms);
            }
            t.last_tick = snap.tick;
            t.last_speed = snap.velocity.length();
            t.last_com = [snap.com.x, snap.com.y, snap.com.z];
            t.last_mode = format!("{:?}", snap.mode);
            t.audio_active = audio_active;
        });
    }

    fn stats_json(vals: &[f64]) -> String {
        if vals.is_empty() {
            return "{\"n\":0,\"p50\":0,\"p95\":0,\"p99\":0,\"max\":0,\"mean\":0}".into();
        }
        let mut sorted = vals.to_vec();
        sorted.sort_by(f64::total_cmp);
        let pct = |p: f64| {
            let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
            sorted[idx.min(sorted.len() - 1)]
        };
        let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
        format!(
            "{{\"n\":{},\"p50\":{:.4},\"p95\":{:.4},\"p99\":{:.4},\"max\":{:.4},\"mean\":{:.4}}}",
            sorted.len(),
            pct(0.50),
            pct(0.95),
            pct(0.99),
            sorted[sorted.len() - 1],
            mean
        )
    }

    /// Launches the interactive WebGPU game loop on `#firn-canvas`.
    #[wasm_bindgen]
    pub fn launch_game() -> Result<(), JsValue> {
        crate::shell::run(None, None).map_err(|e| JsValue::from_str(&e))
    }

    /// Supplies pre-built `world.bin` bytes fetched & decompressed by `worker.js`.
    #[wasm_bindgen]
    pub fn provide_world_bytes(bytes: Vec<u8>) {
        crate::game::loader::provide_world_bytes(bytes);
    }

    /// Updates download progress shown on the in-game loading bar.
    #[wasm_bindgen]
    pub fn set_world_download_progress(fraction: f32, stage: String) {
        crate::game::loader::set_download_progress(fraction, stage);
    }

    /// Reports a fatal mountain download error to the loader.
    #[wasm_bindgen]
    pub fn set_world_download_error(err: String) {
        crate::game::loader::set_download_error(err);
    }

    /// Returns JSON telemetry for live frame/sim timings and skier state.
    #[wasm_bindgen]
    pub fn get_web_telemetry() -> String {
        TELEMETRY.with(|cell| {
            let t = cell.borrow();
            format!(
                "{{\"screen\":\"{}\",\"frames_total\":{},\"ski_frames\":{},\"tick\":{},\"speed\":{:.4},\"com\":[{:.3},{:.3},{:.3}],\"mode\":\"{}\",\"audio_active\":{},\"sim_ms\":{},\"draw_ms\":{},\"frame_ms\":{}}}",
                t.screen,
                t.frames_total,
                t.ski_frames,
                t.last_tick,
                t.last_speed,
                t.last_com[0],
                t.last_com[1],
                t.last_com[2],
                t.last_mode,
                t.audio_active,
                stats_json(&t.sim_ms),
                stats_json(&t.draw_ms),
                stats_json(&t.frame_ms),
            )
        })
    }

    /// Resets rolling browser frame and simulation timing samples.
    #[wasm_bindgen]
    pub fn reset_web_telemetry() {
        TELEMETRY.with(|cell| {
            let mut t = cell.borrow_mut();
            t.sim_ms.clear();
            t.draw_ms.clear();
            t.frame_ms.clear();
        });
    }

    // ---- Determinism verification (SPEC section 5.4, Stage 12) ----
    // Identical recording and FNV-1a full-snapshot checksum to `xtask/src/web.rs`.

    fn build_determinism_recording(seconds: u32) -> Recording {
        let spawn = Spawn {
            x: Lane::Groomed.centre(),
            z: 35.0,
            heading: DVec3::Z,
            speed: 8.0,
        };
        let setup = Setup {
            ski: SkiPreset::AllMountain,
            assist: Assist::SkilledLegs,
            wind: DVec3::new(-1.5, 0.0, 0.8),
            seed: 2026,
            ..Setup::default()
        };
        let mut rec = Recording::new(spawn, setup);
        let total_ticks = seconds as usize * 1000;
        for tick in 0..total_ticks {
            let t = tick as f64 * 1e-3;
            let steer = if t < 1.0 {
                0.0
            } else {
                firn_sim::math::sin((t - 1.0) * 1.15) * 0.45 + firn_sim::math::sin(t * 0.37) * 0.15
            };
            let stance = 0.10 * firn_sim::math::cos(t * 0.8);
            let right = (0.20 + 0.25 * firn_sim::math::fabs(steer)).clamp(0.0, 0.8);
            let left = if ((tick / 4000) % 5) == 4 && (tick % 4000) < 350 {
                0.6
            } else {
                0.0
            };
            let buttons = if tick == 200 {
                Buttons::POLE_PUSH
            } else {
                Buttons::default()
            };
            rec.push(InputFrame::from_axes(steer, stance, right, left, buttons));
        }
        rec
    }

    fn fnv_u64(hash: &mut u64, v: u64) {
        for b in v.to_le_bytes() {
            *hash ^= u64::from(b);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn fnv_f64(hash: &mut u64, v: f64) {
        fnv_u64(hash, v.to_bits());
    }

    fn fnv_vec3(hash: &mut u64, v: DVec3) {
        fnv_f64(hash, v.x);
        fnv_f64(hash, v.y);
        fnv_f64(hash, v.z);
    }

    fn fnv_pose(hash: &mut u64, p: &firn_sim::math::Pose) {
        fnv_vec3(hash, p.p);
        fnv_f64(hash, p.q.x);
        fnv_f64(hash, p.q.y);
        fnv_f64(hash, p.q.z);
        fnv_f64(hash, p.q.w);
    }

    fn snapshot_checksum(s: &Snapshot) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        fnv_u64(&mut h, s.tick);
        fnv_f64(&mut h, s.time);
        fnv_u64(
            &mut h,
            match s.mode {
                SkierMode::Skiing => 0,
                SkierMode::Airborne => 1,
                SkierMode::Crashed => 2,
            },
        );
        fnv_pose(&mut h, &s.pelvis);
        fnv_pose(&mut h, &s.upper);
        for b in &s.boots {
            fnv_pose(&mut h, b);
        }
        for k in &s.skis {
            fnv_pose(&mut h, &k.pose);
            for n in &k.nodes {
                fnv_f64(&mut h, n.s);
                fnv_f64(&mut h, n.height);
                fnv_f64(&mut h, n.twist);
            }
            fnv_u64(&mut h, u64::from(k.attached));
            fnv_f64(&mut h, k.edge_angle);
            fnv_f64(&mut h, k.load);
            fnv_f64(&mut h, k.side_force);
            fnv_f64(&mut h, k.slip_speed);
            fnv_f64(&mut h, k.slip_angle);
            fnv_f64(&mut h, k.sinkage);
            fnv_f64(&mut h, k.grip_used);
            fnv_f64(&mut h, k.spray_rate);
            fnv_u64(&mut h, k.surface as u64);
            fnv_f64(&mut h, k.hardness);
        }
        for r in &s.ragdoll {
            fnv_pose(&mut h, r);
        }
        fnv_vec3(&mut h, s.com);
        fnv_vec3(&mut h, s.velocity);
        fnv_f64(&mut h, s.control.edge_target);
        fnv_f64(&mut h, s.control.stance);
        fnv_f64(&mut h, s.control.leg_extension[0]);
        fnv_f64(&mut h, s.control.leg_extension[1]);
        fnv_f64(&mut h, s.control.effort);
        fnv_f64(&mut h, s.control.tuck);
        fnv_f64(&mut h, s.control.assist_power);
        h
    }

    fn replay_recording_json(rec: &Recording) -> String {
        let hill = TestHill::default();
        let mut sim = Sim::new(&hill, rec.spawn, rec.setup);
        let mut rows = Vec::new();
        let mut total_ticks = 0usize;
        for (i, inp) in rec.ticks().enumerate() {
            sim.step(&hill, &inp);
            total_ticks = i + 1;
            if total_ticks.is_multiple_of(1000) {
                let s = sim.snapshot();
                let sec = total_ticks / 1000;
                let hash = snapshot_checksum(s);
                rows.push(format!(
                    "{{\"sec\":{sec},\"tick\":{},\"hash\":\"{hash:016x}\",\"com\":[{:.9},{:.9},{:.9}],\"speed\":{:.9},\"mode\":\"{:?}\"}}",
                    s.tick,
                    s.com.x,
                    s.com.y,
                    s.com.z,
                    s.velocity.length(),
                    s.mode
                ));
            }
        }
        format!(
            "{{\"platform\":\"wasm32\",\"seconds\":{},\"checksums\":[{}]}}",
            total_ticks / 1000,
            rows.join(",")
        )
    }

    /// Replays the standard deterministic recording for `seconds` (at least 60 s)
    /// and returns per-second full-state checksums as JSON.
    #[wasm_bindgen]
    pub fn replay_determinism_default(seconds: u32) -> String {
        let rec = build_determinism_recording(seconds.max(1));
        replay_recording_json(&rec)
    }

    /// Replays an arbitrary RON-encoded `firn_sim::sim::Recording` on `TestHill`
    /// and returns per-second full-state checksums as JSON.
    #[wasm_bindgen]
    pub fn replay_determinism_ron(recording_ron: &str) -> Result<String, JsValue> {
        let rec: Recording = ron::from_str(recording_ron)
            .map_err(|e| JsValue::from_str(&format!("invalid recording RON: {e}")))?;
        Ok(replay_recording_json(&rec))
    }

    /// Benchmarks simulation time per 60 fps frame over `frames` frames (target >= 3000)
    /// on firm groomed snow and deep powder, returning p50/p95/p99 JSON.
    #[wasm_bindgen]
    pub fn bench_sim_frames(frames: u32) -> String {
        let n_frames = frames.max(60) as usize;
        let run_case = |snow: SnowPreset, ski: SkiPreset, slope_deg: f64, speed: f64| -> String {
            let hill = Plane::preset(slope_deg, snow);
            let spawn = Spawn {
                x: 0.0,
                z: 0.0,
                heading: DVec3::Z,
                speed,
            };
            let setup = Setup {
                ski,
                seed: 42,
                ..Setup::default()
            };
            let mut sim = Sim::new(&hill, spawn, setup);
            // Warm up 120 frames (~2 s) so caches and JIT tiers stabilize.
            for f in 0..120usize {
                let steer = firn_sim::math::sin(f as f64 * 0.05) * 0.45;
                let inp = InputFrame::from_axes(steer, 0.05, 0.25, 0.0, Buttons::default());
                for _ in 0..16 {
                    sim.step(&hill, &inp);
                }
            }
            sim.restart(&hill, spawn);

            let mut frame_ms = Vec::with_capacity(n_frames);
            let mut total_ticks = 0usize;
            let mut rem = 0.0f64;
            for f in 0..n_frames {
                rem += 1000.0 / 60.0;
                let ticks = rem.floor() as usize;
                rem -= ticks as f64;
                let steer = firn_sim::math::sin(f as f64 * 0.04) * 0.45;
                let inp = InputFrame::from_axes(steer, 0.05, 0.25, 0.0, Buttons::default());
                let t0 = js_now_ms();
                for _ in 0..ticks {
                    sim.step(&hill, &inp);
                }
                let elapsed = js_now_ms() - t0;
                frame_ms.push(elapsed);
                total_ticks += ticks;
                if sim.fall().is_some() {
                    sim.restart(&hill, spawn);
                }
            }
            format!(
                "{{\"frames\":{n_frames},\"ticks\":{total_ticks},\"frame_ms\":{}}}",
                stats_json(&frame_ms)
            )
        };

        let firm = run_case(SnowPreset::FirmGroomed, SkiPreset::AllMountain, 18.0, 14.0);
        let powder = run_case(SnowPreset::ColdPowder, SkiPreset::Powder, 25.0, 11.0);
        format!("{{\"firm_carve\":{firm},\"deep_powder\":{powder}}}")
    }
}

mod clip;
mod grooves;
mod impostors;
pub mod light;
mod models;
mod objects;
#[cfg(not(target_arch = "wasm32"))]
mod panel;
mod particles;
mod post;
mod powder;
mod range;
mod settings;
mod timing;
