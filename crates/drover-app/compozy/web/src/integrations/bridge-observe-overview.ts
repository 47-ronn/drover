// Their Home (0.6 slice 14): the overview family — /api/observe/overview
// is the ONE door their landing screen reads, so it speaks the fleet's
// whole truth; the payload mappers (task/run) are the same words the
// task doors speak next door (the 1051 law: one fact, one word, N
// doors). Cut verbatim from bridge-observe.ts (0.11 re-tightening,
// 1096: the module drifted past the house <1000 as the doors grew).
// Zero behavior change — the entry's re-export chain carries every
// name exactly as before.
import type { JournalLine, Snapshot } from "./bridge-core";
import { iso, nowIso, snapshot } from "./bridge-core";
import { SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID } from "./bridge-sessions";
import { QUEUE_BACKLOG_AFTER_MS, taskStateOf } from "./bridge-observe";

// ---- their Home (0.6 slice 14): /api/observe/overview is the ONE door
// ---- their landing screen reads — so it speaks the fleet's whole truth. ----
// Attention IS the parked gates (the bell's rows, one fact two doors);
// today and outcomes ARE the journal's endings; the pulse IS the
// journal's hours; usage and hooks are honest zeros — the fleet meters
// no tokens and runs no hooks, and their own empty fixture renders
// that truth (cost reads "cost unavailable", not a fake currency).
// The live beat already rides the journal stream (slice 11): a task.*
// line invalidates this door, so a workflow firing or ending repaints
// Home within their refetch cadence.

// The journal's end-of-work family: `workflow <name> ended <word>` and
// the stall's bare `workflow <name> stalled` (the orchestrator's own
// ending note). Peer task notes (`task <id> → Done`) are the pane's
// status arriving early — the SAME fact as the workflow's ending, not
// a second one; counting them would double-count the dispatch.
export function endingOutcome(line: string): "completed" | "failed" | "canceled" | null {
  if (!line.startsWith("workflow ")) return null;
  if (line.includes(" ended ")) {
    if (line.endsWith(" ended done")) return "completed";
    if (line.endsWith(" ended failed")) return "failed";
    return "canceled"; // cancelled, exhausted — every other ending is cancel-class
  }
  if (line.endsWith(" stalled")) return "canceled";
  return null;
}

// Their wire dates are local-day keys ("2026-07-22"): the daemon
// buckets by its own wall clock, and so does the fleet's journal.
export const dayKey = (ms: number): string => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

export const OVERVIEW_WINDOW_DAYS = 14; // their outcomes and pulse both say 14
export const WEEK_MS = 86_400_000;

export function overviewOf(
  snap: Snapshot,
  journal: JournalLine[],
  usageWindowDays: number,
  now: number = Date.now()
): Record<string, unknown> {
  // The gates: the same rows the bell serves (slice 13). The verbs the
  // fleet honors ride in `actions` — their zone renders buttons from
  // this list, so an unhonored verb is never shown. `notification_id`
  // carries the acknowledge (the mapped bell door — 204, the board
  // re-asserts).
  const parked = snap.workflows.filter((w) => w.state.startsWith("needs_human"));
  const attentionItems = parked.map((w) => ({
    workspace_id: SESSION_WORKSPACE_ID,
    kind: "approval", // a gate asks approve/reject — their own word
    title: w.name,
    detail: w.note ?? "", // the WHY — the console's own rule
    notification_id: w.id,
    occurred_at: iso(w.state_changed_at ?? snap.updated_at),
    task_id: w.id,
    actions: ["approve", "reject"],
  }));
  const running = snap.workflows.filter((w) => w.state === "fired" || w.state === "verifying").length;

  // The endings, bucketed off the journal (the board's visible window —
  // the journal IS the fleet's memory; no invented history behind it).
  const midnight = new Date(now);
  midnight.setHours(0, 0, 0, 0);
  const todayStart = midnight.getTime();
  const windowStart = todayStart - (OVERVIEW_WINDOW_DAYS - 1) * WEEK_MS;
  const days = new Map<string, { completed: number; failed: number; canceled: number }>();
  const buckets = new Map<string, number>(); // "weekday:hour", Sunday-first (their axis)
  let todayCompleted = 0;
  let todayFailed = 0;
  let todayClosed = 0;
  let completed = 0;
  let failed = 0;
  let canceled = 0;
  let latestEvent = snap.updated_at;
  for (const e of journal) {
    if (e.t > latestEvent) latestEvent = e.t;
    if (e.t >= windowStart) {
      const d = new Date(e.t);
      const cell = `${d.getDay()}:${d.getHours()}`;
      buckets.set(cell, (buckets.get(cell) ?? 0) + 1);
    }
    const outcome = endingOutcome(e.line);
    if (outcome === null || e.t < windowStart) continue;
    if (outcome === "completed") {
      completed += 1;
    } else if (outcome === "failed") {
      failed += 1;
    } else {
      canceled += 1;
    }
    const key = dayKey(e.t);
    const day = days.get(key) ?? { completed: 0, failed: 0, canceled: 0 };
    day[outcome] += 1;
    days.set(key, day);
    if (e.t >= todayStart) {
      todayClosed += 1;
      if (outcome === "completed") todayCompleted += 1;
      if (outcome === "failed") todayFailed += 1;
    }
  }
  const decided = completed + failed + canceled;
  const successPct = decided === 0 ? 0 : Math.round((completed / decided) * 1000) / 10;
  const busiestCell = [...buckets.entries()].reduce<string | null>(
    (best, [cell, events]) =>
      best === null || events > (buckets.get(best) ?? 0) ? cell : best,
    null
  );
  const ageMs = Math.max(0, now - latestEvent);
  const stale = ageMs > QUEUE_BACKLOG_AFTER_MS;
  return {
    schema_version: "observe-overview/v1",
    generated_at: nowIso(),
    attention: {
      total: parked.length,
      by_kind: { approval: parked.length, failure: 0, needs_input: 0 },
      items: attentionItems,
      snapshot: String(snap.updated_at),
    },
    today: { runs_completed: todayCompleted, runs_failed: todayFailed, tasks_closed: todayClosed },
    outcomes: {
      window_days: OVERVIEW_WINDOW_DAYS,
      days: [...days.entries()]
        .sort(([a], [b]) => (a < b ? -1 : 1))
        .map(([date, counts]) => ({ date, ...counts })),
      completed,
      failed,
      canceled,
      success_pct: successPct,
    },
    usage: {
      // The fleet meters no tokens: honest zeros, no invented currency.
      // Their own empty fixture renders this truth (cost unavailable).
      window_days: usageWindowDays,
      retention_days: 0, // the fleet prunes by rows (EVENT_CAP), not by days
      truncated: false,
      total_tokens: 0,
      days: [],
      agent_share: [],
      profiles: [],
    },
    pulse: {
      window_days: OVERVIEW_WINDOW_DAYS,
      buckets: [...buckets.entries()].map(([cell, events]) => {
        const [weekday, hour] = cell.split(":").map(Number);
        return { weekday, hour, events };
      }),
      ...(busiestCell === null
        ? {}
        : {
            busiest: (() => {
              const [weekday, hour] = busiestCell.split(":").map(Number);
              return { weekday, hour, events: buckets.get(busiestCell) ?? 0 };
            })(),
          }),
      // no session durations exist in the fleet — the insight drops out
    },
    system: { hook_runs_today: 0, hook_failures_today: 0, retention_days: 0 },
    freshness: {
      observed_at: nowIso(),
      latest_activity_at: iso(latestEvent),
      age_ms: ageMs,
      stale_after_ms: QUEUE_BACKLOG_AFTER_MS,
      stale,
      status: stale ? "stale" : "fresh",
      has_live_work: running > 0 || parked.length > 0,
    },
  };
}

// The gate decisions (their Home attention zone and the tasks surface
// both POST these): the workflow IS the task, approve IS the console's
// `y`, reject IS the `x` — local store writes with the same contract
// (an ungated or already-ended row answers false, and that is a 409,
// their own "not in needs_attention" word). The reply re-reads the row
// so the task speaks its NEW state word.
export function taskPayloadOf(
  wf: Snapshot["workflows"][number],
  now: number
): Record<string, unknown> {
  return {
    id: wf.id,
    title: wf.name,
    status: taskStateOf(wf.state),
    scope: "workspace",
    created_at: iso(wf.created_at ?? now),
    updated_at: iso(now),
    created_by: { kind: "human", ref: "drover" }, // the operator decided
    origin: { kind: "daemon", ref: "drover" }, // the fleet's own board spoke
    profile_id: SESSION_PROFILE_ID,
    profile_name: SESSION_PROFILE_NAME,
    wake_creator: false,
    latest_event_seq: 0,
    needs_attention: wf.state.startsWith("needs_human"),
  };
}

export function runPayloadOf(
  wf: Snapshot["workflows"][number],
  now: number
): Record<string, unknown> {
  const dispatched = wf.fired_task ?? null;
  return {
    // A fresh approval has no dispatch yet (the tick fires it within a
    // beat): the id names the family, `status` says the truth.
    id: dispatched ?? `${wf.id}#next`,
    task_id: wf.id,
    status: dispatched ? "running" : "pending",
    attempt: wf.iterations ?? 0,
    queued_at: iso(wf.state_changed_at ?? now),
    origin: { kind: "daemon", ref: "drover" },
    recovery_count: 0,
    resolved_worktree_mode: "none", // the fleet dispatches in the pane's own directory
  };
}

