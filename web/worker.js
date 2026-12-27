// Off-main-thread mountain asset fetcher and gzip decompressor.
// Runs in a standard Web Worker (no SharedArrayBuffer or nightly Rust needed)
// and transfers the built world as an ArrayBuffer zero-copy to the main thread.

// A separate worker fits skiers. The page sends its own copy of the game along, so that
// nothing big is loaded twice. Yield between pieces so a new choice can replace an
// unfinished outfit without waiting behind the rest of it.
let moduleReady, latest;
async function load(module) {
  const app = await import("./pkg/firn_app.js");
  await app.default({ module_or_path: module });
  return app;
}
async function fit(msg) {
  latest = msg.serial;
  let app;
  try {
    app = await moduleReady;
  } catch (error) {
    return self.postMessage({ lost: String(error) });
  }
  if (latest !== msg.serial) return;
  // In hand from now on.
  self.postMessage({ serial: latest });
  try {
    const outfit = new app.Outfit(msg.code, msg.ski, msg.detail);
    try {
      while (latest === msg.serial) {
        const until = performance.now() + 1;
        do {
          if (outfit.piece()) {
            const parts = [outfit.vertices(), outfit.indices()];
            self.postMessage({ serial: latest, parts }, parts.map(p => p.buffer));
            return;
          }
        } while (performance.now() < until);
        await new Promise(resolve => setTimeout(resolve, 0));
      }
    } finally {
      outfit.free();
    }
  } catch (error) {
    self.postMessage({ serial: msg.serial, error: String(error) });
  }
}

self.onmessage = async (event) => {
  const msg = event.data || {};
  if (msg.type === "game") moduleReady = load(msg.module);
  if (msg.type === "fit") return fit(msg);
  if (msg.type !== "load-world") return;

  const { gzUrl, rawUrl } = msg;

  try {
    let response = null;
    let compressed = false;

    if (typeof DecompressionStream === "function") {
      try {
        const res = await fetch(gzUrl, { cache: "default" });
        if (res.ok) {
          response = res;
          compressed = true;
        }
      } catch (_) {
        // Fall through to the uncompressed file.
      }
    }

    if (!response) {
      response = await fetch(rawUrl, { cache: "default" });
      if (!response.ok) {
        throw new Error(`HTTP ${response.status} fetching mountain asset`);
      }
      compressed = false;
    }

    const total = Number(response.headers.get("content-length") || 0);
    const body = response.body;
    let rawBytes;

    if (body && typeof body.getReader === "function") {
      const reader = body.getReader();
      const chunks = [];
      let loaded = 0;
      let lastReport = 0;

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        chunks.push(value);
        loaded += value.byteLength;
        const now = performance.now();
        if (now - lastReport > 40 || (total > 0 && loaded >= total)) {
          lastReport = now;
          const fraction = total > 0 ? Math.min(loaded / total, 1) : 0.5;
          const mb = (loaded / (1024 * 1024)).toFixed(1);
          const totalMb = total > 0 ? ` / ${(total / (1024 * 1024)).toFixed(1)} MB` : " MB";
          self.postMessage({
            type: "progress",
            fraction: fraction * 0.85,
            stage: `Downloading mountain (${mb}${totalMb})…`,
          });
        }
      }

      const merged = new Uint8Array(loaded);
      let offset = 0;
      for (const chunk of chunks) {
        merged.set(chunk, offset);
        offset += chunk.byteLength;
      }

      if (compressed) {
        self.postMessage({
          type: "progress",
          fraction: 0.9,
          stage: "Decompressing mountain terrain…",
        });
        const ds = new DecompressionStream("gzip");
        const decompressedStream = new Blob([merged]).stream().pipeThrough(ds);
        rawBytes = new Uint8Array(await new Response(decompressedStream).arrayBuffer());
      } else {
        rawBytes = merged;
      }
    } else {
      const buf = await response.arrayBuffer();
      if (compressed) {
        self.postMessage({
          type: "progress",
          fraction: 0.9,
          stage: "Decompressing mountain terrain…",
        });
        const ds = new DecompressionStream("gzip");
        const decompressedStream = new Blob([buf]).stream().pipeThrough(ds);
        rawBytes = new Uint8Array(await new Response(decompressedStream).arrayBuffer());
      } else {
        rawBytes = new Uint8Array(buf);
      }
    }

    self.postMessage({ type: "progress", fraction: 1.0, stage: "Mountain asset ready" });
    self.postMessage({ type: "ready", buffer: rawBytes.buffer }, [rawBytes.buffer]);
  } catch (err) {
    self.postMessage({
      type: "error",
      message: err instanceof Error ? err.message : String(err),
    });
  }
};
