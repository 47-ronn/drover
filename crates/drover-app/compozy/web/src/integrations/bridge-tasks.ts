// The tasks catalog's honest words (the tasks-depth hunt, piece A: the
// three surfaces the tasks ROUTE itself drives — the list tab, the
// inbox badge and its lane groups, and the detail+runs reads the
// dashboard's live rows already drive by hover and click). Unmapped,
// every navigation of the tasks route preloaded a lying 503 and the
// detail page showed an error banner for a row the board itself had
// rendered. The rows are the SAME derivation the dashboard door
// speaks: a workflow IS the task, the states translate through
// taskStateOf, the run rows ride the task doors' own words
// (taskPayloadOf / runPayloadOf) — agreement by construction (1051).
// The lanes are their inbox's own truth table: a parked gate IS an
// approval, a failed end IS a failed run, the live work IS my_work;
// done and cancelled rows have no lane (their work is over, nothing
// left to triage). Triage reads TRUE — the operator watches the
// console, reading happens there; the badge stays quiet while the
// attention door keeps the !! N loud. The task detail tabs spoke piece
// Б (timeline / inspect / reviews, 1070), the execution profile piece
// В (1071), and the run-detail route's reads speak piece Г below (the
// run itself, the run's inspect, the run's reviews); piece Д is the
// task's LIVE stream — its item and frame builders live below
// (taskTimelineItemOf / taskStreamFrameOf), the door rides the SSE seam
// (bridge-ws-seam). Every WRITE verb — task and run alike — is the
// refusal family.
import type { RouteCtx, Snapshot, Tauri } from "./bridge-core";
import { errorPayload, iso, json, report, snapshot, tauri } from "./bridge-core";
import { activityEventId, activityKind, runPayloadOf, TASK_STATES, taskPayloadOf, taskStateOf } from "./bridge-observe";
import type { JournalLine } from "./bridge-observe";
import { SESSION_WORKSPACE_ID } from "./bridge-sessions";

type Workflow = Snapshot["workflows"][number];

/** Their inbox lane for a workflow, or null when the row has no lane:
 * done and cancelled ends fall out of every lane (their fixture puts
 * completed work in none), the fleet sets no triage state. */
function laneOf(state: string): "approvals" | "failed_runs" | "my_work" | null {
  if (state.startsWith("needs_human")) return "approvals";
  if (state === "ended:failed") return "failed_runs";
  if (state === "armed" || state === "approved" || state === "fired" || state === "verifying") {
    return "my_work";
  }
  return null;
}

/** The run's status word for ANY state — runPayloadOf speaks the
 * pre-fire ("pending") and live ("running") words its consumers ask
 * for, but the catalog and the runs door also meet ENDED rows, where
 * "running" would be the lie. Their enum, the board's truth. */
function runStatusOf(state: string): string {
  if (state === "fired" || state === "verifying") return "running";
  if (state === "ended:done") return "completed";
  if (state === "ended:failed") return "failed";
  if (state.startsWith("ended:")) return "canceled";
  return "pending";
}

/** The run row in TaskRunPayload words, state-aware. task_id joins the
 * row to its workflow — the detail link the dashboard's rows already
 * speak. */
function runRowOf(wf: Workflow, now: number): Record<string, unknown> {
  return { ...runPayloadOf(wf, now), status: runStatusOf(wf.state) };
}

/** The run row in TaskCatalogRunPayload words (their catalog and inbox
 * run): adds the required max_attempts — the workflow's own iteration
 * budget, the dashboard's word. */
function catalogRunRowOf(wf: Workflow, now: number): Record<string, unknown> {
  return { ...runRowOf(wf, now), max_attempts: wf.max_iterations ?? 1 };
}

/** Their catalog row: taskPayloadOf's words + the desk label every
 * surface filters by (one fleet behind every label, 1062), the live
 * dispatch's ids, and for a live dispatch the active_run their rows
 * render. A live dispatch is the only run their active_run means —
 * ended rows speak their history through the runs door, not here. */
function catalogRowOf(wf: Workflow, now: number): Record<string, unknown> {
  const live = wf.state === "fired" || wf.state === "verifying";
  return {
    ...taskPayloadOf(wf, now),
    workspace_id: SESSION_WORKSPACE_ID,
    ...(live && wf.fired_task ? { current_run_id: wf.fired_task } : {}),
    ...(live ? { active_run: catalogRunRowOf(wf, now) } : {}),
  };
}

/** Their TaskInboxTaskPayload: the row's identity words, scoped to the
 * one desk. */
function inboxTaskOf(wf: Workflow): Record<string, unknown> {
  return {
    id: wf.id,
    latest_event_seq: 0,
    owner: null, // the fleet keeps no ownership rows (the dashboard's
    // owner selectors honestly aggregate nothing)
    scope: "workspace",
    status: taskStateOf(wf.state),
    title: wf.name,
    workspace_id: SESSION_WORKSPACE_ID,
  };
}

/** Their TaskInboxItemPayload. Triage: read TRUE — the console showed
 * it (reading happens in the console, the fleet's primary surface);
 * archived/dismissed false — the fleet sets no triage state. The
 * actor is the operator, the same created_by word the task rows
 * speak. An approval row carries their manual/pending words; a failed
 * run row carries the run and the board's note — the same WHY the
 * console shows. */
function inboxItemOf(wf: Workflow, lane: string, seenAt: number): Record<string, unknown> {
  const failed = lane === "failed_runs";
  return {
    lane,
    latest_activity_at: iso(wf.state_changed_at ?? seenAt),
    ...(lane === "approvals" ? { approval_policy: "manual", approval_state: "pending" } : {}),
    ...(failed
      ? {
          run: {
            ...catalogRunRowOf(wf, seenAt),
            // The board's note is the same WHY the console shows — the
            // run's error word only when the board actually said one.
            ...(wf.note ? { error: wf.note } : {}),
          },
        }
      : {}),
    task: inboxTaskOf(wf),
    triage: {
      actor: { kind: "human", ref: "drover" }, // the operator decided
      archived: false,
      dismissed: false,
      read: true,
      task_id: wf.id,
      updated_at: iso(wf.state_changed_at ?? seenAt),
    },
  };
}

/** Their TasksResponse: the whole board as their catalog, under their
 * filters. The status filter speaks the fleet's OWN translated words
 * (taskStateOf), query matches the workflow's name, limit is their
 * page — the board serves whole (has_more false, next_cursor unsaid,
 * the loopRequests precedent). The facets are the corpus's real
 * counts (non-zero rows, the dashboard's breakdown precedent); owners
 * stay empty — no ownership rows exist. */
export function tasksCatalogOf(
  snap: Snapshot,
  query: URLSearchParams,
  now: number = Date.now()
): Record<string, unknown> {
  let rows = snap.workflows;
  const status = (query.get("status") ?? "").trim();
  if (status !== "") rows = rows.filter((w) => taskStateOf(w.state) === status);
  const q = (query.get("query") ?? "").trim().toLowerCase();
  if (q !== "") rows = rows.filter((w) => w.name.toLowerCase().includes(q));
  const limitRaw = Number(query.get("limit") ?? 0);
  const limit = Number.isFinite(limitRaw) && limitRaw > 0 ? limitRaw : 50;
  const statuses = TASK_STATES.map((s) => ({
    count: snap.workflows.filter((w) => taskStateOf(w.state) === s).length,
    status: s,
  })).filter((r) => r.count > 0);
  return {
    facets: { owners: [], statuses },
    page: { has_more: false, limit, total: rows.length },
    tasks: rows.slice(0, limit).map((w) => catalogRowOf(w, now)),
  };
}

/** Their TaskInboxResponse: the board mirrored into their lanes. The
 * totals are honest zeros — nothing is unread (the console is where
 * reading happens) and nothing was archived (no triage state exists);
 * the !! N loudness lives in the attention door, not in a badge. The
 * groups carry only the lanes that have rows (their populated fixture
 * drops empty lanes; their default fixture speaks groups [] for a
 * quiet board). */
export function taskInboxOf(
  snap: Snapshot,
  query: URLSearchParams,
  now: number = Date.now()
): Record<string, unknown> {
  const seenAt = snap.updated_at;
  const lanes: Record<string, Record<string, unknown>[]> = {};
  for (const w of snap.workflows) {
    const lane = laneOf(w.state);
    if (!lane) continue;
    (lanes[lane] ??= []).push(inboxItemOf(w, lane, seenAt));
  }
  const order = ["approvals", "failed_runs", "my_work"];
  let total = 0;
  const groups = order
    .filter((lane) => (lanes[lane]?.length ?? 0) > 0)
    .map((lane) => {
      total += lanes[lane]!.length;
      return { lane, count: lanes[lane]!.length, unread_count: 0, items: lanes[lane] };
    });
  const limitRaw = Number(query.get("limit") ?? 0);
  const limit = Number.isFinite(limitRaw) && limitRaw > 0 ? limitRaw : 50;
  return {
    archived_total: 0,
    facets: { priorities: [], statuses: [] },
    groups,
    page: { has_more: false, limit, total },
    unread_total: 0,
  };
}

/** Their TaskDetailResponse: the summary and the record speak the same
 * taskPayloadOf words (their two slots, one row — the workflow), the
 * runs slot carries the workflow's current dispatch. children and
 * dependencies stay unsaid — the fleet has none. An unknown id is
 * their own not-found word, the gate-decision reply's shape. */
export function taskDetailOf(wf: Workflow, now: number): Record<string, unknown> {
  const row = catalogRowOf(wf, now);
  return {
    task: {
      summary: row,
      task: row,
      runs: [runRowOf(wf, now)],
    },
  };
}

// ---- the detail tabs (piece Б): the reads their detail page fires on
// ---- open (timeline / inspect poll with the detail; reviews answers
// ---- its empty machinery). The timeline speaks the fleet's RETAINED
// ---- history — the console journal's own lines for this workflow's
// ---- name, classified by the same activityKind the feed speaks.

/** Their next_action token for the state: their six tokens speak where
 * their copy is TRUE (running, terminal); the gate and the armed wait
 * speak the fleet's own tokens — their drawer renders an unknown token
 * by its own words (underscores become spaces), which is exactly the
 * graceful word the fallback was built for. */
function nextActionOf(state: string): string {
  if (state === "fired" || state === "verifying") return "running";
  if (state.startsWith("ended:")) return "terminal";
  if (state.startsWith("needs_human")) return "waiting_for_human";
  return "ready_to_fire"; // armed / approved — the engine's tick fires it
}

/** The run's record in TaskInspectRunPayload words. A run record
 * EXISTS only where a dispatch happened — the fleet keeps no pre-run
 * records, so a never-fired workflow's recent_runs is empty (their
 * daemon's own meaning: nothing has run yet). */
function inspectRunRowOf(wf: Workflow, now: number): Record<string, unknown> | null {
  if (!wf.fired_task) return null;
  const ended = wf.state.startsWith("ended:");
  return {
    run_id: wf.fired_task,
    task_id: wf.id, // their required join word — the same row everywhere
    attempt: wf.iterations ?? 0,
    status: runStatusOf(wf.state),
    queued_at: iso(wf.state_changed_at ?? now),
    ...(ended ? { ended_at: iso(wf.state_changed_at ?? now) } : {}),
    ...(wf.state === "ended:failed" && wf.note ? { last_error_summary: wf.note } : {}),
  };
}

/** Their TaskInspectPayload: what the fleet's engine is doing with this
 * workflow right now. The scheduler slot speaks paused false — the
 * fleet pauses nothing; both stamps ride the SNAPSHOT's own word (678:
 * no per-answer clock churn). */
export function taskInspectOf(wf: Workflow, snapAt: number): Record<string, unknown> {
  const run = inspectRunRowOf(wf, snapAt);
  const live = wf.state === "fired" || wf.state === "verifying";
  return {
    as_of: iso(snapAt),
    target: wf.id,
    task: catalogRowOf(wf, snapAt),
    scheduler: { paused: false, updated_at: iso(snapAt) },
    next_action: nextActionOf(wf.state),
    ...(run && live ? { current_run: run } : {}),
    ...(run ? { recent_runs: [run] } : {}),
  };
}

/** The journal's grammar lines AFTER a workflow name — the keyword
 * boundary keeps "loop" from matching "loop two" (the engine writes
 * the keyword right after the name; the spaced-name lesson, wave
 * 1049). */
const WF_LINE_KEYWORDS = [
  " fired",
  " re-fired",
  " ended ",
  " stalled",
  " tick error ",
  " cancelled its task",
];

export function journalLineForWorkflow(line: string, name: string): boolean {
  if (!line.startsWith("workflow ")) return false;
  const rest = line.slice("workflow ".length);
  if (!rest.startsWith(name)) return false;
  const after = rest.slice(name.length);
  return WF_LINE_KEYWORDS.some((k) => after.startsWith(k));
}

/** One journal line as their TaskTimelineItemPayload — the timeline
 * door's row AND the stream's frame payload (piece Д): one derivation,
 * one set of words (agreement by construction, 1051). The journal is a
 * tail: rotated lines are simply absent. sequence rides the journal's
 * own clock: stable across polls, monotonic in fact. */
export function taskTimelineItemOf(wf: Workflow, line: JournalLine): Record<string, unknown> {
  const kind = activityKind(line.line);
  return {
    actor: { kind: "daemon", ref: "drover" }, // the engine's own act
    event_id: activityEventId(line),
    event_type: kind.type,
    origin: { kind: "daemon", ref: "drover" },
    sequence: line.t,
    task: { id: wf.id, identifier: wf.name, latest_event_seq: 0 },
    timestamp: iso(line.t),
  };
}

/** Their TaskStreamEventPayload: one frame per journal event of this
 * workflow — the timeline item above, the sequence repeating the frame's
 * own cursor word, the type repeating the item's event word. */
export function taskStreamFrameOf(wf: Workflow, line: JournalLine): Record<string, unknown> {
  const timeline = taskTimelineItemOf(wf, line);
  return { sequence: line.t, timeline, type: timeline.event_type };
}

/** Their TaskTimelineResponse: the fleet's retained history for this
 * workflow — the journal's own lines for the name, classified by the
 * SAME activityKind the feed speaks (their task.* lifecycle words).
 * An empty timeline is an honest empty, not a failure. */
export function taskTimelineOf(
  wf: Workflow,
  journal: JournalLine[],
  now: number = Date.now()
): Record<string, unknown> {
  const lines = journal.filter((e) => journalLineForWorkflow(e.line, wf.name));
  return {
    timeline: lines.map((e) => taskTimelineItemOf(wf, e)),
  };
}

/** Their ExecutionProfile: the fleet's answer is the mirror of their
 * configured story — EVERY slot speaks their "no overrides" word,
 * because that is the fleet's truth: the workflow runs ITSELF. The
 * coordinator and worker inherit the task's own agent (their mode
 * word for taking the parent's way); the review and participant
 * policies are empty (no judge machinery, no roster restrictions —
 * dst_agent is the workflow's own word); the runtime is their default
 * (no evidence mode); the worktree mode is "none" — the SAME word the
 * run rows already speak (the fleet dispatches in the pane's own
 * directory). Both stamps ride the task's own birth: the profile is
 * as old as the task and never updated (the fleet keeps no profile
 * record — the 678 law: stable words, no churn). PUT and DELETE stay
 * unmapped: a stored override the next GET wouldn't return is the lie
 * chain (the PATCH rule). */
export function executionProfileOf(wf: Workflow, now: number): Record<string, unknown> {
  return {
    task_id: wf.id,
    coordinator: { mode: "inherit" },
    worker: { mode: "inherit" },
    review: {},
    participants: {},
    runtime: { mode: "default" },
    worktree: { mode: "none" }, // the pane's own directory — the run rows' word
    created_at: iso(wf.created_at ?? now),
    updated_at: iso(wf.created_at ?? now),
  };
}

// ---- the run-depth doors (piece Г): the reads their run-detail route
// ---- (/_app/tasks/$id/runs/$runId) drives — the route preloads the
// ---- run on every navigation (-tasks-preload) and the page polls the
// ---- run's inspect and reviews while the run is live. The fleet's run
// ---- IS the workflow's dispatch: a run id is the fired task's id, or
// ---- the pending-run family word (`${id}#next`) before the first
// ---- fire.

/** The workflow a run id belongs to: the dispatch's own id, or the
 * pending-run family word runPayloadOf speaks for a workflow that has
 * not fired yet. */
function workflowForRun(snap: Snapshot, runId: string): Workflow | null {
  return (
    snap.workflows.find((w) => w.fired_task === runId) ??
    snap.workflows.find((w) => `${w.id}#next` === runId) ??
    null
  );
}

/** Their TaskRunOperationalSummaryPayload: the one live word is the
 * board's own last transition. The fleet meters no tokens and no cost
 * (the provider-usage word, 690) — their measured slots stay unsaid:
 * an absent word renders their own quiet row, a zero would claim a
 * measurement nobody made. */
function runSummaryOf(wf: Workflow, now: number): Record<string, unknown> {
  return { last_activity_at: iso(wf.state_changed_at ?? now) };
}

/** Their TaskRunDetailPayload: the run row the lists already speak
 * (state-aware status), the task's own catalog row, the honest summary,
 * and no their-session — the run lives on the host's pane, not in a
 * session registry. result and result_ref stay unsaid: the fleet keeps
 * no result file store — the run's output lives on the pane's screen
 * and in the console transcript — so their completed-run section
 * renders its own "No result was recorded" empty, which is exactly
 * true. The board keeps ONE stamp per transition: started_at only
 * while the run is live (then the stamp IS the fire), ended_at on an
 * ended row (the fire time is then unsaid — speaking it would invent a
 * duration nobody measured). */
export function taskRunDetailOf(wf: Workflow, now: number): Record<string, unknown> {
  const live = wf.state === "fired" || wf.state === "verifying";
  const ended = wf.state.startsWith("ended:");
  return {
    run: {
      ...runRowOf(wf, now),
      ...(live ? { started_at: iso(wf.state_changed_at ?? now) } : {}),
      ...(ended ? { ended_at: iso(wf.state_changed_at ?? now) } : {}),
      ...(wf.state === "ended:failed" && wf.note ? { error: wf.note } : {}),
    },
    task: catalogRowOf(wf, now),
    summary: runSummaryOf(wf, now),
  };
}

/** Their TaskInspectPayload for a RUN: the task door's words (1070)
 * with the target naming the run itself. The current run record rides
 * their extra inspect words — retries = attempt − 1, their own
 * formula, clamped (their fixture's word); the claim-internal slots
 * (claim token, bound session) stay unsaid: the board keeps neither. */
export function taskRunInspectOf(
  wf: Workflow,
  runId: string,
  snapAt: number
): Record<string, unknown> {
  const base = inspectRunRowOf(wf, snapAt);
  const live = wf.state === "fired" || wf.state === "verifying";
  const run =
    base === null
      ? null
      : {
          ...base,
          ...(live ? { started_at: iso(wf.state_changed_at ?? snapAt) } : {}),
          retries: Math.max(0, (wf.iterations ?? 0) - 1),
        };
  return {
    as_of: iso(snapAt),
    target: runId,
    task: catalogRowOf(wf, snapAt),
    scheduler: { paused: false, updated_at: iso(snapAt) },
    next_action: nextActionOf(wf.state),
    ...(run && live ? { current_run: run } : {}),
    ...(run ? { recent_runs: [run] } : {}),
  };
}

export function journalTail(): Promise<JournalLine[]> {
  const t = tauri();
  if (!t) return Promise.resolve([]);
  return t.core
    .invoke("journal_tail", { limit: 400 })
    .then((journal) => (Array.isArray(journal) ? (journal as JournalLine[]) : []));
}

/** The tasks catalog domain: the route-driven reads. The WRITE verbs
 * (create, delete, pause/resume, publish, recover, cancel, blocks,
 * children, dependencies, triage, and the profile's set/clear) fall
 * through to the honest refusal tail — they would pretend to drive
 * the fleet's board, which the operator drives from the console (the
 * PATCH rule); the tree door has no live consumer (useTaskTree is
 * uncalled under their chrome). The run write family (cancel/start/
 * complete/fail/attach-session/release/recover/retry, the review
 * request and its verdict) rides the same tail, and so does the run
 * result pager — no result_ref is ever spoken, the fleet keeps no
 * result file store (piece Г). */
export async function routeTasks(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  if (method === "GET" && path === "/api/tasks") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, tasksCatalogOf(s, query)) : errorPayload(503, "drover: no snapshot")
    );
  }
  if (method === "GET" && path === "/api/observe/tasks/inbox") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, { inbox: taskInboxOf(s, query) }) : errorPayload(503, "drover: no snapshot")
    );
  }
  const id = /^\/api\/tasks\/([^/]+)$/.exec(path);
  if (id && method === "GET") {
    const wfId = decodeURIComponent(id[1] ?? "");
    return snapshot().then((s) => {
      const wf = s?.workflows.find((w) => w.id === wfId);
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_not_found", message: `drover: no workflow ${wfId}` },
        });
      }
      report(key, "mapped");
      return json(200, taskDetailOf(wf, Date.now()));
    });
  }
  const runs = /^\/api\/tasks\/([^/]+)\/runs$/.exec(path);
  if (runs && method === "GET") {
    const wfId = decodeURIComponent(runs[1] ?? "");
    return snapshot().then((s) => {
      const wf = s?.workflows.find((w) => w.id === wfId);
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_not_found", message: `drover: no workflow ${wfId}` },
        });
      }
      report(key, "mapped");
      let rows = [runRowOf(wf, Date.now())];
      const status = (query.get("status") ?? "").trim();
      if (status !== "") rows = rows.filter((r) => r.status === status);
      const limitRaw = Number(query.get("limit") ?? 0);
      if (Number.isFinite(limitRaw) && limitRaw > 0) rows = rows.slice(0, limitRaw);
      return json(200, { runs: rows });
    });
  }
  const timeline = /^\/api\/tasks\/([^/]+)\/timeline$/.exec(path);
  if (timeline && method === "GET") {
    const wfId = decodeURIComponent(timeline[1] ?? "");
    return Promise.all([snapshot(), journalTail()]).then(([s, journal]) => {
      const wf = s?.workflows.find((w) => w.id === wfId);
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_not_found", message: `drover: no workflow ${wfId}` },
        });
      }
      report(key, "mapped");
      return json(200, taskTimelineOf(wf, journal));
    });
  }
  const inspect = /^\/api\/tasks\/([^/]+)\/inspect$/.exec(path);
  if (inspect && method === "GET") {
    const wfId = decodeURIComponent(inspect[1] ?? "");
    return snapshot().then((s) => {
      const wf = s?.workflows.find((w) => w.id === wfId);
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_not_found", message: `drover: no workflow ${wfId}` },
        });
      }
      report(key, "mapped");
      return json(200, { inspect: taskInspectOf(wf, s.updated_at) });
    });
  }
  const reviews = /^\/api\/tasks\/([^/]+)\/reviews$/.exec(path);
  if (reviews && method === "GET") {
    const wfId = decodeURIComponent(reviews[1] ?? "");
    return snapshot().then((s) => {
      const wf = s?.workflows.find((w) => w.id === wfId);
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_not_found", message: `drover: no workflow ${wfId}` },
        });
      }
      // The fleet runs no review machinery (no judge profiles, no
      // reviewed runs) — the empty list IS the truth.
      report(key, "mapped");
      return json(200, { reviews: [] });
    });
  }
  const profile = /^\/api\/tasks\/([^/]+)\/execution-profile$/.exec(path);
  if (profile && method === "GET") {
    const wfId = decodeURIComponent(profile[1] ?? "");
    return snapshot().then((s) => {
      const wf = s?.workflows.find((w) => w.id === wfId);
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_not_found", message: `drover: no workflow ${wfId}` },
        });
      }
      report(key, "mapped");
      return json(200, { profile: executionProfileOf(wf, s.updated_at) });
    });
  }
  // ---- the run-depth doors (piece Г). The run id rides URL-encoding
  // (`#next` arrives as %23); an unknown id speaks their not-found word
  // for a RUN.
  const runDetail = /^\/api\/task-runs\/([^/]+)$/.exec(path);
  if (runDetail && method === "GET") {
    const runId = decodeURIComponent(runDetail[1] ?? "");
    return snapshot().then((s) => {
      const wf = s ? workflowForRun(s, runId) : null;
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_run_not_found", message: `drover: no task run ${runId}` },
        });
      }
      report(key, "mapped");
      return json(200, { run: taskRunDetailOf(wf, Date.now()) });
    });
  }
  const runInspect = /^\/api\/runs\/([^/]+)\/inspect$/.exec(path);
  if (runInspect && method === "GET") {
    const runId = decodeURIComponent(runInspect[1] ?? "");
    return snapshot().then((s) => {
      const wf = s ? workflowForRun(s, runId) : null;
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_run_not_found", message: `drover: no task run ${runId}` },
        });
      }
      report(key, "mapped");
      return json(200, { inspect: taskRunInspectOf(wf, runId, s.updated_at) });
    });
  }
  const runReviews = /^\/api\/task-runs\/([^/]+)\/reviews$/.exec(path);
  if (runReviews && method === "GET") {
    const runId = decodeURIComponent(runReviews[1] ?? "");
    return snapshot().then((s) => {
      const wf = s ? workflowForRun(s, runId) : null;
      if (!s || !wf) {
        return json(404, {
          error: { code: "task_run_not_found", message: `drover: no task run ${runId}` },
        });
      }
      // The fleet runs no review machinery (no judge profiles, no
      // reviewed runs) — the empty list IS the truth (the task door's
      // word next door).
      report(key, "mapped");
      return json(200, { reviews: [] });
    });
  }
  return null;
}
