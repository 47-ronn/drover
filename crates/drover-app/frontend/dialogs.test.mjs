// Pins for the dialogs' pure layer (0.7, the console's dialog index) —
// run: node --test crates/drover-app/frontend/dialogs.test.mjs (CI does
// exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { capDialogs, dialogLine, dialogCounts, resumeError, resumedMessage, DIALOG_CAP } from "./dialogs.mjs";

test("the cap shows the newest and counts what stays behind", () => {
  const ten = Array.from({ length: 10 }, (_, i) => ({ id: `d${i}` }));
  const { shown, more } = capDialogs(ten);
  assert.equal(shown.length, DIALOG_CAP, "the newest eight ride the first page");
  assert.deepEqual(shown.map((d) => d.id), ten.slice(0, 8).map((d) => d.id), "order is the index's");
  assert.equal(more, 2, "the more-row counts the rest");
});

test("a short index is all shown, an absent one is empty — never a crash", () => {
  assert.deepEqual(capDialogs([{ id: "a" }]), { shown: [{ id: "a" }], more: 0 });
  assert.deepEqual(capDialogs([]), { shown: [], more: 0 });
  assert.deepEqual(capDialogs(undefined), { shown: [], more: 0 }, "no scan yet is empty, not a throw");
});

test("the live mark speaks the panes' dot vocabulary", () => {
  const live = dialogLine({ live: true, updated: 60_000 }, 120_000);
  assert.equal(live.dot, "●");
  assert.equal(live.cls, "dot working", "live borrows working's one meaning");
  const idle = dialogLine({ updated: 60_000 }, 120_000);
  assert.equal(idle.dot, "✓", "absent live is not live");
  assert.equal(idle.cls, "dot idle");
  assert.equal(live.age, "1m ago", "the age line is the console's clock");
  assert.equal(dialogLine({ updated: undefined }, 120_000).age, "2m ago", "no timestamp is now, not NaN");
});

test("the counts are facts, including (0/0)", () => {
  assert.equal(dialogCounts([]), "0 dialogs · 0 live", "empty stays honest, no max(1) clamp");
  assert.equal(dialogCounts(undefined), "0 dialogs · 0 live");
  assert.equal(
    dialogCounts([{ live: true }, { live: false }, { live: true }]),
    "3 dialogs · 2 live",
  );
});

test("the front refuses an empty resume prompt earlier than the core", () => {
  assert.equal(resumeError(""), "prompt is empty — what should the host continue with?");
  assert.equal(resumeError("   "), "prompt is empty — what should the host continue with?", "whitespace is empty");
  assert.equal(resumeError("carry on"), null);
  assert.equal(resumeError(undefined), "prompt is empty — what should the host continue with?");
});

test("the resumed word is the console's toast, title shortened", () => {
  assert.equal(
    resumedMessage("fix the build", "kkk", "task-abcd1234"),
    `resumed "fix the build" on kkk → task task-abc`,
  );
  const long = resumedMessage("a very long dialog title that keeps going and going", "kkk", "t1");
  assert.ok(long.includes("…"), "a long title is cut, not wrapped");
  assert.ok(long.length < 80, "the status line stays a line");
});
