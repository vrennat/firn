// The output link lasts for this page session. Input stays on Gamepad.
// Only the player's click opens the chooser. Never reopen a previous grant.
let link = null;
let choosing = false;
let generation = 0;
let failed = false;
const resets = new Map();
const deadline = 120;

export function supported() {
  return !!navigator.hid && typeof navigator.hid.requestDevice === "function";
}

export function status() {
  if (choosing) return "Connecting…";
  if (link?.closing) return "Disconnecting…";
  if (link) return "Disconnect DualSense";
  return failed ? "Retry DualSense" : "Connect DualSense";
}

// WebHID describes the body of each report, excluding its leading ID.
// Ignore audio, sensor and other collections on the composite device.
function reportSize(collections) {
  for (const group of collections) {
    if (group.usagePage !== 1 || group.usage !== 5) continue;
    for (const report of group.outputReports) {
      const bits = report.items.reduce((n, item) => n + item.reportSize * item.reportCount, 0);
      const size = 1 + bits / 8;
      if (report.reportId === 2 && [48, 63, 64].includes(size)) return size;
      if (report.reportId === 0x31 && size === 78) return size;
    }
  }
  return 0;
}

export async function toggle(vendor, standard, edge) {
  if (choosing || link?.closing) return;
  if (link) {
    disconnect(link);
    return;
  }
  if (!supported() || !navigator.userActivation?.isActive) return;
  choosing = true;
  const attempt = generation;
  failed = false;
  try {
    const filters = [standard, edge].map(productId => ({
      vendorId: vendor, productId, usagePage: 1, usage: 5,
    }));
    const [device] = await navigator.hid.requestDevice({ filters });
    if (!device || attempt !== generation) return;
    const size = reportSize(device.collections);
    const index = slot(device);
    if (device.opened || !size || index === null || device.vendorId !== vendor
        || ![standard, edge].includes(device.productId)) {
      failed = true;
      return;
    }
    await device.open();
    if (attempt !== generation || slot(device) !== index) {
      await bounded(device.close());
      return;
    }
    link = { device, size, index, enabled: false, closing: false, sending: false,
      next: null, quiet: null, stop: null };
  } catch (error) {
    failed = attempt === generation && error.name !== "NotAllowedError";
  } finally {
    choosing = false;
  }
}

function matches(pad, device) {
  if (!pad?.connected) return false;
  const id = pad.id.toLowerCase();
  return [device.vendorId, device.productId].every(n => id.includes(n.toString(16).padStart(4, "0")));
}

// Gamepad does not expose the HID serial number. A stale pad can still be
// connected in a snapshot when a second pad has taken its place.
function slot(device) {
  try {
    const pads = Array.from(navigator.getGamepads()).filter(p => matches(p, device));
    return pads.length === 1 ? pads[0].index : null;
  } catch {
    return null;
  }
}

export function route(pad) {
  if (!link || link.closing) return 0;
  const device = link.device;
  if (!device.opened || slot(device) !== link.index) {
    disconnect(link);
    return 0;
  }
  link.enabled = matches(pad, device) && pad.index === link.index;
  if (!link.enabled) release();
  return link.enabled ? link.size : 0;
}

// A late reset from one writer could silence the first command from the other.
export function canRumble(pad) {
  return !link || !matches(pad, link.device);
}

export async function resetting(promise, index) {
  resets.set(index, (resets.get(index) || 0) + 1);
  try {
    await bounded(promise);
  } catch {
    if (link?.index === index) disconnect(link);
  } finally {
    const left = resets.get(index) - 1;
    if (left) resets.set(index, left);
    else resets.delete(index);
  }
}

// The timeout bounds our wait. It cannot cancel a request in the driver.
async function bounded(promise) {
  let timer;
  try {
    await Promise.race([
      promise,
      new Promise((_, reject) => { timer = setTimeout(reject, deadline); }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

function write(device, packet) {
  return bounded(device.sendReport(packet[0], packet.subarray(1)));
}

// A release outranks any newer effect. After a timeout the only remaining
// write is one best-effort release.
async function flush(s) {
  if (s.sending) return;
  s.sending = true;
  try {
    while (s.stop || s.next) {
      if (s.stop) {
        await write(s.device, s.stop);
        s.stop = null;
      } else {
        const { report, quiet, until } = s.next;
        s.next = null;
        if (performance.now() >= until || !s.enabled || document.hidden || !document.hasFocus()
            || slot(s.device) !== s.index) {
          stop(s);
          continue;
        }
        s.quiet = quiet;
        await write(s.device, report);
      }
    }
  } catch {
    // On a failed write return to standard rumble. Try to release any
    // spring we already engaged before closing the HID interface.
    s.closing = true;
    s.enabled = false;
    failed = true;
    const off = s.quiet || s.stop;
    if (off && s.device.opened) {
      try { await write(s.device, off); } catch {}
    }
  } finally {
    s.sending = false;
    if (s.closing) {
      clearTimeout(s.timer);
      try { await bounded(s.device.close()); } catch {}
      link = null;
    }
  }
}

function stop(s) {
  clearTimeout(s.timer);
  s.next = null;
  if (s.quiet) {
    s.stop = s.quiet;
    s.quiet = null;
  }
}

export function submit(report, quiet) {
  if (!link?.enabled || resets.has(link.index) || document.hidden || !document.hasFocus()) {
    release();
    return;
  }
  // Both arguments borrow WebAssembly memory only until this call returns.
  link.next = { report: report.slice(), quiet: quiet.slice(), until: performance.now() + deadline };
  clearTimeout(link.timer);
  link.timer = setTimeout(release, deadline);
  flush(link);
}

export function release() {
  if (!link || link.closing) return;
  stop(link);
  if (link.stop) flush(link);
}

function disconnect(s) {
  if (s.closing) return;
  s.closing = true;
  s.enabled = false;
  stop(s);
  flush(s);
}

if (supported()) {
  window.addEventListener("blur", release);
  window.addEventListener("pagehide", () => {
    generation++;
    if (link) disconnect(link);
  });
  const changed = e => {
    if (choosing) generation++;
    if (!link) return;
    if (link.index === e.gamepad?.index || slot(link.device) !== link.index) disconnect(link);
  };
  window.addEventListener("gamepaddisconnected", changed);
  window.addEventListener("gamepadconnected", changed);
  document.addEventListener("visibilitychange", () => { if (document.hidden) release(); });
  navigator.hid.addEventListener("disconnect", e => {
    if (choosing) generation++;
    if (link?.device === e.device) disconnect(link);
  });
}
