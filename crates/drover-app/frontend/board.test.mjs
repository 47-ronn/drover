// Pins for the board's pure layer (0.4): the lane→doors contract is the
// console's y/x semantics — run: node --test
// crates/drover-app/frontend/board.test.mjs (CI does exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { actionsFor, decisionMessage, needsYouCount } from "./board.mjs";

test("y answers only needs_you; x answers every live lane", () => {
  assert.deepEqual(actionsFor("needs_you"), { approve: true, cancel: true });
  assert.deepEqual(actionsFor("active"), { approve: false, cancel: true });
  assert.deepEqual(actionsFor("armed"), { approve: false, cancel: true });
});

test("history has no decision doors", () => {
  assert.deepEqual(actionsFor("done"), { approve: false, cancel: false });
  assert.deepEqual(actionsFor("ended"), { approve: false, cancel: false });
  assert.deepEqual(
    actionsFor("something-else"),
    { approve: false, cancel: false },
    "an unknown lane never screams and never acts",
  );
});

test("the board's words are the console's toasts", () => {
  assert.equal(
    decisionMessage("approve", "w667", true),
    "approved w667 — the engine dispatches on its tick",
  );
  assert.equal(decisionMessage("approve", "w667", false), "not parked at a gate");
  assert.equal(decisionMessage("cancel", "w667", true), "cancelled w667");
  assert.equal(decisionMessage("cancel", "w667", false), "already ended");
});

test("the header's loud counter counts only needs_you", () => {
  assert.equal(needsYouCount([]), 0, "an empty board never screams");
  assert.equal(
    needsYouCount([{ lane: "needs_you" }, { lane: "active" }, { lane: "needs_you" }]),
    2,
  );
  assert.equal(
    needsYouCount([{ lane: "done" }, { lane: "ended" }, { lane: "armed" }]),
    0,
    "anything not parked on a human stays quiet",
  );
  assert.equal(needsYouCount(undefined), 0, "no workflows yet is zero, not a crash");
});
