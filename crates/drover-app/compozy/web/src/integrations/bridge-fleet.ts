// The fleet's read mappers: computers, instances, the agent catalog, profiles, the honest empties.
// Cut verbatim from drover-bridge.ts (0.11 slice 2). Zero behavior change.
import type { Snapshot } from "./bridge-core";
import { BOOTED_AT, instanceRows, iso, json, nowIso, tauri } from "./bridge-core";
import { SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID, sessionDetailOf, sessionRows } from "./bridge-sessions";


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

export function mapComputers(snap: Snapshot): Response {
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

export function fleetModelSources(rows: FleetCatalogRow[]): Array<Record<string, unknown>> {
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
