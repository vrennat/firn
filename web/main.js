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

function setProgress(fraction, stage) {
  const clamped = Math.max(0, Math.min(1, Number(fraction) || 0));
  if (progressFill) {
    progressFill.style.width = `${Math.max(4, Math.round(clamped * 100))}%`;
  }
  if (progressPct) {
    progressPct.textContent = `${Math.round(clamped * 100)}%`;
  }
  if (progressStage && stage) {
    progressStage.textContent = stage;
  }
}

function showError(title, message, detail = "") {
  state.error = detail ? `${title}: ${message} (${detail})` : `${title}: ${message}`;
  if (loadingEl) loadingEl.classList.add("hidden");
  if (errorTitle) errorTitle.textContent = title;
  if (errorMessage) errorMessage.textContent = message;
  if (errorDetail) {
    if (detail) {
      errorDetail.textContent = detail;
      errorDetail.classList.remove("hidden");
    } else {
      errorDetail.classList.add("hidden");
    }
  }
  if (errorEl) errorEl.classList.remove("hidden");
}

function hideLoading() {
  if (loadingEl && !loadingEl.classList.contains("hidden")) {
    loadingEl.classList.add("hidden");
    try {
      canvas.focus({ preventScroll: true });
    } catch (_) {}
  }
}

// Hooks called from Rust WASM (`lib.rs` / `shell.rs`).
window.__firnOnProgress = (fraction, stage, screen) => {
  state.screen = screen || state.screen;
  if (screen === "Loading") {
    // Worker download occupied 0..38%; Rust decode + snow bake fills 38..100%.
    const mapped = 0.38 + Math.max(0, Math.min(1, fraction)) * 0.62;
    setProgress(mapped, stage);
  } else if (screen) {
    if (state.titleAt === null) {
      state.titleAt = performance.now();
    }
    setProgress(1, "Ready");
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

// Built worlds are large, so the page fetches only the one to be skied. The game
// asks for it by name once it runs. To save time, the one from the last visit is
// fetched before that.
const FIRST_WORLD = "%FIRST_WORLD%";
const LAST_WORLD = "firn.world";
let world = null;

function fetchWorld(file) {
  if (world && world.file === file) return world;
  if (world) world.worker.terminate();
  const worker = new Worker("./worker.js", { type: "module" });
  const bytes = new Promise((resolve, reject) => {
    worker.onmessage = (event) => {
      const msg = event.data || {};
      if (msg.type === "progress") {
        setProgress(0.05 + (msg.fraction || 0) * 0.33, msg.stage);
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
  // The early fetch fails if the last visit was to an older version of the game.
  bytes.catch(() => {});
  worker.postMessage({
    type: "load-world",
    gzUrl: `./worlds/${file}.gz`,
    rawUrl: `./worlds/${file}`,
  });
  world = { file, worker, bytes };
  return world;
}

function lastWorld() {
  try {
    return localStorage.getItem(LAST_WORLD);
  } catch (_) {
    return null;
  }
}

function rememberWorld(file) {
  try {
    localStorage.setItem(LAST_WORLD, file);
  } catch (_) {}
}

// Called from Rust WASM (`loader.rs`) for each place the player goes to.
window.__firnLoadWorld = async (file) => {
  const asked = fetchWorld(file);
  try {
    const bytes = await asked.bytes;
    if (world !== asked) return;
    firn.provide_world_bytes(bytes);
    rememberWorld(file);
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

async function boot() {
  setProgress(0.03, "Checking WebGPU support…");

  if (!("gpu" in navigator) || !navigator.gpu) {
    showError(
      "WebGPU Not Available",
      "Your browser does not expose navigator.gpu. Firn requires WebGPU to render its snowpack and terrain.",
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

  setProgress(0.08, "Downloading engine & mountain…");

  try {
    fetchWorld(lastWorld() || FIRST_WORLD);
    await init();
    state.wasmReady = true;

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
