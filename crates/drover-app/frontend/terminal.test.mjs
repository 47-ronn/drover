import test from "node:test";
import assert from "node:assert/strict";
import { applyFrame, screenOf, screenOrFrozen, SCROLLBACK_LINES } from "./terminal.mjs";

test("output is a full frame: it replaces, never merges", () => {
  const buf = applyFrame(new Map(), {
    op: "output",
    target: "ra:0.0",
    data: "$ ls\nbuild",
  });
  assert.equal(screenOf(buf, "ra:0.0"), "$ ls\nbuild");
  applyFrame(buf, { op: "output", target: "ra:0.0", data: "done" });
  assert.equal(screenOf(buf, "ra:0.0"), "done");
});

test("different panes keep different screens", () => {
  const buf = applyFrame(new Map(), { op: "output", target: "a:0.0", data: "A" });
  applyFrame(buf, { op: "output", target: "a:0.1", data: "B" });
  assert.equal(screenOf(buf, "a:0.0"), "A");
  assert.equal(screenOf(buf, "a:0.1"), "B");
});

test("exit remembers the goodbye — the last screen never shows again", () => {
  const buf = applyFrame(new Map(), { op: "output", target: "ra:0.0", data: "hi" });
  applyFrame(buf, { op: "exit", target: "ra:0.0" });
  assert.equal(screenOf(buf, "ra:0.0"), null);
});

test("never-seen and exited say different things", () => {
  const buf = applyFrame(new Map(), { op: "output", target: "a:0.0", data: "x" });
  assert.equal(screenOf(buf, "a:0.9"), undefined, "never seen");
  assert.equal(screenOf(buf, "a:0.0"), "x");
  applyFrame(buf, { op: "exit", target: "a:0.0" });
  assert.equal(screenOf(buf, "a:0.0"), null, "exited");
});

test("unknown ops are ignored honestly", () => {
  const buf = applyFrame(new Map(), { op: "presence", target: "x" });
  assert.equal(buf.size, 0);
});

// --- the scrolled view (0.3 slice 3) ---------------------------------------

test("frozen wins over live frames, the buffer keeps truth underneath", () => {
  const buf = applyFrame(new Map(), { op: "output", target: "a:0.0", data: "live" });
  const v = screenOrFrozen("old-1\nold-2", buf, "a:0.0");
  assert.deepEqual(v, { text: "old-1\nold-2", live: false }, "the view froze on history");
  assert.equal(screenOf(buf, "a:0.0"), "live", "the buffer still holds the live frame");
  applyFrame(buf, { op: "output", target: "a:0.0", data: "newer-live" });
  assert.deepEqual(
    screenOrFrozen("old-1\nold-2", buf, "a:0.0"),
    { text: "old-1\nold-2", live: false },
    "a fresh frame must not repaint the snapshot you scrolled into",
  );
});

test("live shows the buffer's frame and says so", () => {
  const buf = applyFrame(new Map(), { op: "output", target: "a:0.0", data: "live" });
  assert.deepEqual(screenOrFrozen(null, buf, "a:0.0"), { text: "live", live: true });
});

test("exit beats the freeze — a dead pane's last screen is a lie", () => {
  const buf = applyFrame(new Map(), { op: "output", target: "a:0.0", data: "live" });
  applyFrame(buf, { op: "exit", target: "a:0.0" });
  assert.deepEqual(
    screenOrFrozen("old-1", buf, "a:0.0"),
    { text: null, live: false },
    "the goodbye wins even while scrolled",
  );
});

test("never-peeked keeps its own honesty, frozen or not", () => {
  const buf = new Map();
  assert.deepEqual(screenOrFrozen(null, buf, "a:0.9"), { text: undefined, live: false });
  assert.deepEqual(screenOrFrozen("old", buf, "a:0.9"), { text: undefined, live: false });
});

test("the scrollback depth is the console's default (config.rs)", () => {
  assert.equal(SCROLLBACK_LINES, 400);
});
