// The terminal's pure layer (0.3 slice 1, read-only): compozy
// terminal-wire v3 frames arrive as Tauri events. A screen is a FULL
// frame every time (tmux capture is the truth) — the buffer replaces,
// never merges. Panes keep separate buffers; `exit` remembers the
// goodbye — a dead pane's last screen must never show again.

// buf: Map<target, string | null> — string = the screen, null = exited.
// `screenOf` says which: undefined = never seen, null = exited.
export function applyFrame(buf, frame) {
  if (frame.op === "output") {
    buf.set(frame.target, frame.data);
  } else if (frame.op === "exit") {
    buf.set(frame.target, null);
  }
  return buf;
}

export function screenOf(buf, target) {
  return buf.has(target) ? buf.get(target) : undefined;
}

// --- the scrolled view (0.3 slice 3 — scrollback) --------------------------

// How far back a scrolled read reaches: the console's own default
// (drover-core/src/config.rs DEFAULT_SCROLLBACK).
export const SCROLLBACK_LINES = 400;

// What the screen card shows: the fetched history (`frozen`, from
// pane_scrollback) while scrolled, else the live buffer's frame. While
// frozen the live frame stream keeps filling the buffer but the VIEW
// stands still — a snapshot you scrolled into must not flicker under
// fresh frames. `exit` still wins: a dead pane's last screen is a lie,
// frozen or not. undefined (never peeked) keeps its own honesty too.
export function screenOrFrozen(frozen, buf, target) {
  const screen = screenOf(buf, target);
  if (screen === null) return { text: null, live: false };
  if (screen === undefined) return { text: undefined, live: false };
  if (frozen !== null) return { text: frozen, live: false };
  return { text: screen, live: true };
}
