// The board's pure layer (0.4): what a lane may DO. The console's
// contract, mirrored for the front: `y` answers only a row parked at a
// gate (needs_you — the human read the note), `x` ends any LIVE row
// (needs_you / active / armed). done and ended are history, not
// patients — a decision door on them would be a lie. Unknown lanes
// (a corrupt state never screams) get no doors either.

import { fmtDuration } from "./transcript.mjs";

export function actionsFor(lane) {
  const live = lane === "needs_you" || lane === "active" || lane === "armed";
  return {
    approve: lane === "needs_you",
    cancel: live,
  };
}

// The words the board answers with — the console's own toasts, one
// honest line under the card header. ok=false is the door refusing, not
// an error: the store said no because the row moved on.
export function decisionMessage(kind, name, ok) {
  if (kind === "approve") {
    return ok ? `approved ${name} — the engine dispatches on its tick` : "not parked at a gate";
  }
  return ok ? `cancelled ${name}` : "already ended";
}

// The header's one loud counter (the console's `!! N needs you`): how
// many rows are parked on a human RIGHT NOW. Zero stays quiet — the
// badge appears only when a human is actually wanted.
export function needsYouCount(workflows) {
  return (workflows ?? []).filter((w) => w.lane === "needs_you").length;
}

// The board's live filter (0.7 parity, the console's `/`): substring,
// case-insensitive across the workflow name, its destination agent and
// its note — `fail` narrows to failed runs, `local` to the local
// companion's. Empty query matches everything (the fast path). The
// filter only narrows visibility; it never reorders the board. Mirrors
// wf_filter.rs row_matches — one semantics, two fronts.
export function rowMatches(name, dstAgent, note, query) {
  const q = (query ?? "").toLowerCase();
  if (q === "") return true;
  return (
    (name ?? "").toLowerCase().includes(q) ||
    (dstAgent ?? "").toLowerCase().includes(q) ||
    (note ?? "").toLowerCase().includes(q)
  );
}

// Filter the board rows, preserving the snapshot's order. Empty query is
// the fast path (the same array, no copy).
export function filterWorkflows(workflows, query) {
  const rows = workflows ?? [];
  if ((query ?? "") === "") return rows;
  return rows.filter((w) => rowMatches(w.name, w.dst_agent, w.note, query));
}

// The deadline's words (engine::fmt_age_until): a past or exact
// deadline is "now", a future one is "in 4m".
function until(deadline, now) {
  return deadline <= now ? "now" : `in ${fmtDuration(deadline - now)}`;
}

// The contract card's body (0.4 master/detail): the console's right
// pane (detail.rs wf_detail) word for word — state, join with numbered
// sources, the whole prompt, the verify step, iterations, the wake
// deadline, the gate, the note, and the two ages. Optional facts are
// absent when the workflow doesn't carry them — never blank lines.
export function contractLines(w, now) {
  const lines = [
    `state   ${w.state}`,
    `join    ${w.join} over ${w.sources.length} source(s) → dst ${w.dst_agent}`,
    ...w.sources.map((s, i) => `  ${i + 1}. ${s.agent}#${s.task}`),
    `prompt  ${w.prompt}`,
  ];
  if (w.verify) lines.push(`verify  ${w.verify.agent} $ ${w.verify.command}`);
  lines.push(`iter    ${w.iterations}/${w.max_iterations}`);
  if (w.wake_at !== null && w.wake_at !== undefined) {
    lines.push(`wake    fires ${until(w.wake_at, now)}`);
  }
  if (w.require_gate) lines.push("gate    human approval required");
  if (w.note) lines.push(`note    ${w.note}`);
  lines.push(
    `age     created ${fmtDuration(Math.max(0, now - w.created_at))} ago · ` +
      `last transition ${fmtDuration(Math.max(0, now - w.state_changed_at))} ago`,
  );
  return lines.join("\n");
}
