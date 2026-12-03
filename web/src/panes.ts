// The fleet tree's dots, pure (stage 0.2, slice 2). The server detects
// with the SAME function as the console (core agent_state) and sends the
// console's words; this layer only decides how they LOOK and in which
// order the eye meets them. Tested with node --test (panes.test.ts).

export interface PaneView {
  target: string;
  window: string;
  command: string;
  state: string | null;
}

/** The one-cell mark — the console's own icons, not a renaming. */
export function dotChar(state: string | null): string {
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
    bare mark. */
export function dotClass(state: string | null): string {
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
export function orderPanes(panes: PaneView[]): PaneView[] {
  const waiting = panes.filter((p) => p.state === "waiting");
  const rest = panes.filter((p) => p.state !== "waiting");
  return [...waiting, ...rest];
}
