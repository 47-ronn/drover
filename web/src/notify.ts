// The NEEDS YOU alarm, browser edition — the web's OSC 9.
//
// The console already refuses to let a parked workflow be quiet (TUI
// `notify.rs`): one alarm per transition into needs_human, and a reason
// change while parked is not a new alarm. This module is the same pure
// decision layer for the page — `App` constructs the `Notification`s.
//
// Policy (mirrors drover-tui/src/notify.rs):
// - the FIRST snapshot seeds silently: history is not news, and the
//   operator opening the page sees the badge, not a stack of stale alarms;
// - inside a live stream, a workflow that parks announces exactly once;
// - still parked on later frames announces nothing (once per transition);
// - leaving needs_you and parking again announces again (a new transition).

export interface NotifyFlow {
  id: string;
  name: string;
  lane: string;
}

/** id → last seen lane. */
export type SeenLanes = Map<string, string>;

export interface NotificationDecision {
  /** Workflows that just entered needs_you — emit one notification each. */
  announce: NotifyFlow[];
  /** The map to carry into the next frame. */
  seen: SeenLanes;
}

/**
 * Diff `flows` against `prev` (`null` = first snapshot: seed only) and
 * return the fresh needs_you entries plus the advanced seen-map. The seen
 * map advances on EVERY call — even when the caller will not emit — so a
 * chip enabled mid-session never replays parks that predate it.
 */
export function decideNotifications(
  prev: SeenLanes | null,
  flows: NotifyFlow[],
): NotificationDecision {
  const seen: SeenLanes = new Map(prev ?? []);
  const announce: NotifyFlow[] = [];
  if (prev === null) {
    for (const f of flows) seen.set(f.id, f.lane);
    return { announce, seen };
  }
  for (const f of flows) {
    const was = seen.get(f.id);
    if (f.lane === "needs_you" && was !== "needs_you") announce.push(f);
    seen.set(f.id, f.lane);
  }
  return { announce, seen };
}
