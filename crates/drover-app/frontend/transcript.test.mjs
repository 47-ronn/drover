// Pins for the transcript's pure layer (0.4): the console's `t` words —
// run: node --test crates/drover-app/frontend/transcript.test.mjs (CI
// does exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { stripAnsi, fmtAge, formatTask } from "./transcript.mjs";

// ANSI junk in these pins is built from char codes — naked escape
// bytes in a JS source have already been mangled once by tooling
// (the wave-668 lesson): a regex that silently stripped nothing.
const ESC = String.fromCharCode(27);
const BEL = String.fromCharCode(7);

test("ANSI never paints: SGR colors and OSC junk are stripped", () => {
  assert.equal(stripAnsi(ESC + "[31mred" + ESC + "[0m plain"), "red plain");
  assert.equal(stripAnsi(ESC + "]0;title" + BEL + "text"), "text", "OSC title sets ride out");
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
      result: `partial ${ESC}[31m output`, // ANSI junk rides, never paints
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

test("the verify journal rides below the task's own sections — the console's words", () => {
  const verify = [
    "",
    "── verify journal ──",
    "$ echo MARKER-669-VERIFY",
    "exit 0",
    "MARKER-669-VERIFY",
  ];
  const { body } = formatTask(
    { id: "t", status: "done", exit_code: 0, created_at: 0, result: "MARKER-DONE\n" },
    1_000,
    verify,
  );
  const out = body.indexOf("── output ──");
  const journal = body.indexOf("── verify journal ──");
  assert.ok(journal > out, "the WHY comes after the task's own truth");
  assert.ok(body.includes("$ echo MARKER-669-VERIFY"), "the pass's command rides");
  assert.ok(body.includes("MARKER-669-VERIFY"), "the pass's evidence rides");
  assert.match(body.slice(journal - 2), /^\n\n/, "a blank line separates the sections");
});

test("no verify journal — the body stays exactly the task's own truth", () => {
  const plain = formatTask(
    { id: "t", status: "done", exit_code: 0, created_at: 0, result: "out\n" },
    1_000,
  );
  const withEmpty = formatTask(
    { id: "t", status: "done", exit_code: 0, created_at: 0, result: "out\n" },
    1_000,
    [],
  );
  assert.equal(plain.body, withEmpty.body, "an empty journal adds nothing");
  assert.ok(!plain.body.includes("verify"), "no header word without passes");
});

test("a silent task still shows its verify journal — the evidence is held", () => {
  const { body } = formatTask(
    { id: "t", status: "done", exit_code: 0, created_at: 0 },
    1_000,
    ["", "── verify journal ──", "$ true", "exit 0"],
  );
  assert.ok(body.startsWith("(no output)"), "the honest empty word stays");
  assert.ok(body.includes("── verify journal ──"), "and the journal rides below it");
});
