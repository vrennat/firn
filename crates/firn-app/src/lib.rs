//! The game: window, renderer, character, camera, sound, input and menus.
//! See `SPEC.md` sections 10 to 14.

pub mod audio;
mod character;
mod haptics;
mod mesh;
mod replay;

pub use firn_sim;
pub use firn_world;
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod capture;
#[cfg(not(target_arch = "wasm32"))]
mod clips;
mod controls;
mod finishes;
mod flags;
mod game;
mod gates;
mod groundwork;
mod photos;
mod render;
#[cfg(test)]
const SHADERS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/shader_inventory.rs"));
#[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
mod rhythm;
mod ride;
mod shell;
mod ui;
mod version;

/// A drop on the shared mountain or a scene for offline capture.
#[derive(Clone, Debug, Default, PartialEq)]
struct Choice {
    place: Option<String>,
    /// Counted from 0.
    drop: Option<usize>,
    /// Skiing with somebody on the same network.
    way: Option<net::Way>,
    /// Explicitly supplied local music for one solo descent.
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    track: Option<std::path::PathBuf>,
}

impl Choice {
    /// Reads location and multiplayer options and returns what follows.
    /// A native rhythm build also accepts one `--rhythm FILE` for solo play.
    #[cfg(not(target_arch = "wasm32"))]
    fn parse(args: &[String]) -> Result<(Self, &[String]), String> {
        let mut choice = Self::default();
        let mut rest = args;
        loop {
            match rest {
                #[cfg(feature = "rhythm")]
                [flag, args @ ..] if flag == "--rhythm" => {
                    let Some((file, tail)) = args.split_first().filter(|(file, _)| {
                        choice.track.is_none() && !file.is_empty() && !file.starts_with("--")
                    }) else {
                        return Err("Choose one local audio file for Afterglow.".into());
                    };
                    choice.track = Some(file.into());
                    rest = tail;
                }
                [flag, tail @ ..] if flag == "--test-hill" => {
                    choice.place = Some(settings::TEST_HILL.into());
                    rest = tail;
                }
                [flag, id, tail @ ..] if flag == "--mountain" => {
                    find_mountain(id)?;
                    choice.place = Some(id.clone());
                    rest = tail;
                }
                [flag, ..]
                    if choice.way.is_some()
                        && matches!(
                            flag.as_str(),
                            "--host" | "--join" | "--tailscale-host" | "--tailscale-join"
                        ) =>
                {
                    return Err("Choose just one host or join option.".into());
                }
                [flag, tail @ ..] if flag == "--tailscale-host" || flag == "--tailscale-join" => {
                    let (address, args) = tail
                        .split_first()
                        .ok_or("Supply your friend’s Tailscale IPv4 address.")?;
                    let role = if flag == "--tailscale-host" {
                        net::Role::Host
                    } else {
                        net::Role::Join
                    };
                    choice.way = Some(net::Way::tailscale(role, address)?);
                    rest = args;
                }
                [flag, tail @ ..] if flag == "--host" => {
                    choice.way = Some(net::Way::Host);
                    rest = tail;
                }
                [flag, address, tail @ ..] if flag == "--join" => {
                    choice.way = Some(net::Way::Join(address.clone()));
                    rest = tail;
                }
                [flag, n, tail @ ..] if flag == "--drop" => {
                    let n = n.parse::<usize>().ok().filter(|n| *n > 0);
                    choice.drop = Some(n.ok_or("drops count from 1")? - 1);
                    rest = tail;
                }
                _ => break,
            }
        }
        #[cfg(feature = "rhythm")]
        if choice.track.is_some()
            && (choice.way.is_some() || rest.first().is_some_and(|arg| arg != "--smoke"))
        {
            return Err("Afterglow needs a solo run.".into());
        }
        // Old runs can still be studied offline. Play, including LAN and
        // windowed smoke tests, always uses the shared mountain.
        let offline = matches!(
            rest.first().map(String::as_str),
            Some("--capture" | "--review")
        );
        let id = choice.place.as_deref().unwrap_or(firn_world::HOME);
        if !offline && id != firn_world::HOME {
            return Err(format!(
                "The playable mountain is Alderhorn. Use --mountain {}.",
                firn_world::HOME
            ));
        }
        if let Some(drop) = choice.drop {
            let drops = firn_world::mountain(id).map_or(1, |m| m.drops.len());
            if drop >= drops {
                return Err(format!("{id} has drops 1 to {drops}"));
            }
        }
        Ok((choice, rest))
    }

    fn apply(&self, settings: &mut settings::UserSettings) {
        // A save from an older build may still name a retired mountain.
        // Switch normally so its pins and the last Alderhorn drop survive.
        let id = self.place.as_deref().unwrap_or(firn_world::HOME);
        if id != settings.place {
            settings.choose_place(id);
        }
        if let Some(drop) = self.drop {
            settings.drop_index = drop;
        } else if self.way.is_some() && id == firn_world::HOME {
            // Host and guest should see each other even with different
            // saved runs. An explicit --drop still wins.
            settings.drop_index = 0;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn find_mountain(id: &str) -> Result<&'static std::sync::Arc<firn_world::Mountain>, String> {
    firn_world::mountain(id)
        .ok_or_else(|| format!("Unknown mountain {id}. Try --mountain {}", firn_world::HOME))
}

// These headless probes are standalone. Do not let another option consume
// one as a file or address, or expose an invitation through the usual CLI.
#[cfg(not(target_arch = "wasm32"))]
fn invite_robot(args: &[String]) -> Result<Option<(net::Role, &str)>, &'static str> {
    let role = |flag: &str| match flag {
        "--robot-invite-host" => Some(net::Role::Host),
        "--robot-invite-join" => Some(net::Role::Join),
        _ => None,
    };
    if let [flag, seconds] = args
        && let Some(side) = role(flag)
        && role(seconds).is_none()
    {
        return Ok(Some((side, seconds)));
    }
    if args.iter().any(|arg| role(arg).is_some()) {
        return Err("An invitation robot takes only a duration in seconds.");
    }
    Ok(None)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> Result<(), String> {
    logbook::install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "grpc")]
    if let [flag, seconds] = args.as_slice()
        && flag == "--robot-mountain"
    {
        return net::robot::mountain::run(seconds);
    }
    if let Some((role, seconds)) = invite_robot(&args)? {
        return net::robot::invite(role, seconds);
    }
    let (choice, rest) = Choice::parse(&args)?;
    match rest {
        [] => shell::run(None, choice),
        [flag, n] if flag == "--smoke" => shell::run(
            Some(
                n.parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.)
                    .ok_or("invalid duration")?,
            ),
            choice,
        ),
        [flag, seconds] if flag == "--robot" => net::robot::run(&choice, seconds),
        [flag, file] if flag == "--review" => runlog::review(file.as_ref()),
        [flag, name, rest @ ..] if flag == "--capture" => {
            let mut options = args[..args.len() - rest.len() - 2].to_vec();
            options.extend_from_slice(rest);
            pollster::block_on(capture::run(name, &options))
        }
        [flag, name, rest @ ..] if flag == "--scenario" => match name.as_str() {
            "shell" => pollster::block_on(shell::run_scenario_shell(rest)),
            other => Err(format!("unknown scenario: {other}")),
        },
        _ => Err(
            "expected --mountain alderhorn, --drop number, --host, --join address, --tailscale-host peer, --tailscale-join peer, --robot seconds, --smoke seconds, --review run.csv, --capture scene --out dir, or --scenario shell [--out dir] [--clip] [--size WxH] [--scale S] [--large] [--settings | --hints | --menus | --overview | --feedback-large]"
                .into(),
        ),
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod web_runtime {
    use firn_sim::input::{Buttons, InputFrame};
    use firn_sim::sim::{Recording, Setup, Sim, Spawn};
    use firn_sim::ski::SkiPreset;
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
export function js_load_world(file) {
  if (typeof globalThis !== 'undefined' && typeof globalThis.__firnLoadWorld === 'function') {
    globalThis.__firnLoadWorld(file);
  }
}
export function js_now_ms() {
  if (typeof performance !== 'undefined' && typeof performance.now === 'function') {
    return performance.now();
  }
  return Date.now();
}
")]
    extern "C" {
        fn js_notify_progress(fraction: f32, stage: &str, screen: &str);
        fn js_report_error(message: &str);
        fn js_load_world(file: &str);
        fn js_now_ms() -> f64;
    }

    pub fn notify_progress(fraction: f32, stage: &str, screen: &str) {
        js_notify_progress(fraction, stage, screen);
    }

    /// Asks the page for a built world. It answers with `provide_world_bytes`.
    pub fn load_world(file: &str) {
        js_load_world(file);
    }

    pub fn report_error(message: &str) {
        js_report_error(message);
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
        crate::shell::run(None, Default::default()).map_err(|e| JsValue::from_str(&e))
    }

    /// Supplies the built world last asked for, fetched & decompressed by `worker.js`.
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

mod bands;
mod branches;
mod clip;
mod clipboard;
mod cuts;
mod dye;
mod fall;
mod grooves;
mod impostors;
mod light;
#[cfg(not(target_arch = "wasm32"))]
mod logbook;
mod materials;
mod models;
#[cfg_attr(
    target_arch = "wasm32",
    expect(dead_code, reason = "no link for browsers yet")
)]
mod net;
mod objects;
mod options;
// Browsers set the pace themselves, and do not say what a frame cost.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod pace;
#[cfg(not(target_arch = "wasm32"))]
mod panel;
mod particles;
mod pipes;
mod poles;
mod post;
mod progression;
mod rails;
mod range;
mod relief;
#[cfg(not(target_arch = "wasm32"))]
mod runlog;
mod scenery;
mod settings;
mod spray;
mod timing;
mod trails;
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
pub mod trouble;
mod wall_tracks;
mod wisps;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    #[test]
    fn start_one_local_rhythm_file_only_in_solo_play() {
        let parse = |args: &str| {
            Choice::parse(
                &args
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            )
            .map(|(choice, _)| choice.track)
        };
        assert_eq!(
            parse("--drop 8 --rhythm ride.mp3").unwrap(),
            Some("ride.mp3".into())
        );
        assert!(parse("--rhythm").is_err());
        assert!(parse("--rhythm --drop 8").is_err());
        assert!(parse("--host --rhythm ride.mp3").is_err());
        assert!(parse("--rhythm ride.mp3 --join local").is_err());
        assert!(parse("--rhythm one.mp3 --rhythm two.mp3").is_err());
        assert!(parse("--rhythm one.mp3 --robot 10").is_err());
    }

    #[test]
    fn retiring_a_mountain_restores_the_players_alderhorn_run() {
        let mut settings = settings::UserSettings {
            drop_index: 12,
            ..Default::default()
        };
        settings.choose_place("sidetrack");
        settings.drop_index = 3;
        let saved = settings.to_ron().unwrap();
        let mut returning = settings::UserSettings::from_ron_recover(&saved);
        Choice::default().apply(&mut returning);
        assert_eq!(returning.place, firn_world::HOME);
        assert_eq!(returning.drop_index, 12);
        assert_eq!(returning.drops.get("sidetrack"), Some(&3));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn invitation_robots_take_only_a_duration() {
        for (flag, side) in [
            ("--robot-invite-host", net::Role::Host),
            ("--robot-invite-join", net::Role::Join),
        ] {
            let args = [flag, "60"].map(String::from);
            assert_eq!(invite_robot(&args), Ok(Some((side, "60"))));
            for args in [
                vec![flag],
                vec![flag, "60", "more"],
                vec![flag, "--robot-invite-host"],
                vec!["--host", flag, "60"],
                vec!["--join", flag],
                vec!["--rhythm", "solo.wav", flag, "60"],
                vec![flag, "60", "--rhythm", "solo.wav"],
            ] {
                assert!(
                    invite_robot(&args.into_iter().map(String::from).collect::<Vec<_>>()).is_err()
                );
            }
        }
        assert_eq!(
            invite_robot(&["--host", "--robot", "60"].map(String::from)),
            Ok(None)
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn tailscale_and_local_roles_cannot_override_each_other() {
        for (flag, role) in [
            ("--tailscale-host", net::Role::Host),
            ("--tailscale-join", net::Role::Join),
        ] {
            let args = [flag, "100.79.12.33", "--robot", "12"].map(String::from);
            let (choice, rest) = Choice::parse(&args).unwrap();
            assert_eq!(
                choice.way,
                Some(net::Way::tailscale(role, " 100.79.12.33\r\n").unwrap())
            );
            assert_eq!(rest, &args[2..]);
            for rejected in [
                vec![flag],
                vec![flag, "192.168.2.1"],
                vec![flag, "100.79.12.33", "--host"],
                vec!["--join", "192.168.1.2", flag, "100.79.12.33"],
            ] {
                assert!(
                    Choice::parse(&rejected.into_iter().map(String::from).collect::<Vec<_>>())
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn the_command_line_picks_a_place() {
        let args = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        let started = |line: &str| {
            let args = args(line);
            let (choice, rest) = Choice::parse(&args)?;
            let mut settings = settings::UserSettings::default();
            choice.apply(&mut settings);
            let s = settings.sanitized();
            Ok::<_, String>((s.place, s.drop_index, rest.join(" ")))
        };
        let at = |place: &str, drop, rest: &str| Ok((place.into(), drop, rest.into()));
        assert_eq!(
            started("--mountain alderhorn --drop 2 --smoke 5"),
            at(firn_world::HOME, 1, "--smoke 5")
        );
        let way = |line: &str| Choice::parse(&args(line)).unwrap().0.way;
        assert_eq!(way("--drop 6"), None);
        assert_eq!(way("--host --drop 6"), Some(net::Way::Host));
        assert_eq!(
            way("--mountain alderhorn --join 192.168.1.20"),
            Some(net::Way::Join("192.168.1.20".into()))
        );
        assert_eq!(started("--drop 6"), at(firn_world::HOME, 5, ""));
        assert!(started("--test-hill").is_err());
        assert!(started("--drop 999").is_err());
        for place in firn_world::mountains()
            .iter()
            .filter(|m| m.id != firn_world::HOME)
        {
            for mode in ["", " --host", " --join 192.168.1.20", " --smoke 5"] {
                assert!(started(&format!("--mountain {}{mode}", place.id)).is_err());
            }
        }
        assert!(started("--mountain firn --capture character").is_ok());
        assert_eq!(
            started("--review run.csv"),
            at(firn_world::HOME, 0, "--review run.csv")
        );
        assert!(
            started("--mountain atlantis")
                .unwrap_err()
                .contains(firn_world::HOME)
        );
        assert!(started("--mountain firn --drop 99").is_err());
        assert!(started("--drop 0").is_err());
    }
}
