// The entry module's pin: app.js is imported by NO other test, and no
// Rust gate sees JS — a parser error ships a STATIC page (found live in
// wave 664: the fleet rendered "Reaching the room…" forever). The
// dynamic import below IS the gate: it rejects on any parse error.

import test from "node:test";
import assert from "node:assert/strict";

test("the front's entry module parses over a mocked __TAURI__", async () => {
  function fakeEl() {
    return {
      className: "",
      textContent: "",
      hidden: false,
      dataset: {},
      append() {},
      addEventListener() {},
      setAttribute() {},
      replaceChildren() {},
    };
  }
  globalThis.window = {
    __TAURI__: {
      core: {
        invoke: async () => ({
          room: "",
          connected: false,
          me: "",
          agents: [],
          workflows: [],
          updated_at: 0,
        }),
      },
      event: { listen: async () => {} },
    },
  };
  globalThis.document = {
    getElementById: () => fakeEl(),
    createElement: () => fakeEl(),
    querySelectorAll: () => [],
    // the board's keydown rides a top-level listener (0.4) — the import
    // must find it, or the parser gate rejects a healthy module
    addEventListener() {},
  };
  // the boot retry is runtime, not import truth — a live interval would
  // keep the event loop (and this pin) alive forever
  globalThis.setInterval = () => 0;
  await assert.doesNotReject(() => import("./app.js"));
});
