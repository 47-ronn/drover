// The fleet card's dialogs (0.7, the console's dialog index): the
// display's pure layer — the visible slice, the live marks, the honest
// counts and ages. The snapshot carries the host's whole index (its own
// agent reported it); this layer only decides how the eye meets it.
// Tested by node --test (dialogs.test.mjs, run in CI).

import { dotChar, dotClass } from "./panes.mjs";
import { fmtDuration } from "./transcript.mjs";

/** Rows shown before the "… N more" row takes over — the console's
    tree cap: a host with 30 dialogs stays scannable. */
export const DIALOG_CAP = 8;

/** The visible slice + how many stay behind the more-row. An empty
    index is empty, not an error; a shorter list than the cap is all
    shown. */
export function capDialogs(list, cap = DIALOG_CAP) {
  const rows = list ?? [];
  return { shown: rows.slice(0, cap), more: Math.max(0, rows.length - cap) };
}

/** One row's look: the console's dot vocabulary (live = working's ●,
    idle = ✓), the relative age. A dialog never seen active is not live
    — absent and false mean the same thing here. */
export function dialogLine(d, now) {
  const state = d.live ? "working" : "idle";
  return {
    dot: dotChar(state),
    cls: dotClass(state),
    age: `${fmtDuration(Math.max(0, now - (d.updated ?? 0)))} ago`,
  };
}

/** The host's collapsed headline: counts are facts — (0/0) stays
    honest, never a clamp. */
export function dialogCounts(list) {
  const rows = list ?? [];
  return `${rows.length} dialogs · ${rows.filter((d) => d.live).length} live`;
}

/** The resume's honest payload guard — the front refuses an empty
    prompt EARLIER than the core does (the form refuses first, the wire
    never sees a wasted dispatch). */
export function resumeError(prompt) {
  return (prompt ?? "").trim() === ""
    ? "prompt is empty — what should the host continue with?"
    : null;
}

/** The status word after a queued resume — the console's toast, short
    title included (a 60-char title would eat the status line). */
export function resumedMessage(title, agent, task) {
  const short = (title ?? "").length > 30 ? `${(title ?? "").slice(0, 30)}…` : (title ?? "");
  return `resumed "${short}" on ${agent} → task ${(task ?? "").slice(0, 8)}`;
}
