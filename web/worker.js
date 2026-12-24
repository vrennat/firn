// Off-main-thread mountain asset fetcher and gzip decompressor.
// Runs in a standard Web Worker (no SharedArrayBuffer or nightly Rust needed)
// and transfers the raw `world.bin` ArrayBuffer zero-copy to the main thread.

self.onmessage = async (event) => {
  const msg = event.data || {};
  if (msg.type !== "load-world") return;

  const gzUrl = msg.gzUrl || "./world.bin.gz";
  const rawUrl = msg.rawUrl || "./world.bin";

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
        // Fall through to uncompressed world.bin.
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
