// Pins for the tree's look-and-order layer. Run: node --test
// crates/drover-app/frontend/ (CI does exactly that — the box has no
// node, so the runner is the live proof).

import test from "node:test";
import assert from "node:assert/strict";
import { dotChar, dotClass, orderPanes } from "./panes.mjs";

const pane = (target, state) => ({
  target,
  window: "ra:0.0",
  command: "opencode",
  state,
});

test("the dot is the console's mark, one class per meaning", () => {
  assert.equal(dotChar("working"), "●");
  assert.equal(dotChar("waiting"), "◐");
  assert.equal(dotChar("idle"), "✓");
  assert.equal(dotChar("dead"), "✝");
  assert.equal(dotChar(null), "·", "unseen is a bare mark, not a fake dot");
  assert.equal(dotClass("waiting"), "dot waiting");
  assert.equal(dotClass("working"), "dot working");
  assert.equal(dotClass(null), "dot unseen");
});

test("a garbled state never paints a lane", () => {
  assert.equal(dotChar("busy!!"), "·");
  assert.equal(dotClass("busy!!"), "dot unseen");
});

test("waiting panes come first, the rest keep their order", () => {
  const panes = [
    pane("%1", "idle"),
    pane("%2", "waiting"),
    pane("%3", "working"),
    pane("%4", "waiting"),
  ];
  const out = orderPanes(panes).map((p) => p.target);
  assert.deepEqual(out, ["%2", "%4", "%1", "%3"], "the eye starts where it is needed");
});

test("ordering is stable and empty-safe", () => {
  const panes = [pane("%1", "working"), pane("%2", "idle")];
  assert.deepEqual(orderPanes(panes).map((p) => p.target), ["%1", "%2"]);
  assert.deepEqual(orderPanes([]), []);
});
