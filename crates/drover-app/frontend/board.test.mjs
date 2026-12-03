// Pins for the board's pure layer (0.4): the lane→doors contract is the
// console's y/x semantics — run: node --test
// crates/drover-app/frontend/board.test.mjs (CI does exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { actionsFor, contractLines, decisionMessage, filterWorkflows, needsYouCount, rowMatches } from "./board.mjs";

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

// --- the live filter (0.7, the console's `/`) ------------------------------

test("the filter matches name, dst agent and note, case-insensitively", () => {
  assert.equal(rowMatches("w671", "local", "gate", "w671"), true, "by name");
  assert.equal(rowMatches("w671", "local", "gate", "LOCAL"), true, "by agent");
  assert.equal(rowMatches("w671", "local", "no sources — vacuously met", "VACUOUS"), true, "by note");
  assert.equal(rowMatches("w671", "local", "gate", "kkk"), false, "a stranger narrows to nothing");
});

test("an empty query is the whole board, never a crash", () => {
  assert.equal(rowMatches("w", "local", "", ""), true);
  assert.equal(rowMatches("w", "local", "", undefined), true, "no query typed yet");
  assert.deepEqual(filterWorkflows([], ""), []);
  assert.equal(filterWorkflows(undefined, "x").length, 0, "no snapshot yet is zero rows, not a throw");
});

test("the filter narrows in board order, preserving the snapshot", () => {
  const rows = [
    { name: "w-a", dst_agent: "local", note: "boom" },
    { name: "w-b", dst_agent: "kkk", note: "gate" },
    { name: "w-c", dst_agent: "local", note: "audit" },
  ];
  assert.deepEqual(filterWorkflows(rows, "local"), [rows[0], rows[2]], "order is the board's, not the filter's");
  assert.deepEqual(filterWorkflows(rows, "audit"), [rows[2]]);
  assert.deepEqual(filterWorkflows(rows, "w-"), rows, "a matching-everything query keeps every row");
  assert.equal(filterWorkflows(rows, ""), rows, "empty query is the fast path: the same array, no copy");
  assert.equal(filterWorkflows(rows, "").length, 3, "empty query = the whole board");
});

test("a filtered board counts honestly", () => {
  const rows = [
    { name: "w-a", dst_agent: "local", note: "" },
    { name: "w-b", dst_agent: "kkk", note: "" },
  ];
  assert.equal(filterWorkflows(rows, "local").length, 1, "1 of 2 — the count the header says");
  assert.equal(filterWorkflows(rows, "nomatch").length, 0, "0 of 2 — zero is a fact, not a blank");
});
