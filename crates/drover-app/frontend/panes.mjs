// The fleet tree's look-and-order layer, pure (the vanilla front's
// counterpart of the console's own marks). The server detects with the
// SAME function as the console (core agent_state) and sends the
// console's words; this layer only decides how they LOOK and in which
// order the eye meets them. Tested by node --test (panes.test.mjs, run
// in CI) — the same pins the React front carried.

/** The one-cell mark — the console's own icons, not a renaming. */
export function dotChar(state) {
  switch (state) {
    case "working":
      return "●";
    case "waiting":
      return "◐";
    case "idle":
      return "✓";
    case "dead":
      return "✝";
    default:
      return "·"; // alive per tmux, screen unseen yet
  }
}

/** One meaning per color: waiting is destructive (a human is wanted),
    working is brand (on the move), idle and dead stay quiet, unseen is a
    bare mark. A garbled word never paints a lane. */
export function dotClass(state) {
  switch (state) {
    case "working":
      return "dot working";
    case "waiting":
      return "dot waiting";
    case "idle":
      return "dot idle";
    case "dead":
      return "dot dead";
    default:
      return "dot unseen";
  }
}

/**
 * The eye starts where it is needed: waiting panes first (compozy's
 * subagent order), everything else keeps the host's own (tmux) order.
 * Stable — no shuffling between frames.
 */
export function orderPanes(panes) {
  return [
    ...panes.filter((p) => p.state === "waiting"),
    ...panes.filter((p) => p.state !== "waiting"),
  ];
}
