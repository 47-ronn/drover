// The observe domain: the board as their dashboard, the journal as their feed.
// Cut verbatim from drover-bridge.ts (0.11 slice 3). Zero behavior change.
import type { RouteCtx, Snapshot } from "./bridge-core";
import { errorPayload, iso, json, nowIso, report, snapshot, tauri } from "./bridge-core";
import { SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID } from "./bridge-sessions";


// ---- the activity feed (0.6 slice 11): the dashboard reads the fleet's
// ---- journal. ----
// Their home feed is two doors: GET /api/logs (the list) and
// /api/logs/stream WITHOUT component (the live tail — the profile
// variant rides the WS shim, slice 10). The fleet HAS the content: the
// board journal — the same tail the console's F3 shows (connections,
// hosts joining/leaving, scans, task transitions, workflow fire/end/
// stall). A journal line becomes one activity row: the type speaks the
// fleet's own words (task.* rides their lifecycle class — aggregates
// refresh immediately), the summary is the line verbatim, the id is the
// journal's own dedupe key so a replayed event never duplicates.

export type JournalLine = { t: number; agent: string | null; line: string };

// A stable short id from the line text (FNV-1a): the journal dedupes by
// (t, agent, line), so the id — "j{t}-{agent}-{hash}" — is exactly that
// key in their feed's own currency (their prepend dedupes by id).
export function activityEventId(e: JournalLine): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < e.line.length; i += 1) {
    h ^= e.line.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return `j${e.t}-${e.agent ?? "relay"}-${h.toString(36)}`;
}

// The line's class. One meaning per type word, the fleet's vocabulary:
// workflow lines speak task.* (their lifecycle class — the stream hook
// refreshes attention/outcome aggregates on task.* immediately, which a
// workflow firing or ending IS), connection/scan lines speak fleet.*.
// The name is ANY single-line text — validate_spine refuses only empty
// and multi-line names, so the name's word count is no parse anchor
// (a `\S+` name capture turned every spaced name's line into
// fleet.event: the domain grid's spaced-name fixture caught it, wave
// 1049). The parse reads the grammar's KEYWORDS the way endingOutcome
// already does — the words the engine's line builders write after the
// name (`fired · iter`, `ended <ending>`, `stalled`, `tick error`,
// `cancelled its task`).
export function activityKind(line: string): { type: string; outcome?: string } {
  const wf = /^workflow (.+)$/.exec(line);
  if (wf) {
    const rest = wf[1] ?? "";
    if (/ (?:re-)?fired · iter /.test(rest)) return { type: "task.started" };
    if (rest.includes(" ended ")) {
      const ending = rest.slice(rest.lastIndexOf(" ended ") + " ended ".length);
      if (ending === "done") return { type: "task.completed", outcome: "success" };
      if (ending === "failed") return { type: "task.failed", outcome: "failure" };
      if (ending === "cancelled") return { type: "task.cancelled" };
      if (ending === "stalled") return { type: "task.stalled", outcome: "warning" };
      return { type: `task.ended.${ending}` };
    }
    if (/(^| )stalled$/.test(rest)) return { type: "task.stalled", outcome: "warning" };
    if (rest.includes(" tick error ")) return { type: "task.error", outcome: "warning" };
    if (rest.includes("cancelled its task")) return { type: "task.cancelled" };
    return { type: "fleet.event" };
  }
  const peer = /^task (\S+) → (.+)$/.exec(line);
  if (peer) {
    const status = peer[2] ?? "";
    if (status === "Done") return { type: "task.completed", outcome: "success" };
    if (status === "Failed") return { type: "task.failed", outcome: "failure" };
    if (status === "Cancelled") return { type: "task.cancelled" };
    return { type: "task.updated" };
  }
  if (line.startsWith("scanned ·")) return { type: "fleet.scanned" };
  if (line === "host joined" || line === "peer joined") return { type: "fleet.joined" };
  if (line === "left") return { type: "fleet.left" };
  if (line.startsWith("connected ·")) return { type: "fleet.connected" };
  if (line.startsWith("relay link lost")) return { type: "fleet.connection_lost", outcome: "warning" };
  return { type: "fleet.event" };
}

// One journal line as their feed row: the required openapi words carry
// the profile (the same permanent profile the catalog and the registry
// speak — the journal is that profile's activity), the summary is the
// line verbatim. A relay-level line has no host — agent_name stays the
// empty string (their schema wants the field; the feed renders no chip).
export function activityRow(e: JournalLine): Record<string, unknown> {
  const kind = activityKind(e.line);
  return {
    id: activityEventId(e),
    type: kind.type,
    ...(kind.outcome !== undefined ? { outcome: kind.outcome } : {}),
    timestamp: iso(e.t),
    agent_name: e.agent ?? "",
    summary: e.line,
    profile_id: SESSION_PROFILE_ID,
    profile_name: SESSION_PROFILE_NAME,
    profile_color: "",
    profile_archived: false,
    session_id: "",
    spawn_depth: 0,
    workspace_id: SESSION_WORKSPACE_ID,
  };
}

// The list door: limit, agent_name, type, since and error_only filter
// rows the fleet can actually filter; selectors naming concepts the
// journal has no rows for (session ids, runs, actors) honestly match
// nothing — their own precedent (mapSessions' type/agent rule).
export function mapLogs(
  journal: JournalLine[],
  query: URLSearchParams
): Response {
  let rows = journal;
  for (const key of ["session_id", "run", "actor", "actor_kind", "actor_id", "provider", "task_id", "worktree_id", "component"]) {
    if ((query.get(key) ?? "").trim() !== "") return json(200, { events: [] });
  }
  const agent = (query.get("agent_name") ?? "").trim();
  if (agent !== "") rows = rows.filter((e) => e.agent === agent);
  const type = (query.get("type") ?? "").trim();
  if (type !== "") rows = rows.filter((e) => activityKind(e.line).type === type);
  const since = (query.get("since") ?? "").trim();
  if (since !== "") {
    const at = Date.parse(since);
    if (!Number.isNaN(at)) rows = rows.filter((e) => e.t >= at);
  }
  if (query.get("error_only") === "true") {
    rows = rows.filter((e) => activityKind(e.line).outcome === "warning" || activityKind(e.line).outcome === "failure");
  }
  const limit = Number(query.get("limit") ?? 0);
  if (Number.isFinite(limit) && limit > 0) rows = rows.slice(0, limit);
  return json(200, { events: rows.map(activityRow) });
}

// ---- the bell (0.6 slice 13): their shell's NEEDS YOU badge IS the
// ---- fleet's own loud word. ----
// Their bell polls /api/notifications/attention every 5s and shows
// `needs_you` as the badge; the fleet parks workflows at needs_human and
// shouts `!! N` — the same fact, one door. Items are the parked
// workflows: the title is the workflow's name, the detail rides the
// note (the WHY — the console's own rule), the destination agent rides
// agent_name. finished is false everywhere: a gate asks the operator
// something, it is not a "finished" notice. acknowledge is a read
// receipt: the fleet's truth re-asserts on the next poll — NEEDS YOU is
// decided at the gate (y/x), not dismissed at the bell.

export function mapAttention(snap: Snapshot): Response {
  const parked = snap.workflows.filter((w) => w.state.startsWith("needs_human"));
  const items = parked.map((w, index) => ({
    id: w.id,
    kind: "workflow_gate",
    title: w.name,
    detail: w.note ?? "",
    agent_name: w.dst_agent,
    occurred_at: iso(snap.updated_at),
    finished: false,
    generation: 0,
    item_index: index,
    redacted: false,
    source_id: w.id,
    workspace_id: SESSION_WORKSPACE_ID,
    workspace_label: SESSION_WORKSPACE_ID,
  }));
  return json(200, {
    finished: 0,
    items,
    needs_you: parked.length,
    snapshot: String(snap.updated_at),
    total: items.length,
  });
}

// ---- the honest small tail: doors the fleet answers with truth or an
// ---- honest empty — never a lying 503. ----


// ---- the tasks dashboard (0.6 slice 12): the fleet's board IS their
// ---- dashboard. ----
// Their shell polls /api/observe/tasks/dashboard every second — the
// loudest unmapped door in a real window (76 registry lines in two
// minutes). The fleet HAS the numbers: a workflow IS a task, its live
// dispatch IS a run, and the states already speak close words. The
// mapping is workflow-level (a run = the workflow's current dispatch;
// per-iteration history is not in the snapshot), every number derives
// from the board, nothing clamps (the wave-154 rule).

export function taskStateOf(state: string): string {
  if (state === "armed") return "ready";
  if (state === "approved" || state === "fired" || state === "verifying") return "in_progress";
  if (state.startsWith("needs_human")) return "needs_attention";
  if (state.startsWith("ended:")) {
    const ending = state.slice("ended:".length);
    if (ending === "done") return "completed";
    if (ending === "failed") return "failed";
    return "canceled"; // cancelled, stalled — every other ending is cancel-class
  }
  return "pending";
}

export const TASK_STATES = ["ready", "in_progress", "needs_attention", "completed", "failed", "canceled"] as const;

export const QUEUE_BACKLOG_AFTER_MS = 60_000; // their daemon's own default threshold

export function mapTaskDashboard(snap: Snapshot, query: URLSearchParams): Response {
  // Selectors naming concepts the fleet has no rows for (worktrees,
  // owners, origins) honestly aggregate nothing.
  for (const key of ["worktree", "owner_kind", "owner_ref", "origin_kind"]) {
    if ((query.get(key) ?? "").trim() !== "") return json(200, { dashboard: taskDashboardOf([], Date.now()) });
  }
  // Workspace/profile labels all name the one fleet — the same rows
  // under every scope word.
  return json(200, { dashboard: taskDashboardOf(snap.workflows, snap.updated_at) });
}

export function taskDashboardOf(
  workflows: NonNullable<Snapshot["workflows"]>,
  snapshotAt: number,
  now: number = Date.now()
): Record<string, unknown> {
  const by = { ready: 0, in_progress: 0, needs_attention: 0, completed: 0, failed: 0, canceled: 0 };
  let running = 0;
  let runsTotal = 0;
  let completedRuns = 0;
  let failedRuns = 0;
  let canceledRuns = 0;
  let oldestArmed: number | null = null;
  let latestActivity = snapshotAt;
  const items: Record<string, unknown>[] = [];
  for (const wf of workflows) {
    const state = taskStateOf(wf.state);
    if (state in by) by[state as keyof typeof by] += 1;
    const liveDispatch = wf.state === "fired" || wf.state === "verifying";
    if (liveDispatch) running += 1;
    const iterations = wf.iterations ?? 0;
    if (iterations > 0) runsTotal += 1;
    if (wf.state === "ended:done") completedRuns += 1;
    else if (wf.state === "ended:failed") failedRuns += 1;
    else if (wf.state.startsWith("ended:")) canceledRuns += 1;
    if (wf.state === "armed") {
      // The queue's wait began when the workflow ENTERED armed — the
      // state's own change stamp. The birth stamp said the workflow's
      // age: a re-armed old row (R on an ended workflow) warned "oldest
      // waiting 3d" while it had been waiting for a minute (the card's
      // own word: formatDurationMs of this age).
      const at = wf.state_changed_at ?? snapshotAt;
      if (oldestArmed === null || at < oldestArmed) oldestArmed = at;
    }
    if (liveDispatch && wf.fired_task) {
      const changedAt = wf.state_changed_at ?? snapshotAt;
      items.push({
        age_ms: Math.max(0, now - changedAt),
        // A live dispatch is always past its first fire (the engine's
        // step_fired counts it) — the iteration IS the attempt; the
        // max(1,) clamp was a dead arm against a word the fleet never
        // speaks (the honest-counters rule: no clamps).
        attempt: iterations,
        health_status: "ok",
        last_activity_at: iso(changedAt),
        latest_event_seq: 0,
        max_attempts: wf.max_iterations ?? 1,
        run_id: wf.fired_task,
        run_status: "running",
        scope: "workspace",
        stuck: false,
        task_id: wf.id,
        task_identifier: wf.name,
        task_status: "in_progress",
        task_title: wf.name,
      });
    }
    const changedAt = wf.state_changed_at ?? 0;
    if (changedAt > latestActivity) latestActivity = changedAt;
  }
  const tasksTotal = workflows.length;
  const total = by.ready + by.in_progress + by.needs_attention + by.completed + by.failed + by.canceled;
  const share = (count: number): number => (tasksTotal === 0 ? 0 : Math.round((count / tasksTotal) * 100));
  const breakdown = TASK_STATES
    .map((status) => ({ count: by[status], share_percent: share(by[status]), status }))
    .filter((row) => row.count > 0);
  const oldestQueueAgeMs = oldestArmed === null ? 0 : Math.max(0, now - oldestArmed);
  const ageMs = Math.max(0, now - latestActivity);
  const stale = ageMs > QUEUE_BACKLOG_AFTER_MS;
  const backlogWarning = oldestQueueAgeMs > QUEUE_BACKLOG_AFTER_MS;
  const zeroLatency = { average_ms: 0, maximum_ms: 0, samples: 0 };
  return {
    active_runs: {
      claimed: 0, // the fleet dispatches synchronously — no claim phase
      items,
      queued: 0,
      running,
      starting: 0,
      total: running,
    },
    cards: {
      blocked: {
        awaiting_approval: by.needs_attention,
        awaiting_dependencies: 0, // sources are probes, not a dependency graph
        health_status: by.needs_attention > 0 ? "warning" : "ok",
        tasks: by.needs_attention,
      },
      failed: {
        failed_runs: failedRuns,
        forced_stops: 0,
        health_status: by.failed > 0 ? "warning" : "ok",
        tasks: by.failed,
      },
      in_progress: {
        active_runs: running,
        claimed_runs: 0,
        health_status: "ok",
        queued_runs: 0,
        running_runs: running,
        starting_runs: 0,
        tasks: by.in_progress,
      },
      latency: {
        // No claim/start latency exists to measure: the dispatch is one
        // synchronous wire call. Honest zeros, not an invented sample.
        claim_latency_ms: zeroLatency,
        start_latency_ms: zeroLatency,
      },
    },
    freshness: {
      age_ms: ageMs,
      has_live_work: running > 0 || by.needs_attention > 0,
      latest_activity_at: iso(latestActivity),
      observed_at: nowIso(),
      stale,
      stale_after_ms: QUEUE_BACKLOG_AFTER_MS,
      status: stale ? "stale" : "fresh",
    },
    health: {
      active_orphan_runs: 0, // a stall ENDS its workflow — nothing orphaned
      queue_backlog: backlogWarning,
      status: "ok",
      stuck_runs: 0,
    },
    queue: {
      backlog_status: backlogWarning ? "warning" : "ok",
      backlog_threshold_ms: QUEUE_BACKLOG_AFTER_MS,
      backlog_warning: backlogWarning,
      oldest_queue_age_ms: oldestQueueAgeMs,
      // An empty queue says NOTHING: "" is their unsaid-timestamp word
      // (the wake-slot law — 1058). The old `?? now` claimed a fresh
      // enqueue on every poll — a per-answer stamp on a schema field
      // (the 678 rewind class), and a lie about WHO is queued: nobody.
      // No runtime reader exists (their card renders "nothing waiting"
      // from the counts); the field stays truthful for the next reader.
      oldest_queued_at: oldestArmed === null ? "" : iso(oldestArmed),
      total: by.ready,
    },
    status_breakdown: breakdown,
    totals: {
      active_runs: running,
      awaiting_approval_tasks: by.needs_attention,
      blocked_tasks: 0, // blocked is a dependency word; the fleet parks at gates
      canceled_runs: canceledRuns,
      canceled_tasks: by.canceled,
      claimed_runs: 0,
      completed_runs: completedRuns,
      completed_tasks: by.completed,
      dependency_blocked_tasks: 0,
      draft_tasks: 0,
      failed_runs: failedRuns,
      failed_tasks: by.failed,
      in_progress_tasks: by.in_progress,
      pending_tasks: 0,
      queued_runs: 0,
      ready_tasks: by.ready,
      running_runs: running,
      runs_total: runsTotal,
      starting_runs: 0,
      tasks_total: total,
    },
  };
}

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

// ---- their settings ring and the loop door (0.6 slice 15): the loudest
// ---- unmapped tail of the real window (loop-requests ×20, settings
// ---- sections ×36 in four minutes). The settings sections answer the
// ---- fleet's defaults — truth about what the app actually does; the
// ---- loop-requests door speaks the gates in their request words (a
// ---- gate parked at a human IS a pending ask). ----

// Their breadth query polls this every beat: the fleet's parked gates as
// their pending asks. kind "ask", state "pending", the prompt is the WHY
// (the console's rule), decisions ["respond"] — their own verb for an
// ask. The fleet's own fields ride in context. The respond door itself
// needs their loop-run view (later piece) — the list is what their
// breadth query reads.
export function loopRequestsOf(
  snap: Snapshot,
  query: URLSearchParams,
  now: number = Date.now()
): Record<string, unknown> {
  const parked = snap.workflows.filter((w) => w.state.startsWith("needs_human"));
  const state = (query.get("state") ?? "pending").trim();
  const run = (query.get("run_id") ?? "").trim();
  let items = parked.map((w, index) => ({
    workspace_id: SESSION_WORKSPACE_ID,
    kind: "ask", // a gate asks the operator — their word for it
    loop_run_id: w.id,
    node_id: w.id,
    loop_name: w.name,
    state: "pending",
    prompt: w.note ?? "", // the WHY — the console's own rule
    context: {
      fleet_state: w.state,
      dst_agent: w.dst_agent,
      sources: w.sources ?? [],
    },
    decisions: ["respond"],
    agents: "allow",
    opened_at: iso(w.state_changed_at ?? snap.updated_at),
    generation: 0,
    item_index: index,
    profile_id: SESSION_PROFILE_ID,
  }));
  // The fleet CAN filter by its own run: a workflow id is a loop_run_id.
  if (run !== "") items = items.filter((r) => r.loop_run_id === run);
  // Answered history is not in the board snapshot — an answered/state
  // selector honestly matches nothing (their precedent: mapSessions).
  if (state !== "" && state !== "pending") items = [];
  const limit = Number(query.get("limit") ?? 0);
  if (Number.isFinite(limit) && limit > 0) items = items.slice(0, limit);
  // The board serves whole: no pages behind this door (next_cursor "").
  return { aggregates: { pending: parked.length }, items, next_cursor: "" };
}

// The settings sections: their shapes, the fleet's defaults. Nothing
// drover overrides yet (the same word as the mapped settings/shell).
// PATCH doors stay unmapped on purpose — the fleet's settings live in
// config.toml; a lying 200 would pretend a save that never happened.
export function settingsAutomationSection(): Response {
  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  return json(200, {
    section: "automation",
    scope: "user",
    available_scopes: ["user"],
    config: {
      // The fleet runs no automation scheduler: disabled and empty —
      // their runtime.available false renders the section unavailable.
      enabled: false,
      timezone: tz,
      max_concurrent_jobs: 0,
      default_fire_limit: { max: 0, window: "1m" },
    },
    runtime: {
      host_timezone: tz,
      available: false,
      running: false,
      scheduler_running: false,
      job_enabled: 0,
      job_total: 0,
      trigger_enabled: 0,
      trigger_total: 0,
    },
    links: [],
  });
}

export function settingsAttentionSection(): Response {
  // The app's own notification truth: it fires SYSTEM notifications at
  // needs-you (slice 0.5, heard live as "drover: w688 needs you"); no
  // sounds, no extra toasts, nothing muted.
  return json(200, {
    section: "attention",
    scope: "user",
    available_scopes: ["user"],
    workspace_id: SESSION_WORKSPACE_ID,
    config: { toasts: false, sound: false, system: true, muted_workspaces: [] },
  });
}

// ---- the provider catalog (0.6 slice 20): their providers page speaks
// ---- the fleet's model truth -------------------------------------------
//
// The console reads a host's catalog on demand (detect → auth slots →
// `opencode models` — the picker's own wire path); the desktop app scans
// the same words per host every few minutes and answers this door FROM
// MEMORY — their page re-polls every 45 s and a poll never burns the
// wire (the 676 rule, the queue-strip's own discipline). One row per
// (provider × host): the fleet's catalog is a per-host word, and their
// own `source_metadata.effective_source.agent_name` is where the host
// rides — a provider slot on kkk and an empty one on web are two rows,
// never one averaged lie.


/** Their LoopCatalogBatchResponse (the All projects batch): nothing to
 * say — no entries, no per-workspace errors (nothing failed; nothing
 * was asked), not truncated. */
export function loopsBatchEmpty(): Record<string, unknown> {
  return { entries: [], errors: [], truncated: false };
}

/** Their LoopsResponse (the workspace catalog): empty facets (their own
 * tally of nothing), their daemon's default limit word (50) on the page. */
export function loopsCatalogEmpty(): Record<string, unknown> {
  return {
    facets: { categories: {}, kinds: {}, statuses: {} },
    loops: [],
    page: { has_more: false, limit: 50, total: 0 },
  };
}

/** Their LoopRunsResponse zeros: the honest counts (no max(1) clamps —
 * the 153/154 rule); next_cursor is their fixture word for "nothing
 * follows" (""). */
export function loopRunsEmpty(): Record<string, unknown> {
  return {
    aggregates: { failed: 0, historical: 0, live: 0, succeeded: 0, terminal: 0, total: 0 },
    runs: [],
    next_cursor: "",
  };
}

// ---- the settings sections' honest words (their Go → Settings ----
// ---- pages, part 1: the mechanically-empty sections). Their fixture ----
// ---- vocabulary, the fleet's truth: no skills registry, no hooks or ----
// ---- installed extensions, no capture database. Their off word is ----
// ---- "0s" (their own general fixture: session_timeout "0s" disables) ----
// ---- and their optional-when-unavailable design omits measured words ----
// ---- (sources/diagnostics on skills, stream_url on a dead tail). ----

/** Their SettingsSkillsResponse: the fleet discovers no skill files —
 * the registry is empty and its runtime is away (their own page renders
 * "runtime unavailable"; their tests derive that variant). */
export function settingsSkillsSection(): Response {
  return json(200, {
    section: "skills",
    scope: "user",
    available_scopes: ["user", "profile", "workspace", "agent"],
    runtime_available: false,
    discovered_count: 0,
    disabled_count: 0,
    config: {
      enabled: false,
      disabled_skills: [],
      poll_interval: "0s",
      allowed_marketplace_hooks: [],
      sources: [],
      custom_sources: [],
    },
  });
}

/** Their SettingsHooksExtensionsResponse: no hooks defined, no
 * extensions installed, and the policy that admits nothing — zero rate
 * limits over an empty kind list (the fleet serves no extension
 * resources). The GitHub base_url is their unsaid word: "" (nothing
 * configured — the 1058 law). */
export function settingsHooksExtensionsSection(): Response {
  return json(200, {
    section: "hooks-extensions",
    scope: "user",
    available_scopes: ["user"],
    config: {
      trust: { allow_unverified: false },
      sources: { github: { enabled: false, base_url: "" }, git: { enabled: false } },
      dev: { watch_interval: "0s" },
      resources: {
        allowed_kinds: [],
        operator_write_rate_limit: { queue: 0, requests: 0, window: "0s" },
        snapshot_rate_limit: { queue: 0, requests: 0, window: "0s" },
      },
    },
    hooks: [],
    installed: [],
  });
}

/** Their SettingsObservabilityResponse: the fleet keeps no capture
 * database — everything off, every count and byte honestly zero, the
 * tail capability and the runtime away (their optionals omitted: their
 * own payload design makes stream_url/transport available-only). */
export function settingsObservabilitySection(): Response {
  return json(200, {
    section: "observability",
    scope: "user",
    available_scopes: ["user"],
    config: {
      enabled: false,
      max_global_bytes: 0,
      retention_days: 0,
      transcripts: { enabled: false, max_bytes_per_session: 0, segment_bytes: 0 },
    },
    log_tail: { available: false },
    runtime: {
      active_agents: 0,
      active_sessions: 0,
      available: false,
      global_db_size_bytes: 0,
      session_db_size_bytes: 0,
      uptime_seconds: 0,
    },
  });
}

/** The observe domain: journal, attention, the dashboard, overview, gates, loop-requests. */
export async function routeObserve(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  // The settings sections (0.6 slice 15): their shapes, the fleet's
  // defaults — the loudest unmapped tail of the real window goes quiet.
  // PATCH doors stay unmapped: the fleet's settings live in config.toml.
  if (method === "GET" && path === "/api/settings/automation") {
    report(key, "mapped");
    return Promise.resolve(settingsAutomationSection());
  }
  if (method === "GET" && path === "/api/settings/attention") {
    report(key, "mapped");
    return Promise.resolve(settingsAttentionSection());
  }
  // The settings section doors (their Settings pages): the mechanically
  // empty ones speak here — and their part 2 (persona / roles / the
  // roles status / marketplace / the mcp-servers and hooks collections /
  // the runtime-mcp inventory) speaks next door, in bridge-settings.
  // GENERAL is the leftover chunk on purpose: the daemon runtime card
  // (socket / http / uptime), the limits and the permissions word each
  // need a per-field truth decision (the 1064 lesson: the chunk boundary
  // is where mechanics end and truth design begins). The WRITE doors
  // (PATCH) stay unmapped: the fleet's settings live in config.toml, and
  // a lying 200 would pretend a save that never happened (the PATCH
  // rule).
  if (method === "GET" && path === "/api/settings/skills") {
    report(key, "mapped");
    return Promise.resolve(settingsSkillsSection());
  }
  if (method === "GET" && path === "/api/settings/hooks-extensions") {
    report(key, "mapped");
    return Promise.resolve(settingsHooksExtensionsSection());
  }
  if (method === "GET" && path === "/api/settings/observability") {
    report(key, "mapped");
    return Promise.resolve(settingsObservabilitySection());
  }

  // The loop-requests door (0.6 slice 15): the gates speak their request
  // words — a gate parked at a human IS a pending ask. The aggregate is
  // the fleet's !! N. The workspace-scoped variant answers the same rows
  // (one fleet under every scope label).
  if (method === "GET" && path === "/api/loop-requests") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? json(200, loopRequestsOf(s, query)) : errorPayload(503, "drover: no snapshot")));
  }
  const wsLoop = /^\/api\/workspaces\/([^/]+)\/loop-requests$/.exec(path);
  if (wsLoop && method === "GET") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? json(200, loopRequestsOf(s, query)) : errorPayload(503, "drover: no snapshot")));
  }

  // The loops catalog doors (their Go → Loops page): the fleet runs
  // workflows, not loop definitions — no loop file lives here, so every
  // catalog answer is the honest empty in THEIR shape. Unmapped, the
  // page answered 503 "Failed to fetch loops" on every open — a lie
  // that something broke, where their own words say "no loops yet".
  // One fleet under every scope label: the workspace id is echoed, the
  // answer is the fleet's. The fleet's live asks stay in loop-requests
  // above; the board speaks the tasks dashboard (0.6 slice 12) — runs
  // of definition-less loops would be dangling rows their chrome
  // cannot open (a NEW dead click, not an honest empty).
  if (method === "GET" && path === "/api/loops") {
    report(key, "mapped");
    return Promise.resolve(json(200, loopsBatchEmpty()));
  }
  if (method === "GET" && path === "/api/loop-runs") {
    report(key, "mapped");
    return Promise.resolve(json(200, loopRunsEmpty()));
  }
  const wsLoops = /^\/api\/workspaces\/([^/]+)\/loops$/.exec(path);
  if (wsLoops && method === "GET") {
    report(key, "mapped");
    return Promise.resolve(json(200, loopsCatalogEmpty()));
  }
  const wsLoopRuns = /^\/api\/workspaces\/([^/]+)\/loop-runs$/.exec(path);
  if (wsLoopRuns && method === "GET") {
    report(key, "mapped");
    return Promise.resolve(json(200, loopRunsEmpty()));
  }
  // The activity list (0.6 slice 11): the board's journal tail through
  // the shell's journal_tail door — always answerable (an empty board is
  // an empty feed, not a failure).
  if (method === "GET" && path === "/api/logs") {
    report(key, "mapped");
    return Promise.resolve(
      tauri()!
        .core.invoke("journal_tail", { limit: 400 })
        .then((journal) => mapLogs(Array.isArray(journal) ? (journal as JournalLine[]) : [], query))
        .catch(() => errorPayload(503, "drover: journal unavailable")),
    );
  }

  // Their Activity depth (the dashboard window's /activity route, found
  // by the 1094 live sweep): the page reads two audit doors — the rollup
  // totals (their heatmap / sentence / per-agent chips) and the newest
  // entries (their log rows). The fleet keeps NO permission-decision
  // store: an approval lives on the host whose pane asked for it, the
  // desk writes no audit rows anywhere. Their honest word for both
  // rosters is the empty list (the 1086 reports precedent); the rollup
  // window bounds derive from the query's own `days` word (their schema:
  // UTC calendar days 1 through 90, default 30, the page always asks 14)
  // — a derivation of the window they asked about, not a stored fact.
  // The 503 tail here would leak the machine word into their Activity
  // error slot ("Couldn't load activity") the first time the route is
  // visited — the same verbatim slot class the 1082 law closed.
  if (method === "GET" && path === "/api/permissions") {
    report(key, "mapped");
    return Promise.resolve(json(200, { entries: [] }));
  }
  if (method === "GET" && path === "/api/permissions/rollup") {
    report(key, "mapped");
    const asked = Number(query.get("days") ?? "");
    const days = Number.isFinite(asked) && asked >= 1 && asked <= 90 ? Math.floor(asked) : 30;
    const until = new Date();
    const since = new Date(until.getTime() - days * 24 * 60 * 60 * 1000);
    return Promise.resolve(
      json(200, { rollups: [], since: since.toISOString(), until: until.toISOString() }),
    );
  }

  // The tasks dashboard (0.6 slice 12): the fleet's board as their
  // dashboard aggregates — the shell's own 1 Hz poll.
  if (method === "GET" && path === "/api/observe/tasks/dashboard") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapTaskDashboard(s, query) : errorPayload(503, "drover: no snapshot"),
    );
  }

  // Their Home (0.6 slice 14): the landing screen's one door. Every
  // scope word (workspace / profile / receipt_profile / all_*) names
  // the one fleet — the same rows under every label (slice 12's rule);
  // usage_window echoes into the (honest-zero) usage card.
  if (method === "GET" && path === "/api/observe/overview") {
    report(key, "mapped");
    const asked = Number(query.get("usage_window") ?? "");
    const usageWindow = asked === 7 || asked === 90 ? asked : 30;
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      // The journal feeds today/outcomes/pulse; if it cannot be read
      // the overview still answers from the snapshot — the history
      // windows go honestly empty, the attention and freshness stay
      // true (a failed side-read is not a failed screen).
      return tauri()!
        .core.invoke("journal_tail", { limit: 400 })
        .then((journal) => json(200, { overview: overviewOf(s, Array.isArray(journal) ? (journal as JournalLine[]) : [], usageWindow) }))
        .catch(() => json(200, { overview: overviewOf(s, [], usageWindow) }));
    });
  }

  // The gate decisions (0.6 slice 14): their Approve/Reject buttons on
  // the Home attention zone — the console's y/x, through the app's own
  // wf_approve/wf_cancel doors (local store writes, the engine nudged).
  const gate = /^\/api\/tasks\/([^/]+)\/(approve|reject)$/.exec(path);
  if (gate && method === "POST") {
    const id = decodeURIComponent(gate[1] ?? "");
    const verb = gate[2] ?? "";
    report(key, "mapped");
    const t = tauri();
    if (!t) return Promise.resolve(errorPayload(503, "drover: no shell"));
    return t.core
      .invoke(verb === "approve" ? "wf_approve" : "wf_cancel", { id })
      .then((ok) => {
        if (ok !== true) {
          // false = the decision did not land. Honest distinction: a row
          // the fleet never knew is 404 (their own word); a row that is
          // not parked at a gate is 409 (their "not in needs_attention").
          return snapshot().then((s) => {
            const known = s?.workflows.some((w) => w.id === id) ?? false;
            return known
              ? json(409, {
                  error: {
                    code: "task_not_actionable",
                    message: `drover: workflow ${id} is not waiting at a gate`,
                  },
                })
              : json(404, {
                  error: { code: "task_not_found", message: `drover: no workflow ${id}` },
                });
          });
        }
        // The row re-reads so the reply speaks the NEW state word
        // (approve → approved → the tick dispatches within a beat).
        return snapshot().then((s) => {
          const wf = s?.workflows.find((w) => w.id === id);
          if (!s || !wf) return errorPayload(503, "drover: workflow vanished mid-decision");
          return json(201, { run: runPayloadOf(wf, Date.now()), task: taskPayloadOf(wf, Date.now()) });
        });
      })
      .catch(() => json(404, { error: { code: "task_not_found", message: `drover: no workflow ${id}` } }));
  }

  // The bell (0.6 slice 13): the fleet's parked gates as their attention
  // items; acknowledge is a read receipt — 204, the board re-asserts.
  if (method === "GET" && path === "/api/notifications/attention") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapAttention(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "POST" && path === "/api/notifications/attention/acknowledge") {
    report(key, "mapped");
    return Promise.resolve(new Response(null, { status: 204 }));
  }

  // The honest small tail: definitions, folders, palette commands — the
  // fleet answers with truth (an empty list is the fleet's own word).
  return null;
}
