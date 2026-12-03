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
