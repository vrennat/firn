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
| `cargo xtask web` | Ensures that every place has a current `cache/<id>.bin`, compiles `firn-app` (`--release --target wasm32-unknown-unknown`), runs `wasm-bindgen --target web`, copies `web/*` into `dist/`, compresses each world to `dist/worlds/<id>-<key>.bin.gz` and the game to `.wasm.gz`/`.js.gz`, verifies zero external URLs, and prints asset sizes. |
| `cargo xtask serve [port]` | Standard-library HTTP server bound to `127.0.0.1:<port>` (default `8080`). Fails fast with a clear message if the port is already in use. Serves correct MIME types, precompressed `.gz` assets on `Accept-Encoding: gzip`, and `Cross-Origin-Opener-Policy: same-origin` / `Cross-Origin-Embedder-Policy: require-corp` / `Cross-Origin-Resource-Policy: same-origin`. |
| `cargo xtask web --determinism [secs]` | Replays the deterministic test recording natively for `secs` seconds (default `65`) and prints per-second 64-bit FNV-1a full-state checksums as JSON. |
| `cargo xtask scenarios [name\|all\|soak]` | Runs `firn_sim::trials::TRIALS` in parallel across seeds and start nudges, writes CSVs to `evidence/scenarios/`, and exits non-zero on any fall. |
| `cargo xtask bench [--runs N] [--ticks T]` | Runs the SPEC section 15 simulation benchmark protocol (default 3 warmup + 30 runs × 1,000 ticks = 30,000 ticks/case) across firm snow, powder, ice, repeated tracks, and tile boundaries, writing `evidence/bench/sim_bench.csv`. |

## Architecture & Non-Blocking Loading

The browser build **never generates a mountain client-side**, and it downloads **one place at a time**. The game itself holds only the description and the small menu model of each place, about 80 KB. When the player goes somewhere, the game asks the page for that world by name (`__firnLoadWorld` in `web/main.js`). The page fetches it, about 9 MB for Mount Firn, and drops the last. A dozen places therefore add about 1 MB to the first visit.

The name of a world file changes with its contents. So the browser can keep it for good, and a page never gets a world made for another version. The page remembers the last file and fetches it before the game has started; a first visit starts with Mount Firn.

The steps:

1. **WebGPU pre-flight (`web/main.js`)**: Checks `navigator.gpu` and `requestAdapter()` before launching WASM. If unavailable, displays a styled early-2000s fallback screen explaining how to enable WebGPU without panicking.
2. **Off-main-thread asset worker (`web/worker.js`)**: Fetches the world that was asked for with streaming progress and decompresses it off the main thread via `DecompressionStream('gzip')`, transferring the `ArrayBuffer` zero-copy to the main thread (`provide_world_bytes`).
3. **Frame-stepped terrain assembly & weather baking (`crates/firn-app/src/game/loader.rs`)**:
   - `firn_world::WorldDecode` splits parsing the world, derived land map computation, and obstacle placement across animation frames.
   - `firn_world::WeatherBake` solves occupied weather archetypes in ~8 ms frame slices so both initial boot and switching Conditions in the Mountain Overview keep the browser tab responsive at 60 fps.
4. **Browser runtime ergonomics**:
   - **Graphics tier**: Defaults to `Medium` on `wasm32` (10 cm finest clipmap with 5 cm normals, reduced particles and shafts).
   - **Resize & DPR**: `winit` observes `#firn-canvas` (`100vw × 100vh`) via `ResizeObserver` and `devicePixelRatio` changes; surface dimensions are clamped to `device.limits().max_texture_dimension_2d`.
   - **Focus & pointer**: Clicking focuses `#firn-canvas`, right-drag orbits/looks, context menu and page-scrolling keys are suppressed while focused, and held keys + gamepad rumble stop immediately on `blur` / `visibilitychange`.
   - **Audio**: `cpal` (`wasm-bindgen` feature) defers `AudioContext` creation/resume until the first user input event (mouse, touch, keyboard, or gamepad).
   - **Gamepad & Rumble**: Standard Gamepad API polling (`controls.rs`) plus `WebSink` (`haptics/web.rs`) driving `GamepadHapticActuator.playEffect("dual-rumble", ...)` on the controller in use, with `.reset()` on pause/blur.
   - **Persistence**: `UserSettings` (`firn:settings.ron`), including the saved restart points, persists in `localStorage`.

## Bundle Size

Measured on 2026-12-24 from `cargo xtask web` with four mountains (a trial merge of `work/many-mountains` and `work/new-mountains`), release `wasm32-unknown-unknown`, `wasm-bindgen 0.2.130`. About 11 MiB of the game are recorded sounds (`assets/audio/`), which hardly shrink.

| Asset | Raw | Gzip |
| --- | ---: | ---: |
| `pkg/firn_app_bg.wasm` | 19.26 MiB | 12.84 MiB |
| `pkg/firn_app.js` | 115.0 KiB | 19.9 KiB |
| `worlds/firn` | 12.84 MiB | 8.82 MiB |
| `worlds/kiln` | 20.06 MiB | 12.24 MiB |
| `worlds/stormglass` | 12.84 MiB | 8.90 MiB |
| `worlds/paperwood` | 8.22 MiB | 4.78 MiB |
| `web/` shell (`index.html`, `style.css`, `main.js`, `worker.js`, `check.html`) | 19.7 KiB | — |
| **First visit, with one world** | **32.23 MiB** | **21.70 MiB** |

Going to another mountain downloads that one file and no more. In headless Chrome on the same Mac, busy with other builds, the Kiln was ready 1.8 and 3.5 s after it was chosen, and the next visit to the page fetched the Kiln only and showed the title after 4 to 5 s (3 visits).

## Verification & Measurements

All browser measurements below were taken at `34b851d` on macOS (Apple Silicon) in real headless Google Chrome (`--headless=new --enable-unsafe-webgpu`) serving `dist/` via `cargo xtask serve`, before the steadying hand, menu rework, and recorded foley merged. They have not been re-run since those merges, except that the title, the list of mountains, loading another mountain and skiing it work in headless Chrome (2026-12-24).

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
