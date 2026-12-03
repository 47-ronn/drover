// Pins for the input layer: the key vocabulary is the console's
// direct-mode twin (drover-tui/src/keys.rs) — run: node --test
// crates/drover-app/frontend/keys.test.mjs (CI does exactly that).

import test from "node:test";
import assert from "node:assert/strict";
import { translate, Typer, isPaste, isCopy } from "./keys.mjs";

const base = { ctrlKey: false, altKey: false, metaKey: false, shiftKey: false };

function key(k, mods = {}) {
  return translate({ ...base, ...mods, key: k });
}

test("printable chars are text and keep case and punctuation", () => {
  assert.deepEqual(key("a"), { text: "a" });
  assert.deepEqual(key("A"), { text: "A" });
  assert.deepEqual(key("?"), { text: "?" });
  assert.deepEqual(key(" "), { text: " " });
});

test("editing and navigation keys use the tmux names", () => {
  for (const [k, name] of [
    ["Enter", "Enter"],
    ["Tab", "Tab"],
    ["Backspace", "BSpace"],
    ["Escape", "Escape"],
    ["ArrowUp", "Up"],
    ["ArrowDown", "Down"],
    ["ArrowLeft", "Left"],
    ["ArrowRight", "Right"],
    ["Home", "Home"],
    ["End", "End"],
    ["PageUp", "PPage"],
    ["PageDown", "NPage"],
    ["Insert", "IC"],
    ["Delete", "DC"],
  ]) {
    assert.deepEqual(key(k), { keys: name }, k);
  }
});

test("ctrl is C-notation, alt is meta, meta alone is dead", () => {
  assert.deepEqual(key("c", { ctrlKey: true }), { keys: "C-c" });
  assert.deepEqual(key("C", { ctrlKey: true }), { keys: "C-c" }, "case normalises");
  assert.deepEqual(key(" ", { ctrlKey: true }), { keys: "C-Space" });
  assert.deepEqual(key("b", { altKey: true }), { keys: "M-b" });
  assert.equal(key("x", { metaKey: true }), null);
  assert.equal(key("F5", { ctrlKey: true }), null, "ctrl+F-keys are dead");
});

test("F-keys are themselves, unhandled keys are dead", () => {
  assert.deepEqual(key("F5"), { keys: "F5" });
  assert.equal(key("Shift"), null);
  assert.equal(key("Dead"), null);
});

test("the Typer coalesces text and flushes on a named key, in order", () => {
  const t = new Typer();
  assert.equal(t.push(key("d")), null, "typing stays in the buffer");
  assert.equal(t.push(key("r")), null);
  const send = t.push(key("Enter"));
  assert.deepEqual(send, { text: "dr", keys: "Enter" }, "buffer flushes FIRST");
  assert.equal(t.buf, "", "the buffer is empty after a flush");
});

test("the Typer's flush yields plain text and empties", () => {
  const t = new Typer();
  t.push(key("h"));
  t.push(key("i"));
  assert.deepEqual(t.flush(), { text: "hi", keys: null });
  assert.equal(t.flush(), null, "nothing left");
});

test("paste is ctrl+shift+v and shift+Insert — never plain ctrl+v", () => {
  assert.equal(isPaste({ key: "v", ctrlKey: true, shiftKey: true }), true);
  assert.equal(
    isPaste({ key: "V", ctrlKey: true, shiftKey: true }),
    true,
    "caps-lock must not hide the paste gesture",
  );
  assert.equal(isPaste({ key: "Insert", shiftKey: true }), true);
  assert.equal(
    isPaste({ key: "v", ctrlKey: true, shiftKey: false }),
    false,
    "plain ctrl+v belongs to the pane (C-v), not to paste",
  );
  assert.equal(isPaste({ key: "v", shiftKey: true }), false);
  assert.equal(isPaste({ key: "Insert" }), false, "bare Insert is the pane's IC");
  assert.deepEqual(
    translate({ ...base, ctrlKey: true, key: "v" }),
    { keys: "C-v" },
    "ctrl+v rides translate like any other key",
  );
});

test("copy is ctrl+shift+c — never plain ctrl+c", () => {
  assert.equal(isCopy({ key: "c", ctrlKey: true, shiftKey: true }), true);
  assert.equal(
    isCopy({ key: "C", ctrlKey: true, shiftKey: true }),
    true,
    "caps-lock must not hide the copy gesture",
  );
  assert.equal(
    isCopy({ key: "c", ctrlKey: true, shiftKey: false }),
    false,
    "plain ctrl+c belongs to the pane (the interrupt), not to copy",
  );
  assert.equal(isCopy({ key: "c", shiftKey: true }), false, "shift+c is a typed letter");
  assert.equal(isCopy({ key: "c", ctrlKey: false, shiftKey: true, metaKey: false }), false);
  assert.equal(isCopy({ key: "v", ctrlKey: true, shiftKey: true }), false, "paste owns ctrl+shift+v");
  assert.deepEqual(
    translate({ ...base, ctrlKey: true, shiftKey: true, key: "c" }),
    { keys: "C-c" },
    "translate still normalises the combination — the app routes copy BEFORE the pane sees it",
  );
});
