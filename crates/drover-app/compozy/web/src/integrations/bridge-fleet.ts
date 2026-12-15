// The fleet's read mappers: computers, instances, the agent catalog, profiles, the honest empties.
// Cut verbatim from drover-bridge.ts (0.11 slice 2). Zero behavior change.
import type { RouteCtx, Snapshot } from "./bridge-core";
import { BOOTED_AT, errorPayload, instanceRows, iso, json, parseBody, report, snapshot, sseFrame, tauri } from "./bridge-core";
import { SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID, sessionDetailOf, sessionRows } from "./bridge-sessions";
import { emptyAgents, emptyWorkspaceFolders } from "./bridge-terminals";


export function computerRows(snap: Snapshot) {
  // The host row's stamps speak the boot word (the 1053 law — the desk's
  // word): the fleet's computers "were added" when this process learned
  // the roster, and the current link began at the boot; a per-call now
  // said "added 0m ago · connected 0m ago" on every refetch (the 678
  // rewind class — their computers view renders formatRelativeLabel
  // from last_connected_at). No link → their nullable word: null (their
  // label falls back to "never").
  const boot = BOOTED_AT;
  return snap.agents.map((a) => ({
    id: a.id,
    name: a.name,
    platform: a.os,
    status: a.send_only ? "offline" : "connected",
    enabled: !a.send_only,
    account_id: "drover",
    added_at: boot,
    last_connected_at: snap.connected ? boot : null,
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

export function mapComputers(snap: Snapshot): Response {
  return json(200, {
    computers: computerRows(snap),
    local: { load_balancing: false, load_balancing_weight: 1, run_agents: true },
  });
}

// ---- the host-sample door (1077): the settings computers page polls
// ---- /api/host/resources every 10 s per machine while open — the desk
// ---- at the plain transport, every capable host under its
// ---- /c/{id}/api label. The fleet meters NO load: no protocol verb
// ---- reads a host's CPU or memory, and their own meter iron rule
// ---- says an unsampled machine reads "Unsampled", never "0%". Their
// ---- schema carries the unmeasured words itself (nullable meters,
// ---- cpu_count their UNSAMPLED 0), and their toHostLoadView nulls a
// ---- null-reading sample — the truth spoken in their vocabulary, one
// ---- fleet answering every transport label (the 1062 law).
export function hostSampleOf(): Record<string, unknown> {
  return {
    cpu_count: 0,
    cpu_util: null,
    mem_available: null,
    mem_total: null,
    sampled_at: BOOTED_AT,
  };
}

// agent-instances ← the fleet's truth: an instance per capable host;
// activity speaks the panes' own words, needs_attention is the fleet
// saying a human is wanted (a NEEDS YOU workflow aimed at the host or
// a pane waiting on input). The workflow runs live on the board — the
// instance list stays a fleet summary. instanceRows is the one mapping
// behind both doors: the REST list and the stream's updated frames.
export function mapInstances(snap: Snapshot): Response {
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
// ---- the model catalog's fleet half (0.9) ----

/** One row of the app's provider catalog (serde-CatalogProvider's shape). */
export type FleetCatalogRow = {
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
export async function fleetCatalogRows(): Promise<FleetCatalogRow[]> {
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

export function fleetModelEntries(rows: FleetCatalogRow[]): Array<Record<string, unknown>> {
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

// Their source-status row (ModelCatalogSourceStatusPayload). The stamps
// are the SCAN stamp (iso(updated_at)) — a word that moves only when a
// real scan happened (the 678 rule): their settings provider card
// renders "refreshed <relative>" from last_success/last_refresh, and a
// per-call now would churn it on every 30 s poll. refresh_state "ready"
// is honest: a row exists only because its host's scan succeeded — a
// failed host is dropped whole by the scan, never a half-word. A named
// provider narrows the rows to its own (their per-provider doors).
// The refresh verb's answer: invoke the app's scan-now command and speak
// the FRESH catalog's source rows (their refresh buttons render
// refreshMutation.data.sources — the memory's old rows would answer a
// refresh with a pre-refresh word). A named provider is checked against
// the memory first: an unknown name is refused with the settings detail
// door's own 404 word BEFORE any wire burn — no scan rides for a ghost.
async function refreshProviderCatalog(provider: string | undefined): Promise<Response> {
  if (provider !== undefined) {
    const memory = await providerCatalog();
    if (!memory) return errorPayload(503, "drover: no catalog");
    const known = (memory.providers ?? []).some((row) => row.name === provider);
    if (!known) return json(404, { error: `Provider not found: ${provider}` });
  }
  const t = tauri();
  if (!t) return errorPayload(503, "drover: no catalog");
  let catalog: Catalog;
  try {
    catalog = (await t.core.invoke("provider_catalog_refresh")) as Catalog;
  } catch {
    return errorPayload(503, "drover: no catalog");
  }
  return json(200, { sources: fleetSourcesOf(catalog, provider) });
}

export function fleetSourcesOf(catalog: Catalog, provider?: string): Array<Record<string, unknown>> {
  const stamp = iso(catalog.updated_at);
  return (catalog.providers ?? [])
    .filter((row) => provider === undefined || row.name === provider)
    .map((row) => ({
      provider_id: row.name,
      source_id: row.host_id,
      source_kind: "opencode",
      refresh_state: "ready",
      priority: 1,
      row_count: row.models.length,
      stale: false,
      last_refresh: stamp,
      last_success: stamp,
    }));
}
export type CatalogRow = {
  name: string; // "provider@host-id" — the row's id, round-trips the detail URL
  provider: string;
  host: string; // the roster's display name
  host_id: string;
  command_available: boolean;
  authenticated: boolean; // the auth slot holds a key
  default_model: string | null; // the host's configured model, when it rides this provider
  models: string[]; // "provider/…" lines, as `opencode models` printed them
};

export type Catalog = {
  updated_at: number;
  providers: CatalogRow[];
};

// The app's catalog memory (invoke "provider_catalog"). Null = no shell —
// the caller answers their honest 503, like the snapshot doors.
export async function providerCatalog(): Promise<Catalog | null> {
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

export function isUsageStreamUrl(url: string): boolean {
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

/** The fleet's read doors: computers, instances, profiles, catalog, providers, usage, honest empties. */
export async function routeFleet(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query, rawBody } = ctx;
  if (method === "GET" && path === "/api/computers") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapComputers(s) : errorPayload(503, "drover: no snapshot")));
  }
  const hostSample = /^(?:\/c\/[^/]+)?\/api\/host\/resources$/.exec(path);
  if (hostSample && method === "GET") {
    report(key, "mapped");
    return Promise.resolve(json(200, hostSampleOf()));
  }
  if (method === "GET" && path === "/api/computers/available") {
    // The account registry of not-yet-added machines: the fleet keeps
    // no cloud registry — every machine the room knows already rides
    // the roster door above. The settings computers page reads this at
    // load, and their 503 classifier calls a refusal "cloud
    // unreachable" — the empty roster is the word that un-lies that
    // banner (nothing is unreachable; there is no cloud at all).
    report(key, "mapped");
    return Promise.resolve(json(200, { computers: [] }));
  }
  if (method === "POST" && path === "/api/computers/placement") {
    // Their deterministic Auto word (their own render: "No computer
    // can run this project."): the fleet holds no least-busy picker —
    // where a dispatch runs is the operator's dst word, aimed by hand.
    report(key, "mapped");
    return Promise.resolve(
      json(409, {
        error: "drover: the fleet holds no auto-picker — the operator aims the dispatch",
        code: "no_eligible_computer",
      }),
    );
  }
  if (method === "GET" && path === "/api/agent-instances") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapInstances(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/remote") {
    // This computer's remote-access daemon (their Computers → This
    // computer section). The fleet runs no such daemon: their own off
    // state is the truth — the switch renders unchecked and their
    // description says remote access is off — and `enabled: false` is
    // the gate that keeps the dependent family (devices, approvals,
    // account stream) silent. Their schema's string slots say "" where
    // their daemon would say an address (the 1058 law); entitlement is
    // their nullable no-plan word.
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        enabled: false,
        computer_id: "",
        control_link: "off",
        listener: "",
        require_device_approval: false,
        direct: { enabled: false },
        cloud_route: { enabled: false, hostname: null, state: "off" },
        entitlement: null,
      }),
    );
  }
  if (method === "PATCH" && path === "/api/remote") {
    // Their "Remote access" switch. The PATCH rule: a written enable
    // would not survive the next read (the door above still says off),
    // so the toggle refuses with the family's word in their message
    // slot (their adapter reads body.error).
    report(key, "mapped");
    return Promise.resolve(
      json(503, {
        error:
          "drover: the fleet runs no remote-access daemon — the next read still says remote access is off",
      }),
    );
  }
  // ---- the instance family (1086): the fleet's instance rows ARE the ----
  // ---- room's discovered hosts (the list door above), and the agent ----
  // ---- detail home reads their sub-doors against exactly that truth. ----
  // The create verb: the detail home's no-places branch renders their
  // Add-a-place flow (AgentAddPlace), whose submit POSTs the collection.
  // The fleet registers no instances — its rows are the hosts the room
  // discovered, and an added instance would not survive the next list
  // (the PATCH rule). Their mutation toasts the body's word verbatim
  // (the 1082 class), so the refusal speaks the registry's own word.
  if (method === "POST" && path === "/api/agent-instances") {
    report(key, "mapped");
    return Promise.resolve(
      json(503, {
        error:
          "drover: the fleet registers no instances — its rows are the hosts the room discovered; an added instance would not survive the next list",
      }),
    );
  }
  // The machine sweep (the 1076 rule) found the hot set on the detail
  // home: the findings poll (GET {id}/reports — their useFindings fires
  // it every 30 s per place; the 1085 handoff's "kind absent → cold"
  // read was wrong — their `places.length > 0` wakes it through the
  // team-fallback scope), the home's MAIN button (POST {id}/ensure-main
  // — "Open session" / "See what it needs" run it because the fleet's
  // rows carry no pinned main session), and the place card's verbs
  // (pause / resume on the card, "Remove from {label}…" in its menu,
  // the skill auto-approve switch — agent-place-card). Unmapped, the
  // poll met the refusal tail every 30 s and every click toasted the
  // machine word ("…is not mapped yet").
  const instanceDoor =
    /^\/(?:c\/[^/]+\/)?api\/agent-instances\/([^/]+)(?:\/(reports|ensure-main|pause|resume))?$/.exec(
      path,
    );
  if (instanceDoor !== null) {
    const id = decodeURIComponent(instanceDoor[1] ?? "");
    const verb = instanceDoor[2];
    // The findings poll: the fleet keeps NO report store — a host's
    // story is its pane (the 695 law) — and their consumer maps any
    // failure to [] already (useFindings reads `data ?? []`). Their
    // schema's own empty roster is the truth here; a foreign id keeps
    // their honest not-found.
    if (method === "GET" && verb === "reports") {
      report(key, "mapped");
      return snapshot().then((s) => {
        if (!s) return errorPayload(503, "drover: no snapshot");
        const known = instanceRows(s).some((row) => row.id === id);
        return known
          ? json(200, { reports: [], next_cursor: "" })
          : json(404, {
              error: `drover: no agent instance '${id}' in the fleet's rows — the instances are the discovered hosts`,
            });
      });
    }
    // The home's main button: "Open session" / "See what it needs"
    // (agent-profile-home) call ensure-main, then open the named
    // session. A host's main session ALREADY IS — its freshest live
    // dialog (else its freshest dialog); the answer derives it from the
    // roster's own rows (the list door cannot disagree — the 1051 law),
    // creates nothing, and the next list still says main_session_id ""
    // (nothing was pinned: a derivation, not a mutation). A host with
    // no dialogs has no world to open — the honest refusal names it.
    if (method === "POST" && verb === "ensure-main") {
      report(key, "mapped");
      return snapshot().then((s) => {
        if (!s) return errorPayload(503, "drover: no snapshot");
        const row = instanceRows(s).find((r) => r.id === id);
        if (!row) {
          return json(404, {
            error: `drover: no agent instance '${id}' in the fleet's rows — the instances are the discovered hosts`,
          });
        }
        const host = s.agents.find((a) => a.id === id);
        const sorted = (host?.dialogs ?? [])
          .slice()
          .sort((x, y) => (y.updated || 0) - (x.updated || 0));
        const main = sorted.find((d) => d.live) ?? sorted[0];
        if (!main) {
          return json(503, {
            error: `drover: '${row.agent_name}' keeps no dialogs to open — its panes hold no conversation yet`,
          });
        }
        return json(200, { instance: { ...row, main_session_id: main.id } });
      });
    }
    // The place card's verbs: pause / resume / archive. A 200 would lie
    // — the host is a DISCOVERED row and the next list would say the
    // same (state "active", the row still returned; the PATCH rule).
    // Their mutations key no status — the toast renders the body's
    // word — so the refusal speaks the discovered-host law at 503,
    // borrowing no route-missing status (404/405/501 mean "no route" in
    // their checks machinery, a claim about the wire, not the world).
    if (
      (method === "POST" && (verb === "pause" || verb === "resume")) ||
      (method === "DELETE" && verb === undefined)
    ) {
      report(key, "mapped");
      return snapshot().then((s) => {
        if (!s) return errorPayload(503, "drover: no snapshot");
        const row = instanceRows(s).find((r) => r.id === id);
        if (!row) {
          return json(404, {
            error: `drover: no agent instance '${id}' in the fleet's rows — the instances are the discovered hosts`,
          });
        }
        const word =
          verb === "pause"
            ? `drover: '${row.agent_name}' is a discovered host — the fleet cannot pause it; the next list would still say active`
            : verb === "resume"
              ? `drover: '${row.agent_name}' was never paused — there is nothing for the fleet to resume`
              : `drover: '${row.agent_name}' cannot be archived — the next list would still return it`;
        return Promise.resolve(json(503, { error: word }));
      });
    }
    // One field per PATCH (their comment): skill_auto_approve is LIVE
    // (the place card's switch) — the fleet keeps no skill store, so
    // the toggle refuses with its own word. checks_enabled is NOT
    // reachable — it lives in the check-ins editor, which loads only
    // after a successful heartbeat read the fleet never serves (the
    // 1084 gate) — so the heartbeat body falls through UNMAPPED (no
    // "mapped" line for a refused call), pinned to the tail in the grid.
    if (method === "PATCH" && verb === undefined) {
      const body = parseBody(rawBody) ?? {};
      if (typeof body.skill_auto_approve === "boolean") {
        report(key, "mapped");
        return snapshot().then((s) => {
          if (!s) return errorPayload(503, "drover: no snapshot");
          const known = instanceRows(s).some((row) => row.id === id);
          return known
            ? json(503, {
                error:
                  "drover: the fleet keeps no skill approvals to toggle — skills live on the hosts",
              })
            : json(404, {
                error: `drover: no agent instance '${id}' in the fleet's rows — the instances are the discovered hosts`,
              });
        });
      }
    }
    // Every other shape (bare GET {id}, the away pair, POST check, the
    // occurrences / check-ins reads, the report pick) falls through to
    // the refusal tail CONSCIOUSLY — each lives behind a gate the fleet
    // never opens: the away pair rides a session view's instance (fleet
    // dialogs carry no instance_id), the check family lives in the
    // check-ins editor behind the heartbeat gate, and no report exists
    // to pick. The grid pins each with its reason.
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
  const wsDetail = /^\/api\/workspaces\/([^/]+)$/.exec(path);
  if (wsDetail && method === "GET") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, workspaceDetailOf(s)) : errorPayload(503, "drover: no snapshot"),
    );
  }
  const catalogDoor = /^\/(?:c\/[^/]+\/)?api\/agents\/catalog$/.exec(path);
  if (catalogDoor !== null && method === "GET") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapAgentCatalog(s) : errorPayload(503, "drover: no snapshot")));
  }
  // The aggregate door: the OS palette's workspace catalogs read it on
  // EVERY palette open (the 1075 lesson — the palette is the hottest
  // surface), and the agents window's global view reads it too. Their
  // AgentCatalogResponse is the catalog door's own shape — the fleet
  // answers the catalog's own body: one truth, N doors, the two
  // answers cannot disagree (the grid compares their bodies). The
  // filters (workspace_ids, profile, limit, the infinite page) are the
  // read's business and ride the URL; the fleet's rows are the same
  // under every filter.
  const aggregateDoor = /^\/(?:c\/[^/]+\/)?api\/agents\/aggregate$/.exec(path);
  if (aggregateDoor !== null && method === "GET") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapAgentCatalog(s) : errorPayload(503, "drover: no snapshot")));
  }
  // The definitions registry's write verbs (create, update, delete,
  // duplicate). The definitions registry is the list door's own truth
  // — {agents: []}, "the fleet has no agent files": the fleet's agent
  // rows are DISCOVERED hosts (the catalog's runtime view), not stored
  // definitions, and a written definition would not survive the next
  // list (the PATCH rule). Their flows render the failure's message
  // slot (the create dialog's inline error, the settings page's save
  // error, the delete confirm's error line), and their adapters key
  // exactly two statuses — 409 target-exists/digest-conflict and 404
  // not-found — whose stories are FALSE here (no stored definition
  // exists to collide with, and "Agent not found" beside a visible
  // catalog row would be the 1083 lie again), so the honest refusal
  // borrows neither and speaks the registry's word at 503 — their
  // delete's own declared slot ("definition sync unavailable"). Both
  // transports (the 1062 law). The editors' sub-doors (authority,
  // history, tools, the memory family) stay on the tail: they live
  // only inside a loaded editor, and the fleet never serves one.
  const agentWrite =
    method === "POST" || method === "PUT" || method === "DELETE"
      ? /^\/(?:c\/[^/]+\/)?api\/agents(?:\/([^/]+)(?:\/(duplicate))?)?$/.exec(path)
      : null;
  if (agentWrite !== null) {
    const [, name, duplicate] = agentWrite;
    // The four verb forms their schema declares; any other shape
    // (POST on a bare name, DELETE on the collection) is not a door —
    // it falls through unmapped.
    const isCreate = method === "POST" && name === undefined;
    const isDuplicate = method === "POST" && name !== undefined && duplicate === "duplicate";
    const isUpdate = method === "PUT" && name !== undefined;
    const isDelete = method === "DELETE" && name !== undefined;
    if (isCreate || isDuplicate || isUpdate || isDelete) {
      report(key, "mapped");
      if (isCreate) {
        return Promise.resolve(
          json(503, {
            error:
              "drover: the fleet registers no agent definitions — its agents are the room's discovered hosts; a stored definition would not survive the next list",
          }),
        );
      }
      if (isDuplicate) {
        return Promise.resolve(
          json(503, {
            error:
              "drover: the fleet registers no agent definitions — a duplicated definition has no store to live in",
          }),
        );
      }
      if (isUpdate) {
        return Promise.resolve(
          json(503, {
            error: `drover: no stored definition '${decodeURIComponent(name ?? "")}' to update — the fleet's rows are discovered hosts, not definitions`,
          }),
        );
      }
      return Promise.resolve(
        json(503, {
          error: `drover: '${decodeURIComponent(name ?? "")}' is a discovered host, not a stored definition — there is no definition file to remove; the roster keeps its rows`,
        }),
      );
    }
  }
  // The agent detail: their Agents window's rows ARE the fleet's hosts
  // (the catalog door serves them), and clicking a row deep-links the
  // detail, whose loader reads THIS door. Unmapped, the read met the
  // refusal tail and both locations rendered their AgentNotFound
  // empty-state — "Agent not found" for a row the fleet itself had
  // just served (the 1080 class: a mapped-door's sibling lying about
  // the world its twin describes). The honest answer is the catalog's
  // OWN row derivation for that name — one truth, N doors: the
  // catalog and the detail cannot disagree (the grid compares their
  // bodies). A name the catalog does not serve — a foreign name or a
  // send-only peer the fleet never lists — speaks their honest
  // not-found (their classifier keys the 404 and their empty-state
  // says the true word: "No agent named … was found in this
  // project."). The workspace/profile query params are their read's
  // business and ride the URL; the fleet holds one desk and one
  // profile. The editors this page mounts (soul / memory / heartbeat
  // reads) and the agent-context bundle stay on the refusal tail
  // CONSCIOUSLY (see the grid): the agent's authored files live on the
  // hosts, no protocol verb reads them, and their editors render their
  // own honest load-error state for ANY failure — a mapped refusal
  // would invent a word nobody reads; the write verbs are unreachable
  // (an editor only renders its save flow after a successful read).
  const agentDetail = method === "GET" ? /^\/(?:c\/[^/]+\/)?api\/agents\/([^/]+)$/.exec(path) : null;
  if (agentDetail !== null) {
    report(key, "mapped");
    return snapshot().then((s) => {
      if (!s) return errorPayload(503, "drover: no snapshot");
      const name = decodeURIComponent(agentDetail[1] ?? "");
      const row = agentCatalogRows(s).find(
        (r) => (r as { agent: { name: string } }).agent.name === name,
      );
      if (!row) {
        return json(404, {
          error: `drover: no agent '${name}' in the fleet's rows — the catalog holds the room's hosts`,
        });
      }
      return json(200, { agent: (row as { agent: unknown }).agent });
    });
  }
  // The activity digest: their detail home reads it beside the
  // sessions list (the recent-work section rides the sessions door's
  // agent filter — the fleet's own rows; the digest is a derived
  // aggregate their daemon keeps, and the fleet keeps none). Their
  // adapter maps 404 to `null` BY DESIGN ("no route means no digest,
  // never a made-up one") and their home hides the section — the
  // refusal IS their honest state machine's input. The days/profile
  // query rides the URL; both transports (the 1062 law).
  const agentActivity =
    method === "GET" ? /^\/(?:c\/[^/]+\/)?api\/agents\/([^/]+)\/activity$/.exec(path) : null;
  if (agentActivity !== null) {
    report(key, "mapped");
    return Promise.resolve(
      json(404, {
        error: `drover: the fleet keeps no activity digest for '${decodeURIComponent(agentActivity[1] ?? "")}' — its work is the sessions list their home reads beside it`,
      }),
    );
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
  if (method === "GET" && path === "/api/agents") {
    report(key, "mapped");
    return Promise.resolve(emptyAgents());
  }
  if (method === "GET" && path === "/api/workspace-folders") {
    report(key, "mapped");
    return Promise.resolve(emptyWorkspaceFolders());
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
    // The full catalog (not just rows) — the stamps are the scan's word.
    return providerCatalog().then((catalog) =>
      catalog
        ? json(200, { sources: fleetSourcesOf(catalog) })
        : errorPayload(503, "drover: no catalog"),
    );
  }
  // ---- the refresh half (0.9): their refresh affordances ASK for a ----
  // ---- scan, not memory — the 676 line is poll-vs-verb: the picker's ----
  // ---- refresh, the settings provider card's button, and the boot ----
  // ---- readiness completion (initialModelCatalogReadiness) all ride ----
  // ---- POST refresh; unmapped, each answered a lying 503 while the ----
  // ---- fleet's scan verb existed behind the shell the whole time. ----
  const providerStatus = /^\/api\/model-catalog\/providers\/([^/]+)\/models\/status$/.exec(path);
  if (providerStatus && method === "GET") {
    const name = decodeURIComponent(providerStatus[1] ?? "");
    report(key, "mapped");
    return providerCatalog().then((catalog) => {
      if (!catalog) return errorPayload(503, "drover: no catalog");
      // An unknown name is the settings detail door's own 404 word —
      // the same entity's doors agree on their refusals (the 1051 law).
      const known = (catalog.providers ?? []).some((row) => row.name === name);
      return known
        ? json(200, { sources: fleetSourcesOf(catalog, name) })
        : json(404, { error: `Provider not found: ${name}` });
    });
  }
  const providerRefresh = /^\/api\/model-catalog\/providers\/([^/]+)\/models\/refresh$/.exec(path);
  if (providerRefresh && method === "POST") {
    const name = decodeURIComponent(providerRefresh[1] ?? "");
    report(key, "mapped");
    return refreshProviderCatalog(name);
  }
  if (method === "POST" && path === "/api/model-catalog/models/refresh") {
    report(key, "mapped");
    return refreshProviderCatalog(undefined);
  }
  // The window-manager routes: /api/workspaces/{id}/window-manager[...].
  // The workspace id is echoed back wherever the wire names one — their
  // shell may bind "global" or any id it resolved, the fleet has one truth.
  return null;
}
