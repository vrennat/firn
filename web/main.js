import init, * as firn from "./pkg/firn_app.js";

const canvas = document.getElementById("firn-canvas");
const loadingEl = document.getElementById("loading-screen");
const progressFill = document.getElementById("progress-fill");
const progressStage = document.getElementById("progress-stage");
const progressPct = document.getElementById("progress-pct");
const errorEl = document.getElementById("error-screen");
const errorTitle = document.getElementById("error-title");
const errorMessage = document.getElementById("error-message");
const errorDetail = document.getElementById("error-detail");

const state = {
  wasmReady: false,
  booted: false,
  screen: "Boot",
  error: null,
  startedAt: performance.now(),
  titleAt: null,
  frameDeltas: [],
  lastRaf: 0,
};

const opening = document.getElementById("opening");
const progressTrack = document.getElementById("progress-track");
const video = document.getElementById("descent");
const motion = document.getElementById("motion");
const reduced = matchMedia("(prefers-reduced-motion: reduce)");

// Playback is optional. The still and the game work if autoplay or the movie fails.
function showDescent() {
  if (reduced.matches || navigator.connection?.saveData) return;
  video.muted = true;
  video.src = "./loading.mp4";
  video.play().catch(stopDescent);
}

function stopDescent() {
  motion.hidden = true;
  video.classList.remove("playing");
  if (video.hasAttribute("src")) {
    video.pause();
    video.removeAttribute("src");
    video.load();
  }
}

video.addEventListener("playing", () => {
  if (!video.hasAttribute("src") || state.titleAt !== null || state.error) return;
  video.classList.add("playing");
  motion.hidden = false;
  motion.classList.remove("paused");
  motion.setAttribute("aria-label", "Pause video");
});
video.addEventListener("error", stopDescent);
reduced.addEventListener("change", stopDescent);
motion.addEventListener("click", () => {
  if (video.paused) {
    video.play().catch(stopDescent);
  } else {
    video.pause();
    motion.classList.add("paused");
    motion.setAttribute("aria-label", "Play video");
  }
});

let shown = -1;
function setProgress(fraction, stage) {
  if (state.error || opening.classList.contains("ready")) return;
  const pct = Math.min(100, Math.round(fraction * 100));
  if (pct < shown || !Number.isFinite(pct)) return;
  if (pct !== shown) {
    shown = pct;
    progressFill.style.transform = `scaleX(${pct / 100})`;
    progressPct.textContent = `${pct}%`;
    progressTrack.setAttribute("aria-valuenow", String(pct));
  }
  if (stage && progressStage.textContent !== stage) progressStage.textContent = stage;
}

// These streams arrive in either order. The compressed engine is about twice
// the size of Alderhorn. The remaining third covers compilation and the snow.
let engineFraction = 0;
let terrainFraction = 0;
function updateDownloads() {
  const progress = .03 + .42 * engineFraction + .21 * terrainFraction;
  const stage = engineFraction < 1 ? "Downloading Firn…"
    : terrainFraction < 1 ? "Loading the mountain…"
    : state.wasmReady ? "Starting graphics…" : "Starting Firn…";
  setProgress(progress, stage);
}

function showError(title, message, detail = "") {
  state.error = detail ? `${title}: ${message} (${detail})` : `${title}: ${message}`;
  canvas.inert = true;
  stopDescent();
  opening.hidden = false;
  opening.classList.remove("ready");
  opening.classList.add("failed");
  loadingEl.classList.add("hidden");
  errorTitle.textContent = title;
  errorMessage.textContent = message;
  document.getElementById("error-tip").textContent = title.includes("WebGPU")
    ? "Use a recent browser with hardware acceleration enabled."
    : "Check your connection and try again in an up-to-date browser.";
  errorDetail.textContent = detail;
  errorDetail.classList.toggle("hidden", !detail);
  errorEl.classList.remove("hidden");
}
document.getElementById("retry").addEventListener("click", () => location.reload());

function hideLoading() {
  setProgress(1, "Ready");
  opening.classList.add("ready");
  video.pause();
  motion.hidden = true;
  canvas.inert = false;
  canvas.focus({ preventScroll: true });
  // A timeout also runs when a reduced-motion preference disables the fade.
  setTimeout(() => {
    if (state.error) return;
    opening.hidden = true;
    stopDescent();
  }, reduced.matches ? 0 : 240);
}

// Hooks called from Rust WASM (lib.rs / shell.rs). The Rust loading phase
// starts with the same download. Hand off when it begins decoding at 35%.
window.__firnOnProgress = (fraction, _stage, screen) => {
  state.screen = screen || state.screen;
  if (state.titleAt !== null || state.error) return;
  if (screen === "Loading") {
    if (fraction < .349) return;
    const stage = fraction < .55 ? "Building terrain…" :
      fraction < .96 ? "Preparing snow…" : "Getting ready…";
    setProgress(Math.min(.99, .7 + .29 * (fraction - .35) / .65), stage);
  } else if (screen) {
    state.titleAt = performance.now();
    hideLoading();
  }
};

window.__firnOnError = (message) => {
  showError(
    "WebGPU Error",
    "Firn could not start the WebGPU renderer in this browser.",
    String(message || "Unknown GPU initialization error")
  );
};

// Track real browser requestAnimationFrame frame deltas for performance measurement.
function trackFrames(ts) {
  if (state.lastRaf > 0) {
    const dt = ts - state.lastRaf;
    if (dt > 0 && dt < 500) {
      state.frameDeltas.push(dt);
      if (state.frameDeltas.length > 2000) {
        state.frameDeltas.shift();
      }
    }
  }
  state.lastRaf = ts;
  requestAnimationFrame(trackFrames);
}
requestAnimationFrame(trackFrames);

// winit attaches a ResizeObserver and devicePixelRatio listener directly to
// #firn-canvas (sized 100vw x 100vh in CSS) and updates its backing store cleanly.
// We only ensure initial backing dimensions match viewport x DPR before WASM boots.
if (canvas) {
  const dpr = window.devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.round(window.innerWidth * dpr));
  canvas.height = Math.max(1, Math.round(window.innerHeight * dpr));
}

// Focus and pointer/keyboard ergonomics so browser defaults never fight gameplay.
if (canvas) {
  canvas.addEventListener("pointerdown", () => {
    try {
      canvas.focus({ preventScroll: true });
    } catch (_) {}
  });
  canvas.addEventListener("contextmenu", (e) => e.preventDefault());
}

window.addEventListener(
  "keydown",
  (e) => {
    if (
      ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Space", "Tab"].includes(e.code) &&
      document.activeElement === canvas
    ) {
      e.preventDefault();
    }
  },
  { passive: false }
);

function stopAllGamepadRumble() {
  if (!navigator.getGamepads) return;
  try {
    for (const gp of navigator.getGamepads()) {
      if (gp && gp.vibrationActuator && typeof gp.vibrationActuator.reset === "function") {
        gp.vibrationActuator.reset().catch(() => {});
      }
    }
  } catch (_) {}
}

window.addEventListener("blur", stopAllGamepadRumble);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) stopAllGamepadRumble();
});

// The game always opens on HOME, even when it migrates a retired save.
// Fetch that terrain while the engine loads, without consulting old cache hints.
const FIRST_WORLD = "%FIRST_WORLD%";
let world = null;

function fetchWorld(file) {
  if (world && world.file === file) return world;
  if (world) world.worker.terminate();
  const worker = new Worker("./worker.js", { type: "module" });
  const bytes = new Promise((resolve, reject) => {
    worker.onmessage = (event) => {
      const msg = event.data || {};
      if (msg.type === "progress") {
        terrainFraction = msg.fraction || 0;
        updateDownloads();
        if (state.wasmReady && typeof firn.set_world_download_progress === "function") {
          firn.set_world_download_progress(msg.fraction || 0, msg.stage || "Loading mountain…");
        }
      } else if (msg.type === "ready") {
        worker.terminate();
        resolve(new Uint8Array(msg.buffer));
      } else if (msg.type === "error") {
        worker.terminate();
        reject(new Error(msg.message || "Failed to load mountain asset"));
      }
    };
    worker.onerror = (err) => {
      worker.terminate();
      reject(new Error(err.message || "World worker error"));
    };
  });
  // Rust may ask for these bytes after a failed preload. Report errors there.
  bytes.catch(() => {});
  worker.postMessage({
    type: "load-world",
    gzUrl: `./worlds/${file}.gz`,
    rawUrl: `./worlds/${file}`,
  });
  world = { file, worker, bytes };
  return world;
}

// Called from Rust WASM (`loader.rs`) for each place the player goes to.
window.__firnLoadWorld = async (file) => {
  const asked = fetchWorld(file);
  try {
    const bytes = await asked.bytes;
    if (world !== asked) return;
    firn.provide_world_bytes(bytes);
  } catch (err) {
    if (world !== asked) return;
    firn.set_world_download_error(err instanceof Error ? err.message : String(err));
  }
  // The game has its own copy now, or will ask again.
  world = null;
};

function summarize(arr) {
  if (!arr.length) return { n: 0, p50: 0, p95: 0, p99: 0, max: 0, mean: 0 };
  const sorted = [...arr].sort((a, b) => a - b);
  const pct = (p) => sorted[Math.min(sorted.length - 1, Math.round((sorted.length - 1) * p))];
  const mean = arr.reduce((a, b) => a + b, 0) / arr.length;
  return {
    n: arr.length,
    p50: pct(0.5),
    p95: pct(0.95),
    p99: pct(0.99),
    max: sorted[sorted.length - 1],
    mean,
  };
}

// Expose structured telemetry and check entrypoints for automated smoke/perf tests.
window.__firn = {
  getState: () => ({
    ...state,
    rafStats: summarize(state.frameDeltas),
    wasmTelemetry:
      state.wasmReady && typeof firn.get_web_telemetry === "function"
        ? JSON.parse(firn.get_web_telemetry())
        : null,
  }),
  resetFrameStats: () => {
    state.frameDeltas.length = 0;
    if (state.wasmReady && typeof firn.reset_web_telemetry === "function") {
      firn.reset_web_telemetry();
    }
  },
  benchSim: (frames = 3000) => {
    if (!state.wasmReady) throw new Error("WASM not initialized");
    return JSON.parse(firn.bench_sim_frames(frames));
  },
  runDeterminism: (seconds = 65) => {
    if (!state.wasmReady) throw new Error("WASM not initialized");
    return JSON.parse(firn.replay_determinism_default(seconds));
  },
  runDeterminismRon: (ronText) => {
    if (!state.wasmReady) throw new Error("WASM not initialized");
    return JSON.parse(firn.replay_determinism_ron(ronText));
  },
};

// The engine exceeds some static hosts' per-file limits.
// Feed the decompressed stream directly to WebAssembly.instantiateStreaming.
// The stored gzip is a file, independent of HTTP transfer compression.
async function loadEngine() {
  const response = await fetch("./pkg/firn_app_bg.wasm.gz");
  if (!response.ok || !response.body) {
    throw new Error(`Could not load the engine (HTTP ${response.status}).`);
  }
  const total = Number(response.headers.get("Content-Length"));
  let loaded = 0;
  const meter = new TransformStream({
    transform(chunk, controller) {
      loaded += chunk.byteLength;
      if (total > 0) {
        engineFraction = Math.min(.99, loaded / total);
        updateDownloads();
      } else {
        // Some proxies omit Content-Length. Show actual bytes until compilation.
        setProgress(.03 + .21 * terrainFraction, `Downloading Firn · ${(loaded / 1e6).toFixed(1)} MB`);
      }
      controller.enqueue(chunk);
    },
    flush() {
      engineFraction = 1;
      updateDownloads();
    },
  });
  const bytes = response.body.pipeThrough(meter).pipeThrough(new DecompressionStream("gzip"));
  await init({
    module_or_path: new Response(bytes, {
      headers: { "Content-Type": "application/wasm" },
    }),
  });
}

async function boot() {
  setProgress(0, "Checking graphics support…");

  if (!("gpu" in navigator) || !navigator.gpu) {
    showError(
      "WebGPU Not Available",
      "Firn needs WebGPU to draw the mountain. This browser does not have it enabled.",
      "navigator.gpu is undefined"
    );
    return;
  }

  let adapter;
  try {
    adapter = await navigator.gpu.requestAdapter();
  } catch (err) {
    showError(
      "WebGPU Adapter Error",
      "Failed while requesting a WebGPU graphics adapter.",
      err instanceof Error ? err.message : String(err)
    );
    return;
  }

  if (!adapter) {
    showError(
      "No WebGPU Adapter Found",
      "WebGPU is present in this browser, but no compatible graphics adapter was returned.",
      "navigator.gpu.requestAdapter() returned null"
    );
    return;
  }

  if (typeof DecompressionStream !== "function") {
    showError(
      "Browser Update Required",
      "Firn needs a browser that can unpack the game and its mountains.",
      "DecompressionStream is unavailable"
    );
    return;
  }

  updateDownloads();
  showDescent();

  try {
    fetchWorld(FIRST_WORLD);
    await loadEngine();
    state.wasmReady = true;
    updateDownloads();

    // Launch the winit/wgpu app immediately so its Loading screen and GPU pipelines
    // initialize while the worker finishes transferring the world.
    firn.launch_game();
    state.booted = true;
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    showError("Failed To Start Firn", "Could not initialize the game engine or mountain data.", msg);
  }
}

boot();
