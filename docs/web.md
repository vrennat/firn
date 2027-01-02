# Firn Browser Build (`wasm32` + WebGPU)

Firn compiles its full 1,000 Hz Rust snow/ski physics, recorded 48 kHz mono PCM foley mixed through `cpal` / WebAudio, skinned IK/ragdoll character, and WebGPU renderer to a self-contained static bundle in `dist/` with **zero CDN dependencies**, **no nightly Rust**, and **no `SharedArrayBuffer`**.

## Quick Start

```bash
# Build release wasm32 bundle + compressed pre-built mountain into dist/
cargo xtask web

# Serve dist/ locally on 127.0.0.1 with COOP/COEP headers and gzip negotiation
cargo xtask serve 8080
```

Open `http://127.0.0.1:8080/` in a WebGPU-enabled browser (Chrome/Edge 113+, Safari 26+, or Firefox Nightly with WebGPU enabled).

## Commands

| Command | Purpose |
| --- | --- |
| `cargo xtask web` | Ensures that `cache/alderhorn.bin` is current, compiles `firn-app` (`--release --target wasm32-unknown-unknown`), runs `wasm-bindgen --target web`, copies `web/*` into `dist/`, compresses the world to `dist/worlds/alderhorn-<key>.bin.gz` and the game to `.wasm.gz`/`.js.gz`, verifies zero external URLs, and prints asset sizes. |
| `cargo xtask serve [port]` | Standard-library HTTP server bound to `127.0.0.1:<port>` (default `8080`). Fails fast with a clear message if the port is already in use. Serves correct MIME types, precompressed `.gz` assets on `Accept-Encoding: gzip`, and `Cross-Origin-Opener-Policy: same-origin` / `Cross-Origin-Embedder-Policy: require-corp` / `Cross-Origin-Resource-Policy: same-origin`. |
| `cargo xtask web --determinism [secs]` | Replays the deterministic test recording natively for `secs` seconds (default `65`) and prints per-second 64-bit FNV-1a full-state checksums as JSON. |
| `cargo xtask scenarios [name\|all\|soak]` | Runs `firn_sim::trials::TRIALS` in parallel across seeds and start nudges, writes CSVs to `evidence/scenarios/`, and exits non-zero on any fall. |
| `cargo xtask bench [--runs N] [--ticks T]` | Runs the SPEC section 15 simulation benchmark protocol (default 3 warmup + 30 runs × 1,000 ticks = 30,000 ticks/case) across firm snow, powder, ice, repeated tracks, and tile boundaries, writing `evidence/bench/sim_bench.csv`. |

## Architecture & Non-Blocking Loading

The browser build **never generates a mountain client-side**, it downloads the built world. The game itself holds only the description and the small menu model of the mountain. It asks the page for the world by name (`__firnLoadWorld` in `web/main.js`).

The name of a world file changes with its contents. So the browser can keep it for good, and a page never gets a world made for another version. The page remembers the last file and fetches it before the game has started.

The steps:

1. **WebGPU pre-flight (`web/main.js`)**: Checks `navigator.gpu` and `requestAdapter()` before launching WASM. If unavailable, displays a styled early-2000s fallback screen explaining how to enable WebGPU without panicking.
2. **Off-main-thread asset worker (`web/worker.js`)**: Fetches the world that was asked for with streaming progress and decompresses it off the main thread via `DecompressionStream('gzip')`, transferring the `ArrayBuffer` zero-copy to the main thread (`provide_world_bytes`).
3. **Frame-stepped terrain assembly & weather baking (`crates/firn-app/src/game/loader.rs`)**:
   - `firn_world::WorldDecode` splits parsing the world, derived land map computation, and obstacle placement across animation frames.
   - `firn_world::WeatherBake` solves occupied weather archetypes in ~8 ms frame slices so both initial boot and switching Conditions in the Mountain Overview keep the browser tab responsive at 60 fps.
4. **Browser runtime ergonomics**:
   - **Graphics tier**: A fresh profile starts at `Medium` on WebGPU hardware (10 cm finest clipmap with 5 cm normals, reduced particles and shafts). A browser reporting a fallback software adapter starts at `Low`. An existing profile keeps its saved tier.
   - **Resize & DPR**: `winit` observes `#firn-canvas` (`100vw × 100vh`) via `ResizeObserver` and `devicePixelRatio` changes; surface dimensions are clamped to `device.limits().max_texture_dimension_2d`.
   - **Focus & pointer**: Clicking focuses `#firn-canvas`, right-drag orbits/looks, context menu and page-scrolling keys are suppressed while focused, and held keys + gamepad rumble stop immediately on `blur` / `visibilitychange`.
   - **Audio**: `cpal` (`wasm-bindgen` feature) defers `AudioContext` creation/resume until the first user input event (mouse, touch, keyboard, or gamepad).
   - **Controllers** use Gamepad for input and [dual rumble](https://developer.mozilla.org/en-US/docs/Web/API/GamepadHapticActuator/playEffect) when available. Pause and loss of focus stop feedback.
   - **Persistence**: `UserSettings` (`firn:settings.ron`), including the saved restart points, persists in `localStorage`.

## DualSense in the browser

Use HTTPS or localhost in a browser with [WebHID](https://developer.chrome.com/docs/capabilities/hid).
Press a button on the pad first. In **Settings → Controls**, click **Connect
DualSense** and pick the controller. This click opens the
[device chooser](https://developer.mozilla.org/en-US/docs/Web/API/HID/requestDevice).
Firn never opens a previous grant automatically. **Disconnect DualSense**
closes the output link. The browser manages permission separately.

The link accepts only a DualSense or DualSense Edge with a recognized USB or
Bluetooth output report and one matching gamepad slot. The linked pad uses
the Windows motor and trigger settings. Firn stops direct output if that
slot disappears or a second pad of the same model appears. If the browser
cannot identify the pad, ordinary rumble stays available where supported.

Run `node --test web/tests/dualsense.mjs` to check the chooser, disconnects,
stalled writes and handoffs with simulated devices. To check hardware,
scrape the skis sideways over hard snow at speed, pause and release both triggers. Repeat
over USB and Bluetooth. Confirm **Controller vibration** at zero silences
both motors and resistance. With **Adaptive triggers** at zero, check that
the motors still work at normal vibration strength.

## Bundle Size

`cargo xtask web` prints the size of every file. About 11 MiB of the game are recorded sounds (`assets/audio/`), which hardly shrink.

## Verification & Measurements

All browser measurements below were taken at `34b851d` on macOS (Apple Silicon) in real headless Google Chrome (`--headless=new --enable-unsafe-webgpu`) serving `dist/` via `cargo xtask serve`, before the steadying hand, menu rework, and recorded foley merged. They have not been re-run since those merges.

### 1. Native vs. Browser Determinism (SPEC 5.4)

- **Test**: 65-second deterministic `firn_sim::sim::Recording` (65,000 ticks on `TestHill`, `AllMountain` skis, carving links, edge releases, and pole push), hashing every `Snapshot` field via IEEE-754 `f64::to_bits()` into a 64-bit FNV-1a checksum every 1.0 s.
- **Comparison**: Native `cargo xtask web --determinism 65` vs. Chrome V8 WASM `replay_determinism_default(65)` via `/check.html`.
- **Result (at `34b851d`)**: **Exact bit-for-bit match across all 65/65 seconds** (final `t = 65 s` hash at that commit: `b42262ef55bed7d5`; the hash changes after the steadying-hand sim changes and needs a fresh browser run to re-confirm).

### 2. Simulation Performance

#### Browser WASM (Chrome V8, `n = 3,000` frames / `50,000` ticks per case at 60 fps)

| Case | Sample Size | p50 ms/frame | p95 ms/frame | p99 ms/frame | Max ms | Mean ms | Target (6 ms p95) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| `firm_carve` (18° FirmGroomed) | 3,000 frames (50,000 ticks) | 3.39–3.91 | 4.83–6.42 | 5.42–9.31 | 7.50–21.70 | 3.36–3.96 | Meets (~4.9 ms typical; 6.42 ms under contention) |
| `deep_powder` (25° ColdPowder) | 3,000 frames (50,000 ticks) | 9.44–9.75 | 19.75–20.51 | 23.05–24.88 | 42.28–112.88 | 9.70–10.16 | Above 6 ms target in WASM |

#### Native Release (`cargo xtask bench`, 3 warmup + 30 runs × 1,000 ticks = `30,000` ticks/case)

| Case | Sample Size | Tick p50 (µs) | Tick p95 (µs) | Tick p99 (µs) | Worst (µs) | 60 fps Frame p95 (ms) | Run Mean ± SD (µs) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `firm_carve` | 30,000 ticks (30 runs) | 85.92 | 106.29 | 118.75 | 244.25 | 1.772 | 85.8 ± 1.3 |
| `deep_powder` | 30,000 ticks (30 runs) | 139.67 | 165.88 | 183.62 | 443.88 | 2.765 | 140.8 ± 1.0 |
| `boilerplate_ice` | 30,000 ticks (30 runs) | 100.46 | 175.58 | 228.00 | 562.29 | 2.926 | 108.5 ± 1.3 |
| `repeated_tracks` | 30,000 ticks (30 runs) | 95.67 | 122.42 | 248.58 | 3131.92 | 2.040 | 99.5 ± 10.8 |
| `tile_boundaries` | 30,000 ticks (30 runs) | 83.38 | 129.46 | 168.04 | 1679.67 | 2.158 | 85.8 ± 1.5 |

### 3. Live Headless Chrome WebGPU Smoke Test (1920×1080, Medium Tier)

- **Start-to-Title**: **3,576 ms** (budget: 5,000 ms; 130 frames rendered during stepped load with zero tab freeze).
- **Flow verified**: Load → Title (`01-title.png`) → Mountain Overview (`02-overview.png`) → Drop In (`03-drop.png`) → Set Pin (`localStorage` persistence verified; settings and saved pins are now stored together under `firn:settings.ron`) → 10.5 s live skiing run (`04-ski-10s.png`, 87.8 m horizontal travel, 82.1 m vertical drop, 10,548 ticks, 617 rendered frames, WebAudio active).
- **Whole-frame time (`requestAnimationFrame` delta, `n = 617` frames, 1080p Medium)**:
  - **p50 = 16.67 ms**, **p95 = 16.67 ms**, **p99 = 33.33 ms**, **mean = 17.10 ms** (meets 16.6 ms / 60 fps p95 budget).
  - CPU render submission (`wasmDrawMs`): p50 = 0.68 ms, p95 = 1.07 ms, p99 = 1.60 ms.
  - Live `wasmSimMs` (on Blue Amphitheatre Bluebird powder): p50 = 2.16 ms, p95 = 17.36 ms, mean = 4.81 ms.
- **Missing-WebGPU fallback (`06-no-webgpu.png`)**: Verified with `navigator.gpu = undefined`; styled error screen renders cleanly with zero uncaught exceptions.
- **Console errors / panics**: **0**.
