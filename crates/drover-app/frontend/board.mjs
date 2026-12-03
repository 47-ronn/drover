// The board's pure layer (0.4): what a lane may DO. The console's
// contract, mirrored for the front: `y` answers only a row parked at a
// gate (needs_you — the human read the note), `x` ends any LIVE row
// (needs_you / active / armed). done and ended are history, not
// patients — a decision door on them would be a lie. Unknown lanes
// (a corrupt state never screams) get no doors either.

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
