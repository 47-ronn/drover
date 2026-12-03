// The terminal's input layer (0.3 slice 2): a DOM KeyboardEvent → what
// PaneSend sends. The tmux key names are the console's direct-mode
// vocabulary (drover-tui/src/keys.rs is the Rust twin — one vocabulary,
// two fronts): text rides literally (`send-keys -l`), everything else
// by its tmux name. A dead combination says null — it sends nothing and
// never invents a key the wire doesn't know.

const NAMED = {
  Enter: "Enter",
  Tab: "Tab",
  Backspace: "BSpace",
  Escape: "Escape",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  Home: "Home",
  End: "End",
  PageUp: "PPage",
  PageDown: "NPage",
  Insert: "IC",
  Delete: "DC",
};

const CTRL_PUNCT = ["@", "[", "]", "\\", "^", "_"];

// {text} | {keys} | null. Named keys come first (ctrl+Enter is still
// Enter — the console's order), then ctrl → C-notation, alt → M-, a
// single printable char → text.
export function translate(e) {
  if (e.key in NAMED) return { keys: NAMED[e.key] };
  const key = e.key ?? "";
  if (e.ctrlKey) {
    const c = key.toLowerCase();
    if (c.length === 1 && c >= "a" && c <= "z") return { keys: "C-" + c };
    if (key === " ") return { keys: "C-Space" };
    if (CTRL_PUNCT.includes(key)) return { keys: "C-" + key };
    return null;
  }
  if (key.length === 1 && e.altKey) return { keys: "M-" + key.toLowerCase() };
  if (e.metaKey) return null;
  if (/^F\d+$/.test(key)) return { keys: key };
  if (key.length === 1) return { text: key };
  return null;
}

// The coalescing buffer (the console direct mode coalesces too):
// consecutive text merges into ONE invoke; a named key flushes the
// buffer first — order is the session's truth.
export class Typer {
  constructor() {
    this.buf = "";
  }
  // t: translate()'s result or null → the PaneSend payload to fire now
  // (or null: keep typing into the buffer).
  push(t) {
    if (!t) return null;
    if (t.text !== undefined) {
      this.buf += t.text;
      return null;
    }
    const send = { text: this.buf, keys: t.keys };
    this.buf = "";
    return send;
  }
  // Whatever is left (blur / pane switch / teardown).
  flush() {
    if (!this.buf) return null;
    const send = { text: this.buf, keys: null };
    this.buf = "";
    return send;
  }
}

// The paste gesture (0.3 slice 3): the terminal conventions —
// ctrl+shift+v, and shift+Insert for the other school. Plain ctrl+v is
// NOT paste: C-v belongs to the pane (vim block-select, shells read it
// as their own), it rides translate() like any other key.
export function isPaste(e) {
  if (e.shiftKey && e.key === "Insert" && !e.ctrlKey) return true;
  // A predicate answers with a verdict: Boolean coerces the short-
  // circuit (absent ctrlKey used to leak `undefined` as the answer —
  // `undefined === false` is red under node:assert/strict).
  return Boolean(e.ctrlKey && e.shiftKey && (e.key === "v" || e.key === "V"));
}

// The copy gesture (0.7 parity, the console's copy mode reason to
// exist): ctrl+shift+c — the same school as paste. Plain ctrl+c is NOT
// copy: C-c belongs to the pane (the agent's interrupt), it rides
// translate() like any other key. Shift+letter alone is a typed
// uppercase letter, not a gesture.
export function isCopy(e) {
  return Boolean(e.ctrlKey && e.shiftKey && (e.key === "c" || e.key === "C"));
}
