import test from "node:test";
import assert from "node:assert/strict";
import { applyFrame, screenOf } from "./terminal.mjs";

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
