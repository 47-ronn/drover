// drover's data bridge — THE integration point (BACKLOG 0.6): the web
// app talks to its daemon over same-origin /api/*. In drover's Tauri
// shell there is no daemon server; this module replaces the transport.
// Their client delegates through globalThis.fetch at call time BY
// DESIGN ("so tests can stub it after module import" — api-client.ts),
// so the bridge wraps fetch before the app boots and:
//   - mocks the account gate off (the desktop app IS the peer; their
//     own rule: `gate === "off"` hands straight to the app),
//   - maps the fleet endpoints to drover-core's snapshot (invoke
//     "state"): computers ← hosts, agent-instances ← hosts+workflows,
//   - answers every other /api/* with the wire's own error shape and a
//     registry line in drover's app log — the evidence the next chunks
//     map (their views' real calls, not guesses),
//   - passes non-API traffic through untouched.
// IRON RULE: no components, no styles — transport, config, mapping.
// This file and one import line in main.tsx are the entire footprint.

type Dialog = {
  provider: string;
  id: string;
  title: string;
  updated: number;
  live?: boolean;
  view_only?: boolean;
};

type Snapshot = {
  room: string;
  connected: boolean;
  me: string;
  updated_at: number;
  agents: Array<{
    id: string;
    name: string;
    hostname: string;
    os: string;
    send_only: boolean;
    autonomous: boolean;
    panes: Array<{ target: string; window: string; command: string; state: string | null }>;
    dialogs?: Dialog[];
    scan_error?: string;
  }>;
  workflows: Array<{
    id: string;
    name: string;
    lane: string;
    state: string;
    dst_agent: string;
    note: string | null;
    iterations?: number;
    max_iterations?: number;
    require_gate?: boolean;
    fired_task?: string;
    created_at?: number;
    state_changed_at?: number;
    sources?: Array<{ agent: string; task: string }>;
  }>;
};

type Tauri = {
  core: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
  event?: { listen: (name: string, cb: (event: { payload: unknown }) => void) => Promise<() => void> };
};

function tauri(): Tauri | null {
  return (globalThis as { __TAURI__?: Tauri }).__TAURI__ ?? null;
}

async function snapshot(): Promise<Snapshot | null> {
  const t = tauri();
  if (!t) return null;
  try {
    return (await t.core.invoke("state")) as Snapshot;
  } catch {
    return null;
  }
}

// The registry: every request the app makes lands in drover's log —
// matched paths say what the mapping covers, unknown ones say what the
// next chunk maps. Never a guess.
function report(path: string, kind: "mapped" | "unmapped"): void {
  const t = tauri();
  if (!t) return;
  void t.core
    .invoke("front_report", { view: "api", detail: `${kind} ${path}` })
    .catch(() => {});
}

function json(status: number, payload: unknown): Response {
  return new Response(JSON.stringify(payload), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function errorPayload(status: number, message: string): Response {
  return json(status, { code: status, message });
}

// The terminal family answers in THEIR error envelope — their
// `parseTerminalResponse` accepts exactly two shapes ({error:{code,
// message}} or the remote flat {error, code}); anything else throws
// TerminalProtocolError and their chrome says "The daemon returned an
// invalid terminal response" — a lie about WHO refused (found live,
// wave 763: the launcher's create POST fell through to the generic
// wire envelope). Their `code` slot takes any non-empty string, but
// their enum words make the pill specific where one fits.
function terminalError(status: number, code: string, message: string): Response {
  return json(status, { error: { code, message } });
}

// An SSE response that says its piece once and then keeps the line
// warm (their readers treat a closed stream as a state change).
function sse(event: string, data: unknown): Response {
  const encoder = new TextEncoder();
  const stream = new ReadableStream({
    start(controller) {
      controller.enqueue(encoder.encode(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`));
      const beat = setInterval(() => {
        try {
          controller.enqueue(encoder.encode(": beat\n\n"));
        } catch {
          clearInterval(beat);
        }
      }, 15000);
    },
  });
  return new Response(stream, {
    status: 200,
    headers: { "content-type": "text/event-stream", "cache-control": "no-cache" },
  });
}

const iso = (ms: number): string => new Date(ms).toISOString();
const nowIso = (): string => new Date().toISOString();

// The process boot, taken once: fields their code compares across reads
// (identity.started_at — use-runtime-reconnect-refresh invalidates the
// WHOLE cache when pid:started_at moves; settings/update checked_at —
// use-settings-general-page diffs it) must say "one runtime process that
// never restarted", not a fresh stamp per answer. A per-call timestamp
// here was the hot loop of waves 676/677: every poll looked like a
// daemon restart and refetched everything, ~900 calls/s in a real window.
const BOOTED_AT = nowIso();

function accountStatus(): Response {
  // Their own rule (use-sign-in-page.ts): `gate === "off"` hands over
  // immediately. The desktop app is the peer — there is no cloud gate.
  return json(200, {
    signed_in: true,
    state: "signed_in",
    gate: "off",
    installation_linked: true,
    plan: "local",
    cloud_routes_limit: 0,
    cloud_routes_used: 0,
    device: null,
    grace: null,
    payment_issue: false,
    pre_account_install: false,
    marketing_opt_in: false,
  });
}

// computers ← the fleet: a computer per host; send_only peers are
// offline and disabled — the roster's own words (accepts_commands
// false). computerRows is the one mapping behind both doors: the REST
// list and the stream's changed frames.
export function computerRows(snap: Snapshot) {
  const now = nowIso();
  return snap.agents.map((a) => ({
    id: a.id,
    name: a.name,
    platform: a.os,
    status: a.send_only ? "offline" : "connected",
    enabled: !a.send_only,
    account_id: "drover",
    added_at: now,
    last_connected_at: snap.connected ? now : null,
    load_balancing_weight: 1,
    plan_state: "",
    protocol: null,
    route_in_use: null,
    routes: [],
    scopes: [],
    diagnosis: null,
    version: "",
  }));
}

function mapComputers(snap: Snapshot): Response {
  return json(200, {
    computers: computerRows(snap),
    local: { load_balancing: false, load_balancing_weight: 1, run_agents: true },
  });
}

// agent-instances ← the fleet's truth: an instance per capable host;
// activity speaks the panes' own words, needs_attention is the fleet
// saying a human is wanted (a NEEDS YOU workflow aimed at the host or
// a pane waiting on input). The workflow runs live on the board — the
// instance list stays a fleet summary. instanceRows is the one mapping
// behind both doors: the REST list and the stream's updated frames.
export function instanceRows(snap: Snapshot) {
  const now = nowIso();
  return snap.agents
    .filter((a) => !a.send_only)
    .map((a) => {
      const paneStates = a.panes.map((p) => p.state ?? "");
      const waiting = paneStates.includes("waiting");
      const working = paneStates.includes("working");
      const gated = snap.workflows.some((w) => w.lane === "needs_you" && w.dst_agent === a.name);
      return {
        id: a.id,
        agent_name: a.name,
        label: a.name,
        state: "running",
        activity: waiting ? "waiting" : working ? "working" : "idle",
        needs_attention: waiting || gated,
        attention_dismissible: !gated,
        authority_status: "active",
        pause_reason: "",
        checks_enabled: false,
        skill_auto_approve: false,
        created: true,
        created_at: now,
        updated_at: now,
        last_wake_at: iso(0),
        next_wake_at: iso(0),
        next_wake: null,
        now,
        main_session_id: "",
        profile_id: "drover",
        profile_name: a.name,
        provider: "drover",
        quiet_streak: 0,
        failure_streak: 0,
        fatigue_limit: 0,
        held_wakes: 0,
        unattended_turn_limit: 0,
        unattended_turns: 0,
        resolved_appearance: {},
        scope: "local",
        sources: [],
        workspace_id: "drover",
      };
    });
}

function mapInstances(snap: Snapshot): Response {
  const instances = instanceRows(snap);
  return json(200, {
    instances,
    active_count: instances.length,
    max_active_instances: Math.max(instances.length, 1),
    next_cursor: "",
    peers: [],
  });
}

// ---- the focused-desk doors (0.6 slice 23): the desk-focused chrome
// ---- (the seed of slice 12) polls workspace-scoped reads the pre-seed
// ---- inventory (slices 8–17) never saw — the live registry caught five
// ---- honest 503s on every boot. One fleet under every scope label, the
// ---- loop door's rule: the {ws} word in the path is theirs, the answer
// ---- is the fleet's.

// The agents catalog: an agent per capable host — the same rows
// /api/agent-instances speaks, in their catalog envelope. The fleet's
// definition words (prompt, digest) are empty — no agent files live
// here; the metrics are the host's dialog index (total / the live
// mark), last activity honest or null when the host has no dialogs.
export function agentCatalogRows(snap: Snapshot): Array<Record<string, unknown>> {
  return snap.agents
    .filter((a) => !a.send_only)
    .map((a) => {
      const dialogs = a.dialogs ?? [];
      const live = dialogs.filter((d) => d.live).length;
      const last = dialogs.reduce((m, d) => Math.max(m, d.updated || 0), 0);
      return {
        agent: {
          name: a.name,
          label: a.name,
          provider: "drover",
          prompt: "",
          definition_digest: "",
          origin: "workspace",
          resolved_appearance: {},
          workspace_id: "drover",
        },
        scopes: [],
        sessions: {
          total: dialogs.length,
          active: live,
          failed: 0,
          runtime_seconds: 0,
          last_activity_at: last > 0 ? iso(last) : null,
        },
      };
    });
}

// GET /api/workspaces/{ws}: their WorkspaceDetailPayload. The workspace
// repeats the list door's words (the desk, root "/", the boot stamp —
// not a per-answer churn); the arrays carry only truths the fleet has:
// sessions ← the dialog index through the session page's own payload
// builder, agents ← the catalog's own rows.
export function workspaceDetailOf(snap: Snapshot): Record<string, unknown> {
  const sessions = snap.agents
    .flatMap((a) => (a.dialogs ?? []).map((d) => d.id))
    .map((id) => sessionDetailOf(snap, SESSION_WORKSPACE_ID, id))
    .filter((r): r is Record<string, unknown> => r !== null);
  return {
    workspace: {
      id: "drover",
      name: "drover",
      root_dir: "/",
      add_dirs: [],
      created_at: BOOTED_AT,
      updated_at: BOOTED_AT,
      root_missing: false,
    },
    agents: agentCatalogRows(snap).map((r) => (r as { agent: unknown }).agent),
    sessions,
  };
}

export function mapAgentCatalog(snap: Snapshot): Response {
  const rows = agentCatalogRows(snap);
  // busy = the host's own panes say working/waiting (their facets split
  // the catalog by activity); categories — the fleet has none.
  const busy = snap.agents.filter(
    (a) =>
      !a.send_only &&
      a.panes.some((p) => p.state === "working" || p.state === "waiting"),
  ).length;
  return json(200, {
    agents: rows,
    facets: {
      total: rows.length,
      active: busy,
      idle: rows.length - busy,
      categories: [],
    },
    next_cursor: "",
    page: { has_more: false, limit: rows.length, total: rows.length },
    sessions_available: true,
  });
}

// ---- the sessions catalog (0.6 chunk 2): their main view runs on the
// ---- fleet's truth. Rows ← the hosts' dialog index (the same index the
// ---- console's [3] hosts carries); counts ← the fleet's own words:
// ---- needs_you is the workflows parked on the human (the `!! N` the
// ---- TUI header shouts), working/waiting are pane states, done is the
// ---- Done lane. Every number says where it comes from; nothing clamps.

type SessionRow = {
  created_at: string;
  id: string;
  name?: string;
  profile_id: string;
  profile_name: string;
  state: "active" | "stopped";
  updated_at: string;
};

export function sessionRows(snap: Snapshot): SessionRow[] {
  const rows: SessionRow[] = [];
  for (const agent of snap.agents) {
    for (const d of agent.dialogs ?? []) {
      const at = iso(d.updated || 0);
      rows.push({
        // The autoscan index has no birth time — the required field
        // carries the same last-activity word, not an invented date.
        created_at: at,
        id: d.id,
        name: d.title,
        // The profile word is the registry's: one permanent profile
        // ("default" — the word the catalog frames and /api/profiles
        // speak). Their SessionPayload requires the fields; their
        // launcher groups by them.
        profile_id: SESSION_PROFILE_ID,
        profile_name: SESSION_PROFILE_NAME,
        // The row's agent is the host whose autoscan index holds the
        // dialog, the workspace is the one desk — their dialog renders
        // the agent identity from these words (a missing agent_name
        // crashed their shell's render, wave 760's live find).
        agent_name: agent.name,
        workspace_id: SESSION_WORKSPACE_ID,
        state: d.live ? "active" : "stopped",
        updated_at: at,
      });
    }
  }
  // Newest activity first — their list is a "what moved last" board.
  rows.sort((a, b) => (a.updated_at < b.updated_at ? 1 : -1));
  return rows;
}

export function fleetCounts(snap: Snapshot): {
  needs_you: number;
  working: number;
  waiting: number;
  done: number;
  live_dialogs: number;
  instances_needing_attention: number;
} {
  const paneStates = snap.agents.flatMap((a) => a.panes.map((p) => p.state ?? ""));
  const needs_you = snap.workflows.filter((w) => w.lane === "needs_you").length;
  const done = snap.workflows.filter((w) => w.lane === "done").length;
  const waiting = paneStates.filter((s) => s === "waiting").length;
  const working = paneStates.filter((s) => s === "working").length;
  const instances_needing_attention = snap.agents.filter((a) => {
    const paneWaiting = a.panes.some((p) => p.state === "waiting");
    const gated = snap.workflows.some(
      (w) => w.lane === "needs_you" && w.dst_agent === a.name,
    );
    return !a.send_only && (paneWaiting || gated);
  }).length;
  const live_dialogs = snap.agents.reduce(
    (n, a) => n + (a.dialogs ?? []).filter((d) => d.live).length,
    0,
  );
  return { needs_you, working, waiting, done, live_dialogs, instances_needing_attention };
}

// The catalog page. One page carries the whole index: has_more stays
// false, so their infinite query settles after the first read. q (their
// search covers id/name/agent/provider — ours also matches the host's
// name) and state filter exactly; filters that talk about concepts the
// fleet has no rows for (agent definitions, session types) honestly
// match nothing.
export function mapSessions(snap: Snapshot, query: URLSearchParams): Response {
  const counts = fleetCounts(snap);
  const q = (query.get("q") ?? "").trim().toLowerCase();
  const state = query.get("state");
  let rows = sessionRows(snap);
  if (q) {
    rows = rows.filter((r) => {
      const host = snap.agents.find((a) => (a.dialogs ?? []).some((d) => d.id === r.id));
      const provider = snap.agents
        .flatMap((a) => a.dialogs ?? [])
        .find((d) => d.id === r.id)?.provider;
      return (
        (r.name ?? "").toLowerCase().includes(q) ||
        r.id.toLowerCase().includes(q) ||
        (provider ?? "").toLowerCase().includes(q) ||
        (host?.name ?? "").toLowerCase().includes(q)
      );
    });
  }
  if (state) rows = rows.filter((r) => r.state === state);
  if (query.get("type") || query.get("agent")) rows = [];
  const page: Record<string, unknown> = {
    has_more: false,
    limit: rows.length,
    needs_you: counts.needs_you,
    working: counts.working,
  };
  if (!query.has("skip_total")) page.total = rows.length;
  return json(200, { page, sessions: rows });
}

// /api/sessions/facets — the tab badges AND the group sidebar. The wire
// is a three-part response (SessionCatalogFacetsResponse): the top-level
// counts, then the SAME counts per workspace and per profile — one
// workspace (the room), one profile (the fleet). Every number says where
// it comes from; in_review is an honest 0 (drover has no review lane).
export function mapSessionFacets(snap: Snapshot): Response {
  const c = fleetCounts(snap);
  const facets = {
    all: snap.agents.reduce((n, a) => n + (a.dialogs ?? []).length, 0),
    board: {
      done: c.done,
      in_review: 0,
      needs_you: c.needs_you,
      waiting: c.waiting,
      working: c.working,
    },
    finished: c.done,
    idle: c.live_dialogs,
    instances_needing_attention: c.instances_needing_attention,
    needs_you: c.needs_you,
    terminal_approvals: c.waiting,
    working: c.working,
  };
  return json(200, {
    facets,
    by_workspace: [{ workspace_id: "drover", facets }],
    by_profile: [{ profile_id: "drover", facets }],
  });
}

// /api/sessions/attention-summary — the bell badge and the tab title.
// One workspace (the room); needs_you is the same number everywhere.
export function mapAttentionSummary(snap: Snapshot): Response {
  const c = fleetCounts(snap);
  return json(200, {
    by_workspace: [{ finished: c.done, needs_you: c.needs_you, workspace_id: "drover" }],
    finished: c.done,
    needs_you: c.needs_you,
  });
}

// /api/profiles — the fleet's profile registry: ONE profile, the
// permanent "default" their daemon always carries (PERMANENT_PROFILE —
// the word our catalog frames already speak). Their launcher and
// switcher resolve from this list, and one profile keeps their
// switcher quiet (their own rule: it stays quiet until a second
// profile exists). work_items is the fleet's own word — the session
// catalog's population. Create/rename/archive are not our doors: the
// registry is read-only truth.
export function mapProfiles(snap: Snapshot): Response {
  return json(200, [
    {
      id: SESSION_PROFILE_ID,
      name: SESSION_PROFILE_NAME,
      color: "",
      icon: null,
      emoji: null,
      state: "active",
      needs_setup: false,
      created_at: BOOTED_AT,
      archived_at: null,
      credential_requirements: [],
      work_items: sessionRows(snap).length,
    },
  ]);
}

// ---- the session page (0.6 slice 17): their detail reads open on the
// ---- fleet's dialog row. ----
// Clicking a catalog row deep-links /agents/{host}/sessions/{id}; the
// loader proves ownership (GET /api/sessions/{id} by-id), reads the
// workspace detail (GET /api/workspaces/{ws}/sessions/{id}), fetches
// the owner projection for foreign links, and pages the transcript —
// then the live-tail stream mounts beside them. The fleet's dialog row
// is four honest words (provider, id, title, updated + the live mark):
// the detail says exactly that and nothing invented — badge rides the
// live mark ("idle" is their alive-but-quiet word; "running" would
// claim a spinner the fleet cannot see), the transcript is honestly
// EMPTY (no structured conversation lives in the fleet — the live
// screen already speaks through the terminals doors, slice 5). The
// verbs ride slice 18 below: the composer send is the console's
// resume (`dialog_resume`), their stop is TaskCancel on the queued
// task (`dialog_cancel`).
export function findDialog(
  snap: Snapshot,
  sessionId: string
): { agentName: string; dialog: Dialog } | null {
  for (const agent of snap.agents) {
    const dialog = (agent.dialogs ?? []).find((d) => d.id === sessionId);
    if (dialog) return { agentName: agent.name, dialog };
  }
  return null;
}

export function sessionDetailOf(
  snap: Snapshot,
  workspaceId: string,
  sessionId: string
): Record<string, unknown> | null {
  const found = findDialog(snap, sessionId);
  if (!found) return null;
  const { agentName, dialog } = found;
  const at = iso(dialog.updated || 0);
  const live = dialog.live;
  return {
    id: dialog.id,
    // The index has no birth time — the required field carries the same
    // last-activity word (the catalog's own rule, slice 2).
    created_at: at,
    updated_at: at,
    archived_at: null,
    name: dialog.title,
    agent_name: agentName,
    profile_id: SESSION_PROFILE_ID,
    profile_name: SESSION_PROFILE_NAME,
    // Their closed sets. state/badge: the live mark is the fleet's
    // whole word — alive-but-quiet is "idle" (their own word for an
    // open session not visibly working); "running" would claim an
    // activity the fleet cannot see behind the host's pane.
    state: live ? "active" : "stopped",
    badge: live ? "idle" : "stopped",
    board_column: live ? "in_review" : "done",
    // The fleet carries no permission model for dialogs — their own
    // fixtures' empty words.
    scope: "local",
    effective_permissions: "",
    effective_workspace_access: "",
    attachable: false,
    available_commands: [],
    pending_interactions: [],
    permission_mode_degraded: false,
    runtime: { status: live ? "ready" : "stopped", selection_revision: 0 },
    supervision: null,
    pull_request: null,
    pull_request_lookup: null,
    // view_only rides where their wire carries it (a mirror-only
    // session cannot take prompts).
    view_only: dialog.view_only ?? false,
  };
}

export function sessionOwnerOf(
  snap: Snapshot,
  sessionId: string
): Record<string, unknown> | null {
  const found = findDialog(snap, sessionId);
  if (!found) return null;
  // The ownership projection is three fields by contract — no agent,
  // provider, or transcript words ride this surface.
  return {
    session_id: sessionId,
    workspace_id: SESSION_WORKSPACE_ID,
    workspace_name: SESSION_WORKSPACE_ID,
  };
}

// The transcript: the fleet has no structured conversation for a
// dialog — entries honestly empty. Their schema wants the paging frame
// around the emptiness (epoch/generation/max_sequence zero — nothing
// was ever sequenced; limit echoes the ask, 0 when unasked).
export function sessionTranscriptOf(query: URLSearchParams): Record<string, unknown> {
  const askedLimit = Number(query.get("limit") ?? 0);
  const frame: Record<string, unknown> = {
    entries: [],
    epoch: 0,
    generation: 0,
    has_older: false,
    max_sequence: 0,
  };
  frame.limit = Number.isFinite(askedLimit) && askedLimit > 0 ? askedLimit : 0;
  return frame;
}

// The live-tail stream lives on the NATIVE EventSource surface (their
// session-stream-source uses the plain ticketed facade, no websocket
// option) — so the door rides the EventSource shim, one transport up
// from fetch (slice 7's lesson).
export function sessionStreamScope(pathname: string): { sessionId: string } | null {
  const m = /^\/api\/workspaces\/([^/]+)\/sessions\/([^/]+)\/stream$/.exec(pathname);
  return m ? { sessionId: decodeURIComponent(m[2] ?? "") } : null;
}

// The palette's catalog-invalidation stream: one path, the query is a
// lens (workspace / all_profiles / profile) over the same fleet truth,
// never a different answer (the session-catalog scope's rule).
export function paletteStreamScope(pathname: string): boolean {
  return pathname === "/api/cmd-palette/stream";
}

// The one connect frame: their snapshot vocabulary, the fleet's whole
// transcript truth (empty, reset — nothing was ever sequenced).
export function sessionStreamSnapshotFrame(sessionId: string): { event: string; data: unknown } {
  return {
    event: "transcript_snapshot",
    data: {
      entries: [],
      epoch: 0,
      generation: 0,
      has_older: false,
      max_sequence: 0,
      reset: true,
      session_id: sessionId,
      reason: "boot",
    },
  };
}

export function mapSessionDetail(
  snap: Snapshot,
  workspaceId: string,
  sessionId: string
): Response {
  const detail = sessionDetailOf(snap, workspaceId, sessionId);
  return detail
    ? json(200, detail)
    : json(404, { error: { code: "session_not_found", message: `drover: no dialog ${sessionId}` } });
}

export function mapSessionById(snap: Snapshot, sessionId: string): Response {
  const detail = sessionDetailOf(snap, SESSION_WORKSPACE_ID, sessionId);
  return detail
    ? json(200, { session: detail })
    : json(404, { error: { code: "session_not_found", message: `drover: no dialog ${sessionId}` } });
}

export function mapSessionOwner(snap: Snapshot, sessionId: string): Response {
  const owner = sessionOwnerOf(snap, sessionId);
  return owner
    ? json(200, owner)
    : json(404, { error: { code: "session_not_found", message: `drover: no dialog ${sessionId}` } });
}

// ---- the session page's verbs (0.6 slices 18–19): their composer
// ---- send, stop, and queue strip — the fleet's dialog words. ----
// The send IS the console's resume: `dialog_resume` (SessionResume over
// the engine's UiRequest channel) queues the host's own dialog as an
// autonomous task — the console's ⏎, the 0.7 resume door. The one
// honest disposition is "queued": "direct" would promise a stream this
// bridge does not serve (their SSE transcript door stays their fallback
// poll). The stop cancels THAT task (`dialog_cancel` → TaskCancel, the
// engine's own cancel verb); a stop for a dialog this app never sent is
// their nothing-in-flight verdict — never a cancellation of a stranger's
// turn the fleet cannot see. The queue strip (slice 19) speaks the
// handoff truth below: one dispatching row from the app's own memory,
// per-entry mutations meet entry_dispatching, steer rides TaskInput.
// The prompt text: their composer's words ride `messages[].parts[].text`
// (their UI message shape); the thin `message` field is the fallback.
export function promptTextOf(body: Record<string, unknown> | null): string {
  if (!body) return "";
  const fallback = typeof body.message === "string" ? body.message : "";
  const messages = Array.isArray(body.messages) ? body.messages : [];
  const parts = messages
    .flatMap((m) =>
      m && typeof m === "object" && Array.isArray((m as { parts?: unknown }).parts)
        ? (m as { parts: unknown[] }).parts
        : []
    )
    .map((p) =>
      p && typeof p === "object" && typeof (p as { text?: unknown }).text === "string"
        ? (p as { text: string }).text
        : ""
    )
    .filter((t) => t !== "");
  return parts.length > 0 ? parts.join("\n") : fallback;
}

// The send's disposition envelope, their words. queue_position 1: the
// host's task lane runs it next. entry_id/queue_entry_id carry the
// fleet's task id — their queued chip and the app log speak the same
// word. idempotency_key/message_id echo the ask.
export function queuedPromptEnvelopeOf(
  idempotencyKey: string,
  messageId: string,
  taskId: string,
  replayed: boolean
): Record<string, unknown> {
  return {
    prompt: {
      delivery: "after_turn",
      disposition: "queued",
      entry_id: taskId,
      queue_entry_id: taskId,
      idempotency_key: idempotencyKey,
      message_id: messageId,
      queue_position: 1,
      replayed,
      status: "queued",
    },
  };
}

// The app's own memory of the prompts it queued per dialog (their stop
// and their queue strip read it): dialog id → the idempotency key, the
// fleet's task id, the text, the send moment, and whether the entry's
// journey closed (steered into the running task). Module state like
// wmRevision — the bridge speaks for THIS app's sends, not for the
// whole fleet's (a dialog resumed from the console has no entry here,
// and their strip honestly shows an empty queue).
interface DialogTaskEntry {
  key: string;
  task: string;
  text: string;
  at: number;
  closed?: boolean;
}

const dialogTasks = new Map<string, DialogTaskEntry>();

export function dialogTaskOf(sessionId: string): DialogTaskEntry | null {
  return dialogTasks.get(sessionId) ?? null;
}

export function rememberDialogTask(sessionId: string, key: string, task: string, text: string): void {
  dialogTasks.set(sessionId, { key, task, text, at: Date.now() });
}

export function resetDialogTasks(): void {
  dialogTasks.clear();
}

// Their SessionInputPayload for the fleet's one row. The fleet holds NO
// send-queue of its own — a composer send is handed to the host at once
// (SessionResume → TaskQueued) — so the row's only honest status is
// "dispatching": handed off, no completion news. enqueued_at is the
// send moment, stamped once; a stamp their cache reads must not move
// without news (the 690 rule).
export function sessionInputRowOf(entry: DialogTaskEntry, sessionId: string): Record<string, unknown> {
  return {
    delivery: "after_turn",
    enqueued_at: iso(entry.at),
    held: false,
    id: entry.task,
    mode: "queue",
    queue_generation: 0,
    session_id: sessionId,
    status: "dispatching",
    text: entry.text,
  };
}


// ---- the window-manager layer (0.6 chunk 3): the OS shell's desks. ----
// Their shell asks five questions on boot and on every change: "what does
// the workspace look like" (GET snapshot), "save this layout" (PUT
// layout), "who am I here" (POST clients), "is there an upgrade pending"
// (POST migration) and, since #27, "do this" (POST commands). The fleet
// has no web windows of its own — but their chrome applies the COMMAND
// RESULT itself (reconcileWindowManagerSnapshot, runtime-core:401), so
// the bridge can BE the daemon: it executes the window-opening verbs on
// one in-memory desk and answers with the whole post-command snapshot at
// a new revision. A save against a stale revision is refused the way
// their daemon refuses it (window_manager_revision_conflict), because
// the bridge IS the daemon as far as the wire is concerned.

// The desk store: one revision integer + the desk itself. The revision
// advances only when an applied command or save changes the desk.
let wmRevision = 0;

export function windowManagerRevision(): number {
  return wmRevision;
}

const WM_DESKTOP_ID = "desk";

// ---- the in-memory desk (#27): windows live in tabs on the ONE desktop.
// A tab's root is a leaf (one window) or a split tree of leaves (the
// `insert_tiled` placement). Their chrome renders whatever this snapshot
// says — the fleet's honesty lives in what the executor accepts.

interface WmRoute {
  pathname: string;
  search: Record<string, unknown>;
}

interface WmWindow {
  id: string;
  app: string;
  instance_key: string | null;
  route: WmRoute;
  nav_stack: WmRoute[];
  tab_id: string;
}

type WmNode =
  | { id: string; kind: "leaf"; window_id: string }
  | {
      id: string;
      kind: "split";
      axis: "horizontal" | "vertical";
      children: WmNode[];
      weights: number[];
    };

interface WmTab {
  id: string;
  pinned: boolean;
  root: WmNode;
}

let wmClosedEntries = 0;
let wmActiveTabId = "";
let wmFocusedWindowId = "";
let wmSeq = 0;
const wmWindows = new Map<string, WmWindow>();
const wmTabs = new Map<string, WmTab>(); // insertion order IS the tab bar order

// The desk's registered client (their shell attaches once per boot): the
// one identity the command results speak for when they carry a view.
let wmClientId = "";
let wmClientKind = "shell";
let wmClientConnectedAt = "";
let wmClientViewRevision = 0;

/** A fresh desk: the boot state (tests reset to it between contracts). */
export function resetWindowManagerDesk(): void {
  wmRevision = 0;
  wmClosedEntries = 0;
  wmActiveTabId = "";
  wmFocusedWindowId = "";
  wmSeq = 0;
  wmWindows.clear();
  wmTabs.clear();
  wmClientId = "";
  wmClientKind = "shell";
  wmClientConnectedAt = "";
  wmClientViewRevision = 0;
}

function wmNextId(prefix: string): string {
  wmSeq += 1;
  return `${prefix}-${wmSeq}`;
}

/** Their strict route shape: a "/"-rooted pathname and a plain search object. */
function wmRouteOf(raw: unknown): WmRoute | null {
  if (raw === null || typeof raw !== "object") return null;
  const route = raw as Record<string, unknown>;
  if (typeof route.pathname !== "string" || !route.pathname.startsWith("/")) return null;
  if (route.search === undefined) return { pathname: route.pathname, search: {} };
  // An array is not their z.record — storing one would poison the next
  // read with a snapshot their chrome refuses to parse.
  if (route.search === null || typeof route.search !== "object" || Array.isArray(route.search)) {
    return null;
  }
  return { pathname: route.pathname, search: route.search as Record<string, unknown> };
}

function wmTabOfWindow(windowId: string): WmTab | null {
  const win = wmWindows.get(windowId);
  return win ? (wmTabs.get(win.tab_id) ?? null) : null;
}

function wmLeafIds(node: WmNode): string[] {
  return node.kind === "leaf" ? [node.window_id] : node.children.flatMap(wmLeafIds);
}

/** Removes the window's leaf; a split down to one child collapses into it. */
function wmRemoveLeaf(node: WmNode, windowId: string): WmNode | null {
  if (node.kind === "leaf") return node.window_id === windowId ? null : node;
  const children = node.children
    .map((child) => wmRemoveLeaf(child, windowId))
    .filter((child): child is WmNode => child !== null);
  if (children.length === node.children.length) return node;
  if (children.length === 1) return children[0]!;
  return { ...node, children, weights: children.map(() => 1) };
}

/** The lead leaf of a tab — the window its bar slot speaks for. */
function wmLeadOfTab(tab: WmTab | null): string {
  const leaves = tab === null ? [] : wmLeafIds(tab.root);
  return leaves[0] ?? "";
}

/** The desk's honest focus: what was focused, else the active tab's lead. */
function wmLiveFocusedId(): string {
  if (wmFocusedWindowId !== "" && wmWindows.has(wmFocusedWindowId)) return wmFocusedWindowId;
  return wmLeadOfTab(wmTabs.get(wmActiveTabId) ?? null);
}

/**
 * The registered client's view — ONE builder so the registration and the
 * command results can never drift apart (their strict client-view schema
 * has no room for two truths).
 *
 * Focus lives HERE, not in the snapshot: their runtime reads
 * `focused_window_id` from this view (`client?.focusedWindowId`), and
 * every focus-dependent verb their menus dispatch (Close window,
 * Arrange, Swap) rides it. A desk that never says what it focuses makes
 * those items enabled-but-silent — found live in 761: eight windows
 * open, Close window clicked, zero commands crossed the wire.
 */
function wmClientViewPayload(
  workspaceId: string,
  presentationRevision: number
): Record<string, unknown> {
  const focused = wmLiveFocusedId();
  const activeTab = wmTabs.get(wmActiveTabId) ?? null;
  const inSplit =
    activeTab !== null && activeTab.root.kind === "split" && wmLeafIds(activeTab.root).length > 1;
  return {
    workspace_id: workspaceId,
    client_id: wmClientId,
    kind: wmClientKind === "shell" ? "shell" : "browser",
    presentation_revision: presentationRevision,
    context_revision: 1,
    active_desktop_id: WM_DESKTOP_ID,
    ...(focused !== "" ? { focused_window_id: focused } : {}),
    focus_order: focused !== "" ? [focused] : [],
    active_tab: wmActiveTabId !== "" ? { [WM_DESKTOP_ID]: wmActiveTabId } : {},
    palette_context: {
      window_focused: focused !== "",
      window_in_split: inSplit,
      window_stacked: inSplit,
      desktop_window_count: wmWindows.size,
      scope_global: true,
      shell_desktop: wmClientKind === "shell",
      workspace_trusted: true,
    },
    connected_at: wmClientConnectedAt === "" ? nowIso() : wmClientConnectedAt,
    attachment_token: `tok-${wmClientId}`,
    global_shortcuts: [],
  };
}

/** The empty desk's payload — ONE builder so the GET door, the command
 * results and the stream's snapshot frame can never drift apart (their
 * strict snapshot schema has no room for two truths). */
function windowManagerSnapshotPayload(workspaceId: string): Record<string, unknown> {
  const wireNode = (node: WmNode): Record<string, unknown> =>
    node.kind === "leaf"
      ? { id: node.id, kind: "leaf", window_id: node.window_id }
      : {
          id: node.id,
          kind: "split",
          axis: node.axis,
          children: node.children.map(wireNode),
          weights: node.weights,
        };
  const windows: Record<string, unknown> = {};
  for (const win of wmWindows.values()) {
    windows[win.id] = {
      id: win.id,
      app: win.app,
      ...(win.instance_key !== null ? { instance_key: win.instance_key } : {}),
      route: win.route,
      nav_stack: win.nav_stack,
      desktop_id: WM_DESKTOP_ID,
      tab_id: win.tab_id,
    };
  }
  return {
    version: 6,
    workspace_id: workspaceId,
    revision: wmRevision,
    desktops: [
      {
        id: WM_DESKTOP_ID,
        name: "drover",
        order: 0,
        tabs: [...wmTabs.values()].map((tab) => ({
          id: tab.id,
          pinned: tab.pinned,
          root: wireNode(tab.root),
        })),
        active_tab_id: wmActiveTabId,
      },
    ],
    windows,
    closed_entry_count: wmClosedEntries,
    overrides: {},
    migration: null,
    updated_at: nowIso(),
  };
}

export function mapWindowManagerSnapshot(workspaceId: string): Response {
  return json(200, windowManagerSnapshotPayload(workspaceId));
}

function wmErrorBody(
  status: number,
  code: string,
  workspaceId: string,
  extra: Record<string, unknown>
): Record<string, unknown> {
  return { error: code.replace(/_/g, " "), code, workspace_id: workspaceId, ...extra };
}

function wmError(status: number, code: string, workspaceId: string, extra: Record<string, unknown>): Response {
  return json(status, wmErrorBody(status, code, workspaceId, extra));
}

function parseBody(raw: string | undefined): Record<string, unknown> | null {
  try {
    if (typeof raw !== "string" || raw === "") return null;
    const parsed = JSON.parse(raw) as unknown;
    if (parsed === null || typeof parsed !== "object") return null;
    return parsed as Record<string, unknown>;
  } catch {
    return null;
  }
}

/**
 * The POST body as a string, wherever their client put it.
 *
 * openapi-fetch calls `fetch(new Request(url, {body}))` — `init` is
 * undefined and the body rides the Request object. Found live in 710: the
 * palette's approve POST carried its args in a Request the bridge never
 * read, so every invoke argued from an empty body and the boundary
 * honestly refused ("drover: no workflow named") twice before the black
 * hole was seen. A Request is cloned before anyone consumes it; the
 * ORIGINAL object still falls through to the native fetch untouched.
 */
async function requestBodyText(
  input: RequestInfo | URL,
  init: RequestInit | undefined
): Promise<string | undefined> {
  if (typeof init?.body === "string" && init.body !== "") return init.body;
  if (typeof init?.body === "object" && init.body !== null) {
    try {
      return await new Response(init.body).text();
    } catch {
      return undefined;
    }
  }
  if (input instanceof Request) {
    try {
      return await input.clone().text();
    } catch {
      return undefined;
    }
  }
  return undefined;
}

export function mapWindowManagerLayoutApply(
  workspaceId: string,
  expectedRevision: number | null
): Response {
  if (expectedRevision !== null && expectedRevision < wmRevision) {
    // Their daemon's own refusal: the caller's cache is behind the store.
    return wmError(409, "window_manager_revision_conflict", workspaceId, {
      current_revision: wmRevision,
    });
  }
  wmRevision += 1;
  return json(200, { snapshot: { revision: wmRevision }, applied: true, diagnostics: [] });
}

// ---- the desk executor (#27). Their chrome dispatches window commands
// when its surfaces ask (Go menu, dock, session rows, tab bar); the
// answer is their ContractWindowManagerCommandResult — the whole
// post-command snapshot at a new revision, which their runtime applies
// itself. Refusals speak their error enum (their pill's own words).

interface WmAnswer {
  status: number;
  body: Record<string, unknown>;
}

function wmApplied(
  workspaceId: string,
  changes: Record<string, unknown>,
  withClientView = false
): WmAnswer {
  wmRevision += 1;
  let client: Record<string, unknown> | undefined;
  if (withClientView && wmClientId !== "") {
    // The view moves only when focus moved; a newer presentation
    // revision is what their runtime's adoptClient accepts.
    wmClientViewRevision += 1;
    client = wmClientViewPayload(workspaceId, wmClientViewRevision);
  }
  return {
    status: 200,
    body: {
      snapshot: windowManagerSnapshotPayload(workspaceId),
      applied: true,
      changes,
      diagnostics: [],
      ...(client !== undefined ? { client } : {}),
    },
  };
}

function wmRefused(
  status: number,
  code: string,
  workspaceId: string,
  extra: Record<string, unknown> = {}
): WmAnswer {
  return { status, body: wmErrorBody(status, code, workspaceId, extra) };
}

/** Focus-adjacent verbs: the window's tab becomes the desk's active tab. */
function wmFocusWindow(workspaceId: string, windowId: string): WmAnswer {
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  wmActiveTabId = win.tab_id;
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, { window_ids: [win.id], tab_ids: [win.tab_id] }, true);
}

/** Opens `win` in its own tab: after the active tab, or after the tab of
 * `stack_target_window_id` (their "as a tab right after afterWindowId's
 * tab" policy). */
function wmOpenInTab(workspaceId: string, win: WmWindow, stackTarget: string): WmAnswer {
  const afterTabId = stackTarget !== "" ? (wmWindows.get(stackTarget)?.tab_id ?? wmActiveTabId) : wmActiveTabId;
  const tab: WmTab = { id: wmNextId("t"), pinned: false, root: { id: wmNextId("n"), kind: "leaf", window_id: win.id } };
  const ordered = new Map<string, WmTab>();
  for (const [tabId, entry] of wmTabs) {
    ordered.set(tabId, entry);
    if (tabId === afterTabId) ordered.set(tab.id, tab);
  }
  if (!ordered.has(tab.id)) ordered.set(tab.id, tab);
  wmTabs.clear();
  for (const [tabId, entry] of ordered) wmTabs.set(tabId, entry);
  win.tab_id = tab.id;
  wmWindows.set(win.id, win);
  wmActiveTabId = tab.id;
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, { window_ids: [win.id], tab_ids: [tab.id] }, true);
}

/** `insert_tiled`: the window splits into the ACTIVE tab beside its
 * window — the edge words choose the axis and the side. No window to
 * split beside is their topology refusal, not a silent tab. */
function wmOpenTiled(workspaceId: string, win: WmWindow, edge: string): WmAnswer {
  const tab = wmActiveTabId !== "" ? (wmTabs.get(wmActiveTabId) ?? null) : null;
  if (tab === null || wmLeafIds(tab.root).length === 0) {
    return wmRefused(400, "window_manager_invalid_topology", workspaceId);
  }
  win.tab_id = tab.id;
  const horizontal = edge !== "top" && edge !== "bottom";
  const leaf: WmNode = { id: wmNextId("n"), kind: "leaf", window_id: win.id };
  const children = edge === "left" || edge === "top" ? [leaf, tab.root] : [tab.root, leaf];
  tab.root = {
    id: wmNextId("s"),
    kind: "split",
    axis: horizontal ? "horizontal" : "vertical",
    children,
    weights: children.map(() => 1),
  };
  wmWindows.set(win.id, win);
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, {
    window_ids: [win.id],
    tab_split: wmLeafIds(tab.root),
  }, true);
}

function wmOpenWindow(workspaceId: string, payload: Record<string, unknown>): WmAnswer {
  const raw = payload.window;
  if (raw === null || typeof raw !== "object") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const win = raw as Record<string, unknown>;
  const id = typeof win.id === "string" ? win.id.trim() : "";
  const app = typeof win.app === "string" ? win.app.trim() : "";
  if (id === "" || app === "") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  if (
    typeof win.desktop_id === "string" &&
    win.desktop_id !== "" &&
    win.desktop_id !== WM_DESKTOP_ID
  ) {
    return wmRefused(400, "window_manager_desktop_not_found", workspaceId);
  }
  const route = win.route === undefined ? { pathname: "/", search: {} } : wmRouteOf(win.route);
  if (route === null) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  if (wmWindows.has(id)) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const entry: WmWindow = {
    id,
    app,
    instance_key: typeof win.instance_key === "string" ? win.instance_key : null,
    route,
    nav_stack: [route],
    tab_id: "",
  };
  const tiled = win.insert_tiled === true;
  const edge = typeof win.insert_edge === "string" ? win.insert_edge : "right";
  return tiled
    ? wmOpenTiled(workspaceId, entry, edge)
    : wmOpenInTab(
        workspaceId,
        entry,
        typeof win.stack_target_window_id === "string" ? win.stack_target_window_id : ""
      );
}

function wmNavigateWindow(workspaceId: string, payload: Record<string, unknown>): WmAnswer {
  const windowId = typeof payload.window_id === "string" ? payload.window_id : "";
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  const mode = payload.mode;
  if (mode === "pop") {
    // Their contract: pop travels WITHOUT a route ("strict decode rejects
    // a non-empty route alongside it"), and the stack boundary refuses
    // with their history word.
    if (payload.route !== undefined) {
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    if (win.nav_stack.length <= 1) {
      return wmRefused(400, "window_manager_history_boundary", workspaceId);
    }
    win.nav_stack = win.nav_stack.slice(0, -1);
    win.route = win.nav_stack[win.nav_stack.length - 1]!;
    return wmApplied(workspaceId, { window_ids: [win.id] });
  }
  if (mode !== undefined && mode !== "push" && mode !== "replace") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const route = wmRouteOf(payload.route);
  if (route === null) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  win.nav_stack = mode === "push" ? [...win.nav_stack, route] : [route];
  win.route = route;
  if (typeof payload.instance_key === "string") win.instance_key = payload.instance_key;
  return wmApplied(workspaceId, { window_ids: [win.id] });
}

function wmCloseWindow(workspaceId: string, payload: Record<string, unknown>): WmAnswer {
  const windowId = typeof payload.window_id === "string" ? payload.window_id : "";
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  const scope = payload.scope ?? "tab";
  if (scope !== "tab") {
    // The gestures the desk serves close one tab; group/right/left/all
    // sweeps keep the fleet's honest 503 (their pill's own word).
    return wmRefused(503, "window_manager_unavailable", workspaceId);
  }
  // the closed tab's bar position, read BEFORE the map loses it — the
  // neighbour falls to the same slot (found live-adjacent in 761: closing
  // the ACTIVE tab emptied the active slot instead of its neighbour)
  const barPosition = [...wmTabs.keys()].indexOf(win.tab_id);
  const tab = wmTabs.get(win.tab_id);
  wmWindows.delete(windowId);
  wmClosedEntries += 1;
  let closedTab: string | null = null;
  if (tab !== undefined) {
    const root = wmRemoveLeaf(tab.root, windowId);
    if (root === null) {
      wmTabs.delete(tab.id);
      closedTab = tab.id;
    } else {
      tab.root = root;
    }
  }
  if (closedTab !== null && wmActiveTabId === closedTab) {
    const keys = [...wmTabs.keys()];
    wmActiveTabId = keys[Math.min(Math.max(barPosition, 0), keys.length - 1)] ?? "";
  }
  // A closed window takes its focus with it: the view re-seats to the
  // active tab's lead (or to no window) so their menus keep speaking the
  // desk's truth.
  if (wmFocusedWindowId === windowId) {
    wmFocusedWindowId = wmLiveFocusedId();
  }
  return wmApplied(workspaceId, {
    window_ids: [windowId],
    ...(closedTab !== null ? { tab_ids: [closedTab] } : {}),
  }, true);
}

/**
 * `layout.arrange` (their Window › Arrange): the participants, anchor
 * first, gather into ONE split tab — the anchor's tab keeps its bar
 * position, every other participant leaves its tab (emptied tabs leave
 * with them), and the split becomes the active, focused surface.
 */
function wmArrangeTree(windowIds: string[], arrangement: string): WmNode {
  const leaves = windowIds.map<WmNode>((windowId) => ({
    id: wmNextId("n"),
    kind: "leaf",
    window_id: windowId,
  }));
  const flat = (axis: "horizontal" | "vertical", children: WmNode[]): WmNode => ({
    id: wmNextId("s"),
    kind: "split",
    axis,
    children,
    weights: children.map(() => 1),
  });
  if (arrangement === "horizontal") return flat("horizontal", leaves);
  if (arrangement === "main_stack") {
    // the main window reads larger than the stack beneath it
    return {
      id: wmNextId("s"),
      kind: "split",
      axis: "vertical",
      children: leaves,
      weights: leaves.map((_, index) => (index === 0 ? 2 : 1)),
    };
  }
  // grid: consecutive pairs share a row; an odd tail keeps its own row.
  // One row IS the tab — wrapping it would birth a split with a single
  // child, and their contract refuses that tree on parse ("Couldn't
  // change the window layout", found live in 761 with two windows).
  const rows: WmNode[][] = [];
  for (let index = 0; index < leaves.length; index += 2) {
    rows.push(leaves.slice(index, index + 2));
  }
  if (rows.length === 1) {
    return rows[0]!.length === 1 ? rows[0]![0]! : flat("horizontal", rows[0]!);
  }
  return flat("vertical", rows.map((row) => (row.length === 1 ? row[0]! : flat("horizontal", row))));
}

function wmArrangeLayout(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const desktop = body.desktop_id;
  if (typeof desktop !== "string" || desktop === "") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  if (desktop !== WM_DESKTOP_ID) {
    return wmRefused(400, "window_manager_desktop_not_found", workspaceId);
  }
  const arrangement = body.arrangement;
  if (arrangement !== "horizontal" && arrangement !== "grid" && arrangement !== "main_stack") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const ids = Array.isArray(body.window_ids)
    ? body.window_ids.filter((id): id is string => typeof id === "string")
    : [];
  if (ids.length < 2 || new Set(ids).size !== ids.length) {
    // their builder never sends fewer than two participants or a dupe
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  for (const id of ids) {
    if (!wmWindows.has(id)) {
      return wmRefused(400, "window_manager_window_not_found", workspaceId);
    }
  }
  const anchor = wmWindows.get(ids[0]!)!;
  const anchorTab = wmTabs.get(anchor.tab_id)!;
  for (const id of ids.slice(1)) {
    const win = wmWindows.get(id)!;
    const sourceTab = wmTabs.get(win.tab_id);
    win.tab_id = anchorTab.id;
    wmWindows.set(id, win);
    if (sourceTab !== undefined && sourceTab.id !== anchorTab.id) {
      const root = wmRemoveLeaf(sourceTab.root, id);
      if (root === null) wmTabs.delete(sourceTab.id);
      else sourceTab.root = root;
    }
  }
  anchorTab.root = wmArrangeTree(ids, arrangement);
  wmActiveTabId = anchorTab.id;
  wmFocusedWindowId = ids[0]!;
  return wmApplied(
    workspaceId,
    { window_ids: ids, tab_ids: [anchorTab.id], tab_split: ids },
    true,
  );
}

/** `window.swap` (their Window › Swap): the two leaves trade places in
 * their shared tab's tree; on-screen neighbours live in one tab. */
function wmSwapWindows(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const first = typeof body.first_window_id === "string" ? body.first_window_id : "";
  const second = typeof body.second_window_id === "string" ? body.second_window_id : "";
  const a = wmWindows.get(first);
  const b = wmWindows.get(second);
  if (a === undefined || b === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  if (first === second || a.tab_id !== b.tab_id) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const swap = (node: WmNode): void => {
    if (node.kind === "leaf") {
      if (node.window_id === first) node.window_id = second;
      else if (node.window_id === second) node.window_id = first;
      return;
    }
    node.children.forEach(swap);
  };
  const tab = wmTabs.get(a.tab_id)!;
  swap(tab.root);
  return wmApplied(workspaceId, { window_ids: [first, second] });
}

/** `layout.balance` (their Window › Arrange › Balance sizes): the named
 * split's weights even out; a whole-tab balance evens every split in it. */
function wmBalanceLayout(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const splitId = typeof body.split_id === "string" ? body.split_id : "";
  const tabId = typeof body.tab_id === "string" ? body.tab_id : "";
  const even = (node: WmNode): number => {
    if (node.kind === "leaf") return 0;
    let touched = 0;
    if (splitId === "" || node.id === splitId) {
      node.weights = node.children.map(() => 1);
      touched += 1;
    }
    node.children.forEach((child) => {
      touched += even(child);
    });
    return touched;
  };
  if (splitId !== "") {
    const tab = [...wmTabs.values()].find((candidate) => wmNodeIds(candidate.root).has(splitId));
    if (tab === undefined) {
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    const touched = even(tab.root);
    if (touched === 0) {
      // a leaf id is not a split their balance can even
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    return wmApplied(workspaceId, { node_ids: [splitId] });
  }
  if (tabId !== "") {
    const tab = wmTabs.get(tabId);
    if (tab === undefined) {
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    const touched = even(tab.root);
    if (touched === 0) {
      return wmRefused(400, "window_manager_invalid_topology", workspaceId);
    }
    return wmApplied(workspaceId, { node_ids: [tabId] });
  }
  return wmRefused(400, "window_manager_invalid_command", workspaceId);
}

/** Node ids of a tab's tree — the balance guard's membership read. */
function wmNodeIds(node: WmNode, into: Set<string> = new Set()): Set<string> {
  into.add(node.id);
  if (node.kind === "split") node.children.forEach((child) => wmNodeIds(child, into));
  return into;
}

/**
 * `window.move` with placement "tab" (their Window › "Move to new tab"):
 * a split member becomes its own tab right after its source. The drag
 * placements (into a neighbour's side) are gestures the desk's menus
 * never dispatch — they keep the honest 503.
 */
function wmMoveWindow(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const windowId = typeof body.window_id === "string" ? body.window_id : "";
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  const desktop = body.destination_desktop_id;
  if (desktop !== WM_DESKTOP_ID) {
    return wmRefused(400, typeof desktop === "string" && desktop !== "" && desktop !== WM_DESKTOP_ID
      ? "window_manager_desktop_not_found"
      : "window_manager_invalid_command", workspaceId);
  }
  if (body.placement !== "tab" || body.move_group === true) {
    return wmRefused(503, "window_manager_unavailable", workspaceId);
  }
  const sourceTab = wmTabs.get(win.tab_id);
  if (sourceTab === undefined || wmLeafIds(sourceTab.root).length <= 1) {
    // their client never sends it: a single-window tab has nothing to unsplit
    return wmRefused(400, "window_manager_invalid_topology", workspaceId);
  }
  const sourceTabId = sourceTab.id;
  const root = wmRemoveLeaf(sourceTab.root, windowId);
  if (root === null) wmTabs.delete(sourceTabId);
  else sourceTab.root = root;
  const tab: WmTab = { id: wmNextId("t"), pinned: false, root: { id: wmNextId("n"), kind: "leaf", window_id: win.id } };
  const ordered = new Map<string, WmTab>();
  for (const [tabId, entry] of wmTabs) {
    ordered.set(tabId, entry);
    if (tabId === sourceTabId) ordered.set(tab.id, tab);
  }
  if (!ordered.has(tab.id)) ordered.set(tab.id, tab);
  wmTabs.clear();
  for (const [tabId, entry] of ordered) wmTabs.set(tabId, entry);
  win.tab_id = tab.id;
  wmWindows.set(win.id, win);
  wmActiveTabId = tab.id;
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, {
    window_ids: [win.id],
    tab_ids: [tab.id],
    tab_unsplit: [win.id],
  }, true);
}

/**
 * The commands door's half: parse has already handed us the body (or
 * null). The revision fence matches their daemon's own rule (a caller
 * behind the store meets the conflict word and its recovery re-reads).
 */
export function wmApplyCommand(
  workspaceId: string,
  raw: Record<string, unknown> | null
): WmAnswer {
  const expected = raw?.expected_revision;
  if (typeof expected === "number" && expected !== wmRevision) {
    // Behind OR ahead: the caller's cache and the store disagree — their
    // conflict recovery re-reads (authoritatively when ahead) and retries.
    return wmRefused(409, "window_manager_revision_conflict", workspaceId, {
      current_revision: wmRevision,
    });
  }
  const commandId = raw?.command_id;
  const payload = raw?.payload;
  if (
    typeof commandId !== "string" ||
    commandId === "" ||
    payload === null ||
    typeof payload !== "object"
  ) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const body = payload as Record<string, unknown>;
  switch (commandId) {
    case "window.open":
      return wmOpenWindow(workspaceId, body);
    case "window.navigate":
      return wmNavigateWindow(workspaceId, body);
    case "window.close":
      return wmCloseWindow(workspaceId, body);
    case "window.focus":
    case "window.tab.activate": {
      const windowId = typeof body.window_id === "string" ? body.window_id : "";
      return wmFocusWindow(workspaceId, windowId);
    }
    case "window.swap":
      return wmSwapWindows(workspaceId, body);
    case "window.move":
      return wmMoveWindow(workspaceId, body);
    case "layout.arrange":
      return wmArrangeLayout(workspaceId, body);
    case "layout.balance":
      return wmBalanceLayout(workspaceId, body);
    case "desktop.switch": {
      const target = typeof body.desktop_id === "string" ? body.desktop_id : "";
      if (target !== WM_DESKTOP_ID) {
        return wmRefused(400, "window_manager_desktop_not_found", workspaceId);
      }
      // The one desk is already active: applied, nothing moved, no
      // revision bump (an unchanged desk is not news to their cache).
      return {
        status: 200,
        body: {
          snapshot: windowManagerSnapshotPayload(workspaceId),
          applied: true,
          changes: {},
          diagnostics: [],
        },
      };
    }
    default:
      // resize/pin/drag placements/group sweeps: the gestures their menus
      // never dispatch — the honest 503 their pill already knows.
      return wmRefused(503, "window_manager_unavailable", workspaceId);
  }
}

export function mapWindowManagerRegister(
  workspaceId: string,
  clientId: string,
  kind: string
): Response {
  wmClientId = clientId;
  wmClientKind = kind === "shell" ? "shell" : "browser";
  wmClientConnectedAt = nowIso();
  wmClientViewRevision = 1;
  return json(200, wmClientViewPayload(workspaceId, 1));
}

export function mapWindowManagerMigration(): Response {
  // Nothing to migrate: the fleet's layout has no pre-tab history.
  return json(200, { state: "completed", acknowledged: true, summary: null, error: null });
}

// ---- the terminals (0.6 chunk 5): the fleet's panes ARE the terminals. ----
// Their terminal view lists sessions a project owns; drover's truth is the
// pane cache (host → CLI → panes) — the same panes the console's [1] screen
// drives. One pane = one terminal row; attach rides the app's own event bus
// (terminal frames, v3 server ops) and typing rides pane_send. A tmux pane is
// not a PTY we spawned, so the honest mode is "pipe"; the pane's size is
// tmux's, so resize is a vote we don't take.

type TerminalExit = {
  at: string;
  cause: "exited";
  code: null;
  signal: null;
};

type TerminalRow = {
  id: string;
  workspace_id: string;
  profile_id: string;
  profile_name: string;
  title: string;
  shell: string;
  cwd: string;
  mode: "pty" | "pipe";
  state: "running" | "exited";
  viewers: number;
  bound_run: null;
  capabilities: { interactive: boolean };
  created_at: string;
  exit: TerminalExit | null;
};

export function terminalRows(snap: Snapshot): TerminalRow[] {
  const rows: TerminalRow[] = [];
  for (const agent of snap.agents) {
    for (const p of agent.panes) {
      // tmux's own death verdict (the console's ✝ dot) speaks their
      // run-state word "exited", and the exit payload is the display
      // truth. The bridge cannot know the real clock, so the boot stamp
      // says "dead since this bridge booted" — a per-answer stamp would
      // rewind their "stopped Nm ago" on every refetch (the 678 class).
      const dead = p.state === "dead";
      rows.push({
        id: p.target,
        // The desk IS the fleet (709): every pane belongs to the ONE
        // workspace the catalog carries — the same word sessions, instances
        // and computers already speak (SESSION_WORKSPACE_ID). The old
        // host-name workspaces were phantoms the catalog never served;
        // under the focused desk their scoped reads would filter every
        // pane away ("still connecting" was only the first symptom).
        workspace_id: SESSION_WORKSPACE_ID,
        profile_id: "drover",
        profile_name: agent.name,
        title: p.window,
        shell: p.command,
        cwd: "",
        mode: "pipe",
        state: dead ? "exited" : "running",
        viewers: 0,
        bound_run: null,
        capabilities: { interactive: true },
        created_at: BOOTED_AT,
        exit: dead
          ? { at: BOOTED_AT, cause: "exited", code: null, signal: null }
          : null,
      });
    }
  }
  return rows;
}

export function mapTerminals(snap: Snapshot, workspaceId: string | null): Response {
  const rows = workspaceId === null
    ? terminalRows(snap)
    : terminalRows(snap).filter((r) => r.workspace_id === workspaceId);
  return json(200, { terminals: rows });
}

// ---- the terminal stream: v3 frames over the app's own event bus. ----
// Their client opens `ws://…/terminals/{id}/stream?…` expecting the
// compozy.terminal.v3 wire (OUTPUT = [0x01][seq u64 BE][bytes], control =
// [op][JSON]; ops from their generated terminal-wire.ts). In the app there
// is no WS server: this socket IS the pane — `terminal` events (the
// engine's emitter) arrive as OUTPUT frames with a clear+home before each
// full screen (a capture REPLACES, a terminal writes), the first read is
// pane_scrollback, and typing is pane_send. ack is nothing (their client
// attaches flow=drop), resize stays with tmux, signal is a v2.

const TERMINAL_SERVER_OP = { output: 0x01, attached: 0x02, exit: 0x03, error: 0x04, title: 0x05 };
const TERMINAL_CLIENT_OP = { input: 0x01, ack: 0x02, resize: 0x03, signal: 0x04, detach: 0x05 };
const TERMINAL_COLS = 180;
const TERMINAL_ROWS = 45;

export function terminalOutputFrame(seq: number, text: string): Uint8Array {
  const body = new TextEncoder().encode("\x1b[2J\x1b[H" + text);
  const frame = new Uint8Array(body.byteLength + 9);
  frame[0] = TERMINAL_SERVER_OP.output;
  new DataView(frame.buffer).setBigUint64(1, BigInt(seq), false);
  frame.set(body, 9);
  return frame;
}

function terminalControlFrame(op: number, payload: unknown): Uint8Array {
  const body = new TextEncoder().encode(JSON.stringify(payload));
  const frame = new Uint8Array(body.byteLength + 1);
  frame[0] = op;
  frame.set(body, 1);
  return frame;
}

type TerminalEventPayload = { op: string; target: string; data?: string };
type Listen = (name: string, cb: (event: { payload: unknown }) => void) => Promise<() => void>;

export class DroverTerminalSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<unknown>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // The socket rides the app's event bus: once constructed it is open.
  readyState = 1;

  private readonly target: string;
  private readonly t: Tauri;
  private seq = 0;
  private unlisten: (() => void) | null = null;
  private closed = false;

  constructor(path: string, t: Tauri) {
    this.t = t;
    const m = /\/terminals\/([^/]+)\/stream/.exec(path);
    this.target = m?.[1] ? decodeURIComponent(m[1]) : "";
    // The caller attaches its handlers right after `new` — the same beat
    // their protocol client does (openTerminalStream returns, then the
    // client wires onmessage). Opening on a microtask keeps every early
    // frame (attached, title, snapshot) after the wiring, not before it.
    queueMicrotask(() => void this.open());
  }

  private async open(): Promise<void> {
    if (this.target === "") {
      this.refuse("drover: the stream path names no terminal");
      return;
    }
    const listen: Listen | null = this.t.event?.listen ?? null;
    if (listen === null) {
      this.refuse("drover: the shell exposes no event bus");
      return;
    }
    this.fire(this.onopen, new Event("open"));
    // The snapshot marker: history before it is truncated; the mode is the
    // pane's truth (a tmux pane, not a spawned PTY).
    this.deliver(
      terminalControlFrame(TERMINAL_SERVER_OP.attached, {
        seq: this.seq,
        truncated: true,
        cols: TERMINAL_COLS,
        rows: TERMINAL_ROWS,
        mode: "pipe",
      }),
    );
    this.deliver(terminalControlFrame(TERMINAL_SERVER_OP.title, { title: this.target }));
    try {
      const text = (await this.t.core.invoke("pane_scrollback", {
        target: this.target,
        history: 500,
      })) as string;
      if (this.closed) return;
      this.pushOutput(typeof text === "string" ? text : "");
    } catch {
      // The pane is unreachable right now — an honest empty screen; the
      // events still flow and the next capture paints what the pane has.
    }
    this.unlisten = await listen("terminal", (e) => this.onTerminalEvent(e.payload));
  }

  private onTerminalEvent(payload: unknown): void {
    if (this.closed || payload === null || typeof payload !== "object") return;
    const frame = payload as TerminalEventPayload;
    if (frame.target !== this.target) return;
    if (frame.op === "output") {
      this.pushOutput(frame.data ?? "");
      return;
    }
    if (frame.op === "exit") {
      this.deliver(
        terminalControlFrame(TERMINAL_SERVER_OP.exit, {
          cause: "exited",
          exit_code: null,
          signal: null,
          seq: this.seq,
        }),
      );
    }
  }

  private pushOutput(text: string): void {
    this.seq += 1;
    this.deliver(terminalOutputFrame(this.seq, text));
  }

  private deliver(bytes: Uint8Array): void {
    this.fire(this.onmessage as ((event: Event) => void) | null, new MessageEvent("message", { data: bytes }));
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  private refuse(message: string): void {
    const event =
      typeof ErrorEvent === "function"
        ? new ErrorEvent("error", { message })
        : Object.assign(new Event("error"), { message });
    this.fire(this.onerror, event);
    this.close();
  }

  send(data: Uint8Array): void {
    if (this.closed || data.byteLength === 0) return;
    const op = data[0];
    if (op === TERMINAL_CLIENT_OP.input) {
      const text = new TextDecoder().decode(data.subarray(1));
      void this.t.core.invoke("pane_send", { target: this.target, text }).catch(() => {});
      return;
    }
    // ack (flow=drop needs no credit), resize (tmux owns the pane's size),
    // signal (v2) — received and honestly ignored; detach ends the attach.
    if (op === TERMINAL_CLIENT_OP.detach) this.close();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    const unlisten = this.unlisten;
    this.unlisten = null;
    if (unlisten !== null) unlisten();
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close")
        : (new Event("close") as CloseEvent),
    );
  }
}

function isTerminalStreamUrl(url: string): boolean {
  return /\/terminals\/[^/?]+\/stream\?/.test(url);
}

// ---- the catalog stream (0.6 slice 7): their lists live only on the stream. ----
// Their facade rides WebSocketEventSource: ONE complete SSE frame per
// WebSocket text message ("event: X\ndata: {...}\n\n" — the same field
// grammar their receive() parses; comments never become application data).
// The bridge rides the app's own event bus — "state" is pushed only when
// the snapshot changes — and speaks diffs: a snapshot at open (their reset
// fence: our stream keeps no cursor, every open is the whole truth), then
// created / closed / title_changed / deleted as panes come, die, rename
// and vanish. A stream without the bus would be a SILENT stream — their
// front would trust stale data and slow its polling (the wave-676 rule),
// so no bus is an honest refusal, not a quiet socket.

export function terminalCatalogScope(pathname: string): { workspaceId: string | null } | null {
  if (pathname === "/api/terminals/catalog-stream") return { workspaceId: null };
  const m = /^\/api\/workspaces\/([^/]+)\/terminals\/stream$/.exec(pathname);
  if (m) return { workspaceId: decodeURIComponent(m[1] ?? "") };
  return null;
}

function sseFrame(event: string, data: unknown): string {
  return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

export class DroverCatalogSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private readonly workspaceId: string | null;
  private readonly t: Tauri;
  private closed = false;
  private unlisten: (() => void) | null = null;
  private last: TerminalRow[] | null = null;

  constructor(workspaceId: string | null, t: Tauri) {
    this.workspaceId = workspaceId;
    this.t = t;
    queueMicrotask(() => void this.open());
  }

  private inScope(rows: TerminalRow[]): TerminalRow[] {
    return this.workspaceId === null
      ? rows
      : rows.filter((r) => r.workspace_id === this.workspaceId);
  }

  private async open(): Promise<void> {
    const listen: Listen | null = this.t.event?.listen ?? null;
    if (listen === null) {
      this.refuse("drover: the shell exposes no event bus — a silent catalog stream serves nobody");
      return;
    }
    this.fire(this.onopen, new Event("open"));
    try {
      const s = (await this.t.core.invoke("state").catch(() => null)) as Snapshot | null;
      const rows = s ? this.inScope(terminalRows(s)) : [];
      if (this.closed) return;
      this.last = rows;
      this.deliver(sseFrame("terminal.snapshot", { terminals: rows, reset: true }));
    } catch {
      if (this.closed) return;
      this.last = [];
      this.deliver(sseFrame("terminal.snapshot", { terminals: [], reset: true }));
    }
    this.unlisten = await listen("state", (e) => this.onState(e.payload));
  }

  private onState(payload: unknown): void {
    if (this.closed || this.last === null) return;
    if (payload === null || typeof payload !== "object") return;
    const rows = this.inScope(terminalRows(payload as Snapshot));
    const prevById = new Map(this.last.map((r) => [r.id, r]));
    const nextIds = new Set(rows.map((r) => r.id));
    for (const row of rows) {
      const prev = prevById.get(row.id);
      if (prev === undefined) {
        this.deliver(sseFrame("terminal.created", { terminal: row }));
        continue;
      }
      if (prev.state === "running" && row.state === "exited") {
        this.deliver(
          sseFrame("terminal.closed", {
            terminal_id: row.id,
            exit: row.exit,
            workspace_id: row.workspace_id,
            profile_id: row.profile_id,
          }),
        );
      }
      if (prev.title !== row.title) {
        this.deliver(sseFrame("terminal.title_changed", { terminal_id: row.id, title: row.title }));
      }
    }
    for (const prev of this.last) {
      if (!nextIds.has(prev.id)) {
        this.deliver(
          sseFrame("terminal.deleted", {
            terminal_id: prev.id,
            workspace_id: prev.workspace_id,
            profile_id: prev.profile_id,
          }),
        );
      }
    }
    this.last = rows;
  }

  private deliver(frame: string): void {
    this.fire(
      this.onmessage as ((event: Event) => void) | null,
      new MessageEvent("message", { data: frame }),
    );
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  private refuse(message: string): void {
    const event =
      typeof ErrorEvent === "function"
        ? new ErrorEvent("error", { message })
        : Object.assign(new Event("error"), { message });
    this.fire(this.onerror, event);
    this.close();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    const unlisten = this.unlisten;
    this.unlisten = null;
    if (unlisten !== null) unlisten();
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (new Event("close") as CloseEvent),
    );
  }
}


function isTerminalCatalogStreamUrl(url: string): { workspaceId: string | null } | null {
  try {
    return terminalCatalogScope(new URL(url).pathname);
  } catch {
    return null;
  }
}

// The one transport seam: terminal stream upgrades ride the event bus,
// every other WebSocket stays native — except the doors mapped below
// (usage ready-quiet, the window-manager stream's one desk, the catalogs).
// An unmapped door is reported once per path — the registry line is the
// inventory of the doors the fleet does not serve.
const unmappedWsPaths = new Set<string>();

export function installTerminalSocket(): void {
  const Native = globalThis.WebSocket;
  if (!Native || (Native as unknown as { __drover?: boolean }).__drover) return;
  class DroverWebSocket extends Native {
    constructor(url: string | URL, protocols?: string | string[]) {
      // Their stream builders name paths RELATIVE (`/api/sessions/catalog-
      // stream?…` — their WebSocketEventSource resolves against the page
      // before opening). A native WebSocket refuses a relative url outright
      // — a SyntaxError thrown from THIS constructor, one unhandled
      // rejection, and their boundary paints the dead "route stopped"
      // screen (found live: Session → Toggle sessions, wave 760). The seam
      // resolves exactly as their facade does and speaks its scheme rule
      // too (not https: dials ws:) — the page scheme (tauri://) has no
      // websocket twin, and a url that skips the facade's normalization
      // dies the same death. The fallback keeps its honest native life:
      // the connect fails, their facade backs off, their poll fallback
      // carries the door.
      let u = String(url);
      try {
        const resolved = new URL(u, globalThis.location?.href ?? "http://drover.local");
        resolved.protocol =
          resolved.protocol === "https:" ? "wss:" : resolved.protocol === "wss:" ? "wss:" : "ws:";
        u = resolved.toString();
      } catch {
        // keep the raw word — the native constructor's refusal is honest
      }
      if (isProfilesLogStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverQuietSocket() as unknown as DroverWebSocket;
        }
      }
      if (isUsageStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverUsageSocket() as unknown as DroverWebSocket;
        }
      }
      const wmStream = isWindowManagerStreamUrl(u);
      if (wmStream) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverWindowManagerSocket(wmStream.workspaceId) as unknown as DroverWebSocket;
        }
      }
      if (isSessionCatalogStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverSessionCatalogSocket(shell) as unknown as DroverWebSocket;
        }
      }
      const catalog = isTerminalCatalogStreamUrl(u);
      if (catalog) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverCatalogSocket(catalog.workspaceId, shell) as unknown as DroverWebSocket;
        }
      }
      if (isTerminalStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          return new DroverTerminalSocket(u, shell) as unknown as DroverWebSocket;
        }
      }
      // the unmapped door gets its registry line ONCE per path (their
      // facade retries with backoff — a line per retry would drown the
      // log). Then the honest native life: connect fails, they back off.
      // If even the native constructor refuses the word (WebKit won't dial
      // a ws:// url from a tauri:// page — found live, wave 760), the
      // quiet socket carries the door: alive, nothing to say — a stream
      // of a door the fleet does not serve IS silence.
      let path = u;
      try {
        path = new URL(u).pathname;
      } catch {
        // the raw word then
      }
      if (!unmappedWsPaths.has(path)) {
        unmappedWsPaths.add(path);
        report(`WS ${path}`, "unmapped");
      }
      try {
        super(u, protocols);
      } catch {
        return new DroverQuietSocket() as unknown as DroverWebSocket;
      }
    }
  }
  (DroverWebSocket as unknown as { __drover?: boolean }).__drover = true;
  globalThis.WebSocket = DroverWebSocket as unknown as typeof WebSocket;
}

// ---- the sessions catalog stream (0.6 slice 8): their board lives on
// ---- the fleet's pushes. ----
// Their session hook (use-session-catalog-streams) opens
// `/api/sessions/catalog-stream` over the same WebSocketEventSource
// facade: one SSE frame per WS text. Their protocol has NO snapshot
// frame — the facade's `open` event makes the hook re-read every list
// through our REST doors, and frames after that are wakes: the
// `session_catalog_changed` event with kind upserted/deleted (their
// parseSessionCatalogEvent field rules), and `agent_instance.updated`
// carrying the full mapped instance row (their patch keeps the cached
// profile_name, so the row is exactly what our REST list serves). The
// frames never patch state — they wake reads; a wake without a frame is
// a slower beat, a frame without a wake is a missed toast, so the only
// sin is silence (the wave-676 rule): no bus is a refusal, and a quiet
// fleet sends no frames.

// The scope labels the frames carry. The workspace is the room (the
// one workspace /api/workspaces serves); the profile word is the one
// their shell settles on — PERMANENT_PROFILE ("default", their own
// fixtures' DEFAULT_PROFILE_LABEL) — because catalogReadAffected
// compares a frame's profile_name to the list scope's profile, and our
// /api/profiles stays their gate: the view is "default", so the frames
// must speak the view their shell sits in.
const SESSION_WORKSPACE_ID = "drover";
const SESSION_PROFILE_ID = "drover";
const SESSION_PROFILE_NAME = "default";

export function sessionCatalogScope(pathname: string): boolean {
  // The query (all_workspaces, all_profiles, profile, last_event_id)
  // names scopes of one fleet — the same rows under every label. The
  // resume cursor exists on their side only: our stream keeps no
  // cursor, every open re-reads the whole truth via their open wake.
  return pathname === "/api/sessions/catalog-stream";
}

function isSessionCatalogStreamUrl(url: string): boolean {
  try {
    return sessionCatalogScope(new URL(url).pathname);
  } catch {
    return false;
  }
}

function sessionChanged(
  row: SessionRow,
  kind: "upserted" | "deleted"
): Record<string, unknown> {
  const payload: Record<string, unknown> = {
    kind,
    session_id: row.id,
    workspace_id: SESSION_WORKSPACE_ID,
    profile_id: SESSION_PROFILE_ID,
    profile_name: SESSION_PROFILE_NAME,
  };
  if (row.name !== undefined) payload.name = row.name;
  return payload;
}

// The instance diff reads only what an instance IS, never the per-answer
// stamps: now/created_at/updated_at are fresh on every mapping, and a
// signature over them would turn every snapshot push into a frame storm.
const INSTANCE_STAMP_KEYS = new Set(["now", "created_at", "updated_at"]);

function instanceSignatures(snap: Snapshot | null): Map<string, string> {
  const signatures = new Map<string, string>();
  if (snap === null) return signatures;
  for (const row of instanceRows(snap)) {
    signatures.set(
      row.id,
      JSON.stringify(row, (key, value) => (INSTANCE_STAMP_KEYS.has(key) ? undefined : value)),
    );
  }
  return signatures;
}

export class DroverSessionCatalogSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private readonly t: Tauri;
  private closed = false;
  private unlisten: (() => void) | null = null;
  private lastSessions: SessionRow[] | null = null;
  private lastInstances: Map<string, string> | null = null;

  constructor(t: Tauri) {
    this.t = t;
    queueMicrotask(() => void this.open());
  }

  private async open(): Promise<void> {
    const listen: Listen | null = this.t.event?.listen ?? null;
    if (listen === null) {
      this.refuse("drover: the shell exposes no event bus — a silent catalog stream serves nobody");
      return;
    }
    this.fire(this.onopen, new Event("open"));
    // The baseline is the fleet's truth at subscribe; the frames are the
    // changes after. Their daemon's frames mean the same thing: what
    // moved since you listened, not what exists.
    try {
      const s = (await this.t.core.invoke("state").catch(() => null)) as Snapshot | null;
      if (this.closed) return;
      this.lastSessions = s ? sessionRows(s) : [];
      this.lastInstances = instanceSignatures(s);
    } catch {
      if (this.closed) return;
      this.lastSessions = [];
      this.lastInstances = new Map();
    }
    this.unlisten = await listen("state", (e) => this.onState(e.payload));
  }

  private onState(payload: unknown): void {
    if (this.closed || this.lastSessions === null || this.lastInstances === null) return;
    if (payload === null || typeof payload !== "object") return;
    const snap = payload as Snapshot;
    const rows = sessionRows(snap);
    // Session changes: appeared, renamed, live/stopped flipped — their
    // daemon upserts on every change ("interaction reads whose every
    // change upserts a session"); gone — deleted. A pane flip that
    // leaves the dialog index untouched is not this stream's news.
    const prevById = new Map(this.lastSessions.map((r) => [r.id, r]));
    const nextIds = new Set(rows.map((r) => r.id));
    for (const row of rows) {
      const prev = prevById.get(row.id);
      if (
        prev === undefined ||
        prev.name !== row.name ||
        prev.state !== row.state ||
        prev.updated_at !== row.updated_at
      ) {
        this.deliver(sseFrame("session_catalog_changed", sessionChanged(row, "upserted")));
      }
    }
    for (const row of this.lastSessions) {
      if (!nextIds.has(row.id)) {
        this.deliver(sseFrame("session_catalog_changed", sessionChanged(row, "deleted")));
      }
    }
    this.lastSessions = rows;
    // Instance changes: the badge words (activity, needs_attention, the
    // pause state) moved for that host — one frame, the full row.
    const signatures = instanceSignatures(snap);
    for (const row of instanceRows(snap)) {
      if (signatures.get(row.id) !== this.lastInstances.get(row.id)) {
        this.deliver(sseFrame("agent_instance.updated", row));
      }
    }
    this.lastInstances = signatures;
  }

  private deliver(frame: string): void {
    this.fire(
      this.onmessage as ((event: Event) => void) | null,
      new MessageEvent("message", { data: frame }),
    );
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  private refuse(message: string): void {
    const event =
      typeof ErrorEvent === "function"
        ? new ErrorEvent("error", { message })
        : Object.assign(new Event("error"), { message });
    this.fire(this.onerror, event);
    this.close();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    const unlisten = this.unlisten;
    this.unlisten = null;
    if (unlisten !== null) unlisten();
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (new Event("close") as CloseEvent),
    );
  }
}

// ---- the profiles doors (0.6 slice 10): the registry gate. ----
// Their profile lifecycle stream rides /api/logs/stream over the WS
// facade (component=profile). Profile lifecycle events cannot happen
// under this shell — the fleet is one permanent profile, and the
// daemon's create/rename/archive doors are not ours — so the honest
// stream is open-and-quiet: their hook marks it live and reconciles
// the catalog through our /api/profiles. The dashboard's DIFFERENT
// /api/logs/stream variant (no component, native EventSource) carries
// the fleet's journal — mapped in slice 11 below.

export function isProfilesLogStreamUrl(url: string): boolean {
  try {
    const parsed = new URL(url, "http://drover.local");
    return (
      parsed.pathname === "/api/logs/stream" &&
      parsed.searchParams.get("component") === "profile"
    );
  } catch {
    return false;
  }
}

// A socket that only opens: the bus carries no profile news, and their
// daemon's own stream would say nothing here either.
export class DroverQuietSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private closed = false;

  constructor() {
    queueMicrotask(() => this.open());
  }

  private open(): void {
    if (this.closed) return;
    this.fire(this.onopen, new Event("open"));
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (new Event("close") as CloseEvent),
    );
  }
}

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
export function activityKind(line: string): { type: string; outcome?: string } {
  const wf = /^workflow (\S+) (.+)$/.exec(line);
  if (wf) {
    const rest = wf[2] ?? "";
    if (/^(re-)?fired ·/.test(rest)) return { type: "task.started" };
    if (rest.startsWith("ended ")) {
      const ending = rest.slice("ended ".length);
      if (ending === "done") return { type: "task.completed", outcome: "success" };
      if (ending === "failed") return { type: "task.failed", outcome: "failure" };
      if (ending === "cancelled") return { type: "task.cancelled" };
      if (ending === "stalled") return { type: "task.stalled", outcome: "warning" };
      return { type: `task.ended.${ending}` };
    }
    if (rest === "stalled") return { type: "task.stalled", outcome: "warning" };
    if (rest.startsWith("tick error")) return { type: "task.error", outcome: "warning" };
    if (rest.startsWith("cancelled its task")) return { type: "task.cancelled" };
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

export function emptyAgents(): Response {
  // Agent DEFINITIONS (their AGENT.md files) — the fleet has none;
  // the peers themselves ride /api/agent-instances and /api/computers.
  return json(200, { agents: [] });
}

export function emptyWorkspaceFolders(): Response {
  // The profile's folder tree and manual order — the fleet's one
  // workspace needs neither.
  return json(200, { folders: [], placements: [] });
}

// ---- the command palette (0.8 «палитра», compozy era): their ⌘K is the
// ---- shell's discovery surface, and it answered an empty catalog. The
// ---- fleet HAS verbs — the palette carries them as THEIR commands
// ---- (action kind "tool" → their dispatch seam POSTs /invoke → the
// ---- bridge executes through the app's own guarded doors). Nothing is
// ---- written over their chrome: rows, arg bar, confirmation and toasts
// ---- are their components; ours is only the data.
//
// Honesty notes (the two traps this surface sets):
// - their registry re-derives availability client-side and overrides the
//   daemon's available:false for availability_exempt tool commands — so
//   "nothing parked" is NOT a hidden row; it is an empty dropdown plus a
//   structured refusal at invoke, in their own error words.
// - an empty-options dropdown degrades to FREE TEXT in their arg bar
//   (validateArgValue returns "" when options are empty), so the invoke
//   door must re-validate every argument against the live snapshot.
//   The boundary refuses before the shell is ever called (the §5 rule).

const PALETTE_SOURCE = "drover";

/** "name · id8" — readable at the row, unambiguous at the wire (id is the truth). */
export function paletteWorkflowLabel(w: { id: string; name: string; state: string }): string {
  return `${w.name} · ${w.id.slice(0, 8)}`;
}

/** A parked gate: the palette's approve targets (the console's NEEDS YOU rows). */
export function parkedWorkflows(snap: Snapshot): Snapshot["workflows"] {
  return snap.workflows.filter((w) => w.state.startsWith("needs_human"));
}

/** A live run: the palette's cancel targets (the console's x candidates). */
export function liveWorkflows(snap: Snapshot): Snapshot["workflows"] {
  const LIVE = new Set(["armed", "approved", "fired", "verifying"]);
  return snap.workflows.filter((w) => LIVE.has(w.state));
}

/** Resolves a dropdown label (or a bare uuid, or a bare name) to its row. */
export function paletteWorkflowRef(
  snap: Snapshot,
  arg: unknown
): { row: Snapshot["workflows"][number] } | { error: string; message: string } {
  const raw = typeof arg === "string" ? arg.trim() : "";
  if (raw === "") return { error: "invalid_arguments", message: "drover: no workflow named" };
  const byId = snap.workflows.find((w) => w.id === raw);
  if (byId) return { row: byId };
  const mark = raw.lastIndexOf(" · ");
  if (mark > 0) {
    const id8 = raw.slice(mark + 3);
    const row = snap.workflows.find((w) => w.id.startsWith(id8));
    if (row) return { row };
  }
  const byName = snap.workflows.filter((w) => w.name === raw);
  if (byName.length === 1) return { row: byName[0]! };
  if (byName.length > 1) {
    return {
      error: "invalid_arguments",
      message: `drover: ${raw} matches ${byName.length} workflows — pick the row from the list (it names the id)`,
    };
  }
  return { error: "task_not_found", message: `drover: no workflow ${raw}` };
}

function paletteCommand(
  id: string,
  title: string,
  icon: string,
  args: Array<{ name: string; type: string; required: boolean; options?: string[]; placeholder?: string }>,
  opts: {
    keywords: string[];
    destructive?: boolean;
    confirmation?: { title: string; confirm: string; body?: string };
    retry_safe: boolean;
    /** Their chrome's own rows (client_op): the toggle that makes the surface reachable. */
    action?: { kind: string; op: string };
    bindings?: string[];
  }
): Record<string, unknown> {
  // The exact key-set their OpenAPI CmdPaletteCommand carries — required
  // keys present, optional keys only where the fleet means them.
  return {
    id,
    title,
    section: PALETTE_SOURCE,
    source: PALETTE_SOURCE,
    icon,
    alias: null,
    keywords: opts.keywords,
    arguments: args,
    action: opts.action ?? { kind: "tool", tool: id },
    availability_exempt: true,
    available: true,
    reason: "",
    destructive: opts.destructive ?? false,
    ...(opts.confirmation ? { confirmation: opts.confirmation } : { confirmation: null }),
    execution: { retry_safe: opts.retry_safe, single_flight: false },
    bindings: opts.bindings ?? [],
  };
}

/** The catalog's fingerprint: changed targets move the revision (a live catalog). */
export function paletteRevisionOf(snap: Snapshot | null): string {
  const parked = snap ? parkedWorkflows(snap).length : 0;
  const live = snap ? liveWorkflows(snap).length : 0;
  const hosts = snap ? snap.agents.filter((a) => !a.send_only).length : 0;
  return `drover-${BOOTED_AT}-${parked}.${live}.${hosts}`;
}

/** The fleet's verbs as their palette commands. */
export function paletteCommandsOf(snap: Snapshot | null): Array<Record<string, unknown>> {
  const parked = snap ? parkedWorkflows(snap) : [];
  const live = snap ? liveWorkflows(snap) : [];
  const hosts = snap ? snap.agents.filter((a) => !a.send_only).map((a) => a.name) : [];
  return [
    // Their chrome's own toggle — the row their menubar, go-menu and
    // chord engine read (`palette.open`); without it the palette has no
    // opener in our app (their daemon served it; ours must). The chord
    // is a binding DECLARATION their keydown engine matches on event.code.
    paletteCommand(
      "palette.open",
      "Command palette",
      "command",
      [],
      {
        keywords: ["palette", "commands", "k"],
        retry_safe: true,
        action: { kind: "client_op", op: "palette.open" },
        // Their chord grammar spells modifiers out (parseShortcutChord's
        // MODIFIER_ORDER is meta|control|alt|shift — "ctrl" parses to null
        // and the binding silently vanishes, found live in 708: the palette
        // never opened on ctrl+k because the chord never existed).
        bindings: ["control+KeyK", "control+shift+KeyP"],
      },
    ),
    paletteCommand(
      "drover.workflow.approve",
      "Approve a parked workflow",
      "list-checks",
      [
        {
          name: "workflow",
          type: "dropdown",
          required: true,
          options: parked.map(paletteWorkflowLabel),
          placeholder: "the workflow waiting on you (NEEDS YOU)",
        },
      ],
      { keywords: ["drover", "approve", "gate", "needs you", "y"], retry_safe: false },
    ),
    paletteCommand(
      "drover.workflow.cancel",
      "Cancel a workflow",
      "x-square",
      [
        {
          name: "workflow",
          type: "dropdown",
          required: true,
          options: live.map(paletteWorkflowLabel),
          placeholder: "the workflow to end (cancelled)",
        },
      ],
      {
        keywords: ["drover", "cancel", "stop", "x"],
        destructive: true,
        confirmation: { title: "Cancel the workflow?", confirm: "Cancel" },
        retry_safe: false,
      },
    ),
    paletteCommand(
      "drover.workflow.arm",
      "Arm a workflow",
      "plus",
      [
        { name: "name", type: "text", required: true, placeholder: "workflow name" },
        {
          name: "dst",
          type: "dropdown",
          required: true,
          options: hosts,
          placeholder: "the host that runs it",
        },
        { name: "prompt", type: "text", required: true, placeholder: "dispatch prompt (one line)" },
        { name: "gate", type: "checkbox", required: false, placeholder: "park at NEEDS YOU first" },
      ],
      { keywords: ["drover", "arm", "run", "new", "workflow"], retry_safe: false },
    ),
    paletteCommand(
      "drover.fleet.rescan",
      "Re-scan the fleet",
      "rotate-ccw",
      [],
      { keywords: ["drover", "rescan", "refresh", "scan", "d"], retry_safe: true },
    ),
    // ---- their chrome's own commands (the daemon's shell sections) ----
    // The menubar gates EVERY item on the registry (`registry.byId.has`):
    // without these rows the Window menu renders an EMPTY box and
    // Session/Go/Help/workspace-picker lose their gated rows — the
    // owner's «меню молчат» (BACKLOG 0.9, found live: an empty Window
    // dropdown fired zero fetches). Declarations mirror their
    // daemon-shaped fixture (os/mocks/cmd-palette-fixtures.ts) and their
    // client-op dispatch table (cmd-palette-window-ops.ts): the fleet
    // only DECLARES, execution is their chrome's own JS. Chords spell
    // modifiers out in THEIR grammar (meta|control|alt|shift — the 708
    // lesson) and speak Linux (control+), not the fixture's macOS meta+.
    ...chromeCommands(),
  ];
}

/** The availability predicates over their closed context-key set (ADR-006). */
const STACKED_PREDICATE = [
  { key: "window.stacked", value: true, reason: "needs a window in a split" },
];
const TWO_WINDOWS_PREDICATE = [
  {
    key: "desktop.windowCount",
    operator: "greater_than_or_equal",
    value: 2,
    reason: "needs two windows on this desktop",
  },
];
const FOCUSED_PREDICATE = [
  { key: "window.focused", value: true, reason: "needs a focused window" },
];

/**
 * One of their chrome's own rows: `client_op` executed by their dispatch
 * table (op = the command id), or `navigate` into their settings/apps.
 * The exact key-set their OpenAPI CmdPaletteCommand carries; `when`
 * predicates ride only where their fixture declares them — the client's
 * own evaluator judges them against its live window-manager state.
 */
function chromeCommand(
  id: string,
  title: string,
  icon: string,
  section: string,
  opts: {
    keywords?: string[];
    exempt?: boolean;
    bindings?: string[];
    when?: Array<{ key: string; value: unknown; operator?: string; reason?: string }>;
    action?: { kind: string; op?: string; app?: string; pathname?: string };
    execution?: { retry_safe: boolean; single_flight: boolean };
  } = {}
): Record<string, unknown> {
  return {
    id,
    title,
    section,
    source: PALETTE_SOURCE,
    icon,
    alias: null,
    keywords: opts.keywords ?? [],
    arguments: [],
    action:
      opts.action ??
      ({ kind: "client_op", op: id } as Record<string, unknown>),
    availability_exempt: opts.exempt ?? false,
    available: true,
    reason: "",
    destructive: false,
    confirmation: null,
    execution: opts.execution ?? { retry_safe: true, single_flight: false },
    bindings: opts.bindings ?? [],
    ...(opts.when ? { when: opts.when } : {}),
  };
}

/** The dock apps their Go menu and dock strip serve (`app.open.<id>`). */
const DOCK_APPS: Array<[string, string, string]> = [
  ["dashboard", "Open Dashboard", "layout-dashboard"],
  ["terminal", "Open Terminal", "square-terminal"],
  ["agents", "Open Agents", "bot"],
  ["files", "Open Files", "folder"],
  ["tasks", "Open Tasks", "list-checks"],
  ["loops", "Open Loops", "repeat"],
  ["automations", "Open Automations", "zap"],
  ["marketplace", "Open Marketplace", "store"],
  ["usage", "Open Usage", "gauge"],
];

/** The settings surfaces their compozy-menu and help-menu gate on. */
const SETTINGS_PAGES: Array<[string, string, string]> = [
  ["settings.general", "Settings → General", "settings"],
  ["settings.appearance", "Settings → Appearance", "palette"],
  ["settings.layouts", "Settings → Layouts", "panels-top-left"],
  ["settings.shortcuts", "Settings → Shortcuts", "keyboard"],
  ["settings.observability", "Settings → Observability", "activity"],
];

function chromeCommands(): Array<Record<string, unknown>> {
  return [
    chromeCommand("session.new", "New session", "square-terminal", "Shell", {
      exempt: true,
      bindings: ["control+KeyN"],
    }),
    chromeCommand("shell.sessions.toggle", "Toggle sessions", "list", "Shell"),
    chromeCommand("workspace.picker", "Workspace picker", "folders", "Shell", { exempt: true }),
    chromeCommand("shortcuts.cheatsheet", "Keyboard shortcuts", "keyboard", "Shell", {
      exempt: true,
      bindings: ["control+Slash"],
    }),
    ...DOCK_APPS.map(([id, title, icon]) =>
      chromeCommand(`app.open.${id}`, title, icon, "Apps", {
        action: { kind: "navigate", app: id },
      }),
    ),
    ...SETTINGS_PAGES.map(([id, title, icon]) =>
      chromeCommand(id, title, icon, "Settings", {
        action: {
          kind: "navigate",
          app: "settings",
          pathname: `/${id.replace("settings.", "settings/")}`,
        },
      }),
    ),
    chromeCommand("window.close", "Close window", "x-square", "Window", {
      bindings: ["control+KeyW"],
      execution: { retry_safe: false, single_flight: true },
    }),
    chromeCommand("window.unsplit", "Move to new tab", "panel-top", "Window", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.left", "Swap left", "arrow-left", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.right", "Swap right", "arrow-right", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.up", "Swap up", "arrow-up", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.down", "Swap down", "arrow-down", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("layout.arrange.main-stack", "Main and stack", "columns-2", "Layout", {
      when: TWO_WINDOWS_PREDICATE,
    }),
    chromeCommand("layout.arrange.columns", "Columns", "columns-2", "Layout", {
      when: TWO_WINDOWS_PREDICATE,
    }),
    chromeCommand("layout.arrange.grid", "Grid", "layout-grid", "Layout", {
      when: TWO_WINDOWS_PREDICATE,
    }),
    chromeCommand("layout.balance", "Balance sizes", "columns-2", "Layout", {
      when: STACKED_PREDICATE,
    }),
    ...Array.from({ length: 9 }, (_, i) =>
      chromeCommand(`window.move_to_desktop.${i + 1}`, `Move to desktop ${i + 1}`, "panel-top", "Window", {
        when: FOCUSED_PREDICATE,
      }),
    ),
    chromeCommand("desktop.overview", "Desktops overview", "layout-grid", "Window"),
  ];
}

// ---- the model catalog's fleet half (0.9) ----

/** One row of the app's provider catalog (serde-CatalogProvider's shape). */
type FleetCatalogRow = {
  name: string;
  provider: string;
  host: string;
  host_id: string;
  command_available: boolean;
  authenticated: boolean;
  default_model: string | null;
  models: string[];
};

/** The catalog's memory door (`provider_catalog`) — answered from MEMORY,
 * a poll never burns the wire (the 676 rule; the 60 s tick warms it). */
async function fleetCatalogRows(): Promise<FleetCatalogRow[]> {
  const t = tauri();
  if (!t) return [];
  try {
    const cat = (await t.core.invoke("provider_catalog")) as {
      providers?: FleetCatalogRow[];
    };
    return cat.providers ?? [];
  } catch {
    return [];
  }
}

function fleetModelEntries(rows: FleetCatalogRow[]): Array<Record<string, unknown>> {
  return rows.flatMap((row) =>
    row.models.map((m) => ({
      model_id: m,
      provider_id: row.name,
      display_name: m.includes("/") ? m.slice(m.indexOf("/") + 1) : m,
      availability_state: row.authenticated ? "available_live" : "unavailable_live",
      available: row.authenticated,
      curated: row.default_model === m,
      featured: false,
      hidden: false,
      deprecated: false,
      stale: false,
      sources: [
        { source_id: row.host_id, source_kind: "opencode", priority: 1, stale: false },
      ],
    })),
  );
}

function fleetModelSources(rows: FleetCatalogRow[]): Array<Record<string, unknown>> {
  return rows.map((row) => ({
    provider_id: row.name,
    source_id: row.host_id,
    source_kind: "opencode",
    refresh_state: "ready",
    priority: 1,
    row_count: row.models.length,
    stale: false,
  }));
}

export function paletteCatalogOf(snap: Snapshot | null): Response {
  const offline = snap === null;
  return json(200, {
    catalog_revision: paletteRevisionOf(snap),
    commands: paletteCommandsOf(snap),
    sources: [
      {
        source: PALETTE_SOURCE,
        status: offline ? "unavailable" : "ready",
        ...(offline ? { reason: "the fleet engine is not reachable" } : {}),
      },
    ],
    profile_lens: { profile_lens_id: SESSION_PROFILE_ID, profile_name: SESSION_PROFILE_NAME },
  });
}

/** Their CmdPaletteError: `error` is the stable code, `message` the sentence. */
function paletteError(status: number, code: string, message: string, fields?: Record<string, string>): Response {
  return json(status, { error: code, message, ...(fields ? { fields } : {}) });
}

function paletteDone(result: unknown): Response {
  return json(200, {
    invocation_id: `drover-${Date.now()}`,
    status: "done",
    result,
    profile_lens: { profile_lens_id: SESSION_PROFILE_ID, profile_name: SESSION_PROFILE_NAME },
  });
}

function paletteInvokeRefusal(refusal: { error: string; message: string }): Response {
  const status = refusal.error === "task_not_found" ? 404 : refusal.error === "invalid_arguments" ? 422 : 409;
  return paletteError(status, refusal.error, refusal.message);
}

/**
 * The invoke door: one command id + their arg payload → the fleet's
 * execution through the app's own doors (wf_approve / wf_cancel are the
 * console's y/x; wf_arm is the CLI's arm; fleet_rescan is the console's
 * d, fleet-wide). Returns their invoke result or their structured error.
 */
export async function paletteInvokeOf(
  id: string,
  args: Record<string, unknown>,
  snap: Snapshot | null
): Promise<Response> {
  const t = tauri();
  if (!t) return paletteError(503, "command_failed", "drover: no shell");
  if (snap === null) return paletteError(503, "command_failed", "drover: the fleet engine is not reachable");
  if (id === "drover.workflow.approve" || id === "drover.workflow.cancel") {
    const ref = paletteWorkflowRef(snap, args["workflow"]);
    if ("error" in ref) return paletteInvokeRefusal(ref);
    const approving = id === "drover.workflow.approve";
    const parked = approving ? parkedWorkflows(snap) : liveWorkflows(snap);
    if (!parked.some((w) => w.id === ref.row.id)) {
      const word = approving ? "is not waiting at a gate" : "is not live (armed/approved/fired/verifying)";
      return paletteError(409, "task_not_actionable", `drover: workflow ${ref.row.id} ${word}`);
    }
    const ok = (await t.core.invoke(approving ? "wf_approve" : "wf_cancel", { id: ref.row.id })) === true;
    if (!ok) {
      // The snapshot said actionable, the store disagreed — a re-park race.
      return paletteError(409, "task_not_actionable", `drover: workflow ${ref.row.id} moved on — try again`);
    }
    return paletteDone({ workflow: ref.row.id, name: ref.row.name, decision: approving ? "approved" : "cancelled" });
  }
  if (id === "drover.workflow.arm") {
    // The boundary refuses before the shell (the form-refuses-earlier rule):
    // the store's validate_spine is the last line, not the first.
    const fields: Record<string, string> = {};
    const name = typeof args["name"] === "string" ? (args["name"] as string).trim() : "";
    const dst = typeof args["dst"] === "string" ? (args["dst"] as string).trim() : "";
    const prompt = typeof args["prompt"] === "string" ? (args["prompt"] as string).trim() : "";
    const gate = args["gate"] === true;
    if (name === "") fields["name"] = "required";
    if (dst === "") fields["dst"] = "required";
    if (prompt === "") fields["prompt"] = "required";
    if (dst !== "" && !snap.agents.some((a) => !a.send_only && a.name === dst)) {
      fields["dst"] = `no command-capable host '${dst}' in the roster`;
    }
    if (Object.keys(fields).length > 0) {
      return paletteError(422, "invalid_arguments", "drover: the contract needs name, dst and prompt", fields);
    }
    try {
      const wfId = await t.core.invoke("wf_arm", { name, dst, prompt, gate });
      return paletteDone({ workflow: wfId, name, decision: "armed" });
    } catch (e) {
      return paletteError(422, "invalid_arguments", `drover: the fleet refused the arm — ${String(e)}`, {
        name: String(e),
      });
    }
  }
  if (id === "drover.fleet.rescan") {
    try {
      const summary = await t.core.invoke("fleet_rescan");
      return paletteDone({ summary: String(summary) });
    } catch (e) {
      return paletteError(503, "command_failed", `drover: the re-scan did not start — ${String(e)}`);
    }
  }
  return paletteError(404, "command_not_found", `drover: no such command ${id}`);
}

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

const TASK_STATES = ["ready", "in_progress", "needs_attention", "completed", "failed", "canceled"] as const;

const QUEUE_BACKLOG_AFTER_MS = 60_000; // their daemon's own default threshold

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
      const at = wf.created_at ?? snapshotAt;
      if (oldestArmed === null || at < oldestArmed) oldestArmed = at;
    }
    if (liveDispatch && wf.fired_task) {
      const changedAt = wf.state_changed_at ?? snapshotAt;
      items.push({
        age_ms: Math.max(0, now - changedAt),
        attempt: Math.max(1, iterations),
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
      oldest_queued_at: iso(oldestArmed ?? now),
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
const dayKey = (ms: number): string => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

const OVERVIEW_WINDOW_DAYS = 14; // their outcomes and pulse both say 14
const WEEK_MS = 86_400_000;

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

type CatalogRow = {
  name: string; // "provider@host-id" — the row's id, round-trips the detail URL
  provider: string;
  host: string; // the roster's display name
  host_id: string;
  command_available: boolean;
  authenticated: boolean; // the auth slot holds a key
  default_model: string | null; // the host's configured model, when it rides this provider
  models: string[]; // "provider/…" lines, as `opencode models` printed them
};

type Catalog = {
  updated_at: number;
  providers: CatalogRow[];
};

// The app's catalog memory (invoke "provider_catalog"). Null = no shell —
// the caller answers their honest 503, like the snapshot doors.
async function providerCatalog(): Promise<Catalog | null> {
  const t = tauri();
  if (!t) return null;
  try {
    return (await t.core.invoke("provider_catalog")) as Catalog;
  } catch {
    return null;
  }
}

// Their provider row, from the fleet's words. The vocabulary is theirs:
// `runtime_strategy: "provider_managed"` (the CLI owns its models/keys),
// `runtime_provider` carries the brand (their own alias mechanism —
// providerLogoKey falls back to it), auth_status.state is their enum
// ("authenticated" / "missing_credential"), effective_source.agent_name
// is the host. The scan stamp rides as last_probe_at — a stamp that
// moves only when a real probe happened (the 678 rule).
export function providerItemOf(row: CatalogRow, probedAt: number): Record<string, unknown> {
  const signedIn = row.authenticated === true;
  return {
    name: row.name,
    command_available: row.command_available === true,
    default: row.default_model !== null && row.default_model !== "",
    runtime_strategy: "provider_managed",
    settings: {
      enabled: true,
      display_name: `${row.provider} · ${row.host}`,
      auth_mode: "native_cli",
      runtime_provider: row.provider,
      models: {
        ...(row.default_model !== null && row.default_model !== ""
          ? { default: row.default_model }
          : {}),
        curated: Array.isArray(row.models) ? row.models.map(id => ({ id })) : [],
      },
    },
    auth_status: {
      mode: "native_cli",
      env_policy: "filtered",
      home_policy: "operator",
      last_probe_at: new Date(probedAt).toISOString(),
      state: signedIn ? "authenticated" : "missing_credential",
      message: signedIn
        ? `the host's own CLI holds the key — ${Array.isArray(row.models) ? row.models.length : 0} models in its catalog`
        : "no key in the host's auth slot — sign in on the host's CLI (the fleet has no key door of its own)",
      login: {
        configured: true,
        executable: "opencode",
        presence: row.command_available === true ? "present" : "missing",
        recommended_action: "inspect",
      },
    },
    source_metadata: {
      available_targets: ["global-config"],
      effective_source: { kind: "global-config", scope: "user", agent_name: row.host },
    },
  };
}

// Their collection envelope (SettingsProvidersResponse). Empty before the
// first scan lands — the honest "not scanned yet", never a placeholder row.
export function providersCollectionOf(catalog: Catalog | null): Record<string, unknown> {
  return {
    scope: "user",
    available_scopes: ["user"],
    collection: "providers",
    providers: (catalog?.providers ?? []).map(row => providerItemOf(row, catalog?.updated_at ?? 0)),
  };
}

// Their detail door's payload: the SAME row the collection served (their
// own rule — a refetch updates the open dialog from the collection).
// Null = unknown name → the caller answers their 404 word.
export function providerDetailOf(catalog: Catalog | null, name: string): Record<string, unknown> | null {
  const found = (catalog?.providers ?? []).find(row => row.name === name);
  return found ? { provider: providerItemOf(found, catalog?.updated_at ?? 0) } : null;
}

export function settingsWindowManagerSection(): Response {
  // The fleet's window manager is the one empty desk (slice 677): their
  // daemon's own default config, zero commands, zero diagnostics.
  return json(200, {
    section: "window-manager",
    scope: "workspace",
    workspace_id: SESSION_WORKSPACE_ID,
    available_scopes: ["user", "workspace"],
    commands: [],
    aliases: {},
    extension_defaults: [],
    diagnostics: [],
    global_shortcuts: [],
    defaults: {},
    effective_shortcuts: {},
    config: {
      new_window_policy: "beside_focus",
      small_viewport_policy: "stack",
      focus_policy: "click_directional",
      focus_wrap: true,
      focus_follows_pointer: false,
      raise_on_focus: false,
      drag_away_policy: "window",
      group_move_modifier: "none",
      swap_modifier: "shift",
      history_limit: 100,
      nav_stack_limit: 50,
      closed_entry_limit: 20,
      desktop_transition: "slide",
      gaps: { inner: 0, top: 0, right: 0, bottom: 0, left: 0 },
      snap: { edge_band: 0, corner_reach: 0, exit_slack: 0, repeat_ratios: [] },
      bindings: { top_center: "none", bottom_center: "none" },
      shortcuts: {},
      global_shortcuts: {},
    },
  });
}

// ---- provider usage (0.6 slice 16): the last unmapped door of the real
// ---- window speaks the fleet's truth — the fleet meters no tokens. ----
// Their shell keeps one usage surface alive from boot: the tray hook polls
// GET /api/provider-usage (staleTime 0) and opens the WS stream beside it
// (provider-usage ×3 in the wave-688 measurement — after slice 15 the ONLY
// unmapped door a real window still asks). The fleet HAS the honest
// answer: no collector runs and no model serves through the app yet (the
// empty provider catalog is slice 15's word), so the envelope says
// enabled:false with zero targets — and their own math hides the tray
// (hasProviderUsageTargets = enabled && rows). generated_at is the boot
// stamp (the 678 rule): a stamp their refresh watcher compares must not
// move without news, and nothing regenerates under this shell — one
// process, one envelope, revision 0 forever.

// One profile under this shell; every scope word names the same fleet
// (the slice-12 rule). An empty ask means their caller-session default.
export function usageProfileOr(asked: string): string {
  const name = asked.trim();
  return name === "" ? "default" : name;
}

// The fleet's one profile answers to its id (drover — /api/profiles) and
// its name (default — their fixture word); anything else is an unknown
// profile, and their daemon's word for that is the nested 404.
export function usageProfileKnown(asked: string): boolean {
  const name = asked.trim();
  return name === "" || name === "default" || name === SESSION_PROFILE_ID;
}

export function providerUsageEnvelopeOf(profile: string): Record<string, unknown> {
  return {
    profile_id: usageProfileOr(profile),
    revision: 0,
    generated_at: BOOTED_AT,
    enabled: false, // the fleet meters no tokens — the whole truth
    keychain_supported: false, // not macOS: no Keychain consent exists here
    tray: null,
    targets: [],
  };
}

// Explicit refresh asks for a collector that does not exist here — their
// daemon's own refusal when the feature is off (their test fixture's
// exact words; their adapter parses the flat {error, code} shape).
export function providerUsageDisabled(): Response {
  return json(409, { error: "provider usage is turned off", code: "provider_usage_disabled" });
}

// A filtered read names a provider row; the fleet has no rows at all —
// their own 404 word (their mock's exact body).
export function providerUsageProviderMissing(providerId: string): Response {
  return json(404, { error: `provider "${providerId}" not found`, code: "provider_not_found" });
}

// An unknown profile — their nested profile error (their fixture's shape).
export function providerUsageProfileMissing(name: string): Response {
  return json(404, {
    error: { code: "profile_not_found", message: `profile "${name}" not found` },
  });
}

// The settings section: their fixture shape, the fleet's truth — the
// master toggle off, no per-provider config, their daemon's default
// cadence word (inert while off: nothing collects to space out).
// keychain_supported false: not macOS. PATCH stays unmapped (slice 15:
// the fleet's settings live in config.toml).
export function settingsProviderUsageSection(): Response {
  return json(200, {
    section: "provider-usage",
    scope: "user",
    available_scopes: ["user"],
    keychain_supported: false,
    config: {
      enabled: false,
      refresh_interval: "5m0s",
      providers: {},
    },
  });
}

// The usage stream rides the WS facade like the catalogs (transport
// "websocket", one SSE frame per WS text). Their daemon sends `ready` on
// every connect ("every connect, reconnects included") and
// `provider_usage_changed` when the revision advances. Under this shell
// the revision never advances — the envelope is the boot truth — so the
// stream says ready once and then stays quiet: a quiet fleet sends no
// frames (the 676 rule), and their poll beat stays theirs. Unmapped, the
// native socket would burn their reconnect curve forever (error → 8s
// retry, never a frame) — the noise this mapping removes.
export function usageStreamScope(pathname: string): boolean {
  return pathname === "/api/provider-usage/stream";
}

function isUsageStreamUrl(url: string): boolean {
  try {
    return usageStreamScope(new URL(url).pathname);
  } catch {
    return false;
  }
}

export function usageReadyFrame(): string {
  return sseFrame("ready", { revision: 0, boot_id: `drover-${BOOTED_AT}` });
}

export class DroverUsageSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private closed = false;

  constructor() {
    queueMicrotask(() => this.open());
  }

  private open(): void {
    if (this.closed) return;
    this.fire(this.onopen, new Event("open"));
    this.deliver(usageReadyFrame());
  }

  private deliver(frame: string): void {
    this.fire(
      this.onmessage as ((event: Event) => void) | null,
      new MessageEvent("message", { data: frame }),
    );
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (new Event("close") as CloseEvent),
    );
  }
}

// ---- the window-manager stream (0.6 slice 21): the desktop chrome's
// ---- desk stream opens and speaks the one honest desk. ----
// Their chrome registers (POST …/window-manager/clients, chunk 3) and then
// opens GET …/window-manager/stream — a WebSocket upgrade whose frame
// contract is their strict discriminated union (snapshot / event / client /
// client_command / heartbeat / error). Unmapped, a NATIVE socket fails
// honestly — and burns their reconnect curve forever (0.5 s → 8 s backoff,
// one open attempt chain, the "reconnecting" chip never calming). The
// fleet's answer is the same empty desk the GET door serves, in their
// frame grammar: ONE snapshot fence on open (their own reconciliation
// accepts it authoritatively), then heartbeats every 25 s — their daemon's
// own cadence is 30 s and their stall watchdog drops a socket silent past
// 75 s, so a quiet stream is NOT alive here: the heartbeat IS the liveness.
// The heartbeat carries the CURRENT wmRevision — after a layout save the
// next heartbeat's revision outruns their cache and their own refresh loop
// re-reads the GET door; one store, no drift. Their writes (the
// client-context refresh, client-command frames) are absorbed: the
// registration truth already holds under one empty desk, and a THROWING
// write would read as a dead socket (their recovery restarts the stream
// for it). The scope word echoes the URL's workspace — their hook drops
// frames whose workspace doesn't match its own.

export function windowManagerStreamScope(pathname: string): string | null {
  const m = /^\/api\/workspaces\/([^/]+)\/window-manager\/stream$/.exec(pathname);
  return m ? decodeURIComponent(m[1] ?? "") : null;
}

function isWindowManagerStreamUrl(url: string): { workspaceId: string } | null {
  try {
    const workspaceId = windowManagerStreamScope(new URL(url).pathname);
    return workspaceId ? { workspaceId } : null;
  } catch {
    return null;
  }
}

// Their heartbeat after every protocol ping: 30 s; the stall watchdog
// fires at 75 s. 25 s sits safely inside both.
const WM_HEARTBEAT_MS = 25_000;

export function wmSnapshotFrame(workspaceId: string): string {
  const snapshot = windowManagerSnapshotPayload(workspaceId);
  return JSON.stringify({
    type: "snapshot",
    workspace_id: workspaceId,
    revision: snapshot.revision,
    snapshot,
  });
}

export function wmHeartbeatFrame(workspaceId: string): string {
  return JSON.stringify({ type: "heartbeat", workspace_id: workspaceId, revision: wmRevision });
}

export class DroverWindowManagerSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private closed = false;
  private timer: ReturnType<typeof setInterval> | null = null;
  private readonly workspaceId: string;

  constructor(workspaceId: string) {
    this.workspaceId = workspaceId;
    queueMicrotask(() => this.open());
  }

  private open(): void {
    if (this.closed) return;
    this.fire(this.onopen, new Event("open"));
    // The fence: their hook applies this snapshot authoritatively and
    // turns its chip "connected" — the desk IS the whole truth.
    this.deliver(wmSnapshotFrame(this.workspaceId));
    this.timer = setInterval(() => {
      if (!this.closed) this.deliver(wmHeartbeatFrame(this.workspaceId));
    }, WM_HEARTBEAT_MS);
  }

  private deliver(frame: string): void {
    this.fire(
      this.onmessage as ((event: Event) => void) | null,
      new MessageEvent("message", { data: frame }),
    );
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  send(_data: string): void {
    // The client-context refresh and command frames meet the empty desk:
    // nothing to change, and no throw — a failed write is their dead-socket
    // signal and would restart the stream for nothing.
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
    this.readyState = 3;
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (new Event("close") as CloseEvent),
    );
  }
}

// Their adapters open several streams with a NATIVE EventSource — and a
// native EventSource BYPASSES the page's fetch entirely (a browser
// primitive with its own network layer), so a fetch-Response door is
// unreachable: the same lesson the WebSocket shim taught in slice 7,
// one transport up. The shim mirrors it: mapped stream paths ride the
// app's own event bus and speak the SSE event grammar through
// MessageEvents; every unmapped path constructs the REAL EventSource,
// whose honest network failure keeps their poll beat (the wave-676
// rule — a fake connection would slow their polling).

// The computer diff: signatures exclude the per-answer stamps
// (added_at/last_connected_at) — a snapshot push that only moved time
// is not news (the 676 rule); name/status/enabled/platform are.
const COMPUTER_STAMP_KEYS = new Set(["added_at", "last_connected_at"]);

function computerSignatures(snap: Snapshot | null): Map<string, string> {
  const signatures = new Map<string, string>();
  if (snap === null) return signatures;
  for (const row of computerRows(snap)) {
    signatures.set(
      row.id,
      JSON.stringify(row, (key, value) => (COMPUTER_STAMP_KEYS.has(key) ? undefined : value)),
    );
  }
  return signatures;
}

// Doors: pathname → a bus subscription that emits SSE events. `emit`
// delivers one event (their readers see event-name + JSON data). The
// computers door speaks their change envelope: the row, its id, and
// `removed` when the host left the roster. The account door is open
// and quiet BY TRUTH: the desktop app IS the peer (gate off), the
// account can never change under this shell, and their account view
// reads /api/account — a stream that never fires is what their daemon
// would run here.
function eventSourceDoor(
  pathname: string,
  t: Tauri,
  emit: (type: string, data: unknown) => void
): Promise<(() => void) | null> | null {
  const listen: Listen | null = t.event?.listen ?? null;
  if (listen === null) return null;
  if (pathname === "/api/computers/stream") {
    return (async () => {
      let last = new Map<string, string>();
      try {
        const s = (await t.core.invoke("state").catch(() => null)) as Snapshot | null;
        last = computerSignatures(s);
      } catch {
        last = new Map();
      }
      return await listen("state", (e) => {
        if (e.payload === null || typeof e.payload !== "object") return;
        const snap = e.payload as Snapshot;
        const signatures = computerSignatures(snap);
        const rows = new Map(computerRows(snap).map((r) => [r.id, r]));
        for (const [id, signature] of signatures) {
          if (last.get(id) === signature) continue;
          emit("computer.changed", { computer: rows.get(id) ?? null, computer_id: id });
        }
        for (const [id] of last) {
          if (!signatures.has(id)) {
            emit("computer.changed", { computer: null, computer_id: id, removed: true });
          }
        }
        last = signatures;
      });
    })();
  }
  if (pathname === "/api/account/stream") {
    return Promise.resolve(() => {});
  }
  // The palette's catalog-invalidation stream (0.8, the 710 finding):
  // their hook (use-cmd-palette-stream) opens /api/cmd-palette/stream
  // and refetches the catalog on the OPEN event itself and on every
  // `cmd_palette.catalog.changed` frame. Without this door the catalog
  // froze at the boot fetch: a workflow armed AFTER boot never entered
  // the cancel/approve dropdowns — their empty-options free-text trap
  // (707) in its natural habitat, seen live in 710's cancel attempt.
  // The frame's news is the fleet's own revision word
  // (paletteRevisionOf: parked/live/hosts counts), so a park or a fire
  // wakes their invalidateQueries and the arg-bar options rebuild
  // before the palette is even opened. A push that moves no count is
  // silence (the 676 rule), and the OPEN event carries no frame —
  // their handler reconciles on open by itself. The payload speaks
  // their parseCatalogChanged field rules verbatim (workspace +
  // catalog_revision, both non-empty; a frame for another workspace is
  // dropped on their side) — one desk, one truth under every lens the
  // query names (workspace / all_profiles / profile ride the URL, the
  // fleet answers the same way to all of them).
  if (paletteStreamScope(pathname)) {
    return (async () => {
      const s = (await t.core.invoke("state").catch(() => null)) as Snapshot | null;
      let last = paletteRevisionOf(s);
      return await listen("state", (e) => {
        if (e.payload === null || typeof e.payload !== "object") return;
        const revision = paletteRevisionOf(e.payload as Snapshot);
        if (revision === last) return;
        last = revision;
        emit("cmd_palette.catalog.changed", {
          workspace: SESSION_WORKSPACE_ID,
          catalog_revision: revision,
        });
      });
    })();
  }
  // The session live-tail (0.6 slice 17): the stream opens and speaks
  // the transcript's WHOLE truth once — an honest empty snapshot
  // (reset: no structured conversation lives in the fleet; the live
  // screen already speaks through the terminals doors, slice 5) — then
  // stays quiet: nothing ever sequences under this shell (the 676
  // rule). Their transport chip comes off "Reconnecting" because the
  // stream IS live — truthfully carrying no news.
  const sessionStream = sessionStreamScope(pathname);
  if (sessionStream) {
    return (async () => {
      const frame = sessionStreamSnapshotFrame(sessionStream.sessionId);
      emit(frame.event, frame.data);
      return () => {};
    })();
  }
  // The dashboard's live feed (0.6 slice 11): new journal lines arrive
  // on the app's own "journal" event — one unnamed message per row (the
  // SSE grammar their EventSource surface speaks; unnamed = onmessage).
  // No frame at open: history is the LIST's job (/api/logs), a stream
  // that replays would double-feed rows their id-dedupe then hides —
  // silence at open is what their daemon's stream does too.
  if (pathname === "/api/logs/stream") {
    return (async () =>
      await listen("journal", (e) => {
        const lines = Array.isArray(e.payload) ? (e.payload as JournalLine[]) : [];
        for (const line of lines) {
          if (line === null || typeof line !== "object" || typeof line.line !== "string") continue;
          emit("message", activityRow(line));
        }
      }))();
  }
  return null;
}

// Their EventSource surface: named listeners dispatched per event,
// onmessage only for unnamed events (our doors never send those),
// onerror once on refusal, url resolved-absolute, readyState words.
export class DroverEventSource {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  url: string;
  readyState = 0; // CONNECTING until the door is wired

  private readonly t: Tauri;
  private readonly pathname: string | null;
  private readonly listeners = new Map<string, Set<EventListenerOrEventListenerObject>>();
  private closed = false;

  constructor(url: string, t?: Tauri) {
    this.url = url;
    this.t = t ?? (tauri() as Tauri);
    // The consumers hand RELATIVE paths ("/api/computers/stream"); the
    // base here only resolves the path for routing — unmapped paths
    // fall through to the real EventSource with the original url.
    try {
      this.pathname = new URL(url, "http://drover.local").pathname;
    } catch {
      this.pathname = null;
    }
    queueMicrotask(() => void this.open());
  }

  private async open(): Promise<void> {
    if (this.closed) return;
    const door =
      this.pathname === null || !this.t || typeof this.t !== "object"
        ? null
        : eventSourceDoor(this.pathname, this.t, (type, data) =>
            this.deliver(type, JSON.stringify(data)),
          );
    if (door === null) {
      // No door for this path: the honest network word. Their EventSource
      // consumers treat an error as "reconnect or poll" — never silence.
      this.readyState = 2;
      this.fire("error", new Event("error"));
      return;
    }
    const unsubscribe = await door;
    if (this.closed) {
      if (unsubscribe !== null) unsubscribe();
      return;
    }
    this.readyState = 1;
    this.fire("open", new Event("open"));
    this.unlisten = unsubscribe;
  }

  private unlisten: (() => void) | null = null;

  addEventListener(type: string, listener: EventListenerOrEventListenerObject): void {
    const set = this.listeners.get(type);
    if (set) set.add(listener);
    else this.listeners.set(type, new Set([listener]));
  }

  removeEventListener(type: string, listener: EventListenerOrEventListenerObject): void {
    this.listeners.get(type)?.delete(listener);
  }

  private fire(type: string, event: Event): void {
    const handler = type === "open" ? this.onopen : type === "error" ? this.onerror : this.onmessage;
    if (handler !== null) handler(event);
    for (const listener of this.listeners.get(type) ?? []) {
      if (typeof listener === "function") listener(event);
      else listener.handleEvent(event);
    }
  }

  private deliver(type: string, data: string): void {
    if (this.closed) return;
    this.fire(type, new MessageEvent(type, { data }));
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 2;
    const unlisten = this.unlisten;
    this.unlisten = null;
    if (unlisten !== null) unlisten();
  }
}

// The one transport seam for EventSource: mapped doors ride the bus,
// everything else constructs the native source (its failure is their
// poll beat's permission slip).
export function installEventSourceShim(): void {
  const Native = globalThis.EventSource;
  if (!Native || (Native as unknown as { __drover?: boolean }).__drover) return;
  class DroverEventSourceShim extends Native {
    constructor(url: string | URL, eventSourceInitDict?: EventSourceInit) {
      const raw = String(url);
      let pathname: string | null = null;
      try {
        pathname = new URL(raw, "http://drover.local").pathname;
      } catch {
        pathname = null;
      }
      const shell = tauri();
      // The dashboard's /api/logs/stream (no component) rides this door;
      // the profile-lifecycle variant (component=profile) is the WS
      // shim's quiet socket (slice 10) — if it ever arrived HERE it goes
      // native: a lifecycle stream speaking activity rows would lie.
      const logsVariant =
        pathname === "/api/logs/stream" &&
        new URL(raw, "http://drover.local").searchParams.get("component") !== "profile";
      const sessionStream = pathname !== null ? sessionStreamScope(pathname) : null;
      if (
        pathname !== null &&
        shell !== null &&
        (pathname === "/api/computers/stream" ||
          pathname === "/api/account/stream" ||
          pathname === "/api/cmd-palette/stream" ||
          sessionStream !== null ||
          logsVariant)
      ) {
        report(`ES ${pathname}`, "mapped");
        return new DroverEventSource(raw, shell) as unknown as DroverEventSourceShim;
      }
      super(raw, eventSourceInitDict);
    }
  }
  (DroverEventSourceShim as unknown as { __drover?: boolean }).__drover = true;
  globalThis.EventSource = DroverEventSourceShim as unknown as typeof EventSource;
}

const nativeFetch = globalThis.fetch.bind(globalThis);

export async function droverFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = input instanceof Request ? input.url : String(input);
  let pathname = url;
  let query = new URLSearchParams();
  try {
    const parsed = new URL(url, "http://local");
    pathname = parsed.pathname;
    query = parsed.searchParams;
  } catch {
    // not a parseable URL — hand it through
  }
  const path = pathname;
  if (!path.startsWith("/api/")) {
    return nativeFetch(input, init);
  }
  if (!tauri()) {
    // Plain-browser dev (vite dev server): no shell, no bridge — the
    // dev proxy target rule applies (their own env var).
    return nativeFetch(input, init);
  }

  const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
  const key = `${method} ${path}`;
  const rawBody = await requestBodyText(input, init);

  if (method === "GET" && path === "/api/account") {
    report(key, "mapped");
    return Promise.resolve(accountStatus());
  }
  if (path === "/api/account/stream" || path === "/api/account/sign-in/events") {
    report(`${method} ${path}`, "mapped");
    return Promise.resolve(sse("signed_in", { state: "signed_in" }));
  }
  if (method === "POST" && path === "/api/account/logout") {
    report(key, "mapped");
    return Promise.resolve(json(200, { signed_in: false }));
  }
  if (method === "GET" && path === "/api/computers") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapComputers(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/agent-instances") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapInstances(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/profiles") {
    // The fleet's one permanent profile — their launcher's gate.
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapProfiles(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/profiles/selection") {
    // No profile selections — the shell's own default applies.
    report(key, "mapped");
    return Promise.resolve(json(200, []));
  }
  if (method === "GET" && path === "/api/onboarding") {
    // The desktop app ships onboarded: no first-run wizard in the way.
    report(key, "mapped");
    return Promise.resolve(json(200, { onboarding: { completed: true, completed_at: nowIso() } }));
  }
  if (method === "GET" && path === "/api/workspaces") {
    // One workspace: the room. Sessions/agents organize under it.
    report(key, "mapped");
    const now = nowIso();
    return Promise.resolve(
      json(200, {
        workspaces: [
          {
            id: "drover",
            name: "drover",
            root_dir: "/",
            add_dirs: [],
            created_at: now,
            updated_at: now,
          },
        ],
      }),
    );
  }

  // The focused-desk doors (slice 23): their chrome polls these on every
  // boot now that the desk is focused — the registry said so before the
  // mapping did. The {ws} label is theirs; the answers are the fleet's.
  const wsDetail = /^\/api\/workspaces\/([^/]+)$/.exec(path);
  if (wsDetail && method === "GET") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, workspaceDetailOf(s)) : errorPayload(503, "drover: no snapshot"),
    );
  }
  const wsFolders = /^\/api\/workspaces\/([^/]+)\/session-folders$/.exec(path);
  if (wsFolders && method === "GET") {
    // The fleet's dialog index is flat — no folders exist to order.
    report(key, "mapped");
    return Promise.resolve(json(200, { folders: [] }));
  }
  const wsWorktrees = /^\/api\/workspaces\/([^/]+)\/worktrees$/.exec(path);
  if (wsWorktrees && method === "GET") {
    // The desk is the fleet — no repository is indexed. Their launcher
    // reads repo truth for its "where it opens" groups; the honest word
    // rides their own diagnostic field, not a fake repo.
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        discovered: [],
        repo: {
          git_available: false,
          git_backed: false,
          diagnostic: "drover: the desk is the fleet — no repository is indexed",
        },
        worktrees: [],
      }),
    );
  }
  const wsInputRequests = /^\/api\/workspaces\/([^/]+)\/terminals\/input-requests$/.exec(path);
  if (wsInputRequests && method === "GET") {
    // The fleet has no structured input queue — a pane waiting on you is
    // instances.needs_attention and a loop-request gate, not this shape.
    report(key, "mapped");
    return Promise.resolve(json(200, { pending: [], resolved: [] }));
  }
  if (method === "GET" && path === "/api/agents/catalog") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapAgentCatalog(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/settings/update") {
    // The app updates are drover's business (the owner releases) — the
    // shell's update sheet stays quiet.
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        aggregate: "up-to-date",
        app: null,
        operation: null,
        runtime: {
          checked_at: BOOTED_AT,
          current_version: "0.3.1",
          daemon_restarted: false,
          install_method: "direct-binary",
        },
      }),
    );
  }
  if (method === "GET" && path === "/api/status/identity") {
    // The daemon identity poll: the app process is the peer.
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        daemon: {
          http_host: "drover",
          http_port: 0,
          pid: 0,
          readiness: null,
          started_at: BOOTED_AT,
          user_home_dir: "/",
          version: "0.3.1",
        },
        schema_version: "v1",
      }),
    );
  }
  if (method === "GET" && path === "/api/settings/shell") {
    // The shell settings section: compozy's defaults, nothing drover
    // overrides yet (their appearance/sessions payloads stay unset).
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        config: { appearance: null, sessions: {} },
        legacy_scope: { explicit: false, revision: 0, value: "all-workspaces" },
        scope: "user",
        available_scopes: ["user"],
        section: "general",
      }),
    );
  }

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
  // The providers catalog (0.6 slice 20): the fleet's model truth from
  // the app's memory — per-host rows in their words. The write doors
  // (PUT/DELETE/enabled) stay unmapped on purpose: keys live in each
  // host's own auth.json, and a lying 200 would pretend a save that
  // never happened (the PATCH rule).
  if (method === "GET" && path === "/api/settings/providers") {
    report(key, "mapped");
    return providerCatalog().then((catalog) =>
      catalog
        ? json(200, providersCollectionOf(catalog))
        : errorPayload(503, "drover: no catalog"),
    );
  }
  const providerDetail = /^\/api\/settings\/providers\/([^/]+)$/.exec(path);
  if (providerDetail && method === "GET") {
    const name = decodeURIComponent(providerDetail[1] ?? "");
    report(key, "mapped");
    return providerCatalog().then((catalog) => {
      if (!catalog) return errorPayload(503, "drover: no catalog");
      const detail = providerDetailOf(catalog, name);
      return detail
        ? json(200, detail)
        : json(404, { error: `Provider not found: ${name}` });
    });
  }
  if (method === "GET" && path === "/api/settings/window-manager") {
    report(key, "mapped");
    return Promise.resolve(settingsWindowManagerSection());
  }

  // The provider-usage doors (0.6 slice 16): the fleet meters no tokens.
  // The envelope says so (their own math hides the tray), an explicit
  // refresh asks for a collector that does not exist (their 409 word), a
  // filtered read names a row that does not exist (their 404 word), an
  // unknown profile is their nested 404, and the settings section is
  // their fixture shape with the toggle off.
  if (method === "GET" && path === "/api/provider-usage") {
    report(key, "mapped");
    const asked = query.get("profile") ?? "";
    return Promise.resolve(
      usageProfileKnown(asked)
        ? json(200, providerUsageEnvelopeOf(asked))
        : providerUsageProfileMissing(asked.trim()),
    );
  }
  const usageProvider = /^\/api\/provider-usage\/providers\/([^/]+)$/.exec(path);
  if (usageProvider && method === "GET") {
    report(key, "mapped");
    return Promise.resolve(providerUsageProviderMissing(decodeURIComponent(usageProvider[1] ?? "")));
  }
  if (method === "POST" && path === "/api/provider-usage/refresh") {
    report(key, "mapped");
    return Promise.resolve(providerUsageDisabled());
  }
  if (method === "GET" && path === "/api/settings/provider-usage") {
    report(key, "mapped");
    return Promise.resolve(settingsProviderUsageSection());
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

  if (method === "GET" && path === "/api/sessions") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapSessions(s, query) : errorPayload(503, "drover: no snapshot"),
    );
  }
  if (method === "GET" && path === "/api/sessions/facets") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapSessionFacets(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/sessions/attention-summary") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapAttentionSummary(s) : errorPayload(503, "drover: no snapshot")));
  }

  // The session page's reads (0.6 slice 17): the detail, the by-id
  // ownership proof, the owner projection, and the transcript — the
  // catalog row's own words, nothing invented. The live-tail stream
  // (…/stream?frames=transcript) stays unmapped this slice: a native
  // EventSource that fails honestly keeps their fallback poll beat.
  const wsSessionDetail = /^\/api\/workspaces\/([^/]+)\/sessions\/([^/]+)$/.exec(path);
  if (wsSessionDetail && method === "GET") {
    const sid = decodeURIComponent(wsSessionDetail[2] ?? "");
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapSessionDetail(s, decodeURIComponent(wsSessionDetail[1] ?? ""), sid) : errorPayload(503, "drover: no snapshot"),
    );
  }
  const sessionById = /^\/api\/sessions\/([^/]+)$/.exec(path);
  const SESSION_BY_ID_RESERVED = new Set(["catalog-stream", "facets", "attention-summary"]);
  if (sessionById && method === "GET" && !SESSION_BY_ID_RESERVED.has(sessionById[1] ?? "")) {
    const sid = decodeURIComponent(sessionById[1] ?? "");
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapSessionById(s, sid) : errorPayload(503, "drover: no snapshot"),
    );
  }
  const sessionOwner = /^\/api\/sessions\/([^/]+)\/owner$/.exec(path);
  if (sessionOwner && method === "GET") {
    const sid = decodeURIComponent(sessionOwner[1] ?? "");
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapSessionOwner(s, sid) : errorPayload(503, "drover: no snapshot"),
    );
  }
  const sessionTranscript =
    /^\/api\/(?:workspaces\/[^/]+\/)?sessions\/([^/]+)\/transcript$/.exec(path);
  if (sessionTranscript && method === "GET") {
    report(key, "mapped");
    return Promise.resolve(json(200, sessionTranscriptOf(query)));
  }

  // The session page's verbs (0.6 slice 18): their composer send and
  // stop. The send queues the host's dialog as an autonomous task —
  // the console's resume door (`dialog_resume`); the stop cancels that
  // task (`dialog_cancel` → TaskCancel). Their guards get honest words:
  // unknown dialog 404 (their session_not_found), textless send 400
  // (the core's own refusal word), attachments 400 (no road across the
  // bridge), view-only and send-only hosts 409 (refused BEFORE the
  // wire — the resume door's own guard class).
  const sessionPrompt = /^\/api\/workspaces\/([^/]+)\/sessions\/([^/]+)\/prompt$/.exec(path);
  if (sessionPrompt && method === "POST") {
    const sid = decodeURIComponent(sessionPrompt[2] ?? "");
    const t = tauri();
    if (!t) return Promise.resolve(errorPayload(503, "drover: no shell"));
    const body = parseBody(rawBody) ?? {};
    const idem = typeof body.idempotency_key === "string" ? body.idempotency_key : "";
    const mid = typeof body.message_id === "string" ? body.message_id : "";
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      const found = findDialog(s, sid);
      if (!found) {
        return json(404, {
          error: { code: "session_not_found", message: `drover: no dialog ${sid}` },
        });
      }
      // Replay honesty: their client retries a lost answer with the SAME
      // idempotency key expecting the daemon's replayed word — a second
      // dispatch would be a second task and a lie about it. Same key =
      // the same queued task, replayed:true, no second invoke.
      const seen = dialogTaskOf(sid);
      if (seen && idem !== "" && seen.key === idem) {
        report(key, "mapped");
        return json(202, queuedPromptEnvelopeOf(idem, mid, seen.task, true));
      }
      if (Array.isArray(body.attachments) && body.attachments.length > 0) {
        return json(400, {
          error: {
            code: "attachments_unsupported",
            message:
              "drover: the fleet's dialog resume carries text only — attachments have no road across the bridge",
          },
        });
      }
      const text = promptTextOf(body);
      if (text.trim() === "") {
        return json(400, {
          error: {
            code: "invalid_prompt",
            message: "drover: prompt is empty — what should the host continue with?",
          },
        });
      }
      if (found.dialog.view_only) {
        return json(409, {
          error: {
            code: "session_view_only",
            message: `drover: dialog ${sid} is view-only — its provider cannot continue it non-interactively`,
          },
        });
      }
      const hostAgent = s.agents.find((a) => a.name === found.agentName);
      if (hostAgent?.send_only) {
        return json(409, {
          error: {
            code: "dialog_send_only",
            message: `drover: ${found.agentName} is send-only (it runs nothing)`,
          },
        });
      }
      return t.core
        .invoke("dialog_resume", {
          agent: found.agentName,
          provider: found.dialog.provider,
          id: sid,
          prompt: text,
        })
        .then((task) => {
          const taskId = typeof task === "string" ? task : "";
          if (taskId === "") {
            return errorPayload(503, "drover: dialog resume answered no task id");
          }
          rememberDialogTask(sid, idem, taskId, text);
          report(key, "mapped");
          return json(202, queuedPromptEnvelopeOf(idem, mid, taskId, false));
        })
        .catch((e) =>
          errorPayload(503, `drover: dialog resume failed: ${e instanceof Error ? e.message : String(e)}`)
        );
    });
  }
  const sessionPromptCancel =
    /^\/api\/workspaces\/([^/]+)\/sessions\/([^/]+)\/prompt\/cancel$/.exec(path);
  if (sessionPromptCancel && method === "POST") {
    const sid = decodeURIComponent(sessionPromptCancel[2] ?? "");
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      const found = findDialog(s, sid);
      if (!found) {
        return json(404, {
          error: { code: "session_not_found", message: `drover: no dialog ${sid}` },
        });
      }
      const seen = dialogTaskOf(sid);
      const t = tauri();
      if (!t) return Promise.resolve(errorPayload(503, "drover: no shell"));
      if (!seen) {
        // Their own verdict for a stop with nothing in flight
        // (US-009.EC-2): this app never sent a prompt for this dialog —
        // the fleet says so instead of cancelling a turn it cannot see.
        report(key, "mapped");
        return json(200, { outcome: "nothing-in-flight", session_id: sid });
      }
      return t.core
        .invoke("dialog_cancel", { agent: found.agentName, task: seen.task })
        .then(() => {
          // The task is stopped — a second stop honestly finds nothing.
          dialogTasks.delete(sid);
          report(key, "mapped");
          return json(200, { outcome: "canceled", session_id: sid });
        })
        .catch((e) =>
          errorPayload(503, `drover: dialog stop failed: ${e instanceof Error ? e.message : String(e)}`)
        );
    });
  }

  // The queue strip (0.6 slice 19): their pending-input doors. The
  // fleet holds NO send-queue of its own — a composer send is handed to
  // the host at once (SessionResume → TaskQueued) — so the strip's
  // whole truth is ONE row, status "dispatching" (handed off, no
  // completion news), answered from the app's own memory: a POLL reads
  // no wire (the 676 rule — a quiet fleet must not burn polls). Their
  // per-entry verbs meet the fleet's one state: a dispatched entry is
  // never replaceable nor queue-cancellable (their own entry_dispatching
  // refusal — the stop door above is the way to end it), and steer IS
  // the fleet's word for injecting a line into the running turn
  // (TaskInput — the line goes into the task's stdin NOW).
  const sessionQueue = /^\/api\/workspaces\/([^/]+)\/sessions\/([^/]+)\/prompt\/queue$/.exec(path);
  const sessionQueueEntry =
    /^\/api\/workspaces\/([^/]+)\/sessions\/([^/]+)\/prompt\/queue\/([^/]+)(\/steer)?$/.exec(path);
  if (sessionQueue && method === "GET") {
    const sid = decodeURIComponent(sessionQueue[2] ?? "");
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      if (!findDialog(s, sid)) {
        return json(404, {
          error: { code: "session_not_found", message: `drover: no dialog ${sid}` },
        });
      }
      const seen = dialogTaskOf(sid);
      const rows = seen && !seen.closed ? [sessionInputRowOf(seen, sid)] : [];
      report(key, "mapped");
      return json(200, { inputs: rows });
    });
  }
  if (sessionQueue && method === "DELETE") {
    const sid = decodeURIComponent(sessionQueue[2] ?? "");
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      if (!findDialog(s, sid)) {
        return json(404, {
          error: { code: "session_not_found", message: `drover: no dialog ${sid}` },
        });
      }
      const seen = dialogTaskOf(sid);
      const rows = seen && !seen.closed ? [sessionInputRowOf(seen, sid)] : [];
      // The one entry is already dispatching — their ADR-003 word: a
      // dispatched row is never canceled implicitly, the cache keeps
      // exactly what survived (which is: it).
      report(key, "mapped");
      return json(200, { cleared_count: 0, inputs: rows, queue_generation: 0 });
    });
  }
  if (sessionQueueEntry) {
    const sid = decodeURIComponent(sessionQueueEntry[2] ?? "");
    const entryId = decodeURIComponent(sessionQueueEntry[3] ?? "");
    const steerSuffix = sessionQueueEntry[4] === "/steer";
    // The queue-entry verbs' refusals speak their daemon's own flat
    // words (their queue stories pin them): 404 `{error: "Queued input
    // not found: <id>"}`, 409 `{code: "entry_dispatching", error:
    // "queued input is already dispatching"}`.
    const notFound = () =>
      json(404, { error: `Queued input not found: ${entryId}` });
    const dispatching = () =>
      json(409, {
        code: "entry_dispatching",
        error: "queued input is already dispatching",
      });
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      const found = findDialog(s, sid);
      if (!found) {
        return json(404, {
          error: { code: "session_not_found", message: `drover: no dialog ${sid}` },
        });
      }
      const seen = dialogTaskOf(sid);
      const live = seen !== null && !seen.closed;
      if (steerSuffix && method === "POST") {
        // Steer: their "promote queued input to steering" is the
        // fleet's TaskInput — a line into the running task's stdin.
        const body = parseBody(rawBody) ?? {};
        const idem = typeof body.idempotency_key === "string" ? body.idempotency_key : "";
        const mid = typeof body.message_id === "string" ? body.message_id : "";
        if (!live || seen!.task !== entryId) return Promise.resolve(notFound());
        // Their steer body carries the line at the top level (`text`);
        // the composer's message shape stays the fallback.
        const text =
          typeof body.text === "string" && body.text !== "" ? body.text : promptTextOf(body);
        if (text.trim() === "") {
          return json(400, {
            error: {
              code: "invalid_prompt",
              message: "drover: steer text is empty — what should the running task hear?",
            },
          });
        }
        const hostAgent = s.agents.find((a) => a.name === found.agentName);
        if (hostAgent?.send_only) {
          return json(409, {
            error: {
              code: "dialog_send_only",
              message: `drover: ${found.agentName} is send-only (it runs nothing)`,
            },
          });
        }
        return tauri()!
          .core.invoke("dialog_steer", {
            agent: found.agentName,
            task: seen!.task,
            text,
          })
          .then(() => {
            // The line went in NOW — the entry's journey is closed.
            seen!.closed = true;
            report(key, "mapped");
            return json(200, {
              prompt: {
                delivery: "after_turn",
                disposition: "steering",
                idempotency_key: idem,
                message_id: mid,
                queue_entry_id: entryId,
                queue_position: 0,
                replayed: false,
                status: "steering",
                steer_delivery: "injected",
              },
            });
          })
          .catch((e) =>
            errorPayload(503, `drover: dialog steer failed: ${e instanceof Error ? e.message : String(e)}`)
          );
      }
      // Replace / remove a queued entry: the fleet's one entry is
      // already dispatching — their own refusal word; anything else is
      // honestly not found.
      if (method === "PUT" || method === "DELETE") {
        if (live && seen!.task === entryId) {
          report(key, "mapped");
          return Promise.resolve(dispatching());
        }
        report(key, "mapped");
        return Promise.resolve(notFound());
      }
      return Promise.resolve(errorPayload(503, `drover: ${method} on the queue entry is not mapped yet`));
    });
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
  if (method === "GET" && path === "/api/agents") {
    report(key, "mapped");
    return Promise.resolve(emptyAgents());
  }
  if (method === "GET" && path === "/api/workspace-folders") {
    report(key, "mapped");
    return Promise.resolve(emptyWorkspaceFolders());
  }
  if (method === "GET" && path === "/api/cmd-palette/commands") {
    report(key, "mapped");
    return snapshot().then((s) => paletteCatalogOf(s));
  }

  // ---- the model catalog (0.9): the fleet's provider rows ARE the ----
  // ---- catalog their New agent picker eats. ----
  // Unmapped, the picker answered 503 twice per open and the form said
  // «No providers are configured for this scope» while the fleet had six
  // scanned rows (found live). One catalog row (provider × host) speaks
  // its `provider/…` lines as model entries; the auth slot is the
  // availability word — an unauthenticated row stays VISIBLE and
  // disabled (their picker's own needs-auth pattern), never hidden.
  // The provider id is the row's own `provider@host` (the
  // settings/providers mapping's id — 694).
  if (method === "GET" && path === "/api/model-catalog/models") {
    report(key, "mapped");
    return fleetCatalogRows().then((rows) => json(200, { models: fleetModelEntries(rows) }));
  }
  if (method === "GET" && path === "/api/model-catalog/sources/status") {
    report(key, "mapped");
    return fleetCatalogRows().then((rows) => json(200, { sources: fleetModelSources(rows) }));
  }
  // The invoke door: their palette's ⏎ on a fleet command — the bridge
  // executes through the app's own guarded tauri doors (never its own
  // wire). The id arrives percent-encoded.
  const palInvoke = /^\/api\/cmd-palette\/commands\/([^/]+)\/invoke$/.exec(path);
  if (palInvoke && method === "POST") {
    report(key, "mapped");
    const id = decodeURIComponent(palInvoke[1] ?? "");
    const body = parseBody(rawBody) ?? {};
    const args = (body["args"] ?? {}) as Record<string, unknown>;
    return snapshot().then((s) => paletteInvokeOf(id, args, s));
  }

  // The window-manager routes: /api/workspaces/{id}/window-manager[...].
  // The workspace id is echoed back wherever the wire names one — their
  // shell may bind "global" or any id it resolved, the fleet has one truth.
  const wm = /^\/api\/workspaces\/([^/]+)\/window-manager(\/[a-z-]+)?$/.exec(path);
  if (wm) {
    const wsId = decodeURIComponent(wm[1] ?? "");
    const suffix = wm[2] ?? "";
    if (suffix === "" && method === "GET") {
      report(key, "mapped");
      return Promise.resolve(mapWindowManagerSnapshot(wsId));
    }
    if (suffix === "/layout" && method === "PUT") {
      report(key, "mapped");
      const body = parseBody(rawBody);
      const expected = typeof body?.expected_revision === "number" ? body.expected_revision : null;
      return Promise.resolve(mapWindowManagerLayoutApply(wsId, expected));
    }
    if (suffix === "/clients" && method === "POST") {
      report(key, "mapped");
      const body = parseBody(rawBody);
      const clientId = typeof body?.client_id === "string" ? body.client_id : "";
      const kind = typeof body?.kind === "string" ? body.kind : "browser";
      if (clientId.trim() === "") {
        // Their enum word (400 "Invalid window workspace binding"): a
        // refusal their chrome cannot recognize is noise, not a word.
        return Promise.resolve(wmError(400, "window_binding_invalid", wsId, {}));
      }
      return Promise.resolve(mapWindowManagerRegister(wsId, clientId.trim(), kind));
    }
    if (suffix === "/commands" && method === "POST") {
      // #27: the desk executes the window verbs their chrome dispatches
      // (Go menu, dock, session surfaces, tab bar). Their runtime applies
      // the RESULT itself (reconcileWindowManagerSnapshot, runtime-core),
      // so the answer carries the whole post-command snapshot at a new
      // revision; refusals speak their error enum. A 503 here was the
      // source of the "НИ ОДНА кнопка не работает" freeze (their runtime
      // stacked refused commands under its 8 s deadline while every
      // menu queued another).
      report(key, "mapped");
      const parsed = parseBody(rawBody);
      const answer = wmApplyCommand(wsId, parsed);
      // the applied word rides the app's own log — a wave's live proof
      // reads which verb their chrome dispatched and what it cost
      const t = tauri();
      if (t) {
        const word =
          parsed && typeof parsed.command_id === "string" ? parsed.command_id : "unknown";
        void t.core
          .invoke("front_report", { view: "wm", detail: `${word} -> ${answer.status}` })
          .catch(() => {});
      }
      return Promise.resolve(json(answer.status, answer.body));
    }
    if (suffix === "/migration" && method === "POST") {
      report(key, "mapped");
      return Promise.resolve(mapWindowManagerMigration());
    }
  }

  // The terminals: the fleet's pane cache. The aggregate door (the base
  // path, any workspace ids in the query) carries every pane — the fleet
  // is one pool; a workspace-scoped read filters by the pane's host.
  // Sub-paths that are NOT a terminal id (input-requests, journal,
  // recordings, stream) must not be eaten as a lying terminal 404 —
  // they fall through to the honest unmapped line.
  if (method === "GET" && path === "/api/terminals") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapTerminals(s, null) : terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet"),
    );
  }
  const tm = /^\/api\/workspaces\/([^/]+)\/terminals(?:\/([^/]+))?(?:\/(attach-ticket|read))?$/.exec(path);
  const TERMINAL_SUBPATHS = new Set(["input-requests", "journal", "recordings", "stream"]);
  if (tm && !(tm[2] !== undefined && TERMINAL_SUBPATHS.has(tm[2]))) {
    const wsId = decodeURIComponent(tm[1] ?? "");
    const tid = tm[2] ? decodeURIComponent(tm[2]) : null;
    const suffix = tm[3] ?? "";
    if (method === "GET" && tid === null && suffix === "") {
      report(key, "mapped");
      return snapshot().then((s) =>
        s ? mapTerminals(s, wsId) : terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet"),
      );
    }
    if (method === "POST" && tid === null && suffix === "") {
      // Their launcher's "Open a terminal" creates a daemon PTY here.
      // The fleet hosts panes in its agents' tmux — creation belongs to
      // ctrl+p / dispatch, not to this door. The refusal rides THEIR
      // envelope with THEIR code for "no interactive terminal here", so
      // their pill speaks the honest word instead of "invalid response"
      // (their create flow parseTerminalResponse's the body).
      report(key, "mapped");
      return Promise.resolve(
        terminalError(
          503,
          "terminal_interactive_unavailable",
          "the fleet hosts panes in its agents' tmux — ask the host's agent for a new pane",
        ),
      );
    }
    if (method === "GET" && tid !== null && suffix === "") {
      report(key, "mapped");
      return snapshot().then((s) => {
        if (!s)
          return terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet");
        const row = terminalRows(s).find((r) => r.id === tid);
        return row
          ? json(200, { terminal: row })
          : json(404, { error: { code: "terminal_not_found", message: `drover: no pane ${tid}` } });
      });
    }
    if (method === "POST" && tid !== null && suffix === "attach-ticket") {
      // The pass names no server — the socket is the app's own event bus.
      report(key, "mapped");
      return Promise.resolve(
        json(200, { ticket: `tok-${tid}`, expires_at: iso(Date.now() + 3_600_000) }),
      );
    }
    if (method === "GET" && tid !== null && suffix === "read") {
      // The retained-output read (terminal-window-body: an exited pane
      // that has not streamed re-reads its tail before painting). view=tail
      // is the one their UI sends; the answer is the console's scrolled
      // read — a capture replaces, so truncated is the honest word, and a
      // snapshot read is not busy. Their schema is a strictObject: these
      // five keys and no others.
      const view = query.get("view") ?? "";
      if (view !== "tail") {
        report(`${key} view=${view || "?"}`, "unmapped");
        return Promise.resolve(
          terminalError(503, "journal_unavailable", `drover: terminal read serves the tail view only (got ${view || "?"})`),
        );
      }
      report(key, "mapped");
      return snapshot().then(async (s) => {
        if (!s)
          return terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet");
        const known = terminalRows(s).some((r) => r.id === tid);
        if (!known) {
          return json(404, { error: { code: "terminal_not_found", message: `drover: no pane ${tid}` } });
        }
        try {
          const text = (await tauri()?.core.invoke("pane_scrollback", {
            target: tid,
            history: 500,
          })) as unknown;
          return json(200, {
            busy: false,
            content: typeof text === "string" ? text : "",
            seq: "0",
            truncated: true,
            untrusted: false,
          });
        } catch {
          // The pane's screen is unreachable right now — an honest empty
          // tail (the wire shape holds; their window paints nothing).
          return json(200, { busy: false, content: "", seq: "0", truncated: true, untrusted: false });
        }
      });
    }
  }

  // The fetch-SSE doors stay UNMAPPED on purpose: our bridge is
  // pull-based (every fetch re-invokes state()), and a live-but-silent
  // stream would make their front believe the read is push-covered and
  // SLOW its polling. The catalog streams are NOT these doors — they
  // ride WebSocketEventSource (transport "websocket"), and the WS shim
  // serves the terminal catalog (slice 7) and the session catalog (this
  // slice) off the app's own event bus, just as the EventSource shim
  // serves the computers/account doors and the dashboard's journal
  // stream (slice 11). The session's send/stop/queue verbs are fetch
  // doors and live above (slices 18–19); the SSE transcript stream
  // stays for a later chunk.

  // Everything else: the registry line + the wire's own error shape.
  // Their views render their own honest "unavailable" states — which is
  // exactly the evidence the next mapping chunk needs.
  report(key, "unmapped");
  return Promise.resolve(errorPayload(503, `drover: ${path} is not mapped yet`));
}

// ---- the desk focus (709): the palette's last mile. ----
// Their active-workspace store binds every tool invoke to the FOCUSED
// project: `workspaceId === null` refuses before the wire ("This project
// is still connecting…" — found live: ctrl+k → "scan" → Enter toasted the
// refusal while the bridge's invoke door stood ready and silent). Their
// default destination is All projects + User, and the fleet app has
// exactly ONE desk — so the honest default is the desk itself, focused.
// The seed writes THEIR persisted envelope (key compozy:active-workspace:v4,
// their v2 schema, the exact fields their PersistedActiveWorkspace picks)
// ONLY while no project was ever selected (selectedWorkspaceId null — the
// untouched default, read live off this machine): after any pick — theirs
// or ours — the envelope is the operator's and we never write again. Their
// store hydrates synchronously before any bridge code runs, so a fresh
// profile sees the focused desk from its SECOND boot.
export const ACTIVE_WORKSPACE_KEY = "compozy:active-workspace:v4";

/** Their persisted envelope, verbatim shape: `{ context, version: 2 }`. */
export function deskFocusEnvelope(deskId: string): string {
  return JSON.stringify({
    context: {
      breadthMode: "focused",
      focus: { kind: "project", workspaceId: deskId },
      selectedWorkspaceId: deskId,
      worktreeByScope: {},
      worktreePartitionByScope: {},
      legacySessionsScopeApplied: null,
    },
    version: 2,
  });
}

/**
 * Focuses the desk on first contact. Returns whether it wrote; a corrupt
 * envelope is left alone (their migration owns repair), a picked project
 * is never overridden.
 */
export function seedDeskFocus(
  storage: Pick<Storage, "getItem" | "setItem"> | null,
  deskId: string = SESSION_WORKSPACE_ID
): boolean {
  if (storage === null) return false;
  try {
    const raw = storage.getItem(ACTIVE_WORKSPACE_KEY);
    if (raw !== null) {
      const stored = JSON.parse(raw) as { context?: { selectedWorkspaceId?: unknown } };
      if (stored?.context?.selectedWorkspaceId != null) return false;
    }
    storage.setItem(ACTIVE_WORKSPACE_KEY, deskFocusEnvelope(deskId));
    return true;
  } catch {
    return false;
  }
}

// The error eye (wave 760, the #22 class): their shell swallows render
// crashes behind its error boundary ("The route stopped before CompozyOS
// could render this screen") — a dead surface with no words anywhere.
// The eye is the honest instrument: any uncaught error or rejection rides
// the app's own log, so a wave reads WHY a surface died. First stack line
// only — the message is the news, the noise is not.
export function installErrorEye(): void {
  if (typeof window === "undefined") return;
  const eye = (kind: string, detail: unknown): void => {
    const t = tauri();
    if (!t) return;
    let word = "";
    if (detail instanceof Error) {
      const lines = (detail.stack ?? "").split("\n").slice(1, 7).map((line) => line.trim());
      word = `${detail.message} ||| ${lines.join(" ||| ")}`;
    } else if (typeof detail === "string") {
      word = detail;
    } else {
      try {
        word = JSON.stringify(detail);
      } catch {
        word = String(detail);
      }
    }
    void t.core.invoke("front_report", { view: "eye", detail: `${kind} ${word.slice(0, 400)}` }).catch(() => {});
  };
  window.addEventListener("error", (event) => eye("error", event.error ?? event.message));
  window.addEventListener("unhandledrejection", (event) => eye("rejection", event.reason));
  // React's boundary catches render throws BEFORE they reach window error —
  // console.error is the channel they do travel by. Report each distinct
  // first-line once: a boundary retry loop must not flood the log.
  const seen = new Set<string>();
  const originalError = console.error.bind(console);
  console.error = (...parts: unknown[]): void => {
    const word = parts
      .map((part) =>
        part instanceof Error
          ? `${part.message} ||| ${(part.stack ?? "").split("\n").slice(1, 4).join(" ||| ")}`
          : typeof part === "string"
            ? part
            : ""
      )
      .filter(Boolean)
      .join(" ||| ")
      .slice(0, 900);
    if (word !== "" && !seen.has(word)) {
      seen.add(word);
      eye("console", word);
    }
    originalError(...parts);
  };
}

// External links (#28): their chrome leaves the app with plain
// `<a target="_blank">` anchors, and a webview is not a browser — the
// click landed and died in honest silence (wave 761: 0 eye, no window).
// The seam answers: the bridge intercepts the anchor's click (capture
// phase, before their layer sees a default it does not have) and hands
// the URL to the container's browser door (`open_external`), so the
// link opens in the SYSTEM browser — their components untouched, this
// file stays the whole footprint.
/** The absolute http(s) URL behind an anchor href, or null when the
 * click does not leave the app — routes, tauri://, junk: all theirs. */
export function externalHref(raw: string | null): string | null {
  if (raw === null) return null;
  const candidate = raw.trim();
  if (!/^https?:\/\//i.test(candidate)) return null;
  try {
    const url = new URL(candidate);
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    return url.toString();
  } catch {
    return null;
  }
}

export function installExternalLinks(): void {
  if (typeof document === "undefined") return;
  const leave = (target: EventTarget | null, ev: Event): void => {
    // Duck-typed on purpose: the closest <a href> around whatever was
    // hit (the ↗ svg inside their MenubarItem counts as the row).
    const el = target as { closest?: (sel: string) => { getAttribute: (n: string) => string | null } | null } | null;
    const anchor = el?.closest?.("a[href]") ?? null;
    if (anchor === null) return;
    const url = externalHref(anchor.getAttribute("href"));
    if (url === null) return; // their routes and relative hops stay theirs
    ev.preventDefault();
    const t = tauri();
    if (!t) return; // plain-browser dev: the browser owns target=_blank
    void t.core
      .invoke("open_external", { url })
      .then(() =>
        t.core
          .invoke("front_report", { view: "link", detail: `open ${url}` })
          .catch(() => {}),
      )
      .catch((err: unknown) =>
        t.core
          .invoke("front_report", { view: "link", detail: `refused ${url}: ${String(err)}` })
          .catch(() => {}),
      );
  };
  document.addEventListener("click", (ev) => leave(ev.target, ev), true);
  // Middle-click on a source row is still "leaves the app".
  document.addEventListener(
    "auxclick",
    (ev) => {
      if (ev.button === 1) leave(ev.target, ev);
    },
    true,
  );
}


export function installDroverBridge(): void {
  if (!tauri()) return; // plain-browser dev keeps the proxy target rule
  globalThis.fetch = droverFetch as typeof globalThis.fetch;
  installTerminalSocket();
  installEventSourceShim();
  installErrorEye();
  installExternalLinks();
  void tauri()!.core
    .invoke("front_report", { view: "bridge", detail: "installed — the transport is drover's (s22)" })
    .catch(() => {});
}
