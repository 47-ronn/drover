// The daemon-machinery doors (the 1063 sweep's leftover cluster:
// tool-approvals, scheduler, support) — the fleet's truth in their
// shapes. Three live consumers answered the lying 503 under the fleet:
// the tasks dashboard's queue section (its state label renders a
// missing status as a GREEN "Running" pill — the failure rendered as
// success), the settings General page's remembered-decisions section
// (an error banner with retry), and the observability page's
// support-bundle row (fires only on an explicit click — the refusal
// stays, see the tail comment). The queue doors derive from the SAME
// taskDashboardOf derivation the dashboard door speaks: running claims
// are the live dispatches, waiting runs are the armed workflows, the
// parked gates are the attention count — agreement by construction,
// not by discipline (the 1051 law). The fleet REMEMBERS no tool
// decisions (the NEEDS YOU gate asks every dispatch) and keeps NO
// capture base (their observability section says so next door).
import type { RouteCtx, Snapshot } from "./bridge-core";
import { errorPayload, iso, json, report, snapshot } from "./bridge-core";
import { runPayloadOf, taskDashboardOf, taskPayloadOf } from "./bridge-observe";

/** Their SchedulerStatusPayload spoken from the board. paused false is
 * the TRUE word: the engine ticks and dispatches — the green "Running"
 * pill is honest here (their only other word, "Paused", would invent a
 * pauser nobody is). The cycle counters (wake attempts, spawn
 * requests) are machinery the fleet does not run — OMIT, the unsaid
 * word (1058); paused_at/by/reason OMIT — nobody paused anything, and
 * their meta line renders those only when present. */
export function schedulerStatusOf(snap: Snapshot, now: number = Date.now()): Record<string, unknown> {
  const d = taskDashboardOf(snap.workflows, snap.updated_at, now) as {
    totals: { awaiting_approval_tasks: number };
    cards: { in_progress: { running_runs: number } };
    queue: { total: number };
  };
  return {
    active_claim_count: d.cards.in_progress.running_runs,
    as_of: iso(snap.updated_at),
    needs_attention_run_count: d.totals.awaiting_approval_tasks,
    paused: false,
    paused_task_count: 0, // the fleet pauses nothing — an honest zero, no clamp
    queued_run_count: d.queue.total,
    starved_run_count: 0, // no starvation concept — an honest zero
  };
}

/** Their SchedulerBacklogPayload: the armed workflows are the queue's
 * rows, in the SAME words the task doors already speak (taskPayloadOf /
 * runPayloadOf — the pre-fire row family). effective_paused false is
 * the pill's word: their panel renders "Queued" for it, which is what
 * an armed row is. total is the queue's WHOLE truth while runs obeys
 * their page limit; scope/workspace labels all name the one fleet
 * (1062), include_paused changes nothing (there are no paused rows to
 * include — the fleet pauses nothing). */
export function schedulerBacklogOf(
  snap: Snapshot,
  query: URLSearchParams,
  now: number = Date.now()
): Record<string, unknown> {
  const armed = snap.workflows.filter((w) => w.state === "armed");
  const limit = Number(query.get("limit") ?? 0);
  const rows = (Number.isFinite(limit) && limit > 0 ? armed.slice(0, limit) : armed).map((w) => ({
    task: { ...taskPayloadOf(w, now), effective_paused: false, paused: false },
    run: runPayloadOf(w, now),
  }));
  return { runs: rows, total: armed.length };
}

/** Their ToolApprovalGrantListResponse with nothing remembered: the
 * NEEDS YOU gate asks on every dispatch — no decision is ever stored,
 * so the empty list IS the truth, and their section renders its own
 * empty state instead of an error banner. */
export function toolApprovalGrantsEmpty(): Record<string, unknown> {
  return { grants: [], total: 0 };
}

/** The daemon-machinery domain. The WRITE doors fall through to the
 * honest refusal tail ON PURPOSE: pause/resume/drain would pretend a
 * lever over an engine whose pace belongs to the workflows' own
 * deadlines and the console (a lying 200 = the PATCH rule); set/revoke
 * grants would store a decision the very next GET wouldn't return (the
 * lie chain); the support-bundle family would pretend to gather a
 * capture base the fleet does not keep — their section renders the
 * refusal on the explicit click, which is the honest word. */
export async function routeDaemon(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  if (method === "GET" && path === "/api/scheduler") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, { scheduler: schedulerStatusOf(s) }) : errorPayload(503, "drover: no snapshot")
    );
  }
  if (method === "GET" && path === "/api/scheduler/backlog") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, { backlog: schedulerBacklogOf(s, query) }) : errorPayload(503, "drover: no snapshot")
    );
  }
  if (method === "GET" && path === "/api/tool-approval-grants") {
    report(key, "mapped");
    return Promise.resolve(json(200, toolApprovalGrantsEmpty()));
  }
  return null;
}
