// The domain grid (BACKLOG 0.10, the by-domains remainder): the doors
// beyond the entry file's core — the sessions depth (facets, the bell
// summary), the observe/notifications ring (attention, acknowledge,
// loop-requests, the tasks dashboard, the settings sections) and the
// fleet extras (profiles, agents catalog, honest empties, the model
// catalog from memory). Same law as the core grid: every mapped door
// answers in THEIR schema, refusals ride THEIR envelope, and the data
// source is drover's `state` snapshot — HERE SPEAKING THE REAL WIRE:
// the workflow's state is the store's verbatim word
// (`needs_human[:reason]`, `ended:<ending>`), the fields ApiWorkflow
// always serializes are always in the fixture (a thinner snapshot is a
// word the wire never sends — the fixture lie that hid every
// state-word door behind a green grid).
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import type { components } from "../../../../packages/client/src/generated/openapi/compozy-openapi";

type ErrorPayload = components["schemas"]["ErrorPayload"];

// The native fetch every passthrough lands on — captured by the bridge
// at module load, so it is OUR stub, not jsdom's network.
const nativeFetch = vi.hoisted(() => vi.fn(async () => new Response("native-ok")));

// The shell seam: `state` returns the fleet snapshot, `front_report`
// collects the registry lines, `provider_catalog` answers from the
// app's memory (the model-catalog door's own source — a poll never
// burns the wire).
const tauri = vi.hoisted(() => {
  const state: {
    snap: unknown;
    throwOnState: boolean;
    reports: string[];
    catalog: { providers: unknown[] };
  } = {
    snap: null,
    throwOnState: false,
    reports: [],
    catalog: { providers: [] },
  };
  const shell = {
    core: {
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "state") {
          if (state.throwOnState) throw new Error("dead wire");
          return state.snap;
        }
        if (cmd === "front_report") {
          state.reports.push(String(args?.detail ?? ""));
          return null;
        }
        if (cmd === "provider_catalog") {
          return { providers: state.catalog.providers };
        }
        return null;
      },
    },
  };
  return { state, shell };
});

type Bridge = typeof import("../drover-bridge");
type Snapshot = Parameters<typeof import("../drover-bridge").computerRows>[0];

let bridge: Bridge;

beforeAll(async () => {
  vi.stubGlobal("fetch", nativeFetch);
  bridge = await import("../drover-bridge");
});

afterAll(() => {
  vi.unstubAllGlobals();
});

// A fleet of three plus a three-state board: the gate parks on the human
// (the store's park word verbatim), one workflow is mid-flight (fired,
// its task running), one is done. The state words are what state()
// actually sends — the doors downstream read THEM.
function fleetSnapshot(): Snapshot {
  return {
    room: "drover",
    connected: true,
    me: "kkk",
    updated_at: 1_700_000_000_000,
    agents: [
      {
        id: "kkk-id",
        name: "kkk",
        hostname: "kkk-host",
        os: "linux",
        send_only: false,
        autonomous: true,
        panes: [
          { target: "kkk:shell.0", window: "shell", command: "bash", state: "working" },
          { target: "kkk:ask.1", window: "ask", command: "opencode", state: "waiting" },
        ],
        dialogs: [
          { provider: "opencode", id: "d-live", title: "live chat", updated: 5_000, live: true },
          { provider: "opencode", id: "d-old", title: "old chat", updated: 1_000 },
        ],
      },
      {
        id: "local-id",
        name: "local",
        hostname: "local-host",
        os: "linux",
        send_only: false,
        autonomous: false,
        panes: [],
        dialogs: [{ provider: "claude", id: "d-dead", title: "old local", updated: 2_000 }],
      },
      {
        id: "drover-id",
        name: "drover",
        hostname: "drover-host",
        os: "linux",
        send_only: true,
        autonomous: false,
        panes: [],
      },
    ],
    workflows: [
      {
        id: "w-gate",
        name: "gated",
        lane: "needs_you",
        state: "needs_human:no sources — the join is vacuously met: approve to dispatch",
        dst_agent: "kkk",
        note: "no sources — the join is vacuously met: approve to dispatch",
        iterations: 0,
        max_iterations: 1,
        require_gate: true,
        created_at: 1_699_999_000_000,
        state_changed_at: 1_699_999_500_000,
        join: "all",
        sources: [],
        prompt: "reply ok",
      },
      {
        id: "w-loop",
        name: "looping",
        lane: "active",
        state: "fired",
        dst_agent: "kkk",
        note: null,
        iterations: 1,
        max_iterations: 3,
        require_gate: false,
        fired_task: "task-live",
        created_at: 1_699_999_100_000,
        state_changed_at: 1_699_999_600_000,
        join: "all",
        sources: [{ agent: "kkk", task: "t1" }],
        prompt: "loop it",
      },
      {
        id: "w-done",
        name: "done one",
        lane: "done",
        state: "ended:done",
        dst_agent: "local",
        note: null,
        iterations: 1,
        max_iterations: 1,
        require_gate: false,
        fired_task: "task-9",
        created_at: 1_699_998_000_000,
        state_changed_at: 1_699_998_500_000,
        join: "all",
        sources: [{ agent: "kkk", task: "t1" }],
        prompt: "finish it",
      },
    ],
  };
}

async function api(path: string, init?: RequestInit): Promise<Response> {
  return globalThis.fetch(path, init);
}

describe("drover-bridge domain contracts", () => {
  beforeAll(() => {
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = tauri.shell;
    bridge.installDroverBridge();
  });

  beforeEach(() => {
    tauri.state.reports.length = 0;
    tauri.state.throwOnState = false;
    tauri.state.snap = null;
    tauri.state.catalog.providers = [];
  });

  // ---- the sessions depth -------------------------------------------------

  it("speaks the facets: the tab badges and the one-scope groups", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/sessions/facets");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      facets: {
        all: number;
        board: { done: number; in_review: number; needs_you: number; waiting: number; working: number };
        finished: number;
        idle: number;
        instances_needing_attention: number;
        needs_you: number;
        terminal_approvals: number;
        working: number;
      };
      by_workspace: Array<{ workspace_id: string; facets: unknown }>;
      by_profile: Array<{ profile_id: string; facets: unknown }>;
    };
    // The dialog index is the `all` count; the board lanes are the
    // fleet's own words; in_review is an honest 0 (no review lane).
    expect(body.facets.all).toBe(3);
    expect(body.facets.board).toEqual({ done: 1, in_review: 0, needs_you: 1, waiting: 1, working: 1 });
    expect(body.facets.finished).toBe(1);
    expect(body.facets.needs_you).toBe(1);
    expect(body.facets.working).toBe(1);
    expect(body.facets.terminal_approvals).toBe(1);
    expect(body.facets.instances_needing_attention).toBe(1);
    // One desk, one profile — the SAME facets under both scope labels.
    expect(body.by_workspace).toHaveLength(1);
    expect(body.by_workspace[0]?.workspace_id).toBe("drover");
    expect(body.by_workspace[0]?.facets).toEqual(body.facets);
    expect(body.by_profile[0]?.profile_id).toBe("drover");
    expect(body.by_profile[0]?.facets).toEqual(body.facets);
  });

  it("speaks the attention summary: the bell badge counts the gates", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/sessions/attention-summary");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      needs_you: number;
      finished: number;
      by_workspace: Array<{ workspace_id: string; needs_you: number; finished: number }>;
    };
    expect(body.needs_you).toBe(1);
    expect(body.finished).toBe(1);
    expect(body.by_workspace).toEqual([
      { workspace_id: "drover", needs_you: 1, finished: 1 },
    ]);
  });

  it("refuses the sessions facets in their envelope when the snapshot is gone", async () => {
    tauri.state.throwOnState = true;
    const res = await api("/api/sessions/facets");
    expect(res.status).toBe(503);
    const body = (await res.json()) as ErrorPayload;
    expect(body.message).toBe("drover: no snapshot");
  });

  // ---- the observe/notifications ring -------------------------------------

  it("rings the bell with the STORE's park word: the gate is the attention item", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/notifications/attention");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      needs_you: number;
      total: number;
      finished: number;
      snapshot: string;
      items: Array<{
        id: string;
        kind: string;
        title: string;
        detail: string;
        agent_name: string;
        finished: boolean;
        workspace_id: string;
      }>;
    };
    // Only the parked gate is loud; the fired and the done rows are not
    // attention. The item's words come from the workflow itself.
    expect(body.needs_you).toBe(1);
    expect(body.total).toBe(1);
    expect(body.finished).toBe(0);
    expect(body.snapshot).toBe("1700000000000");
    const item = body.items[0];
    expect(item).toMatchObject({
      id: "w-gate",
      kind: "workflow_gate",
      title: "gated",
      agent_name: "kkk",
      finished: false,
      workspace_id: "drover",
    });
    expect(item?.detail).toContain("the join is vacuously met");
  });

  it("answers the acknowledge receipt with their 204", async () => {
    const res = await api("/api/notifications/attention/acknowledge", { method: "POST" });
    expect(res.status).toBe(204);
    expect(await res.text()).toBe("");
  });

  it("speaks the parked gates as their pending asks", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/loop-requests");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      aggregates: { pending: number };
      next_cursor: string;
      items: Array<{
        kind: string;
        state: string;
        loop_run_id: string;
        loop_name: string;
        prompt: string;
        decisions: string[];
        context: { fleet_state: string; dst_agent: string; sources: unknown[] };
      }>;
    };
    expect(body.aggregates.pending).toBe(1);
    expect(body.next_cursor).toBe("");
    const ask = body.items[0];
    expect(ask).toMatchObject({
      kind: "ask",
      state: "pending",
      loop_run_id: "w-gate",
      loop_name: "gated",
      decisions: ["respond"],
    });
    // The WHY is the store's own note, and the context carries the
    // VERBATIM state word — a renamed lane word here would be a lie the
    // wire never sends.
    expect(ask?.prompt).toContain("the join is vacuously met");
    expect(ask?.context.fleet_state).toContain("needs_human:");
    expect(ask?.context.dst_agent).toBe("kkk");
    // The registry line says the door is mapped (the next chunk's
    // evidence rides drover's log).
    expect(tauri.state.reports).toContain("mapped GET /api/loop-requests");
  });

  it("filters the asks: a run id narrows, an answered state matches nothing", async () => {
    tauri.state.snap = fleetSnapshot();
    const byRun = await api("/api/loop-requests?run_id=w-gate");
    const runBody = (await byRun.json()) as { items: unknown[] };
    expect(runBody.items).toHaveLength(1);
    const byOther = await api("/api/loop-requests?run_id=w-done");
    const otherBody = (await byOther.json()) as { items: unknown[] };
    expect(otherBody.items).toHaveLength(0);
    // Answered history is not in the board snapshot — the selector is
    // honest about that (their own mapSessions precedent).
    const answered = await api("/api/loop-requests?state=answered");
    const answeredBody = (await answered.json()) as { items: unknown[]; aggregates: { pending: number } };
    expect(answeredBody.items).toHaveLength(0);
    expect(answeredBody.aggregates.pending).toBe(1);
  });

  it("maps the board onto their dashboard: the gate is attention, the fire is a run", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/observe/tasks/dashboard");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      dashboard: {
        totals: Record<string, number>;
        status_breakdown: Array<{ status: string; count: number }>;
        cards: {
          blocked: { awaiting_approval: number; tasks: number; health_status: string };
          in_progress: { running_runs: number; tasks: number };
        };
        active_runs: {
          running: number;
          items: Array<{
            run_id: string;
            run_status: string;
            task_status: string;
            task_identifier: string;
            max_attempts: number;
          }>;
        };
      };
    };
    const d = body.dashboard;
    // Three workflows, three states, nothing clamped (the 154 rule).
    expect(d.totals.tasks_total).toBe(3);
    expect(d.totals.awaiting_approval_tasks).toBe(1);
    expect(d.totals.in_progress_tasks).toBe(1);
    expect(d.totals.completed_tasks).toBe(1);
    expect(d.totals.completed_runs).toBe(1);
    // The breakdown carries only the non-zero rows.
    expect(d.status_breakdown.map((r) => r.status).sort()).toEqual([
      "completed",
      "in_progress",
      "needs_attention",
    ]);
    expect(d.cards.blocked).toEqual({
      awaiting_approval: 1,
      awaiting_dependencies: 0,
      health_status: "warning",
      tasks: 1,
    });
    expect(d.cards.in_progress).toMatchObject({ running_runs: 1, tasks: 1 });
    // The fired workflow IS the live run — its task id, its name, its
    // iteration budget.
    expect(d.active_runs.running).toBe(1);
    expect(d.active_runs.items).toHaveLength(1);
    expect(d.active_runs.items[0]).toMatchObject({
      run_id: "task-live",
      run_status: "running",
      task_status: "in_progress",
      task_identifier: "looping",
      max_attempts: 3,
    });
  });

  it("answers the settings sections with the fleet's own truth", async () => {
    const automation = await api("/api/settings/automation");
    expect(automation.status).toBe(200);
    const auto = (await automation.json()) as {
      section: string;
      scope: string;
      config: { enabled: boolean; max_concurrent_jobs: number };
      runtime: { available: boolean; running: boolean };
    };
    // The fleet runs no scheduler — disabled and honest about it.
    expect(auto.section).toBe("automation");
    expect(auto.scope).toBe("user");
    expect(auto.config.enabled).toBe(false);
    expect(auto.config.max_concurrent_jobs).toBe(0);
    expect(auto.runtime.available).toBe(false);
    expect(auto.runtime.running).toBe(false);

    const attention = await api("/api/settings/attention");
    expect(attention.status).toBe(200);
    const att = (await attention.json()) as {
      section: string;
      workspace_id: string;
      config: { toasts: boolean; sound: boolean; system: boolean; muted_workspaces: unknown[] };
    };
    // The app's own notify truth: system notifications at needs-you.
    expect(att.section).toBe("attention");
    expect(att.workspace_id).toBe("drover");
    expect(att.config).toEqual({ toasts: false, sound: false, system: true, muted_workspaces: [] });
  });

  // ---- the fleet extras ----------------------------------------------------

  it("speaks the one permanent profile with the catalog's population", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/profiles");
    expect(res.status).toBe(200);
    const body = (await res.json()) as Array<{
      id: string;
      name: string;
      state: string;
      needs_setup: boolean;
      work_items: number;
      credential_requirements: unknown[];
      archived_at: string | null;
    }>;
    expect(body).toHaveLength(1);
    expect(body[0]).toMatchObject({
      id: "drover",
      name: "default",
      state: "active",
      needs_setup: false,
      archived_at: null,
    });
    // work_items is the session catalog's population: three dialogs.
    expect(body[0]?.work_items).toBe(3);
    expect(body[0]?.credential_requirements).toEqual([]);
  });

  it("keeps the profile selection empty (the shell's default applies)", async () => {
    const res = await api("/api/profiles/selection");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual([]);
  });

  it("keeps the agent definitions honest: the fleet has no agent files", async () => {
    const res = await api("/api/agents");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ agents: [] });
    const folders = await api("/api/workspace-folders");
    expect(folders.status).toBe(200);
    expect(await folders.json()).toEqual({ folders: [], placements: [] });
  });

  it("speaks the agents catalog: capable hosts only, busy split off the panes", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/agents/catalog");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      agents: Array<{
        agent: { name: string; provider: string; workspace_id: string };
        sessions: { total: number; active: number; failed: number; last_activity_at: string | null };
      }>;
      facets: { total: number; active: number; idle: number; categories: unknown[] };
      page: { has_more: boolean; total: number };
      sessions_available: boolean;
    };
    // The send-only peer runs nothing — it is not an agent row.
    expect(body.agents.map((r) => r.agent.name)).toEqual(["kkk", "local"]);
    expect(body.agents[0]?.agent).toMatchObject({ provider: "drover", workspace_id: "drover" });
    // kkk holds both dialogs, one live; its last activity is honest.
    expect(body.agents[0]?.sessions).toMatchObject({ total: 2, active: 1, failed: 0 });
    expect(body.agents[0]?.sessions.last_activity_at).toBeTruthy();
    // local has a dialog but no live mark and no pane: idle, last seen.
    expect(body.agents[1]?.sessions).toMatchObject({ total: 1, active: 0 });
    // The busy split: kkk's waiting pane makes it active, local idles.
    expect(body.facets).toEqual({ total: 2, active: 1, idle: 1, categories: [] });
    expect(body.page).toEqual({ has_more: false, limit: 2, total: 2 });
    expect(body.sessions_available).toBe(true);
  });

  it("speaks the model catalog from the app's memory, never a wire burn", async () => {
    tauri.state.catalog.providers = [
      {
        name: "openrouter@kkk-id",
        provider: "openrouter",
        host: "kkk",
        host_id: "kkk-id",
        command_available: true,
        authenticated: true,
        default_model: "openrouter/big",
        models: ["openrouter/big", "openrouter/small"],
      },
      {
        name: "claude@local-id",
        provider: "claude",
        host: "local",
        host_id: "local-id",
        command_available: true,
        authenticated: false,
        default_model: null,
        models: ["claude/sonnet"],
      },
    ];
    const models = await api("/api/model-catalog/models");
    expect(models.status).toBe(200);
    const mBody = (await models.json()) as {
      models: Array<{
        model_id: string;
        provider_id: string;
        display_name: string;
        availability_state: string;
        available: boolean;
        curated: boolean;
        sources: Array<{ source_id: string; source_kind: string }>;
      }>;
    };
    // One entry per (provider × model): three rows.
    expect(mBody.models).toHaveLength(3);
    const big = mBody.models.find((m) => m.model_id === "openrouter/big");
    expect(big).toMatchObject({
      provider_id: "openrouter@kkk-id",
      display_name: "big",
      availability_state: "available_live",
      available: true,
      curated: true, // the host's configured default
    });
    expect(big?.sources[0]).toMatchObject({ source_id: "kkk-id", source_kind: "opencode" });
    const small = mBody.models.find((m) => m.model_id === "openrouter/small");
    expect(small).toMatchObject({ available: true, curated: false });
    // An unauthenticated row stays VISIBLE and disabled — their picker's
    // own needs-auth pattern, never hidden.
    const sonnet = mBody.models.find((m) => m.model_id === "claude/sonnet");
    expect(sonnet).toMatchObject({
      provider_id: "claude@local-id",
      display_name: "sonnet",
      availability_state: "unavailable_live",
      available: false,
      curated: false,
    });

    const sources = await api("/api/model-catalog/sources/status");
    expect(sources.status).toBe(200);
    const sBody = (await sources.json()) as {
      sources: Array<{ provider_id: string; source_id: string; refresh_state: string; row_count: number }>;
    };
    expect(sBody.sources).toHaveLength(2);
    expect(sBody.sources[0]).toMatchObject({
      provider_id: "openrouter@kkk-id",
      source_id: "kkk-id",
      refresh_state: "ready",
      row_count: 2,
    });
  });

  it("answers the model catalog with an honest empty before the first scan", async () => {
    // A cold cache is "not scanned yet", not a failure — the picker
    // renders the empty state, no 503 noise.
    const res = await api("/api/model-catalog/models");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ models: [] });
  });
});
