// Pins for the transcript's pure layer (0.4): the console's `t` words —
// run: node --test crates/drover-app/frontend/transcript.test.mjs (CI
// does exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { stripAnsi, fmtAge, formatTask } from "./transcript.mjs";

test("ANSI never paints: SGR colors and OSC junk are stripped", () => {
  assert.equal(stripAnsi("[31mred[0m plain"), "red plain");
  assert.equal(stripAnsi("]0;titletext"), "text", "OSC title sets ride out");
  assert.equal(stripAnsi("ok\r\ndone"), "ok\r\ndone", "CRs are the format's job, not ANSI's");
  assert.equal(stripAnsi(undefined), "", "absent output is empty, never the word undefined");
});

test("the clock speaks the console's words", () => {
  const now = 1_000_000;
  assert.equal(fmtAge(undefined, now), "—", "absent stays a dash");
  assert.equal(fmtAge(now - 42_000, now), "42s", "sub-minute is seconds");
  assert.equal(fmtAge(now - 5 * 60_000, now), "5m");
  assert.equal(fmtAge(now - 2 * 3600_000 + 30 * 60_000 - 30 * 60_000, now), "2h 0m");
  assert.equal(fmtAge(now - 26 * 3600_000, now), "1d 2h");
});

test("a done task paints header facts and the output section", () => {
  const { header, body } = formatTask(
    {
      id: "task-9",
      status: "done",
      exit_code: 0,
      created_at: 1_000_000 - 30_000,
      started_at: 1_000_000 - 25_000,
      finished_at: 1_000_000 - 5_000,
      result: "MARKER-OUT\n",
    },
    1_000_000,
  );
  assert.deepEqual(header, [
    "task     task-9",
    "status   done",
    "exit     0",
    "created  30s ago",
    "started  25s ago",
    "finished 5s ago",
  ]);
  assert.equal(body, "── output ──\nMARKER-OUT");
});

test("failure tells the whole truth: output then error, nothing truncated", () => {
  const { body } = formatTask(
    {
      id: "t",
      status: "failed",
      exit_code: 1,
      created_at: 0,
      result: "partial  output",
      error: "runner died\n",
    },
    60_000,
  );
  assert.equal(body, "── output ──\npartial  output\n\n── error ──\nrunner died");
});

test("a task with neither output nor error says so — never an empty card", () => {
  const { body } = formatTask({ id: "t", status: "queued", created_at: 0 }, 1_000);
  assert.equal(body, "(no output)");
});
