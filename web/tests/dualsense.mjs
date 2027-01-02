// node --test web/tests/dualsense.mjs
// A private copy of the page and its device for each test. No hardware needed.
import assert from "node:assert/strict";
import { test } from "node:test";
import { setTimeout as wait } from "node:timers/promises";

const sony = 0x054c, standard = 0x0ce6, edge = 0x0df2;
let page = 0;

async function open({ bluetooth = false, product = standard } = {}) {
  const writes = [], grants = [];
  const device = {
    vendorId: sony, productId: product, opened: false,
    collections: [{ usagePage: 1, usage: 5, outputReports: [{
      reportId: bluetooth ? 49 : 2,
      items: [{ reportCount: bluetooth ? 77 : 47, reportSize: 8 }],
    }] }],
    async open() { this.opened = true; },
    async close() { this.opened = false; },
    async sendReport(id, bytes) { writes.push([id, ...bytes]); },
  };
  const pad = {
    index: 0, connected: true,
    id: "Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: " +
      product.toString(16).padStart(4, "0") + ")",
  };
  const pads = [pad];
  const hid = Object.assign(new EventTarget(), {
    async requestDevice(options) { grants.push(options); return [device]; },
  });
  Object.defineProperty(globalThis, "navigator", {
    configurable: true, value: { hid, userActivation: { isActive: true }, getGamepads: () => pads },
  });
  globalThis.window = new EventTarget();
  globalThis.document = Object.assign(new EventTarget(), { hidden: false, hasFocus: () => true });
  const driver = await import("../../crates/firn-app/src/haptics/dualsense/browser.js?" + ++page);
  const size = bluetooth ? 78 : 48;
  // The Rust tests check the full wire values. Distinct sentinels here
  // identify the report, handoff and release at the browser boundary.
  const bytes = n => {
    const packet = new Uint8Array(size).fill(n);
    packet[0] = bluetooth ? 49 : 2;
    return packet;
  };
  return { device, pad, pads, hid, driver, grants, writes, bytes,
    toggle: () => driver.toggle(sony, standard, edge), size };
}

test("no implicit grant, cancellation, and a narrow gamepad chooser", async () => {
  const { hid, pad, driver, grants, toggle, device } = await open();
  assert.equal(driver.route(pad), 0);
  navigator.userActivation.isActive = false;
  await toggle();
  assert.equal(grants.length, 0);
  navigator.userActivation.isActive = true;
  hid.requestDevice = async options => {
    grants.push(options);
    throw new DOMException("Cancelled", "NotAllowedError");
  };
  await toggle();
  assert.equal(device.opened, false);
  assert.equal(driver.route(pad), 0);
  assert.deepEqual(grants, [{ filters: [standard, edge].map(productId =>
    ({ vendorId: sony, productId, usagePage: 1, usage: 5 })) }]);
  navigator.hid = undefined;
  assert.equal(driver.supported(), false);
});

test("unknown devices, collections and lengths stay on Gamepad", async () => {
  for (const change of [
    d => d.vendorId = 1, d => d.productId = 1,
    d => d.collections[0].usagePage = 2, d => d.collections[0].usage = 1,
    d => d.collections[0].outputReports[0].items[0].reportCount = 48,
  ]) {
    const { device, pad, driver, toggle } = await open();
    change(device);
    await toggle();
    assert.equal(device.opened, false);
    assert.equal(driver.route(pad), 0);
  }
});

test("USB and Bluetooth send only to the unique active model and release on handoff", async () => {
  for (const opt of [{}, {bluetooth: true, product: edge}]) {
    const { device, pad, pads, driver, toggle, bytes, size, writes } = await open(opt);
    await toggle();
    assert.equal(driver.route(pad), size);
    const report = bytes(6), off = bytes(0);
    driver.submit(report, off);
    report.fill(7);
    off.fill(7);
    await wait(0);
    assert.deepEqual(writes, [[...bytes(6)]]);
    assert.equal(driver.route({ ...pad, id: "Xbox Wireless Controller" }), 0);
    assert.deepEqual(writes[1], [...bytes(0)]);
    pads.push({...pad, index: 1});
    assert.equal(driver.route(pad), 0);
    pads.pop();
    await wait(0);
    assert.equal(driver.route(pad), 0);
    await toggle();
    assert.equal(driver.route(pad), size);
    await toggle();
    assert.equal(device.opened, false);
    assert.equal(driver.route(pad), 0);
  }
});

test("a pending report cannot replay a queued turn after focus loss", async () => {
  const { device, pad, driver, toggle, bytes, writes } = await open();
  await toggle();
  driver.route(pad);
  let resume;
  const send = device.sendReport;
  device.sendReport = async (...args) => {
    await send(...args);
    if (writes.length === 1) await new Promise(r => { resume = r; });
  };
  driver.submit(bytes(1), bytes(0));
  await wait(0);
  driver.submit(bytes(2), bytes(0));
  driver.submit(bytes(3), bytes(0));
  window.dispatchEvent(new Event("blur"));
  resume();
  await wait(0);
  assert.deepEqual(writes.map(r => r[1]), [1, 0]);
  await toggle();
});

test("stop on a stall, hidden document, unplug or navigation", async () => {
  for (const reason of ["stall", "hidden", "unplug", "leave"]) {
    const { device, hid, pad, driver, toggle, bytes, writes } = await open();
    await toggle();
    driver.route(pad);
    driver.submit(bytes(1), bytes(0));
    if (reason === "stall") await wait(170);
    if (reason === "hidden") {
      document.hidden = true;
      document.dispatchEvent(new Event("visibilitychange"));
    }
    if (reason === "unplug") hid.dispatchEvent(Object.assign(new Event("disconnect"), {device}));
    if (reason === "leave") window.dispatchEvent(new Event("pagehide"));
    await wait(0);
    assert.deepEqual(writes.map(r => r[1]), [1, 0]);
    if (reason === "leave" || reason === "unplug") assert.equal(device.opened, false);
    else await toggle();
  }
});

test("a failed output falls back and does not retry effects", async () => {
  const { device, pad, driver, toggle, bytes, writes } = await open();
  await toggle();
  driver.route(pad);
  const send = device.sendReport;
  device.sendReport = async (id, data) => {
    if (data[0]) throw new Error("Not writable");
    return send(id, data);
  };
  driver.submit(bytes(7), bytes(0));
  await wait(0);
  assert.equal(driver.route(pad), 0);
  assert.equal(device.opened, false);
  assert.deepEqual(writes, [[...bytes(0)]]);
});

test("a late chooser or open cannot restore output after exit or device loss", async () => {
  for (const loss of ["navigate", "unplug"]) {
    for (const delayed of ["request", "open"]) {
      const { driver, toggle, pad, hid, device } = await open();
      const pending = Promise.withResolvers();
      let opened = 0;
      if (delayed === "request") hid.requestDevice = () => pending.promise;
      device.open = async () => {
        opened++;
        if (delayed === "open") await pending.promise;
        device.opened = true;
      };
      const selecting = toggle();
      await wait(0);
      if (loss === "navigate") window.dispatchEvent(new Event("pagehide"));
      else hid.dispatchEvent(Object.assign(new Event("disconnect"), {device}));
      pending.resolve([device]);
      await selecting;
      assert.equal(opened, delayed === "request" ? 0 : 1);
      assert.equal(device.opened, false);
      assert.equal(driver.route(pad), 0);
    }
  }
});

test("a failed release retries only the saved quiet packet, once, before closing", async () => {
  for (const persistent of [true, false]) {
    const { driver, toggle, device, pad, writes, bytes } = await open({ bluetooth: true });
    const send = device.sendReport;
    device.sendReport = async (id, data) => {
      assert.equal(device.opened, true);
      await send(id, data);
      if (!data[0] && (persistent || writes.length === 2)) throw new Error("Failed release");
    };
    await toggle();
    driver.route(pad);
    const off = bytes(0);
    off[77] = 42;
    driver.submit(bytes(1), off);
    await wait(0);
    driver.release();
    await wait(0);
    assert.deepEqual(writes, [[...bytes(1)], [...off], [...off]]);
    assert.equal(device.opened, false);
    assert.equal(driver.route(pad), 0);
  }
});

test("disconnect must finish closing the handle before a new grant", async () => {
  const { driver, toggle, device, pad, grants } = await open();
  const closing = Promise.withResolvers();
  device.close = async () => { await closing.promise; device.opened = false; };
  await toggle();
  const leaving = toggle();
  await toggle();
  assert.equal(grants.length, 1);
  assert.equal(driver.route(pad), 0);
  closing.resolve();
  await leaving;
  await wait(0);
  await toggle();
  assert.equal(grants.length, 2);
  assert.equal(driver.route(pad), 48);
  await toggle();
});

test("the approved gamepad slot cannot migrate to a replacement or a duplicate", async () => {
  for (const reason of ["missing", "replaced", "duplicate"]) {
    const { driver, toggle, device, pad, pads, bytes, writes } = await open();
    await toggle();
    assert.equal(driver.route(pad), 48);
    driver.submit(bytes(1), bytes(0));
    await wait(0);
    const other = {...pad, index: 1};
    if (reason !== "duplicate") pads[0] = null;
    pads.push(other);
    if (reason === "replaced") {
      window.dispatchEvent(Object.assign(new Event("gamepaddisconnected"), { gamepad: pad }));
    }
    assert.equal(driver.route(other), 0);
    await wait(0);
    assert.equal(device.opened, false);
    pads[0] = null;
    assert.equal(driver.route(other), 0);
    assert.deepEqual(writes.map(r => r[1]), [1, 0]);
  }
});

test("Gamepad waits for the last HID write and release, even if a duplicate appears", async () => {
  for (const change of ["disconnect", "duplicate"]) {
    const { driver, toggle, device, pad, pads, bytes, writes } = await open();
    const effect = Promise.withResolvers(), quiet = Promise.withResolvers();
    const send = device.sendReport;
    device.sendReport = async (id, data) => {
      await send(id, data);
      await (data[0] ? effect : quiet).promise;
    };
    await toggle();
    assert.equal(driver.route(pad), 48);
    driver.submit(bytes(1), bytes(0));
    if (change === "disconnect") await toggle();
    else pads.push({...pad, index: 1});
    assert.equal(driver.route(pad), 0);
    assert.equal(driver.canRumble(pad), false);
    assert.equal(driver.canRumble({...pad, id: "Other controller"}), true);
    effect.resolve();
    await wait(0);
    assert.equal(driver.canRumble(pad), false);
    assert.deepEqual(writes.map(r => r[1]), [1, 0]);
    quiet.resolve();
    await wait(0);
    assert.equal(driver.canRumble(pad), true);
  }
});

test("a late Gamepad reset cannot cancel the first adaptive effect", async () => {
  const { driver, toggle, pad, writes, bytes } = await open();
  const pending = Promise.withResolvers();
  await toggle();
  assert.equal(driver.route(pad), 48);
  driver.resetting(pending.promise, pad.index);
  driver.submit(bytes(1), bytes(0));
  await wait(0);
  assert.equal(writes.length, 0);
  pending.resolve();
  await wait(0);
  driver.submit(bytes(2), bytes(0));
  await wait(0);
  assert.deepEqual(writes.map(r => r[1]), [2]);
  await toggle();
});

test("a blocked reset affects only its slot and returns it to Gamepad", async () => {
  const { driver, toggle, device, pad, writes, bytes } = await open();
  const stalled = new Promise(() => {});
  await toggle();
  driver.route(pad);
  driver.resetting(stalled, 1);
  driver.submit(bytes(1), bytes(0));
  assert.deepEqual(writes.map(r => r[1]), [1]);
  driver.resetting(stalled, pad.index);
  driver.submit(bytes(2), bytes(0));
  await wait(180);
  assert.deepEqual(writes.map(r => r[1]), [1, 0]);
  assert.equal(device.opened, false);
  assert.equal(driver.canRumble(pad), true);
});

test("a hanging close cannot block ordinary rumble or grant the stuck handle again", async () => {
  const { driver, toggle, device, pad } = await open();
  await toggle();
  assert.equal(driver.route(pad), 48);
  device.close = () => new Promise(() => {});
  await toggle();
  assert.equal(driver.canRumble(pad), false);
  await wait(180);
  assert.equal(driver.canRumble(pad), true);
  await toggle();
  assert.equal(driver.route(pad), 0);
});

test("an unresponsive send cannot keep the release waiting forever", async () => {
  const { driver, toggle, device, pad, bytes, writes } = await open();
  const send = device.sendReport;
  device.sendReport = async (id, data) => {
    await send(id, data);
    if (data[0]) await new Promise(() => {});
  };
  await toggle();
  driver.route(pad);
  driver.submit(bytes(1), bytes(0));
  driver.release();
  await wait(180);
  assert.deepEqual(writes.map(r => r[1]), [1, 0]);
  assert.equal(device.opened, false);
});

test("an old index, missing pad or blocked Gamepad access cannot drive another pad", async () => {
  const { driver, toggle, pad, pads, bytes, writes } = await open();
  await toggle();
  assert.equal(driver.route({ ...pad, index: 1 }), 0);
  assert.equal(driver.route(pad), 48);
  driver.submit(bytes(1), bytes(0));
  await wait(0);
  pads.length = 0;
  window.dispatchEvent(new Event("gamepaddisconnected"));
  assert.deepEqual(writes.map(r => r[1]), [1, 0]);
  assert.equal(driver.route(pad), 0);
  navigator.getGamepads = () => { throw new Error("Unavailable"); };
  assert.equal(driver.route(pad), 0);
  await toggle();
});
