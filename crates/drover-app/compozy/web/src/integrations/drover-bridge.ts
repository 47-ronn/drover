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
  }>;
};

type Tauri = {
  core: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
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

function mapComputers(snap: Snapshot): Response {
  const now = nowIso();
  return json(200, {
    computers: snap.agents.map((a) => ({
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
    })),
    local: { load_balancing: false, load_balancing_weight: 1, run_agents: true },
  });
}

// agent-instances ← the fleet's truth: an instance per capable host;
// activity speaks the panes' own words, needs_attention is the fleet
// saying a human is wanted (a NEEDS YOU workflow aimed at the host or
// a pane waiting on input). The workflow runs live on the board — the
// instance list stays a fleet summary.
function mapInstances(snap: Snapshot): Response {
  const now = nowIso();
  const instances = snap.agents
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
  return json(200, {
    instances,
    active_count: instances.length,
    max_active_instances: Math.max(instances.length, 1),
    next_cursor: "",
    peers: [],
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

// ---- the window-manager layer (0.6 chunk 3): the OS shell's desks. ----
// Their shell asks four questions on boot and on every change: "what does
// the workspace look like" (GET snapshot), "save this layout" (PUT
// layout), "who am I here" (POST clients), "is there an upgrade pending"
// (POST migration). The fleet has no web windows — the honest layout is
// ONE EMPTY DESK (their schema allows exactly that: tabs [], active_tab_id
// "", windows {}), and a save advances the revision so their optimistic
// cache and ours agree. A save against a stale revision is refused the way
// their daemon refuses it (window_manager_revision_conflict), because the
// bridge IS the daemon as far as the wire is concerned.

// The layout store: one integer. It advances only when a save is accepted.
let wmRevision = 0;

export function windowManagerRevision(): number {
  return wmRevision;
}

const WM_DESKTOP_ID = "desk";

export function mapWindowManagerSnapshot(workspaceId: string): Response {
  return json(200, {
    version: 6,
    workspace_id: workspaceId,
    revision: wmRevision,
    desktops: [
      {
        id: WM_DESKTOP_ID,
        name: "drover",
        order: 0,
        tabs: [],
        active_tab_id: "",
      },
    ],
    windows: {},
    closed_entry_count: 0,
    overrides: {},
    migration: null,
    updated_at: nowIso(),
  });
}

function wmError(status: number, code: string, workspaceId: string, extra: Record<string, unknown>): Response {
  return json(status, { error: code.replace(/_/g, " "), code, workspace_id: workspaceId, ...extra });
}

function parseBody(init: RequestInit | undefined): Record<string, unknown> | null {
  try {
    const raw = init?.body;
    if (typeof raw !== "string" || raw === "") return null;
    const parsed = JSON.parse(raw) as unknown;
    if (parsed === null || typeof parsed !== "object") return null;
    return parsed as Record<string, unknown>;
  } catch {
    return null;
  }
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

export function mapWindowManagerRegister(
  workspaceId: string,
  clientId: string,
  kind: string
): Response {
  const shell = kind === "shell";
  return json(200, {
    workspace_id: workspaceId,
    client_id: clientId,
    kind: shell ? "shell" : "browser",
    presentation_revision: 1,
    context_revision: 1,
    active_desktop_id: WM_DESKTOP_ID,
    focus_order: [],
    active_tab: {},
    palette_context: {
      window_focused: false,
      window_in_split: false,
      desktop_window_count: 0,
      scope_global: true,
      shell_desktop: shell,
      workspace_trusted: true,
    },
    connected_at: nowIso(),
    global_shortcuts: [],
    attachment_token: `tok-${clientId}`,
  });
}

export function mapWindowManagerMigration(): Response {
  // Nothing to migrate: the fleet's layout has no pre-tab history.
  return json(200, { state: "completed", acknowledged: true, summary: null, error: null });
}

const nativeFetch = globalThis.fetch.bind(globalThis);

export function droverFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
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
      const body = parseBody(init);
      const expected = typeof body?.expected_revision === "number" ? body.expected_revision : null;
      return Promise.resolve(mapWindowManagerLayoutApply(wsId, expected));
    }
    if (suffix === "/clients" && method === "POST") {
      report(key, "mapped");
      const body = parseBody(init);
      const clientId = typeof body?.client_id === "string" ? body.client_id : "";
      const kind = typeof body?.kind === "string" ? body.kind : "browser";
      if (clientId.trim() === "") {
        return Promise.resolve(wmError(400, "client_id_required", wsId, {}));
      }
      return Promise.resolve(mapWindowManagerRegister(wsId, clientId.trim(), kind));
    }
    if (suffix === "/migration" && method === "POST") {
      report(key, "mapped");
      return Promise.resolve(mapWindowManagerMigration());
    }
  }

  // The catalog SSE stays UNMAPPED on purpose: our bridge is pull-based
  // (every fetch re-invokes state()), and a live-but-silent stream would
  // make their front believe the catalog is push-covered and SLOW its
  // polling. Uncovered, their stream hook keeps the honest refetch beat.
  // Same for the per-session action doors (prompt/stop/stream) — later
  // chunks ride the terminal/WS work.

  // Everything else: the registry line + the wire's own error shape.
  // Their views render their own honest "unavailable" states — which is
  // exactly the evidence the next mapping chunk needs.
  report(key, "unmapped");
  return Promise.resolve(errorPayload(503, `drover: ${path} is not mapped yet`));
}

export function installDroverBridge(): void {
  if (!tauri()) return; // plain-browser dev keeps the proxy target rule
  globalThis.fetch = droverFetch as typeof globalThis.fetch;
  void tauri()!.core
    .invoke("front_report", { view: "bridge", detail: "installed — the transport is drover's" })
    .catch(() => {});
}
