// Pins for the board's pure layer (0.4): the lane→doors contract is the
// console's y/x semantics — run: node --test
// crates/drover-app/frontend/board.test.mjs (CI does exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { actionsFor, contractLines, decisionMessage, needsYouCount } from "./board.mjs";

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

test("the contract card speaks the console's right pane, word for word", () => {
  const w = {
    id: "11ff1b67",
    name: "w670",
    state: "needs_human:gate",
    lane: "needs_you",
    join: "all",
    sources: [
      { agent: "kkk", task: "t1" },
      { agent: "kkk", task: "t2" },
    ],
    dst_agent: "local",
    prompt: "say the marker",
    verify: { agent: "local", command: "test -f x" },
    iterations: 0,
    max_iterations: 3,
    require_gate: true,
    note: "gate",
    wake_at: null,
    created_at: 0,
    state_changed_at: 60_000,
  };
  const body = contractLines(w, 90_000);
  const lines = body.split("\n");
  assert.equal(lines[0], "state   needs_human:gate");
  assert.equal(lines[1], "join    all over 2 source(s) → dst local");
  assert.equal(lines[2], "  1. kkk#t1", "sources are numbered like the console's");
  assert.equal(lines[3], "  2. kkk#t2");
  assert.equal(lines[4], "prompt  say the marker");
  assert.equal(lines[5], "verify  local $ test -f x");
  assert.equal(lines[6], "iter    0/3");
  assert.equal(lines[7], "gate    human approval required");
  assert.equal(lines[8], "note    gate");
  assert.equal(
    lines[9],
    "age     created 1m ago · last transition 30s ago",
    "both clocks speak the console's duration words",
  );
});

test("optional contract facts are absent, never blank lines", () => {
  const body = contractLines(
    {
      id: "b",
      name: "w-b",
      state: "armed",
      join: "any",
      sources: [],
      dst_agent: "local",
      prompt: "p",
      iterations: 0,
      max_iterations: 1,
      require_gate: false,
      created_at: 60_000,
      state_changed_at: 60_000,
    },
    60_000,
  );
  assert.ok(!body.includes("verify"), "no verify step — no line");
  assert.ok(!body.includes("gate"), "ungated — no line");
  assert.ok(!body.includes("wake"), "no deadline — no line");
  assert.ok(!body.includes("note"), "no note — no line");
  assert.equal(
    body.split("\n")[1],
    "join    any over 0 source(s) → dst local",
    "zero sources is a fact, not a blank",
  );
});

test("a wake deadline speaks the engine's until-words", () => {
  const mk = (wake_at) => ({
    id: "t", name: "w-t", state: "armed", join: "all", sources: [],
    dst_agent: "local", prompt: "p", iterations: 0, max_iterations: 1,
    require_gate: false, created_at: 0, state_changed_at: 0, wake_at,
  });
  const body = contractLines(mk(240_000), 0);
  assert.ok(body.includes("wake    fires in 4m"), body);
  const now = contractLines(mk(60_000), 60_000);
  assert.ok(now.includes("wake    fires now"), now, "a due deadline says now");
});
