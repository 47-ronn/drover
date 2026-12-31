// The domain grid (BACKLOG 0.10, the by-domains remainder): the doors
// beyond the entry file's core — the sessions depth (facets, the bell
// summary), the observe/notifications ring (attention, acknowledge,
// loop-requests, the tasks dashboard, the settings sections) and the
// fleet extras (profiles, agents catalog, honest empties, the model
// catalog from memory) and the journal ring (the activity feed and their
// Home — both reading the shell's `journal_tail` door). Same law as the
// core grid: every mapped door answers in THEIR schema, refusals ride
// THEIR envelope, and the data source is drover's `state` snapshot —
// HERE SPEAKING THE REAL WIRE: the workflow's state is the store's
// verbatim word (`needs_human[:reason]`, `ended:<ending>`), the fields
// ApiWorkflow always serializes are always in the fixture (a thinner
// snapshot is a word the wire never sends — the fixture lie that hid
// every state-word door behind a green grid). The journal fixture obeys
// the same law: JournalLine verbatim (t is Unix MILLISECONDS, agent is
// null for the relay's own lines — serde has no skip), and the lines are
// the fleet's OWN words (engine.rs/peer.rs: `workflow <name> ended done`,
// `task <id8> → Done`, `connected ·`, `scanned ·`, `relay link lost`).
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import type { components } from "../../../../packages/client/src/generated/openapi/compozy-openapi";

import type { JournalLine } from "../bridge-observe";
import { overviewOf, taskDashboardOf } from "../bridge-observe";
// Their own composer gate predicate — the pin reads the REAL gate, not a copy.
import { canPromptSession } from "../../systems/session/lib/session-running";
import { DroverUsageSocket } from "../bridge-fleet";
import {
  DroverQuietSocket,
  DroverTerminalSocket,
  TERMINAL_CLIENT_OP,
  TERMINAL_SERVER_OP,
} from "../bridge-terminals";
import { chromeCommands, DOCK_APPS, paletteRevisionOf } from "../bridge-palette";
import { DroverEventSource } from "../bridge-ws-seam";

// One macrotask: the sources wire their doors in a queued microtask over
// awaited invokes — a setTimeout(0) settles the whole chain.
const flush = (): Promise<void> => new Promise<void>((resolve) => { setTimeout(resolve, 0); });

type Bus = (e: { payload: unknown }) => void;

type ErrorPayload = components["schemas"]["ErrorPayload"];

// The native fetch every passthrough lands on — captured by the bridge
// at module load, so it is OUR stub, not jsdom's network.
const nativeFetch = vi.hoisted(() => vi.fn(async () => new Response("native-ok")));

// The shell seam: `state` returns the fleet snapshot, `front_report`
// collects the registry lines, `provider_catalog` answers from the
// app's memory (the model-catalog door's own source — a poll never
// burns the wire), `journal_tail` serves the board journal — the
// activity feed's and their Home's history door — and `pane_scrollback`
// serves a pane's retained screen — the terminal read door's source.
const tauri = vi.hoisted(() => {
  const state: {
    snap: unknown;
    throwOnState: boolean;
    reports: string[];
    catalog: { updated_at: number; providers: unknown[] };
    journal: unknown[];
    throwOnJournal: boolean;
    scrollback: Record<string, string>;
    throwOnScrollback: boolean;
    scrollCalls: string[];
    unlistens: number;
    // The tracked-send truth (the `dialog_task_state` door): task id →
    // the store's status word, missing = untracked (None). The invoke
    // counters pin the no-wire-burn and the no-second-dispatch laws.
    taskWords: Record<string, string>;
    resumeCalls: number;
    cancelCalls: number;
    truthCalls: number;
    nextTask: string;
    // The refresh verb's answer (the `provider_catalog_refresh` door):
    // the catalog the scan produced — null speaks the memory's words.
    // refreshCalls counts the scans the verbs actually rode.
    catalogRefreshed: { updated_at: number; providers: unknown[] } | null;
    refreshCalls: number;
    // The transcript read's truth (`session_transcript`): dialog id →
    // the host's messages; "throw" = a silent host; missing = no history.
    transcript: Record<string, Array<Record<string, unknown>> | "throw">;
    transcriptReads: Array<{ agent: string; provider: string; id: string }>;
    // The history search's truth (`session_search`): host name → its hits
    // (the host's own rank); "throw" = the engine is silent; the asks
    // record what rode (query, the one host when the filter named one).
    searchHits: Record<string, Array<{ session_id: string; snippet?: string }>>;
    searchThrow: boolean;
    searchAsks: Array<{ query: string; limit: number; agent: string | null }>;
  } = {
    snap: null,
    throwOnState: false,
    reports: [],
    catalog: { updated_at: 1_700_000_000_000, providers: [] },
    journal: [],
    throwOnJournal: false,
    scrollback: {},
    throwOnScrollback: false,
    scrollCalls: [],
    unlistens: 0,
    taskWords: {},
    resumeCalls: 0,
    cancelCalls: 0,
    truthCalls: 0,
    nextTask: "task-strip-1",
    catalogRefreshed: null,
    refreshCalls: 0,
    // The keyboard's way out: every input frame's pane_send.
    sends: [] as Array<{ target: string; text: string }>,
    transcript: {},
    transcriptReads: [],
    searchHits: {},
    searchThrow: false,
    searchAsks: [],
  };
  // The app's own event bus: the streams' source (`t.event.listen`).
  // `push` is the test's hand on the bus; `unlistens` counts the
  // unsubscribes (a closed stream stops listening — the teardown law).
  const bus = new Map<string, Set<(e: { payload: unknown }) => void>>();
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
          return { updated_at: state.catalog.updated_at, providers: state.catalog.providers };
        }
        if (cmd === "provider_catalog_refresh") {
          state.refreshCalls += 1;
          return (
            state.catalogRefreshed ?? {
              updated_at: state.catalog.updated_at,
              providers: state.catalog.providers,
            }
          );
        }
        if (cmd === "journal_tail") {
          if (state.throwOnJournal) throw new Error("dead journal");
          return state.journal;
        }
        if (cmd === "pane_scrollback") {
          state.scrollCalls.push(String(args?.target ?? ""));
          if (state.throwOnScrollback) throw new Error("pane unreachable");
          const target = String(args?.target ?? "");
          if (target in state.scrollback) return state.scrollback[target];
          throw new Error(`no pane ${target}`);
        }
        if (cmd === "session_search") {
          const ask = {
            query: String(args?.query ?? ""),
            limit: Number(args?.limit ?? 0),
            agent: typeof args?.agent === "string" ? args.agent : null,
          };
          state.searchAsks.push(ask);
          if (state.searchThrow) throw new Error("drover engine is gone (no reply)");
          const hosts = ask.agent
            ? [{ agent: ask.agent, hits: state.searchHits[ask.agent] ?? [] }]
            : Object.entries(state.searchHits).map(([agent, hits]) => ({ agent, hits }));
          return hosts.map((h) => ({ ...h, error: null }));
        }
        if (cmd === "session_transcript") {
          const ask = {
            agent: String(args?.agent ?? ""),
            provider: String(args?.provider ?? ""),
            id: String(args?.id ?? ""),
          };
          state.transcriptReads.push(ask);
          const messages = state.transcript[ask.id];
          if (messages === "throw") throw new Error("peer silent, call abandoned");
          return messages ?? [];
        }
        if (cmd === "pane_send") {
          state.sends.push({ target: String(args?.target ?? ""), text: String(args?.text ?? "") });
          return null;
        }
        if (cmd === "dialog_task_state") {
          state.truthCalls += 1;
          const word = state.taskWords[String(args?.task ?? "")];
          return word === undefined ? null : word;
        }
        if (cmd === "dialog_resume") {
          state.resumeCalls += 1;
          return state.nextTask;
        }
        if (cmd === "dialog_cancel") {
          state.cancelCalls += 1;
          return null;
        }
        return null;
      },
    },
    event: {
      listen: async (name: string, cb: (e: { payload: unknown }) => void) => {
        let set = bus.get(name);
        if (!set) {
          set = new Set();
          bus.set(name, set);
        }
        set.add(cb);
        return () => {
          set?.delete(cb);
          state.unlistens += 1;
        };
      },
    },
  };
  return {
    state,
    shell,
    push(name: string, payload: unknown): void {
      for (const cb of bus.get(name) ?? []) void cb({ payload });
    },
    clearBus(): void {
      bus.clear();
    },
  };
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

// The board journal tail, newest first (the peer pushes to the front —
// the same order the console's F3 shows), in the fleet's OWN words. One
// entry is a REPLAY (the same t+agent+line twice): the journal dedupes
// by that triple, and the feed's id is exactly that key — their prepend
// drops the second copy, never a duplicate row.
function journalFixture(): JournalLine[] {
  const base = 1_700_000_000_000;
  return [
    { t: base + 360_000, agent: null, line: "relay link lost — reconnecting" },
    { t: base + 300_000, agent: "kkk", line: "scanned · 2 clis · 3 dialogs · 1 live" },
    { t: base + 240_000, agent: "local", line: "workflow stalled one stalled" },
    { t: base + 180_000, agent: "local", line: "workflow failed one ended failed" },
    { t: base + 120_000, agent: "local", line: "workflow done one ended done" },
    { t: base + 120_000, agent: "local", line: "workflow done one ended done" },
    { t: base + 60_000, agent: "kkk", line: "task t9c1 → Done" },
    { t: base, agent: "kkk", line: "workflow loop two re-fired · iter 2/3 → t9c1 on kkk" },
    { t: base, agent: null, line: "connected · session a1b2c3d4" },
  ];
}

async function api(path: string, init?: RequestInit): Promise<Response> {
  return globalThis.fetch(path, init);
}

describe("drover-bridge domain contracts", () => {
  beforeAll(() => {
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = tauri.shell;
    bridge.installDroverBridge();
  });

  beforeEach(async () => {
    // The history search keeps its answers a moment; a test starts with
    // a swept cache so its own fake answers are the ones read.
    bridge.clearSearchCache();
    tauri.state.reports.length = 0;
    tauri.state.throwOnState = false;
    tauri.state.snap = null;
    tauri.state.catalog.providers = [];
    tauri.state.catalog.updated_at = 1_700_000_000_000;
    tauri.state.catalogRefreshed = null;
    tauri.state.refreshCalls = 0;
    tauri.state.journal = [];
    tauri.state.throwOnJournal = false;
    tauri.state.scrollback = {};
    tauri.state.throwOnScrollback = false;
    tauri.state.scrollCalls.length = 0;
    tauri.state.unlistens = 0;
    tauri.state.taskWords = {};
    tauri.state.resumeCalls = 0;
    tauri.state.cancelCalls = 0;
    tauri.state.truthCalls = 0;
    tauri.state.nextTask = "task-strip-1";
    bridge.resetDialogTasks();
    bridge.resetWindowManagerDesk();
    tauri.clearBus();
  });

  // ---- the sessions depth -------------------------------------------------

  // ---- the process rosters (1078): the operator's "Processes left
  // ---- running" view (the desktop shell's overlay, polled every 10 s
  // ---- while open) and the composer's per-session popover. The fleet
  // ---- spawns agent panes, not background processes — nothing is
  // ---- ever left running, no session carries a counted process tree.

  it("answers the process rosters with the fleet's nothing-left-running word", async () => {
    const left = await api("/api/processes?all_workspaces=true&all_profiles=true&orphaned=true");
    expect(left.status).toBe(200);
    // No process the fleet started outlives its session: the pane
    // teardown is the fleet's own lifecycle. Empty groups render their
    // own line ("Nothing was left running."), supported stays the
    // capability word, the scan stamp is the boot (the 1053 law).
    expect(await left.json()).toEqual({
      groups: [],
      scanned_at: bridge.BOOTED_AT,
      supported: true,
    });
    const perSession = await api("/api/workspaces/drover/sessions/s1/processes?profile=default");
    expect(perSession.status).toBe(200);
    const perSessionBody = await perSession.json();
    expect(perSessionBody).toEqual({
      items: [],
      scanned_at: bridge.BOOTED_AT,
      supported: true,
    });
    // The unscoped session form reaches the same roster (one truth).
    const unscoped = await api("/api/sessions/s1/processes");
    expect(unscoped.status).toBe(200);
    expect(await unscoped.json()).toEqual(perSessionBody);
    expect(tauri.state.reports).toContain("mapped GET /api/processes");
    expect(tauri.state.reports).toContain("mapped GET /api/workspaces/drover/sessions/s1/processes");
  });

  it("refuses the processes' terminate verbs", async () => {
    // A stop would pretend to signal processes the fleet never spawned
    // (the PATCH rule); both terminate doors are unreachable from empty
    // rosters.
    for (const [method, path] of [
      ["POST", "/api/processes/terminate"],
      ["POST", "/api/workspaces/drover/sessions/s1/processes/terminate"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("speaks the remote-access door with their own off state and refuses the toggle by the PATCH rule", async () => {
    // The live sweep's second hot door (wave 1090): their Computers →
    // This computer section reads GET /api/remote, and its dependent
    // family (devices, approvals, the account stream) is gated on
    // `enabled` — their own off state keeps it silent. Their schema's
    // string slots say "" where their daemon would say an address; the
    // toggle's written enable would not survive the next read (the
    // PATCH rule), and the link/devices verbs behind the off gate act
    // on rows and a daemon the fleet never serves (the roster-gate
    // class).
    const get = await api("/api/remote");
    expect(get.status).toBe(200);
    expect(await get.json()).toEqual({
      enabled: false,
      computer_id: "",
      control_link: "off",
      listener: "",
      require_device_approval: false,
      direct: { enabled: false },
      cloud_route: { enabled: false, hostname: null, state: "off" },
      entitlement: null,
    });
    expect(tauri.state.reports).toContain("mapped GET /api/remote");
    const patch = await api("/api/remote", {
      method: "PATCH",
      body: JSON.stringify({ enabled: true }),
    });
    expect(patch.status).toBe(503);
    expect(await patch.json()).toEqual({
      error:
        "drover: the fleet runs no remote-access daemon — the next read still says remote access is off",
    });
    expect(tauri.state.reports).toContain("mapped PATCH /api/remote");
    for (const [method, path] of [
      ["POST", "/api/remote/link"],
      ["DELETE", "/api/remote/link"],
      ["GET", "/api/remote/devices"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
    expect(tauri.state.reports).not.toContain("mapped GET /api/remote/devices");
  });

  it("answers the Layouts page's profile roster with the desk's honest empty and refuses the save by the PATCH rule", async () => {
    // The live sweep's first hot door (wave 1090): their Layouts page
    // reads the saved-layout roster on every load, their strict
    // {records} envelope — extra fields fail the parse. The desk is one
    // desk and registers no saved profiles; the save would not survive
    // the next list (the PATCH rule), and their keyed statuses are
    // borrowed nowhere (a 409 conflict claims a stored profile). The
    // delete and the editor's review pair act on rows and drafts the
    // empty roster never produces (the roster-gate class).
    const get = await api("/api/workspaces/drover/window-manager/layout-profiles");
    expect(get.status).toBe(200);
    expect(await get.json()).toEqual({ records: [] });
    expect(tauri.state.reports).toContain(
      "mapped GET /api/workspaces/drover/window-manager/layout-profiles",
    );
    const put = await api("/api/workspaces/drover/window-manager/layout-profiles/p1", {
      method: "PUT",
      body: JSON.stringify({ version: 1 }),
    });
    expect(put.status).toBe(503);
    expect(await put.json()).toEqual({
      error:
        "drover: the desk keeps no saved layouts — a written profile would not survive the next list of profiles",
    });
    expect(tauri.state.reports).toContain(
      "mapped PUT /api/workspaces/drover/window-manager/layout-profiles/p1",
    );
    for (const [method, path] of [
      ["DELETE", "/api/workspaces/drover/window-manager/layout-profiles/p1"],
      ["POST", "/api/workspaces/drover/window-manager/layout/validate"],
      ["POST", "/api/workspaces/drover/window-manager/layout/preview"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
    expect(tauri.state.reports).not.toContain(
      "mapped DELETE /api/workspaces/drover/window-manager/layout-profiles/p1",
    );
  });

  it("resolves the whole WS shim chain: every door's socket, no free variable in the seam", () => {
    // The boot rejections (every log since 1088, 3 per boot): the shim's
    // WM-stream branch called isWindowManagerStreamUrl — a PRIVATE of
    // bridge-window-commands, never imported in bridge-terminals — and
    // the ReferenceError killed the constructor chain BEFORE the
    // session-catalog branch: their session-catalog and worktree
    // streams were born dead under the bridge (their polls covered the
    // rows, the live pushes never came). The seam's helpers are all
    // imported now; each door of the chain resolves to its socket.
    const wm = new WebSocket("/api/workspaces/drover/window-manager/stream");
    expect(wm).toBeInstanceOf(bridge.DroverWindowManagerSocket);
    const catalog = new WebSocket("/api/sessions/catalog-stream");
    expect(catalog).toBeInstanceOf(bridge.DroverSessionCatalogSocket);
    const terminal = new WebSocket("/api/terminals/kkk%3Aask.1/stream?profile=default");
    expect(terminal).toBeInstanceOf(DroverTerminalSocket);
    // Their worktree catalog stream rides the quiet socket (1375, the
    // desk-boot pass found the door falling through to the native fail):
    // the fleet adapts no worktrees (the roster door next door says so),
    // a stream over nothing carries no events — and their facade keeps
    // the stream LIVE instead of backing off to polls (the
    // profiles-lifecycle arm is the precedent).
    const worktrees = new WebSocket("/api/worktrees/catalog-stream");
    expect(worktrees).toBeInstanceOf(DroverQuietSocket);
    expect(tauri.state.reports).toContain("mapped WS /api/worktrees/catalog-stream");
    expect(tauri.state.reports).toContain("mapped WS /api/workspaces/drover/window-manager/stream");
  });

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

  // ---- the loops catalog (their Go → Loops page): the fleet runs ----
  // ---- workflows, not loop definitions — the honest empty speaks ----
  // ---- their words; the asks stay in loop-requests above. ----

  it("answers the loops aggregate with their honest empty batch", async () => {
    const res = await api("/api/loops?all_workspaces=true&profile=default");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ entries: [], errors: [], truncated: false });
    expect(tauri.state.reports).toContain("mapped GET /api/loops");
  });

  it("answers the loop runs with their honest zeros, under every scope label", async () => {
    const aggregate = await api("/api/loop-runs?live=true");
    expect(aggregate.status).toBe(200);
    const aBody = (await aggregate.json()) as {
      aggregates: { failed: number; historical: number; live: number; succeeded: number; terminal: number; total: number };
      next_cursor: string;
      runs: unknown[];
    };
    expect(aBody.aggregates).toEqual({
      failed: 0,
      historical: 0,
      live: 0,
      succeeded: 0,
      terminal: 0,
      total: 0,
    });
    expect(aBody.runs).toEqual([]);
    expect(aBody.next_cursor).toBe("");
    // One fleet under every scope label: the workspace id is echoed,
    // the answer is the fleet's — the same zeros.
    const scoped = await api("/api/workspaces/drover/loop-runs");
    expect(scoped.status).toBe(200);
    const sBody = (await scoped.json()) as { aggregates: typeof aBody.aggregates; runs: unknown[] };
    expect(sBody.aggregates).toEqual(aBody.aggregates);
    expect(sBody.runs).toEqual([]);
    expect(tauri.state.reports).toContain("mapped GET /api/workspaces/drover/loop-runs");
  });

  it("answers the workspace loops catalog with their empty facets and page", async () => {
    const res = await api("/api/workspaces/drover/loops?sort=name");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      facets: { categories: Record<string, number>; kinds: Record<string, number>; statuses: Record<string, number> };
      loops: unknown[];
      page: { has_more: boolean; limit: number; total: number };
    };
    expect(body.facets).toEqual({ categories: {}, kinds: {}, statuses: {} });
    expect(body.loops).toEqual([]);
    expect(body.page).toEqual({ has_more: false, limit: 50, total: 0 });
    expect(tauri.state.reports).toContain("mapped GET /api/workspaces/drover/loops");
  });

  it("leaves the loops' sub-doors on the tail: rows the empty catalog never renders", async () => {
    // The 1088 machine sweep of the loops family (the 1076 rule): every
    // sub-door acts on or describes a LOOP ROW — loop-nodes lists a
    // loop's nodes, the node verbs (pause/resume/cancel/requeue) act on
    // a run's node, the run reads (turns/briefing/nodes/timeline)
    // describe a run. The catalog next door answers {loops: []} and the
    // fleet runs no loops — no row exists on screen to click through,
    // so the honest tail answers them all (the roster-gate class).
    for (const path of [
      "/api/workspaces/drover/loop-nodes",
      "/api/workspaces/drover/loop-runs/r1/turns",
      "/api/workspaces/drover/loop-runs/r1/briefing",
      "/api/workspaces/drover/loop-runs/r1/nodes",
      "/api/workspaces/drover/loop-runs/r1/timeline",
      "/api/workspaces/drover/loop-runs/r1/nodes/n1/pause",
      "/api/workspaces/drover/loop-runs/r1/nodes/n1/resume",
      "/api/workspaces/drover/loop-runs/r1/nodes/n1/cancel",
      "/api/workspaces/drover/loop-runs/r1/nodes/n1/requeue",
    ]) {
      const method = path.endsWith("/pause") || path.endsWith("/resume") || path.endsWith("/cancel") || path.endsWith("/requeue") ? "POST" : "GET";
      const res = await api(path, { method });
      expect(res.status, path).toBe(503);
      expect(await res.json(), path).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("answers the palette's dispatch telemetry with their 204 and feeds the scorer its empty signals", async () => {
    // The 1088 LIVE sweep (the 1074 rule, on the real app): every
    // dispatched command — the Go menu's "Open Marketplace", a palette
    // ⏎ — fires POST /api/cmd-palette/usage fire-and-forget (their
    // reportUsage → catch console.warn). Their declared success is 204
    // "Recorded" with no content and NO slot reads a body word, so the
    // fleet's answer is their own shape: received, nothing kept.
    const usage = await api("/api/cmd-palette/usage?profile=default", {
      method: "POST",
      body: JSON.stringify({ workspace: "drover", command_id: "app.open.marketplace", query: "" }),
    });
    expect(usage.status).toBe(204);
    expect(await usage.text()).toBe("");
    expect(tauri.state.reports).toContain("mapped POST /api/cmd-palette/usage");
    // rank-signals answers the EMPTY signals over their daemon's OWN v1
    // weights (0.18 piece 6: the fixture the vendored tree's stories
    // import — the numbers a fresh profile gets; a zeroed object would
    // collapse every match score and scramble the palette). The rest of
    // the family stays on the tail CONSCIOUSLY: personalization has no
    // consumer beyond the type, clients lives only in their mocks, and
    // the views/view-sessions family is the program-view machinery the
    // fleet's catalog rows (no view payloads) never open — zero burns
    // in the live drive.
    const signals = await api("/api/cmd-palette/rank-signals?workspace=drover&profile=default");
    expect(signals.status).toBe(200);
    const body = (await signals.json()) as Record<string, unknown>;
    expect(body.usage).toEqual([]);
    expect(body.pins).toEqual([]);
    expect(body.query_hits).toEqual([]);
    expect(body.revision).toBe("drover:empty-signals");
    const weights = body.weights as Record<string, unknown>;
    expect(weights.match_exact).toBe(1000);
    expect(weights.ghost_min_score).toBe(900);
    expect(weights.group_order).toContain("Curated");
    expect(tauri.state.reports).toContain("mapped GET /api/cmd-palette/rank-signals");
    for (const [method, path] of [
      ["GET", "/api/cmd-palette/personalization"],
      ["POST", "/api/cmd-palette/clients"],
      ["GET", "/api/cmd-palette/views/desk"],
      ["POST", "/api/cmd-palette/views/desk/open"],
      ["POST", "/api/cmd-palette/view-sessions/v1"],
      ["POST", "/api/cmd-palette/view-sessions/v1/events"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  // ---- the dock pages (their Go menu surfaces with no fleet subject) ----
  // ---- Marketplace and Automations: the honest empty, their words. ----

  it("answers the Activity depth's audit pair with the fleet's honest empties", async () => {
    // The 1094 sweep's machine-verified pair: the dashboard window's
    // /activity route (their "See everything" gesture) reads the
    // permission rollup — their heatmap, the sentence, the per-agent
    // chips — and the newest entries — their log rows — on every mount
    // (use-activity-page). The fleet keeps NO decision store: an
    // approval lives on the host whose pane asked for it (the pane's
    // screen is the record, the 695 law), the desk writes no audit
    // rows. Their honest word is the empty roster (the 1086 reports
    // precedent); the rollup bounds derive from the query's own days
    // word — the page always asks 14, their schema default is 30 — so
    // `until` parses for their day series and the window is the one
    // they asked about, not a stored fact. The 503 tail here would
    // leak the machine word into their Activity error slot the first
    // time the route is visited ("Couldn't load activity" renders
    // error.message verbatim — the 1082 slot class).
    const entries = await api("/api/permissions?days=14&unattended=true");
    expect(entries.status).toBe(200);
    expect(await entries.json()).toEqual({ entries: [] });
    const rollup = await api("/api/permissions/rollup?days=14&unattended=true");
    expect(rollup.status).toBe(200);
    const body = (await rollup.json()) as { rollups: unknown[]; since: string; until: string };
    expect(body.rollups).toEqual([]);
    expect(Date.parse(body.until) - Date.parse(body.since)).toBe(14 * 24 * 60 * 60 * 1000);
    // Their schema's own default (30) answers the bare query; the
    // clamp follows their documented range (1 through 90).
    const bare = await api("/api/permissions/rollup");
    const bareBody = (await bare.json()) as { since: string; until: string };
    expect(Date.parse(bareBody.until) - Date.parse(bareBody.since)).toBe(30 * 24 * 60 * 60 * 1000);
    const clamped = await api("/api/permissions/rollup?days=400");
    const clampedBody = (await clamped.json()) as { since: string; until: string };
    expect(Date.parse(clampedBody.until) - Date.parse(clampedBody.since)).toBe(
      30 * 24 * 60 * 60 * 1000,
    );
    expect(tauri.state.reports).toContain("mapped GET /api/permissions");
    expect(tauri.state.reports).toContain("mapped GET /api/permissions/rollup");
  });

  it("carries the dock's vault row in the catalog: the Go menu mirrors the strip", async () => {
    // Their app-catalog puts Vault on dock group 4, and the 1094 sweep
    // drove the rail item live: the click opened the vault window and
    // the roster answered mapped. Their go-menu law is "groups and
    // order mirror the dock strip exactly, so the two ways to reach a
    // surface teach the same map" — the catalog row is the declaration
    // of a command their dispatcher already handles (the dock click
    // burned window.open -> 200 over the real relay).
    const vault = DOCK_APPS.find(([id]) => id === "vault");
    expect(vault).toEqual(["vault", "Open Vault", "key-round"]);
    const catalog = chromeCommands().find(row => row.id === "app.open.vault");
    expect(catalog).toMatchObject({
      title: "Open Vault",
      section: "Apps",
      action: { kind: "navigate", app: "vault" },
    });
  });


  it("answers the marketplace catalog with their no-sources empty", async () => {
    const res = await api("/api/marketplace?q=ssh&category=network");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      total: number;
      revision: string;
      stale: boolean;
      sources: unknown[];
      categories: unknown[];
      items: unknown[];
    };
    // No feed registered — no items, no categories, nothing stale; the
    // revision is the stable empty fingerprint (their 409 restart rule
    // never fires on a catalog that cannot change).
    expect(body).toEqual({ total: 0, revision: "", stale: false, sources: [], categories: [], items: [] });
    // The category page reads the SAME door with a category filter —
    // the same empty under every filter word.
    const paged = await api("/api/marketplace/sections");
    expect(paged.status).toBe(200);
    const sBody = (await paged.json()) as { revision: string; stale: boolean; sources: unknown[]; sections: unknown[] };
    expect(sBody).toEqual({ revision: "", stale: false, sources: [], sections: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/marketplace");
    expect(tauri.state.reports).toContain("mapped GET /api/marketplace/sections");
  });

  it("answers the marketplace sources and refresh with their nothing-registered words", async () => {
    const sources = await api("/api/marketplace/sources");
    expect(sources.status).toBe(200);
    expect(await sources.json()).toEqual({ sources: [] });
    // The refresh button refreshes nothing — a truthful 200, not a
    // lying 503 (the affordance stays usable and honest).
    const refresh = await api("/api/marketplace/refresh", { method: "POST" });
    expect(refresh.status).toBe(200);
    expect(await refresh.json()).toEqual({ sources: [] });
    expect(tauri.state.reports).toContain("mapped POST /api/marketplace/refresh");
  });

  it("speaks the add-source and entry-detail doors' fleet words", async () => {
    const addBody = JSON.stringify({ ref: "github.com/example/plugins", name: "example" });
    // The Add plugin marketplace… dialog runs the dry_run preview, then
    // the register; its failure banner renders the body's word verbatim
    // (the 1082 slot) — the fleet's word instead of the machine's.
    const preview = await api("/api/marketplace/sources?dry_run=true", {
      method: "POST",
      body: addBody,
    });
    expect(preview.status).toBe(503);
    expect(await preview.json()).toEqual({
      error:
        "drover: the fleet feeds no marketplace — a registered source would not survive the next list of sources",
    });
    const register = await api("/api/marketplace/sources", { method: "POST", body: addBody });
    expect(register.status).toBe(503);
    expect(await register.json()).toEqual({
      error:
        "drover: the fleet feeds no marketplace — a registered source would not survive the next list of sources",
    });
    expect(tauri.state.reports).toContain("mapped POST /api/marketplace/sources");
    // The detail deep-link: their classifier keys the status — 404
    // renders their own not-found state, which says the truth (the
    // catalog holds no entries at all); the tail's 503 rendered
    // "Unable to load this item" with the machine word in the cause
    // line. The desk client only: no computer-scoped caller exists for
    // the marketplace (their adapters ride the plain apiClient) — a /c
    // URL would be a door nobody knocks on; the tail answers it.
    const detail = await api("/api/marketplace/entries/neon?source=community");
    expect(detail.status).toBe(404);
    expect(await detail.json()).toEqual({
      error: "drover: no marketplace entry 'neon' — the fleet keeps no catalog at all",
    });
    expect(tauri.state.reports).toContain("mapped GET /api/marketplace/entries/neon");
  });

  it("answers the automations lists with their empty scheduled words", async () => {
    const triggers = await api("/api/automation/triggers?enabled=true");
    expect(triggers.status).toBe(200);
    const tBody = (await triggers.json()) as {
      page: { has_more: boolean; limit: number; total: number };
      triggers: unknown[];
    };
    expect(tBody).toEqual({ page: { has_more: false, limit: 50, total: 0 }, triggers: [] });
    const jobs = await api("/api/automation/jobs");
    expect(jobs.status).toBe(200);
    const jBody = (await jobs.json()) as {
      page: { has_more: boolean; limit: number; total: number };
      jobs: unknown[];
    };
    expect(jBody).toEqual({ jobs: [], page: { has_more: false, limit: 50, total: 0 } });
    // Their own handler's word omits the page field — the fixture
    // speaks, not the type.
    const runs = await api("/api/automation/runs?live=true");
    expect(runs.status).toBe(200);
    expect(await runs.json()).toEqual({ runs: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/automation/triggers");
    expect(tauri.state.reports).toContain("mapped GET /api/automation/jobs");
    expect(tauri.state.reports).toContain("mapped GET /api/automation/runs");
  });

  it("answers the automation suggestions empty under every scope label", async () => {
    // The fleet's asks speak in loop-requests — none of them are
    // automation suggestions; one fleet under every scope label.
    const aggregate = await api("/api/automation/suggestions");
    expect(aggregate.status).toBe(200);
    expect(await aggregate.json()).toEqual({ suggestions: [] });
    const scoped = await api("/api/workspaces/drover/automation/suggestions?status=pending");
    expect(scoped.status).toBe(200);
    expect(await scoped.json()).toEqual({ suggestions: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/automation/suggestions");
    expect(tauri.state.reports).toContain("mapped GET /api/workspaces/drover/automation/suggestions");
  });

  it("serves the computer-scoped automation reads and the settings-apply poll", async () => {
    // The 1089 live sweep (the real app, both host scopes burning): the
    // Automations window reads jobs per DISCOVERED HOST — every fleet
    // row becomes a computer scope through apiClientFor — and the
    // settings shell polls apply records for its restart-readiness
    // banner while any settings page is open. The fleet runs no
    // scheduler on any machine and keeps no config generations: the
    // computer-scoped read repeats the desk door's own empty byte for
    // byte (one truth, N doors — the 1051 law; the 1062 scoped
    // transport), and the apply poll reads their schema's own empty
    // roster (the 1086 reports precedent — empty = no pending applies,
    // exactly what the fleet's settings mean). The per-job writes ride
    // job rows no empty list renders — the honest tail answers them
    // (the tail names the bare path: the query rides past the match,
    // the 1085 law).
    const desk = await api("/api/automation/jobs");
    const scoped = await api("/c/test-host-a/api/automation/jobs?scope=all");
    expect(scoped.status).toBe(200);
    expect(await scoped.json()).toEqual(await desk.json());
    const other = await api("/c/test-host-b/api/automation/jobs");
    expect(other.status).toBe(200);
    expect(await other.json()).toEqual({ jobs: [], page: { has_more: false, limit: 50, total: 0 } });
    const scopedTriggers = await api("/c/test-host-a/api/automation/triggers");
    expect(scopedTriggers.status).toBe(200);
    expect(await scopedTriggers.json()).toEqual({
      page: { has_more: false, limit: 50, total: 0 },
      triggers: [],
    });
    expect(tauri.state.reports).toContain("mapped GET /c/test-host-a/api/automation/jobs");
    expect(tauri.state.reports).toContain("mapped GET /c/test-host-b/api/automation/jobs");
    const apply = await api("/api/settings/apply?limit=1");
    expect(apply.status).toBe(200);
    expect(await apply.json()).toEqual({ entries: [] });
    const unfiltered = await api("/api/settings/apply");
    expect(unfiltered.status).toBe(200);
    expect(await unfiltered.json()).toEqual({ entries: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/settings/apply");
    const create = await api("/c/test-host-a/api/automation/jobs", {
      method: "POST",
      body: JSON.stringify({ name: "nightly" }),
    });
    expect(create.status).toBe(503);
    expect(await create.json()).toEqual({
      code: 503,
      message: "drover: /c/test-host-a/api/automation/jobs is not mapped yet",
    });
  });

  // ---- the composer sends' tracked journey (the queue strip's truth) ----
  // The send's entry is the app's memory; the store's tracked row (the
  // engine polls it to its end, BACKLOG #29) is the journey's truth —
  // the doors ask it instead of spinning "Sending…" past the end. Their
  // queue row's status is a CLOSED set (queued | dispatching | sent |
  // failed | canceled): the live journey speaks "dispatching" (the
  // host's middle word is the TASK's lane, not the entry's), an end
  // word empties the strip the way their daemon's pending-only list
  // does.

  async function sendLivePrompt(): Promise<void> {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/workspaces/drover/sessions/d-live/prompt", {
      method: "POST",
      body: JSON.stringify({ messages: [{ parts: [{ text: "continue the work" }] }] }),
    });
    expect(res.status).toBe(202);
  }

  it("serves the queue strip's one dispatching row while the tracked send is live", async () => {
    await sendLivePrompt();
    // The strip's row speaks the ENTRY's word, not the task's lane: the
    // store's row is live, so the closed set's only honest word for a
    // handed-off entry is "dispatching" — the host's queued/running
    // middle words never leak into the queue strip.
    tauri.state.taskWords["task-strip-1"] = "live";
    const res = await api("/api/workspaces/drover/sessions/d-live/prompt/queue");
    expect(res.status).toBe(200);
    const body = (await res.json()) as { inputs: Array<Record<string, unknown>> };
    expect(body.inputs).toHaveLength(1);
    expect(body.inputs[0]).toMatchObject({
      id: "task-strip-1",
      session_id: "d-live",
      status: "dispatching",
      mode: "queue",
      delivery: "after_turn",
      held: false,
      queue_generation: 0,
    });
    expect(body.inputs[0]?.text).toBe("continue the work");
    // The 690 stamp law: the second poll reads the same enqueued_at —
    // a stamp their cache reads must not move without news.
    const again = await api("/api/workspaces/drover/sessions/d-live/prompt/queue");
    const againBody = (await again.json()) as { inputs: Array<Record<string, unknown>> };
    expect(againBody.inputs[0]?.enqueued_at).toBe(body.inputs[0]?.enqueued_at);
    // The clear never cancels implicitly: the row survives, cleared 0.
    const clear = await api("/api/workspaces/drover/sessions/d-live/prompt/queue", {
      method: "DELETE",
    });
    const clearBody = (await clear.json()) as { cleared_count: number; inputs: unknown[] };
    expect(clearBody.cleared_count).toBe(0);
    expect(clearBody.inputs).toHaveLength(1);
  });

  it("closes the strip's row when the store's poll speaks the end — and forgets it", async () => {
    await sendLivePrompt();
    tauri.state.taskWords["task-strip-1"] = "done";
    const res = await api("/api/workspaces/drover/sessions/d-live/prompt/queue");
    const body = (await res.json()) as { inputs: unknown[] };
    expect(body.inputs).toEqual([]);
    // The memory forgot the ended send: the next poll asks the store
    // no more (one truth read per journey, none after its end).
    const before = tauri.state.truthCalls;
    const second = await api("/api/workspaces/drover/sessions/d-live/prompt/queue");
    const secondBody = (await second.json()) as { inputs: unknown[] };
    expect(secondBody.inputs).toEqual([]);
    expect(tauri.state.truthCalls).toBe(before);
  });

  it("ends a stop at the tracked truth: an ended send says nothing-in-flight without the wire", async () => {
    // A live journey's stop rides the cancel wire — the real verb.
    await sendLivePrompt();
    tauri.state.taskWords["task-strip-1"] = "live";
    const liveStop = await api("/api/workspaces/drover/sessions/d-live/prompt/cancel", {
      method: "POST",
    });
    expect(await liveStop.json()).toMatchObject({ outcome: "canceled", session_id: "d-live" });
    expect(tauri.state.cancelCalls).toBe(1);
    // A second stop finds nothing — the stop closed the journey's memory.
    const again = await api("/api/workspaces/drover/sessions/d-live/prompt/cancel", {
      method: "POST",
    });
    expect(await again.json()).toMatchObject({ outcome: "nothing-in-flight", session_id: "d-live" });
    expect(tauri.state.cancelCalls).toBe(1);
    // An ended send's stop is the same verdict WITHOUT burning a cancel
    // on a task the fleet already spoke to its end (the 676 rule).
    tauri.state.nextTask = "task-strip-2";
    await sendLivePrompt();
    tauri.state.taskWords["task-strip-2"] = "failed";
    const deadStop = await api("/api/workspaces/drover/sessions/d-live/prompt/cancel", {
      method: "POST",
    });
    expect(await deadStop.json()).toMatchObject({ outcome: "nothing-in-flight", session_id: "d-live" });
    expect(tauri.state.cancelCalls).toBe(1);
  });

  it("replays only an open journey: the same key over an ended task dispatches fresh", async () => {
    tauri.state.snap = fleetSnapshot();
    const send = () =>
      api("/api/workspaces/drover/sessions/d-live/prompt", {
        method: "POST",
        body: JSON.stringify({
          idempotency_key: "k-1054",
          messages: [{ parts: [{ text: "go on" }] }],
        }),
      });
    const first = await send();
    const firstBody = (await first.json()) as { prompt: { entry_id: string; replayed: boolean } };
    expect(firstBody.prompt).toMatchObject({ entry_id: "task-strip-1", replayed: false });
    // The retry with the SAME key rides the same queued task — no
    // second dispatch, the daemon's replayed word.
    const retry = await send();
    const retryBody = (await retry.json()) as { prompt: { entry_id: string; replayed: boolean } };
    expect(retryBody.prompt).toMatchObject({ entry_id: "task-strip-1", replayed: true });
    expect(tauri.state.resumeCalls).toBe(1);
    // The store's poll spoke the end: the key is a consumed entry — the
    // retry is a NEW send (a replayed:true over a dead task would pin
    // their chip to an entry no queue serves).
    tauri.state.taskWords["task-strip-1"] = "done";
    tauri.state.nextTask = "task-strip-2";
    const fresh = await send();
    const freshBody = (await fresh.json()) as { prompt: { entry_id: string; replayed: boolean } };
    expect(freshBody.prompt).toMatchObject({ entry_id: "task-strip-2", replayed: false });
    expect(tauri.state.resumeCalls).toBe(2);
  });

  it("steers only an open journey: an ended (unpolled) entry meets their not-found word", async () => {
    await sendLivePrompt();
    tauri.state.taskWords["task-strip-1"] = "vanished";
    const res = await api("/api/workspaces/drover/sessions/d-live/prompt/queue/task-strip-1/steer", {
      method: "POST",
      body: JSON.stringify({ text: "skip the tests" }),
    });
    expect(res.status).toBe(404);
    expect(await res.json()).toEqual({ error: "Queued input not found: task-strip-1" });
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

  // ---- the workflow queue speaks the WAIT's age (the workflow-entity hunt) ----
  // The queue's backlog word used to age from the workflow's BIRTH: a
  // re-armed old row (R on an ended workflow — created days ago, armed a
  // minute ago) warned "oldest waiting 3d" from created_at. The wait
  // began when the row ENTERED armed — state_changed_at. And an empty
  // queue said "queued right now" on every poll (oldest_queued_at =
  // iso(now)) — a per-answer stamp claiming an enqueue that never was.

  it("ages the queue from the wait, not the birth: a re-armed old row waits as long as it has been armed", async () => {
    // armed a day after birth, waiting 2 minutes: the backlog word is 2m
    // (their card renders "oldest waiting 2m"), not 1d 2m.
    const base = 1_700_000_000_000;
    const now = base + 10 * 60_000;
    const reArmed = {
      id: "w-rearm",
      name: "re-armed",
      lane: "armed" as const,
      state: "armed",
      dst_agent: "local",
      note: null,
      iterations: 0,
      max_iterations: 1,
      require_gate: false,
      created_at: base - 86_400_000, // born a day before the snapshot
      state_changed_at: base + 480_000, // armed two minutes before `now`
      join: "all",
      sources: [],
      prompt: "again",
    };
    const d = taskDashboardOf([reArmed], base, now) as {
      queue: { backlog_warning: boolean; oldest_queue_age_ms: number; oldest_queued_at: string; total: number };
    };
    expect(d.queue.total).toBe(1);
    expect(d.queue.backlog_warning).toBe(true); // 2m > their 60s threshold
    expect(d.queue.oldest_queue_age_ms).toBe(120_000);
    expect(d.queue.oldest_queued_at).toBe(bridge.iso(base + 480_000));
    // The birth stamp never leaks into the queue's age word.
    expect(d.queue.oldest_queue_age_ms).not.toBe(now - (base - 86_400_000));
    // A live dispatch speaks its iteration as the attempt (no clamp).
    const fired = { ...reArmed, id: "w-fire", name: "fired one", lane: "active" as const, state: "fired", iterations: 2, max_iterations: 3, fired_task: "task-r2", state_changed_at: base - 30_000 };
    const live = taskDashboardOf([fired], base, now) as {
      active_runs: { items: Array<{ attempt: number; max_attempts: number }> };
    };
    expect(live.active_runs.items[0]?.attempt).toBe(2);
    expect(live.active_runs.items[0]?.max_attempts).toBe(3);
  });

  it("leaves an empty queue silent: no oldest-queued stamp pretending a fresh enqueue", async () => {
    // The fixture board holds gated/fired/done rows — nothing armed, the
    // queue is EMPTY. Their card says "nothing waiting"; the schema's
    // timestamp slot stays unsaid ("") and says the SAME word on the
    // next poll — no per-answer clock churn.
    tauri.state.snap = fleetSnapshot();
    const first = await api("/api/observe/tasks/dashboard");
    const firstBody = (await first.json()) as {
      dashboard: { queue: { total: number; backlog_warning: boolean; oldest_queue_age_ms: number; oldest_queued_at: string } };
    };
    expect(firstBody.dashboard.queue.total).toBe(0);
    expect(firstBody.dashboard.queue.backlog_warning).toBe(false);
    expect(firstBody.dashboard.queue.oldest_queue_age_ms).toBe(0);
    expect(firstBody.dashboard.queue.oldest_queued_at).toBe("");
    const second = await api("/api/observe/tasks/dashboard");
    const secondBody = (await second.json()) as typeof firstBody;
    expect(secondBody.dashboard.queue.oldest_queued_at).toBe("");
    // One armed row speaks: the slot names the armed moment (already
    // pinned by age in the pure-layer test above — here the door agrees).
    const armedSnap = fleetSnapshot();
    armedSnap.workflows.push({
      id: "w-arm",
      name: "armed one",
      lane: "armed",
      state: "armed",
      dst_agent: "local",
      note: null,
      iterations: 0,
      max_iterations: 1,
      require_gate: false,
      created_at: 1_699_999_000_000,
      state_changed_at: 1_699_999_900_000,
      join: "all",
      sources: [],
      prompt: "wait",
    });
    tauri.state.snap = armedSnap;
    const third = await api("/api/observe/tasks/dashboard");
    const thirdBody = (await third.json()) as typeof firstBody;
    expect(thirdBody.dashboard.queue.total).toBe(1);
    expect(thirdBody.dashboard.queue.oldest_queued_at).toBe(bridge.iso(1_699_999_900_000));
  });

  // ---- the daemon-machinery hunt (1068): scheduler + tool-approvals ----
  // The tasks dashboard's queue section rendered a MISSING status as a
  // green "Running" pill (the failure rendered as success) and the
  // settings General page's remembered-decisions section showed an
  // error banner — both consumers now speak the fleet's truth in their
  // own shapes, derived from the same derivation the dashboard door
  // speaks.

  it("speaks the scheduler status from the board — the dashboard's own numbers", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/scheduler");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      scheduler: {
        active_claim_count: number;
        as_of: string;
        needs_attention_run_count: number;
        paused: boolean;
        paused_task_count: number;
        queued_run_count: number;
        starved_run_count: number;
      };
    };
    // Agreement by construction: running claims are the live dispatch
    // (the dashboard's running_runs), waiting runs are the armed queue
    // (queue.total — the fixture board holds gated/fired/done, nothing
    // armed), attention is the parked gate (awaiting_approval).
    expect(body.scheduler).toEqual({
      active_claim_count: 1,
      as_of: bridge.iso(1_700_000_000_000),
      needs_attention_run_count: 1,
      paused: false, // the engine dispatches — the green pill is TRUE here
      paused_task_count: 0, // the fleet pauses nothing (honest zero)
      queued_run_count: 0,
      starved_run_count: 0, // no starvation concept (honest zero)
    });
    // The unsaid words stay unsaid: no cycle counters, no pause story.
    expect(JSON.stringify(body.scheduler)).not.toContain("counters");
    expect(JSON.stringify(body.scheduler)).not.toContain("paused_by");
    expect(tauri.state.reports).toContain("mapped GET /api/scheduler");
  });

  it("queues the armed rows: the backlog and the status count the same wait", async () => {
    const snap = fleetSnapshot();
    snap.workflows.push({
      id: "w-arm",
      name: "armed one",
      lane: "armed",
      state: "armed",
      dst_agent: "local",
      note: null,
      iterations: 0,
      max_iterations: 1,
      require_gate: false,
      created_at: 1_699_999_000_000,
      state_changed_at: 1_699_999_900_000,
      join: "all",
      sources: [],
      prompt: "wait",
    });
    tauri.state.snap = snap;
    const status = await api("/api/scheduler");
    const s = (await status.json()) as { scheduler: { queued_run_count: number } };
    expect(s.scheduler.queued_run_count).toBe(1);
    const res = await api("/api/scheduler/backlog?scope=all&include_paused=true&limit=5");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      backlog: {
        total: number;
        runs: Array<{
          run: { id: string; task_id: string; status: string };
          task: { title: string; effective_paused: boolean; status: string };
        }>;
      };
    };
    // total is the queue's WHOLE truth; runs obey their page limit (5
    // over one armed row).
    expect(body.backlog.total).toBe(1);
    expect(body.backlog.runs).toHaveLength(1);
    // The row speaks the task doors' own pre-fire words: the house
    // `${id}#next` run family and the workflow's name as the title.
    expect(body.backlog.runs[0]?.run).toMatchObject({ id: "w-arm#next", task_id: "w-arm" });
    expect(body.backlog.runs[0]?.task).toMatchObject({
      title: "armed one",
      status: "ready", // taskStateOf's word for armed — the dashboard's word
      effective_paused: false, // the pill renders "Queued", which is what it is
    });
    expect(tauri.state.reports).toContain("mapped GET /api/scheduler/backlog");
  });

  it("answers the remembered-decisions door with the fleet's empty memory", async () => {
    const res = await api("/api/tool-approval-grants?workspace_id=drover");
    expect(res.status).toBe(200);
    // The NEEDS YOU gate asks every dispatch — nothing is ever stored,
    // so the empty list IS the truth and their section renders its own
    // empty state instead of an error banner.
    expect(await res.json()).toEqual({ grants: [], total: 0 });
    expect(tauri.state.reports).toContain("mapped GET /api/tool-approval-grants");
  });

  it("refuses the daemon's write verbs: no lever, no stored decision, no capture base", async () => {
    // The refusal family ON PURPOSE (the PATCH rule): pause/resume/
    // drain pretend a lever over an engine whose pace belongs to the
    // workflows' own deadlines; set/revoke grants would store a
    // decision the next GET wouldn't return; the support-bundle family
    // would pretend to gather a capture base the fleet does not keep.
    for (const [method, path] of [
      ["POST", "/api/scheduler/pause"],
      ["POST", "/api/scheduler/resume"],
      ["POST", "/api/scheduler/drain"],
      ["PUT", "/api/tool-approval-grants"],
      ["DELETE", "/api/tool-approval-grants/g1"],
      ["POST", "/api/support/bundles"],
      ["GET", "/api/support/bundles/op-1"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  // ---- the tasks-depth hunt, piece A (1069): the route-driven reads ----
  // Every navigation of the tasks route preloaded the list, the inbox
  // badge and (dashboard mode) the queue reads; the board's live rows
  // drove detail+runs by hover and click — all of them answered the
  // lying 503. The catalog now speaks the dashboard's own derivation.

  it("speaks the catalog from the board: the dashboard's rows, their list words", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/tasks?limit=2");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      facets: { owners: unknown[]; statuses: Array<{ count: number; status: string }> };
      page: { has_more: boolean; limit: number; total: number };
      tasks: Array<{
        id: string;
        status: string;
        workspace_id: string;
        current_run_id?: string;
        active_run?: { id: string; status: string; max_attempts: number };
      }>;
    };
    // The facets count the WHOLE board (the corpus, not the page) —
    // the same numbers the dashboard's breakdown speaks; no owner
    // facets (no ownership rows exist).
    expect(body.facets.owners).toEqual([]);
    expect(body.facets.statuses.map((r) => [r.status, r.count])).toEqual([
      ["in_progress", 1],
      ["needs_attention", 1],
      ["completed", 1],
    ]);
    // The board serves whole: has_more false, their limit spoken back.
    expect(body.page).toEqual({ has_more: false, limit: 2, total: 3 });
    expect(body.tasks).toHaveLength(2);
    expect(body.tasks[0]).toMatchObject({
      id: "w-gate",
      status: "needs_attention",
      workspace_id: "drover",
    });
    // The live dispatch's run: the iteration budget and the desk label.
    const fired = body.tasks.find((t) => t.id === "w-loop");
    expect(fired).toBeDefined();
    expect(fired?.current_run_id).toBe("task-live");
    expect(fired?.active_run).toMatchObject({ id: "task-live", status: "running", max_attempts: 3 });
    // An ended row carries no active_run (their active_run means live).
    expect(body.tasks[0]?.active_run).toBeUndefined();
    expect(tauri.state.reports).toContain("mapped GET /api/tasks");
  });

  it("filters the catalog by their status word and their query", async () => {
    tauri.state.snap = fleetSnapshot();
    const byStatus = await api("/api/tasks?status=needs_attention");
    const s = (await byStatus.json()) as { page: { total: number }; tasks: Array<{ id: string }> };
    expect(s.page.total).toBe(1);
    expect(s.tasks[0]?.id).toBe("w-gate");
    const byQuery = await api("/api/tasks?query=loop");
    const q = (await byQuery.json()) as { page: { total: number }; tasks: Array<{ id: string }> };
    expect(q.page.total).toBe(1);
    expect(q.tasks[0]?.id).toBe("w-loop");
    const none = await api("/api/tasks?status=failed");
    const n = (await none.json()) as { page: { total: number }; tasks: unknown[] };
    expect(n.page.total).toBe(0);
    expect(n.tasks).toEqual([]);
  });

  it("mirrors the board into the inbox lanes: gates ask, failures speak, live work is mine", async () => {
    const snap = fleetSnapshot();
    snap.workflows.push({
      id: "w-fail",
      name: "failed one",
      lane: "ended",
      state: "ended:failed",
      dst_agent: "local",
      note: "partner refused the replay",
      iterations: 1,
      max_iterations: 1,
      require_gate: false,
      fired_task: "task-f1",
      created_at: 1_699_998_000_000,
      state_changed_at: 1_699_998_600_000,
      join: "all",
      sources: [],
      prompt: "x",
    });
    tauri.state.snap = snap;
    const res = await api("/api/observe/tasks/inbox?limit=1");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      inbox: {
        archived_total: number;
        unread_total: number;
        page: { has_more: boolean; total: number };
        groups: Array<{
          lane: string;
          count: number;
          unread_count: number;
          items?: Array<{
            lane: string;
            approval_state?: string;
            run?: { id: string; status: string; error?: string };
            task: { id: string; status: string };
            triage: { read: boolean; archived: boolean };
          }>;
        }>;
      };
    };
    // Reading happens in the console: nothing is unread, nothing was
    // archived — the badge stays quiet while the attention door keeps
    // the !! N loud.
    expect(body.inbox.unread_total).toBe(0);
    expect(body.inbox.archived_total).toBe(0);
    // The done row has no lane (their work is over, nothing to triage).
    expect(body.inbox.page).toEqual({ has_more: false, limit: 1, total: 3 });
    expect(body.inbox.groups.map((g) => g.lane)).toEqual(["approvals", "failed_runs", "my_work"]);
    const lanes = Object.fromEntries(body.inbox.groups.map((g) => [g.lane, g]));
    // The gate IS an approval ask — their manual/pending words.
    expect(lanes.approvals).toMatchObject({ count: 1, unread_count: 0 });
    expect(lanes.approvals?.items?.[0]).toMatchObject({
      lane: "approvals",
      approval_state: "pending",
      task: { id: "w-gate", status: "needs_attention" },
    });
    // The failed end IS a failed run, the board's note as the error.
    expect(lanes.failed_runs?.items?.[0]?.run).toMatchObject({
      id: "task-f1",
      status: "failed",
      error: "partner refused the replay",
    });
    // The live dispatches are my_work.
    expect(lanes.my_work?.items?.[0]?.task).toMatchObject({ id: "w-loop", status: "in_progress" });
    // Triage reads true — the operator watches the console.
    expect(lanes.approvals?.items?.[0]?.triage).toMatchObject({ read: true, archived: false });
    expect(tauri.state.reports).toContain("mapped GET /api/observe/tasks/inbox");
  });

  it("speaks the task detail and their not-found word for unknown ids", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/tasks/w-loop");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      task: {
        summary: { id: string; title: string };
        task: { id: string; status: string };
        runs: Array<{ id: string; status: string }>;
      };
    };
    // The summary and the record are the same row — the workflow.
    expect(body.task.summary).toMatchObject({ id: "w-loop", title: "looping" });
    expect(body.task.task).toMatchObject({ id: "w-loop", status: "in_progress" });
    // The runs slot carries the current dispatch.
    expect(body.task.runs).toHaveLength(1);
    expect(body.task.runs[0]).toMatchObject({ id: "task-live", status: "running" });
    const missing = await api("/api/tasks/nope");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "task_not_found", message: "drover: no workflow nope" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/tasks/w-loop");
  });

  it("speaks the run rows state-aware: running live, pending armed, completed done", async () => {
    const snap = fleetSnapshot();
    snap.workflows.push({
      id: "w-arm",
      name: "armed one",
      lane: "armed",
      state: "armed",
      dst_agent: "local",
      note: null,
      iterations: 0,
      max_iterations: 1,
      require_gate: false,
      created_at: 1_699_999_000_000,
      state_changed_at: 1_699_999_900_000,
      join: "all",
      sources: [],
      prompt: "wait",
    });
    tauri.state.snap = snap;
    const live = await api("/api/tasks/w-loop/runs");
    const l = (await live.json()) as { runs: Array<{ id: string; status: string }> };
    expect(l.runs[0]).toMatchObject({ id: "task-live", status: "running" });
    // The armed row speaks the pre-fire family — the same word the
    // queue's backlog row speaks next door.
    const armed = await api("/api/tasks/w-arm/runs");
    const a = (await armed.json()) as { runs: Array<{ id: string; status: string }> };
    expect(a.runs[0]).toMatchObject({ id: "w-arm#next", status: "pending" });
    // An ended dispatch is NOT running: the end word, state-aware.
    const done = await api("/api/tasks/w-done/runs");
    const d = (await done.json()) as { runs: Array<{ id: string; status: string }> };
    expect(d.runs[0]).toMatchObject({ id: "task-9", status: "completed" });
    // Their status filter applies to the rows.
    const filtered = await api("/api/tasks/w-loop/runs?status=failed");
    const f = (await filtered.json()) as { runs: unknown[] };
    expect(f.runs).toEqual([]);
    expect(tauri.state.reports).toContain("mapped GET /api/tasks/w-done/runs");
  });

  it("speaks the timeline from the journal: the workflow's own lines, their task.* words", async () => {
    tauri.state.snap = fleetSnapshot();
    // The journal tail newest-first (the peer pushes to the front —
    // the console's F3 order). Two lines belong to "looping", one to
    // another workflow, one is fleet noise.
    tauri.state.journal = [
      { t: 1_700_000_400_000, agent: null, line: "relay link lost — reconnecting" },
      { t: 1_700_000_300_000, agent: "kkk", line: "workflow looping tick error retry 1" },
      {
        t: 1_700_000_200_000,
        agent: "kkk",
        line: "workflow looping fired · iter 1/3 → task-live on kkk",
      },
      { t: 1_700_000_100_000, agent: "kkk", line: "workflow done one ended done" },
    ];
    const res = await api("/api/tasks/w-loop/timeline");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      timeline: Array<{
        actor: { kind: string; ref: string };
        event_id: string;
        event_type: string;
        origin: { kind: string };
        sequence: number;
        task: { id: string; identifier: string };
        timestamp: string;
      }>;
    };
    // Only THIS workflow's lines, the journal's own order (newest
    // first), classified by the feed's activityKind.
    expect(body.timeline).toHaveLength(2);
    expect(body.timeline[0]).toMatchObject({
      event_type: "task.error",
      sequence: 1_700_000_300_000,
      task: { id: "w-loop", identifier: "looping" },
      actor: { kind: "daemon", ref: "drover" },
    });
    expect(body.timeline[1]).toMatchObject({
      event_type: "task.started",
      sequence: 1_700_000_200_000,
    });
    // A name boundary: another workflow's lines stay out.
    const other = await api("/api/tasks/w-done/timeline");
    const o = (await other.json()) as { timeline: Array<{ event_type: string }> };
    expect(o.timeline).toHaveLength(1);
    expect(o.timeline[0]?.event_type).toBe("task.completed");
    // A workflow the journal never spoke: an honest empty, not a 503.
    const quiet = await api("/api/tasks/w-gate/timeline");
    const q = (await quiet.json()) as { timeline: unknown[] };
    expect(q.timeline).toEqual([]);
    expect(tauri.state.reports).toContain("mapped GET /api/tasks/w-loop/timeline");
  });

  it("speaks the inspect drawer: their tokens where true, the fleet's where only they exist", async () => {
    tauri.state.snap = fleetSnapshot();
    // The live dispatch: their "running" token (their copy is true),
    // the current_run riding the fired task.
    const live = await api("/api/tasks/w-loop/inspect");
    const l = (await live.json()) as {
      inspect: {
        as_of: string;
        target: string;
        next_action: string;
        scheduler: { paused: boolean; updated_at: string };
        current_run?: { run_id: string; status: string };
        recent_runs?: Array<{ run_id: string; status: string }>;
      };
    };
    expect(l.inspect.target).toBe("w-loop");
    expect(l.inspect.next_action).toBe("running");
    expect(l.inspect.scheduler).toEqual({
      paused: false,
      updated_at: bridge.iso(1_700_000_000_000),
    });
    expect(l.inspect.current_run).toMatchObject({ run_id: "task-live", status: "running" });
    expect(l.inspect.recent_runs).toHaveLength(1);
    // The parked gate: the fleet's own token (their drawer renders it
    // by its words), and NO run record — nothing has run yet.
    const gate = await api("/api/tasks/w-gate/inspect");
    const g = (await gate.json()) as {
      inspect: { next_action: string; current_run?: unknown; recent_runs?: unknown[] };
    };
    expect(g.inspect.next_action).toBe("waiting_for_human");
    expect(g.inspect.current_run).toBeUndefined();
    expect(g.inspect.recent_runs).toBeUndefined();
    // The ended row is terminal, its run speaking the end word.
    const done = await api("/api/tasks/w-done/inspect");
    const d = (await done.json()) as {
      inspect: { next_action: string; recent_runs?: Array<{ status: string }> };
    };
    expect(d.inspect.next_action).toBe("terminal");
    expect(d.inspect.recent_runs?.[0]).toMatchObject({ run_id: "task-9", status: "completed" });
    expect(tauri.state.reports).toContain("mapped GET /api/tasks/w-gate/inspect");
  });

  it("answers the reviews door with the fleet's empty machinery", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/tasks/w-loop/reviews");
    expect(res.status).toBe(200);
    // No judge profiles, no reviewed runs — the empty list IS the
    // truth.
    expect(await res.json()).toEqual({ reviews: [] });
    const missing = await api("/api/tasks/nope/reviews");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "task_not_found", message: "drover: no workflow nope" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/tasks/w-loop/reviews");
  });

  it("speaks the execution profile as the mirror of their configured story: the workflow runs itself", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/tasks/w-loop/execution-profile");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      profile: {
        task_id: string;
        coordinator: { mode: string };
        worker: { mode: string };
        review: Record<string, unknown>;
        participants: Record<string, unknown>;
        runtime: { mode: string };
        worktree: { mode: string };
        created_at: string;
        updated_at: string;
      };
    };
    // Every slot their "no overrides" word: the task's own agent
    // inherits both chairs, no judge machinery, no roster, no evidence
    // mode, and the worktree word the run rows already speak.
    expect(body.profile).toEqual({
      task_id: "w-loop",
      coordinator: { mode: "inherit" },
      worker: { mode: "inherit" },
      review: {},
      participants: {},
      runtime: { mode: "default" },
      worktree: { mode: "none" },
      // The profile is as old as the task and never updated — the
      // fleet keeps no profile record (stable words, no churn).
      created_at: bridge.iso(1_699_999_100_000),
      updated_at: bridge.iso(1_699_999_100_000),
    });
    const missing = await api("/api/tasks/nope/execution-profile");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "task_not_found", message: "drover: no workflow nope" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/tasks/w-loop/execution-profile");
  });

  // ---- the run-depth doors, piece Г (1072): the run-detail route's
  // ---- reads. A run id is the dispatch's own task id, or the pending
  // ---- family word (`${id}#next`) before the first fire.

  it("answers the run-detail route: the dispatch's own record", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/task-runs/task-live");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      run: {
        run: Record<string, unknown>;
        task: { id: string; workspace_id: string; current_run_id?: string };
        summary: { last_activity_at: string };
        session?: unknown;
      };
    };
    // The run row the lists already speak, state-aware, plus the one
    // stamp the board keeps while live (the fire itself).
    expect(body.run.run).toEqual({
      id: "task-live",
      task_id: "w-loop",
      status: "running",
      attempt: 1,
      queued_at: bridge.iso(1_699_999_600_000),
      started_at: bridge.iso(1_699_999_600_000),
      origin: { kind: "daemon", ref: "drover" },
      recovery_count: 0,
      resolved_worktree_mode: "none",
    });
    // The task's own catalog row (the desk label, the live dispatch).
    expect(body.run.task).toMatchObject({
      id: "w-loop",
      workspace_id: "drover",
      current_run_id: "task-live",
    });
    // The honest summary: the board's last transition ONLY — no token
    // metering, no cost, no their-session (the run lives on the host's
    // pane). No result words: the fleet keeps no result file store.
    expect(body.run.summary).toEqual({ last_activity_at: bridge.iso(1_699_999_600_000) });
    expect(body.run.session).toBeUndefined();
    expect(tauri.state.reports).toContain("mapped GET /api/task-runs/task-live");
  });

  it("speaks the ended run's end words: completed and failed", async () => {
    tauri.state.snap = fleetSnapshot();
    const done = await api("/api/task-runs/task-9");
    const d = (await done.json()) as { run: { run: Record<string, unknown> } };
    // The end stamp spoken; the fire time unsaid — the board keeps ONE
    // stamp per transition, speaking a start would invent a duration.
    expect(d.run.run).toEqual({
      id: "task-9",
      task_id: "w-done",
      status: "completed",
      attempt: 1,
      queued_at: bridge.iso(1_699_998_500_000),
      ended_at: bridge.iso(1_699_998_500_000),
      origin: { kind: "daemon", ref: "drover" },
      recovery_count: 0,
      resolved_worktree_mode: "none",
    });
    // A failed end speaks the board's note as the run's error — the
    // same WHY the console shows.
    const snap = fleetSnapshot();
    snap.workflows.push({
      id: "w-crash",
      name: "crashed one",
      lane: "ended",
      state: "ended:failed",
      dst_agent: "local",
      note: "partner refused the replay",
      iterations: 2,
      max_iterations: 3,
      require_gate: false,
      fired_task: "task-x",
      created_at: 1_699_997_000_000,
      state_changed_at: 1_699_997_500_000,
      join: "all",
      sources: [],
      prompt: "x",
    });
    tauri.state.snap = snap;
    const failed = await api("/api/task-runs/task-x");
    const f = (await failed.json()) as {
      run: { run: { status: string; error?: string; ended_at?: string; started_at?: string } };
    };
    expect(f.run.run.status).toBe("failed");
    expect(f.run.run.error).toBe("partner refused the replay");
    expect(f.run.run.ended_at).toBe(bridge.iso(1_699_997_500_000));
    expect(f.run.run.started_at).toBeUndefined();
  });

  it("speaks the pending run before the first fire; unknown ids meet the run's not-found word", async () => {
    tauri.state.snap = fleetSnapshot();
    // The family word arrives URL-encoded (`#` is a fragment to a URL).
    const res = await api("/api/task-runs/w-gate%23next");
    expect(res.status).toBe(200);
    const b = (await res.json()) as {
      run: { run: { id: string; status: string; started_at?: string; ended_at?: string } };
    };
    expect(b.run.run.id).toBe("w-gate#next");
    expect(b.run.run.status).toBe("pending");
    expect(b.run.run.started_at).toBeUndefined();
    expect(b.run.run.ended_at).toBeUndefined();
    const missing = await api("/api/task-runs/nope");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "task_run_not_found", message: "drover: no task run nope" },
    });
  });

  it("inspects the run: their extra words on the current record", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/runs/task-live/inspect");
    expect(res.status).toBe(200);
    const b = (await res.json()) as {
      inspect: {
        as_of: string;
        target: string;
        next_action: string;
        scheduler: { paused: boolean; updated_at: string };
        current_run?: Record<string, unknown>;
        recent_runs?: unknown[];
      };
    };
    expect(b.inspect.target).toBe("task-live");
    expect(b.inspect.next_action).toBe("running");
    expect(b.inspect.scheduler).toEqual({ paused: false, updated_at: bridge.iso(1_700_000_000_000) });
    // retries = attempt − 1, their formula, clamped; the claim-internal
    // words (claim token, bound session) stay unsaid — the board keeps
    // neither.
    expect(b.inspect.current_run).toEqual({
      run_id: "task-live",
      task_id: "w-loop",
      status: "running",
      attempt: 1,
      retries: 0,
      queued_at: bridge.iso(1_699_999_600_000),
      started_at: bridge.iso(1_699_999_600_000),
    });
    expect(b.inspect.recent_runs).toHaveLength(1);
    // The ended row: the end word in the history, no current run.
    const done = await api("/api/runs/task-9/inspect");
    const d = (await done.json()) as {
      inspect: { current_run?: unknown; recent_runs?: Array<Record<string, unknown>> };
    };
    expect(d.inspect.current_run).toBeUndefined();
    expect(d.inspect.recent_runs?.[0]).toEqual({
      run_id: "task-9",
      task_id: "w-done",
      status: "completed",
      attempt: 1,
      retries: 0,
      queued_at: bridge.iso(1_699_998_500_000),
      ended_at: bridge.iso(1_699_998_500_000),
    });
    // The parked gate's pending run: nothing has run — no records.
    const gate = await api("/api/runs/w-gate%23next/inspect");
    const g = (await gate.json()) as {
      inspect: { target: string; next_action: string; current_run?: unknown; recent_runs?: unknown };
    };
    expect(g.inspect.target).toBe("w-gate#next");
    expect(g.inspect.next_action).toBe("waiting_for_human");
    expect(g.inspect.current_run).toBeUndefined();
    expect(g.inspect.recent_runs).toBeUndefined();
    const missing = await api("/api/runs/nope/inspect");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "task_run_not_found", message: "drover: no task run nope" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/runs/task-live/inspect");
  });

  it("answers the run's reviews with the same empty machinery", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/task-runs/task-live/reviews");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ reviews: [] });
    const missing = await api("/api/task-runs/nope/reviews");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "task_run_not_found", message: "drover: no task run nope" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/task-runs/task-live/reviews");
  });

  it("refuses the run write family and the result pager", async () => {
    // The run verbs would pretend to drive a dispatch the console
    // drives (the PATCH rule); the result pager would read a result
    // file store the fleet keeps — no result_ref is ever spoken, their
    // drawer never fires; the review request and its verdict would
    // store a judgement nothing would render.
    for (const [method, path] of [
      ["POST", "/api/task-runs/task-live/cancel"],
      ["POST", "/api/task-runs/task-live/start"],
      ["POST", "/api/task-runs/task-live/complete"],
      ["POST", "/api/task-runs/task-live/fail"],
      ["POST", "/api/task-runs/task-live/attach-session"],
      ["POST", "/api/runs/task-live/release"],
      ["POST", "/api/runs/task-live/fail"],
      ["POST", "/api/runs/task-live/recover"],
      ["POST", "/api/runs/task-live/retry"],
      ["POST", "/api/task-runs/task-live/reviews"],
      ["GET", "/api/task-runs/task-live/result"],
      ["GET", "/api/task-reviews/r-1"],
      ["POST", "/api/task-reviews/r-1/verdict"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  // ---- the vault hunt (1074): their OS chrome grew live vault
  // ---- consumers since 1064 — the palette's Vault section, the vault
  // ---- window/route preload, the MCP add-dialogs and the loop input
  // ---- catalogs. The fleet keeps no secret vault: the empty roster IS
  // ---- the truth, the metadata door speaks the not-found word for any
  // ---- ref, the write family stays on the refusal tail.

  it("answers the vault roster with the honest empty, under every filter", async () => {
    const res = await api("/api/vault/secrets");
    expect(res.status).toBe(200);
    // No secret store exists: no namespaces with rows, no keys spoken —
    // the console masks keys and the hosts keep them (auth.json).
    expect(await res.json()).toEqual({ secrets: [] });
    const filtered = await api("/api/vault/secrets?namespace=mcp&prefix=providers%2Fopenrouter");
    expect(filtered.status).toBe(200);
    // The filters ride the URL — an empty roster answers them all the
    // same way.
    expect(await filtered.json()).toEqual({ secrets: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/vault/secrets");
  });

  it("speaks the vault metadata door's not-found word for any ref", async () => {
    const res = await api("/api/vault/secrets/metadata?ref=providers%2Fopenrouter%2Fkey");
    expect(res.status).toBe(404);
    // No secret exists to describe — the empty roster's per-ref form,
    // their own not-found word in their mock's flat shape ({error:
    // string} — the form their apiErrorMessage reads; the adapter's
    // 404 branch takes its own words, the body is the record).
    expect(await res.json()).toEqual({
      error: "drover: no vault secret providers/openrouter/key",
    });
    expect(tauri.state.reports).toContain("mapped GET /api/vault/secrets/metadata");
  });

  it("refuses the vault's write verbs with the fleet's words in their own slots", async () => {
    // A stored secret the next GET wouldn't return is the lie chain
    // (the PATCH rule): the operator's keys live on the hosts, not in
    // a vault file the fleet keeps. The words land where their UI
    // reads them: the sheet's Replace section renders the PUT failure
    // verbatim (vaultErrorMessage -> error.message — the 1082 slot
    // class; the tail's machine word would have been the lie on
    // screen), and the delete's 404 sends their adapter to its own
    // not-found words (no secret exists to delete — the refusal is
    // the input their honest state machine takes, the 1083/1085/1087
    // class), the body's word the record.
    const store = await api("/api/vault/secrets", {
      method: "PUT",
      body: JSON.stringify({ ref: "vault:providers/openrouter/default", value: "sk-test" }),
    });
    expect(store.status).toBe(503);
    expect(await store.json()).toEqual({
      error:
        "drover: the fleet keeps no vault — a stored secret would not survive the next list of secrets",
    });
    const remove = await api("/api/vault/secrets?ref=providers%2Fopenrouter%2Fdefault", {
      method: "DELETE",
    });
    expect(remove.status).toBe(404);
    expect(await remove.json()).toEqual({
      error: "drover: no vault secret providers/openrouter/default",
    });
    expect(tauri.state.reports).toContain("mapped PUT /api/vault/secrets");
    expect(tauri.state.reports).toContain("mapped DELETE /api/vault/secrets");
  });

  // ---- the resource rosters (1075, the sweep hunt): the palette's
  // ---- remaining sections and the loop input catalogs. The same
  // ---- honest-empty class as the vault — and the SAME words their
  // ---- settings sections already speak next door.

  it("answers the extensions roster with the honest empty", async () => {
    const res = await api("/api/extensions");
    expect(res.status).toBe(200);
    // No extensions installed — the hooks-extensions section's word
    // (installed []) as the roster door; the marketplace pages'
    // installed-state projection reads the same emptiness.
    expect(await res.json()).toEqual({ extensions: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/extensions");
  });

  it("answers the skills roster with the honest empty", async () => {
    const res = await api("/api/skills?workspace=drover");
    expect(res.status).toBe(200);
    // No skill files discovered, the runtime away — the skills
    // section's word (discovered 0) as the roster door; the loop input
    // catalogs and the skill windows read the same emptiness.
    expect(await res.json()).toEqual({ skills: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/skills");
  });

  it("lands the marketplace save in the app store and refuses the extension install", async () => {
    // The marketplace page's save bar (0.18 piece 6, the owner's design
    // that supersedes this door's old refusal): the write lands in the
    // APP's store and the GET next door merges it — a save that
    // survives the next read, so the receipt says applied. The shell
    // seam here is vitest-less (no settings_override_set), so the
    // honest answer is the refusal: a write that did not land must not
    // say applied (the full persistence law is pinned with a real
    // store below).
    const save = await api("/api/settings/marketplace", {
      method: "PATCH",
      body: JSON.stringify({ config: { base_url: "https://example.com", timeout: "5s", ttl: "1h" } }),
    });
    expect(save.status).toBe(503);
    expect(await save.json()).toEqual({
      error: "drover: the app store is unreachable — the toggle would not survive the next read",
    });
    expect(tauri.state.reports).toContain("mapped PATCH /api/settings/marketplace");
    // The Add ▾ install dialog renders error.message inline (the
    // preview field and the store's error slot); the roster next door
    // says {extensions: []} and the next read would not return the
    // install (the PATCH rule).
    const installBody = JSON.stringify({ ref: "github.com/example/tool", source: "github" });
    const preview = await api("/api/extensions/preview-install", {
      method: "POST",
      body: installBody,
    });
    expect(preview.status).toBe(503);
    expect(await preview.json()).toEqual({
      error: "drover: the fleet keeps no extension catalog to preview an install from",
    });
    const install = await api("/api/extensions", { method: "POST", body: installBody });
    expect(install.status).toBe(503);
    expect(await install.json()).toEqual({
      error:
        "drover: the fleet installs no extensions — the roster stays empty and would not return this install",
    });
    expect(tauri.state.reports).toContain("mapped POST /api/extensions/preview-install");
    expect(tauri.state.reports).toContain("mapped POST /api/extensions");
  });

  it("refuses the rosters' write verbs and sub-doors", async () => {
    // The 1087 machine sweep sorted the families by reachability. The
    // per-source verbs (PATCH/DELETE {name}, POST {name}/refresh) act on
    // source ROWS and the roster next door answers {sources: []} — no
    // row exists on screen to act from. The skills {name}/* family has
    // ZERO mounted consumers anywhere (the hooks are exported but never
    // mounted; the expose panel lives only in stories and tests). The
    // agent-skill-reviews family mounts only inside a `session.report`
    // transcript part — the fleet serves no transcript (the 695 law)
    // and no report entries (the honest roster, 1086) — gated twice
    // cold. The batch update rides extension rows the same empty roster
    // never renders. The honest tail answers them all.
    for (const [method, path] of [
      ["POST", "/api/extensions/update"],
      ["PATCH", "/api/marketplace/sources/alpha"],
      ["DELETE", "/api/marketplace/sources/alpha"],
      ["POST", "/api/marketplace/sources/alpha/refresh"],
      ["GET", "/api/extensions/alpha/logs"],
      ["GET", "/api/skills/alpha"],
      ["GET", "/api/skills/alpha/content"],
      ["GET", "/api/skills/alpha/shadows"],
      ["POST", "/api/skills/alpha/enable"],
      ["POST", "/api/skills/alpha/expose"],
      ["GET", "/api/agent-skill-reviews/r1"],
      ["POST", "/api/agent-skill-reviews/r1/approve"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  // ---- the worktrees aggregate (1076): the OS palette burns
  // ---- GET /api/worktrees on EVERY open (workspace-catalogs +
  // ---- entities) and the terminal launcher / window controller read it
  // ---- for their "where it opens" groups; the door answered the lying
  // ---- 503. The fleet adopts no worktree (dispatch lives in the
  // ---- pane's own directory — the run rows' worktree word "none"):
  // ---- the aggregate speaks its per-workspace twin's words byte for
  // ---- byte, ONE truth in TWO doors; the write family and the
  // ---- catalog stream stay on the honest tail.

  it("answers the worktrees aggregate with its twin's words", async () => {
    const res = await api("/api/worktrees");
    expect(res.status).toBe(200);
    const body = await res.json();
    // The aggregate and the per-workspace list are one roster: their
    // chrome cannot see two worlds through one open palette (the 1051
    // law in both directions).
    const twin = await api("/api/workspaces/drover/worktrees");
    expect(twin.status).toBe(200);
    expect(body).toEqual(await twin.json());
    expect(body).toEqual({
      discovered: [],
      repo: {
        git_available: false,
        git_backed: false,
        diagnostic: "drover: the desk is the fleet — no repository is indexed",
      },
      worktrees: [],
    });
    expect(tauri.state.reports).toContain("mapped GET /api/worktrees");
  });

  it("answers the worktrees aggregate's filters with the same roster", async () => {
    // all_workspaces / workspace_ids / include_removed ride the URL —
    // an empty roster answers them all the same way (the vault rule).
    const filtered = await api(
      "/api/worktrees?all_workspaces=true&workspace_ids=drover&include_removed=true",
    );
    expect(filtered.status).toBe(200);
    expect(await filtered.json()).toEqual({
      discovered: [],
      repo: {
        git_available: false,
        git_backed: false,
        diagnostic: "drover: the desk is the fleet — no repository is indexed",
      },
      worktrees: [],
    });
    expect(tauri.state.reports).toContain("mapped GET /api/worktrees");
  });

  it("refuses the worktrees' write verbs; the stream and sub-doors stay unmapped", async () => {
    // Create/adopt/remove would pretend to mutate a repository the
    // fleet does not index (the PATCH rule); the inspect/status/exit
    // sub-doors are unreachable from an empty roster (no worktree id
    // exists to name), and the catalog stream has no live consumer —
    // the tail answers each honestly.
    for (const [method, path] of [
      ["POST", "/api/workspaces/drover/worktrees"],
      ["POST", "/api/workspaces/drover/worktrees/adopt"],
      ["POST", "/api/workspaces/drover/worktrees/remove"],
      ["POST", "/api/workspaces/drover/worktrees/w1/cancel"],
      ["GET", "/api/workspaces/drover/worktrees/w1"],
      ["GET", "/api/workspaces/drover/worktrees/w1/status"],
      ["GET", "/api/worktrees/catalog-stream"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("refuses the catalog's write verbs; the tree read stays unmapped", async () => {
    // The writes would pretend to drive the board the operator drives
    // from the console (the PATCH rule): a stored profile override the
    // next GET wouldn't return is the lie chain, and the tree door has
    // no live consumer (useTaskTree is uncalled). A pin here makes the
    // next piece flip these words consciously.
    for (const [method, path] of [
      ["POST", "/api/tasks"],
      ["DELETE", "/api/tasks/w-gate"],
      ["POST", "/api/tasks/w-gate/pause"],
      ["POST", "/api/tasks/w-gate/recover"],
      ["POST", "/api/tasks/w-gate/cancel"],
      ["POST", "/api/tasks/w-gate/publish"],
      ["POST", "/api/tasks/w-gate/runs"],
      ["PUT", "/api/tasks/w-gate/execution-profile"],
      ["DELETE", "/api/tasks/w-gate/execution-profile"],
      ["GET", "/api/tasks/w-gate/tree"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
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

  it("speaks the skills section with no registry and its runtime away", async () => {
    const res = await api("/api/settings/skills");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      section: string;
      scope: string;
      available_scopes: string[];
      runtime_available: boolean;
      discovered_count: number;
      disabled_count: number;
      config: {
        enabled: boolean;
        disabled_skills: unknown[];
        poll_interval: string;
        allowed_marketplace_hooks: unknown[];
        sources: unknown[];
        custom_sources: unknown[];
      };
      sources?: unknown;
      diagnostics?: unknown;
    };
    // The fleet discovers no skill files: zero counts, the registry off,
    // their off word "0s" on the poll. The measured words (sources,
    // diagnostics) are absent — their own payload design omits them when
    // the runtime is away.
    expect(body).toEqual({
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
    expect(body.sources).toBeUndefined();
    expect(body.diagnostics).toBeUndefined();
    expect(tauri.state.reports).toContain("mapped GET /api/settings/skills");
  });

  it("speaks the hooks-extensions section with nothing defined or installed", async () => {
    const res = await api("/api/settings/hooks-extensions");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      section: string;
      hooks: unknown[];
      installed: unknown[];
      config: {
        trust: { allow_unverified: boolean };
        sources: { github: { enabled: boolean; base_url: string }; git: { enabled: boolean } };
        dev: { watch_interval: string };
        resources: {
          allowed_kinds: unknown[];
          operator_write_rate_limit: { queue: number; requests: number; window: string };
          snapshot_rate_limit: { queue: number; requests: number; window: string };
        };
      };
    };
    // A policy that admits nothing: unverified untrusted, sources off,
    // the GitHub url their unsaid word, zero rate limits over an empty
    // kind list — and no rows on either list.
    expect(body.section).toBe("hooks-extensions");
    expect(body.hooks).toEqual([]);
    expect(body.installed).toEqual([]);
    expect(body.config.trust).toEqual({ allow_unverified: false });
    expect(body.config.sources).toEqual({
      github: { enabled: false, base_url: "" },
      git: { enabled: false },
    });
    expect(body.config.dev).toEqual({ watch_interval: "0s" });
    expect(body.config.resources).toEqual({
      allowed_kinds: [],
      operator_write_rate_limit: { queue: 0, requests: 0, window: "0s" },
      snapshot_rate_limit: { queue: 0, requests: 0, window: "0s" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/settings/hooks-extensions");
  });

  it("speaks the observability section with no capture database", async () => {
    const res = await api("/api/settings/observability");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      section: string;
      config: {
        enabled: boolean;
        max_global_bytes: number;
        retention_days: number;
        transcripts: { enabled: boolean; max_bytes_per_session: number; segment_bytes: number };
      };
      log_tail: { available: boolean; stream_url?: string; transport?: string };
      runtime: {
        active_agents: number;
        active_sessions: number;
        available: boolean;
        global_db_size_bytes: number;
        session_db_size_bytes: number;
        uptime_seconds: number;
      };
    };
    // No capture database: everything off, every count and byte
    // honestly zero; the tail capability is away and says so without
    // the words that only an available tail carries.
    expect(body.section).toBe("observability");
    expect(body.config).toEqual({
      enabled: false,
      max_global_bytes: 0,
      retention_days: 0,
      transcripts: { enabled: false, max_bytes_per_session: 0, segment_bytes: 0 },
    });
    expect(body.log_tail).toEqual({ available: false });
    expect(body.log_tail.stream_url).toBeUndefined();
    expect(body.runtime).toEqual({
      active_agents: 0,
      active_sessions: 0,
      available: false,
      global_db_size_bytes: 0,
      session_db_size_bytes: 0,
      uptime_seconds: 0,
    });
    expect(tauri.state.reports).toContain("mapped GET /api/settings/observability");
  });

  it("speaks the persona defaults with no default agent, under every scope label", async () => {
    for (const [label, query] of [
      ["user", ""],
      ["profile", "?scope=profile&profile=kkk"],
    ] as const) {
      const res = await api(`/api/settings/persona${query}`);
      expect(res.status, label).toBe(200);
      const body = (await res.json()) as {
        section: string;
        scope: string;
        profile?: string;
        available_scopes: string[];
        config: { agent: string; model?: string; provider?: string; reasoning_effort?: string };
      };
      // No default agent exists: the one required slot speaks the unsaid
      // word, the optional runtime words stay absent (nothing configured
      // is not-said), and one fleet answers under every scope label —
      // the profile's address rides back untouched (the 1062 law).
      expect(body.section, label).toBe("persona");
      expect(body.scope, label).toBe(label === "user" ? "user" : "profile");
      if (label === "profile") expect(body.profile).toBe("kkk");
      expect(body.available_scopes, label).toEqual(["user", "profile", "workspace"]);
      expect(body.config, label).toEqual({ agent: "" });
      expect(body.config.model, label).toBeUndefined();
      expect(body.config.provider, label).toBeUndefined();
      expect(body.config.reasoning_effort, label).toBeUndefined();
    }
    expect(tauri.state.reports).toContain("mapped GET /api/settings/persona");
  });

  it("speaks the roles section and the status projection off one truth: no background role runs", async () => {
    const section = await api("/api/settings/roles");
    expect(section.status).toBe(200);
    const sec = (await section.json()) as {
      section: string;
      scope: string;
      available_scopes: string[];
      config: {
        coordinator: Record<string, unknown>;
        auto_title: Record<string, unknown>;
      };
    };
    // Their defaults fixture's own words for the dormant slots (empty
    // agent/model/provider words, the coordinator numbers at their
    // defaults) with the fleet's one divergence: both enabled flags off —
    // no auto-titling, no coordinator routing (their vocabulary for a
    // disabled role is coordinator's own enabled: false).
    expect(sec).toEqual({
      section: "roles",
      scope: "user",
      available_scopes: ["user", "workspace"],
      config: {
        coordinator: {
          acp_options: [],
          agent: "",
          enabled: false,
          fallback_chain: [],
          max_active_sessions_per_workspace: 5,
          max_children: 5,
          model: "",
          provider: "",
          reasoning_effort: "",
          ttl: "2h",
        },
        auto_title: {
          acp_options: [],
          agent: "",
          enabled: false,
          fallback_chain: [],
          model: "",
          provider: "",
          reasoning_effort: "",
        },
      },
    });

    const status = await api("/api/roles");
    expect(status.status).toBe(200);
    const st = (await status.json()) as {
      roles: Array<{
        role: string;
        enabled: boolean;
        resolution_mode: string;
        agent: string | null;
        provenance: Record<string, string>;
        diagnostics: unknown[];
      }>;
    };
    // The projection agrees with the section (the 1051 law): both roles
    // present in their daemon's lexical order, both off, provenance
    // "default" — the fleet's config.toml has no [roles], so off IS the
    // default state, and their roster gate (both names present) reads a
    // complete projection instead of a degraded one.
    expect(st.roles.map(role => role.role)).toEqual(["auto_title", "coordinator"]);
    for (const role of st.roles) {
      expect(role.enabled).toBe(false);
      expect(role.diagnostics).toEqual([]);
      expect(role.provenance.enabled).toBe("default");
    }
    expect(st.roles[0]?.resolution_mode).toBe("inherit");
    expect(st.roles[1]?.agent).toBe("coordinator");
    expect(tauri.state.reports).toContain("mapped GET /api/settings/roles");
    expect(tauri.state.reports).toContain("mapped GET /api/roles");
  });

  it("speaks the marketplace settings with no feed configured", async () => {
    const res = await api("/api/settings/marketplace");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      section: string;
      scope: string;
      available_scopes: string[];
      config: { base_url: string; ttl: string; timeout: string };
    };
    // No feed registered: the unsaid base_url (nothing configured) and
    // their off word "0s" on the timing slots (their general fixture's
    // own disabled word). The catalog's half of the marketplace speaks
    // next door (bridge-dock) with the same truth.
    expect(body).toEqual({
      section: "marketplace",
      scope: "user",
      available_scopes: ["user"],
      config: { base_url: "", timeout: "0s", ttl: "0s" },
    });
    expect(tauri.state.reports).toContain("mapped GET /api/settings/marketplace");
  });

  it("speaks the palette settings with no agent behind it, and refuses its two writes in their readers' words", async () => {
    // #26б: their ⌘K palette polls this door while open for ONE word —
    // fallback_agent_enabled (use-cmd-palette-fallback-settings) — and
    // the Settings → Palette page renders the whole section. The fleet
    // runs no fallback agent (an unmatched command stays unmatched —
    // nothing calls an agent for it), keeps no usage store (the usage
    // door drops at 204, rank-signals says none) so no personalization
    // exists to enable, and keeps no alias store — the empty map is the
    // truth (the 1058 law). One fleet under every scope label: the
    // address rides back untouched (the 1062 law).
    for (const [label, query] of [
      ["user", ""],
      ["profile", "?scope=profile&profile=kkk"],
      ["workspace", "?scope=workspace&workspace_id=drover"],
    ] as const) {
      const res = await api(`/api/settings/cmd-palette${query}`);
      expect(res.status, label).toBe(200);
      const body = (await res.json()) as {
        section: string;
        scope: string;
        profile?: string;
        workspace_id?: string;
        available_scopes: string[];
        fallback_agent_enabled: boolean;
        personalization: boolean;
        aliases: Record<string, string>;
      };
      expect(body.section, label).toBe("cmd-palette");
      expect(body.scope, label).toBe(label);
      if (label === "profile") expect(body.profile, label).toBe("kkk");
      if (label === "workspace") expect(body.workspace_id, label).toBe("drover");
      expect(body.available_scopes, label).toEqual(["user", "profile", "workspace"]);
      expect(body.fallback_agent_enabled, label).toBe(false);
      expect(body.personalization, label).toBe(false);
      expect(body.aliases, label).toEqual({});
    }
    expect(tauri.state.reports).toContain("mapped GET /api/settings/cmd-palette");
    // The toggles save through the PATCH door (0.18 piece 6, the
    // owner's design that supersedes this door's old refusal). The
    // shell seam here is vitest-less (no settings_override_set), so the
    // honest answer is the refusal — a write that did not land must not
    // say applied (the persistence law is pinned with a real store
    // below).
    const save = await api("/api/settings/cmd-palette", {
      method: "PATCH",
      body: JSON.stringify({ fallback_agent_enabled: true }),
    });
    expect(save.status).toBe(503);
    expect(await save.json()).toEqual({
      error: "drover: the app store is unreachable — the toggle would not survive the next read",
    });
    expect(tauri.state.reports).toContain("mapped PATCH /api/settings/cmd-palette");
    // The reset verb's reader (their palette adapter's responseError)
    // takes the daemon's `message` word first. The fleet records no
    // personalization — nothing was ever learned to reset.
    const reset = await api("/api/cmd-palette/personalization?workspace=drover&profile=default", {
      method: "DELETE",
    });
    expect(reset.status).toBe(503);
    expect(await reset.json()).toEqual({
      error: "personalization_unavailable",
      message: "drover: the fleet records no palette personalization — nothing learned to reset",
    });
    expect(tauri.state.reports).toContain("mapped DELETE /api/cmd-palette/personalization");
  });

  it("lands the settings writes in the app store and the reads merge them (0.18 piece 6)", async () => {
    // The owner's design ("store it in the app — JSON in the config
    // dir, GET merges"): the toggle the owner's functional pass caught
    // snapping back (PATCH → 503 → the section's defaults on the next
    // read) now persists. The store here is the REAL round trip — the
    // shell seam answers `settings_overrides`/`settings_override_set`
    // over a live map, exactly the doors the Rust side provides. The
    // merge law: the saved word wins per key, objects deep-merge, and
    // the slots the save never named stay the fleet's defaults.
    const store: Record<string, unknown> = {};
    const realShell = (globalThis as { __TAURI__?: unknown }).__TAURI__;
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = {
      core: {
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          if (cmd === "front_report") {
            tauri.state.reports.push(String(args?.detail ?? ""));
            return null;
          }
          if (cmd === "settings_overrides") return { ...store };
          if (cmd === "settings_override_set") {
            store[String(args?.section)] = args?.body;
            store["#rev"] = typeof store["#rev"] === "number" ? (store["#rev"] as number) + 1 : 1;
            return { ...store };
          }
          return null;
        },
      },
    };
    try {
      // attention: the write persists (their receipt in the app store's
      // words, the generation moving), the read merges — the toggle
      // stays put, the unnamed slots stay the defaults (deep merge).
      const save = await api("/api/settings/attention?scope=user", {
        method: "PATCH",
        body: JSON.stringify({ config: { toasts: true } }),
      });
      expect(save.status).toBe(200);
      const receipt = (await save.json()) as Record<string, unknown>;
      expect(receipt.applied).toBe(true);
      expect(receipt.section).toBe("attention");
      expect(receipt.scope).toBe("user");
      expect(receipt.lifecycle).toBe("live");
      expect(receipt.next_action).toBe("none");
      expect(receipt.restart_required).toBe(false);
      expect(receipt.warnings).toEqual([]);
      expect(receipt.write_target).toBe("global-config");
      expect(receipt.active_generation).toBe(1);
      expect(receipt.apply_record_id).toBe("app-store-attention-1");
      expect(tauri.state.reports).toContain("mapped PATCH /api/settings/attention");
      const merged = await api("/api/settings/attention");
      expect(merged.status).toBe(200);
      const mergedBody = (await merged.json()) as {
        section: string;
        workspace_id: string;
        config: { toasts: boolean; sound: boolean; system: boolean; muted_workspaces: string[] };
      };
      expect(mergedBody.section).toBe("attention");
      expect(mergedBody.config.toasts).toBe(true, "the saved toggle survives the next read");
      expect(mergedBody.config.sound).toBe(false, "the unnamed slots stay the defaults");
      expect(mergedBody.config.system).toBe(true, "the unnamed slots stay the defaults");
      expect(mergedBody.config.muted_workspaces).toEqual([]);
      expect(mergedBody.workspace_id).toBe("drover");
      // The generation moves per write — a standing number would make
      // their save bar lie about a save that happened.
      await api("/api/settings/attention", {
        method: "PATCH",
        body: JSON.stringify({ config: { toasts: false } }),
      });
      const second = await api("/api/settings/attention");
      expect(((await second.json()) as { config: { toasts: boolean } }).config.toasts).toBe(false);
      const receipt2 = await api("/api/settings/attention", {
        method: "PATCH",
        body: JSON.stringify({ config: { toasts: true } }),
      });
      expect(((await receipt2.json()) as Record<string, unknown>).active_generation).toBe(3);
      // cmd-palette: their types' own rule — this door's 200 echoes the
      // section it just wrote (the merged body), not the receipt.
      const echo = await api("/api/settings/cmd-palette", {
        method: "PATCH",
        body: JSON.stringify({ fallback_agent_enabled: true }),
      });
      expect(echo.status).toBe(200);
      const echoBody = (await echo.json()) as {
        section: string;
        fallback_agent_enabled: boolean;
        personalization: boolean;
        aliases: Record<string, string>;
      };
      expect(echoBody.section).toBe("cmd-palette");
      expect(echoBody.fallback_agent_enabled).toBe(true);
      expect(echoBody.personalization).toBe(false, "the unnamed slots stay the defaults");
      expect(echoBody.aliases).toEqual({});
      const echoedRead = await api("/api/settings/cmd-palette");
      expect(((await echoedRead.json()) as { fallback_agent_enabled: boolean }).fallback_agent_enabled).toBe(true);
      // window-manager: the other echo door (the entry file's own).
      const wm = await api("/api/settings/window-manager", {
        method: "PATCH",
        body: JSON.stringify({ config: { focus_policy: "click_directional", gaps: { inner: 4 } } }),
      });
      expect(wm.status).toBe(200);
      const wmBody = (await wm.json()) as { section: string; config: { focus_policy: string; gaps: { inner: number; top: number } } };
      expect(wmBody.section).toBe("window-manager");
      expect(wmBody.config.gaps.inner).toBe(4, "deep merge into the saved config");
      expect(wmBody.config.gaps.top).toBe(0, "the unnamed gap words stay");
      // The dead store refuses: a write that did not land never says
      // applied (the vitest-less seam's own word, pinned above too).
      (globalThis as { __TAURI__?: unknown }).__TAURI__ = { core: { invoke: async () => null } };
      const dead = await api("/api/settings/general", {
        method: "PATCH",
        body: JSON.stringify({ config: { permissions: { mode: "approve-reads" } } }),
      });
      expect(dead.status).toBe(503);
      expect(await dead.json()).toEqual({
        error: "drover: the app store is unreachable — the toggle would not survive the next read",
      });
    } finally {
      (globalThis as { __TAURI__?: unknown }).__TAURI__ = realShell;
    }
  });

  it("answers the migration notices with their own empty frame (0.18 piece 6)", async () => {
    // Their computers page's upgrade frame reads
    // GET /api/migration-notices; the fleet upgrades through the
    // owner's releases, so their own empty frame is the word (the
    // dismiss verb behind it stays unmapped — nothing renders to
    // dismiss).
    const notices = await api("/api/migration-notices");
    expect(notices.status).toBe(200);
    expect(await notices.json()).toEqual({ notices: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/migration-notices");
  });

  it("answers the mcp-servers and hooks collections with their empty words, and the runtime inventory off the boot stamp", async () => {
    for (const [door, word] of [
      ["/api/settings/mcp-servers", "mcp_servers"],
      ["/api/settings/hooks", "hooks"],
    ] as const) {
      for (const query of ["", "?scope=user", "?scope=profile&profile=kkk", "?scope=workspace&workspace_id=drover"]) {
        const res = await api(`${door}${query}`);
        expect(res.status, door).toBe(200);
        const body = (await res.json()) as {
          collection: string;
          scope: string;
          profile?: string;
          workspace_id?: string;
          available_scopes: string[];
        };
        // One collection under every scope label: the address echoes,
        // the fleet's empty roster answers all of them.
        expect(body.collection, door).toBe(door.endsWith("hooks") ? "hooks" : "mcp-servers");
        expect(body.available_scopes, door).toEqual(["user", "profile", "workspace"]);
        const params = new URLSearchParams(query);
        const asked = params.get("scope") ?? "user";
        expect(body.scope, door).toBe(asked);
        if (params.get("profile")) expect(body.profile).toBe(params.get("profile"));
        if (params.get("workspace_id")) expect(body.workspace_id).toBe(params.get("workspace_id"));
        const full = (await (await api(`${door}${query}`)).json()) as Record<string, unknown>;
        expect(full[word], door).toEqual([]);
      }
    }
    const inv = await api("/api/settings/runtime-mcp-servers");
    expect(inv.status).toBe(200);
    const inventory = (await inv.json()) as { generated_at: string; runtimes: unknown[] };
    // No runtime config file inventoried; the freshness word is the boot
    // stamp — two polls, one word (the 678 law: a poll never looks like
    // a regeneration).
    expect(inventory).toEqual({ generated_at: bridge.BOOTED_AT, runtimes: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/settings/mcp-servers");
    expect(tauri.state.reports).toContain("mapped GET /api/settings/hooks");
    expect(tauri.state.reports).toContain("mapped GET /api/settings/runtime-mcp-servers");
  });

  it("speaks the general section slot by slot: the fleet's real files, the off daemon, the live truths", async () => {
    tauri.state.snap = null;
    const res = await api("/api/settings/general");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      section: string;
      scope: string;
      available_scopes: string[];
      actions: { restart: { available: boolean; behavior: string; name: string } };
      config: Record<string, unknown>;
      config_paths: Record<string, string>;
      runtime: Record<string, unknown>;
    };
    // The config words: the daemon machinery the fleet does not run says
    // the off word "0s" and the unsaid ""; the two LIVE truths are
    // redact ON (keys are masked on every surface) and the gate posture
    // (reads automatic, changes and commands ask — the NEEDS YOU gate).
    // The terminal block frames their daemon's PTY registry, which the
    // fleet keeps none of — off/zero, not the hosts' tmux scrollback.
    expect(body.section).toBe("general");
    expect(body.available_scopes).toEqual(["user"]);
    expect(body.actions).toEqual({
      restart: { available: false, behavior: "action_trigger", name: "restart" },
    });
    expect(body.config).toEqual({
      busy_input: undefined,
      daemon: { memory_report_interval: "0s", reload_timeouts: { mcp: "0s", providers: "0s" }, socket: "" },
      desktop: undefined,
      http: { host: "", port: 0 },
      idle_release_after: undefined,
      limits: { max_concurrent_agents: 0 },
      permissions: { mode: "approve-reads" },
      redact: { enabled: true },
      session_timeout: "0s",
      terminal: {
        default_shell: "",
        detached_ttl: "0s",
        exit_retention: "0s",
        max_per_daemon: 0,
        max_per_workspace: 0,
        max_subscribers: 0,
        recording: false,
        recording_retention_days: 0,
        scrollback_bytes: 0,
        shell_integration: false,
      },
    });
    expect(body.config.busy_input).toBeUndefined();
    expect(body.config.desktop).toBeUndefined();
    expect(body.config.idle_release_after).toBeUndefined();
    // The paths are the fleet's REAL files (config.rs): the [ui]
    // config.toml under the config dir, the console log next to the
    // store. The daemon-info and mcp-sidecar files do not exist — the
    // unsaid word.
    expect(body.config_paths).toEqual({
      daemon_info: "",
      global_config: "~/.config/drover/config.toml",
      global_mcp_sidecar: "",
      home_dir: "~/.config/drover",
      log_file: "~/.local/share/drover/drover.log",
    });
    expect(tauri.state.reports).toContain("mapped GET /api/settings/general");
  });

  it("measures the general runtime card off the roster: the doors agree, a dead wire speaks the unavailable card", async () => {
    tauri.state.snap = fleetSnapshot();
    const live = await api("/api/settings/general");
    expect(live.status).toBe(200);
    const rt = ((await live.json()) as { runtime: Record<string, unknown> }).runtime;
    // The measured words: "agents working" counts hosts holding a
    // working pane (kkk only — 1, not the whole roster of 3), sessions
    // speak the catalog's unit (dialogs: 1 live of 3 total). The
    // process words repeat the identity door (started_at/version/pid —
    // the 1051 law); uptime grows from the boot and never rewinds; the
    // serving words (socket/http) stay unsaid — the fleet listens
    // nowhere.
    expect(rt).toMatchObject({
      active_agents: 1,
      active_sessions: 1,
      available: true,
      pid: 0,
      started_at: bridge.BOOTED_AT,
      total_sessions: 3,
      version: "0.3.1",
    });
    expect(rt.socket).toBeUndefined();
    expect(rt.http_host).toBeUndefined();
    expect(rt.http_port).toBeUndefined();
    expect(rt.status).toBeUndefined();
    expect(rt.uptime_seconds).toBeGreaterThanOrEqual(0);
    expect(rt.uptime_seconds).toBeLessThan(300);
    const identity = await api("/api/status/identity");
    const idBody = (await identity.json()) as { daemon: { started_at: string; version: string } };
    expect(idBody.daemon.started_at).toBe(rt.started_at);
    expect(idBody.daemon.version).toBe(rt.version);

    // A dead wire: the card says the runtime is away, every count zero
    // — their own unavailable rendering ("CompozyOS isn't reachable").
    tauri.state.snap = null;
    const dead = await api("/api/settings/general");
    expect(dead.status).toBe(200);
    const deadRt = ((await dead.json()) as { runtime: Record<string, unknown> }).runtime;
    expect(deadRt).toEqual({
      active_agents: 0,
      active_sessions: 0,
      available: false,
      total_sessions: 0,
      uptime_seconds: expect.any(Number),
    });
  });

  it("refuses the files doors with their own deterministic words: no file index under any root label", async () => {
    tauri.state.snap = null;
    // The desk's project root, a nested path, and the session-scoped
    // variant: entries speaks root_unavailable — their code renders a
    // dedicated unavailable state for it (the tree's, find's and
    // search's own panes), not an error banner.
    for (const path of [
      "/api/workspaces/drover/files/entries",
      "/api/workspaces/drover/files/entries?path=docs&show_ignored=true",
      "/api/workspaces/drover/sessions/d-live/files/entries",
    ]) {
      const res = await api(path);
      expect(res.status, path).toBe(503);
      const body = (await res.json()) as { error: string; code: string };
      expect(body.code, path).toBe("root_unavailable");
      expect(body.error, path).toContain("no file index");
    }
    expect(tauri.state.reports).toContain("mapped GET /api/workspaces/drover/files/entries");
    expect(tauri.state.reports).toContain(
      "mapped GET /api/workspaces/drover/sessions/d-live/files/entries",
    );

    // Go to file and content search: the same root word.
    for (const path of [
      "/api/workspaces/drover/files/find?q=read",
      "/api/workspaces/drover/files/search?q=ok&regex=true",
    ]) {
      const res = await api(path);
      expect(res.status, path).toBe(503);
      expect(((await res.json()) as { code: string }).code, path).toBe("root_unavailable");
    }

    // A content read: nothing is stored here — their deterministic
    // not-found word (the viewer's own state).
    const content = await api("/api/workspaces/drover/files/content?path=README.md");
    expect(content.status).toBe(404);
    expect(((await content.json()) as { code: string }).code).toBe("file_not_found");
  });

  it("answers the files doors under the computer label too: one fleet behind every /c/{id} transport", async () => {
    tauri.state.snap = null;
    // Their per-computer daemon transport reaches the same doors; the
    // label names the transport, the fleet answers the words (the 1062
    // law) — a computer label never invents a per-computer file index.
    const res = await api("/c/kkk-id/api/workspaces/drover/files/entries");
    expect(res.status).toBe(503);
    const body = (await res.json()) as { error: string; code: string };
    expect(body.code).toBe("root_unavailable");
    expect(tauri.state.reports).toContain(
      "mapped GET /c/kkk-id/api/workspaces/drover/files/entries",
    );

    // The other /c/-scoped paths have no fleet words: they meet the
    // honest refusal envelope in-transport (a word their chrome
    // recognizes) instead of the dead native fetch a webview handed
    // them before.
    const other = await api("/c/kkk-id/api/computers");
    expect(other.status).toBe(503);
    const deadBody = (await other.json()) as { message?: string };
    expect(deadBody.message).toContain("/c/kkk-id/api/computers is not mapped yet");
  });

  it("answers the OS browse door with the family's word: the Add-project root field reads a listing that cannot exist", async () => {
    tauri.state.snap = null;
    // The workspace-setup dialog's root field lists the daemon's home
    // for the empty-field suggestions (dirs_only) and validates every
    // settled candidate (path, show_hidden) — the query shapes ride the
    // URL and the answer is the fleet's one word. 503 — their field
    // keys STATUS: 404/400/403 are folder verdicts about an inspection
    // the fleet never did, so the honest refusal borrows none of them;
    // the message slot takes the family's word their validation renders
    // inline, and the home listing takes their dedicated
    // home-unavailable state.
    for (const path of [
      "/api/fs/browse?dirs_only=true",
      "/api/fs/browse?path=%2Fsrv%2Fprojects&dirs_only=true",
      "/api/fs/browse?path=%2Fcode%2Fapp&dirs_only=true&show_hidden=true",
    ]) {
      const res = await api(path);
      expect(res.status, path).toBe(503);
      const body = (await res.json()) as { error: string; code: string };
      expect(body.code, path).toBe("root_unavailable");
      expect(body.error, path).toContain("no file index");
    }
    expect(tauri.state.reports).toContain("mapped GET /api/fs/browse");

    // Agreement by construction: the browse door and the file-tree door
    // are one truth at two doors — their bodies cannot disagree.
    const tree = await api("/api/workspaces/drover/files/entries");
    const browse = await api("/api/fs/browse");
    expect(browse.status).toBe(tree.status);
    expect(await browse.text()).toBe(await tree.text());

    // The remote-computer transport label reaches the same door (the
    // 1062 law): a computer label never invents a per-computer home.
    const cLabel = await api("/c/kkk-id/api/fs/browse?dirs_only=true");
    expect(cLabel.status).toBe(503);
    expect(((await cLabel.json()) as { code: string }).code).toBe("root_unavailable");
    expect(tauri.state.reports).toContain("mapped GET /c/kkk-id/api/fs/browse");
  });

  // ---- the journal ring (the shell's journal_tail doors) -------------------

  it("speaks the journal as their feed: the fleet's own words, the dedupe id, agent-less relay rows", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.journal = journalFixture();
    const res = await api("/api/logs");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      events: Array<{
        id: string;
        type: string;
        outcome?: string;
        timestamp: string;
        agent_name: string;
        summary: string;
        profile_id: string;
        workspace_id: string;
        spawn_depth: number;
      }>;
    };
    // The journal's own order rides — the same tail F3 shows, newest first.
    expect(body.events).toHaveLength(9);
    // The lifecycle classes come from the fleet's own line words: the
    // workflow's endings speak task.* (their stream hook refreshes the
    // aggregates on task.* — a workflow ending IS a task lifecycle step),
    // connection/scan lines speak fleet.*.
    const done = body.events.find((e) => e.summary === "workflow done one ended done");
    expect(done).toMatchObject({
      type: "task.completed",
      outcome: "success",
      agent_name: "local",
    });
    const failed = body.events.find((e) => e.summary === "workflow failed one ended failed");
    expect(failed).toMatchObject({ type: "task.failed", outcome: "failure" });
    const stalled = body.events.find((e) => e.summary === "workflow stalled one stalled");
    expect(stalled).toMatchObject({ type: "task.stalled", outcome: "warning" });
    const refire = body.events.find((e) => e.summary.startsWith("workflow loop two re-fired"));
    expect(refire).toMatchObject({ type: "task.started", agent_name: "kkk" });
    // The peer's early note (`task <id8> → Done` — the pane's status
    // arriving before the workflow's own ending) is the same lifecycle
    // class, its Debug word recognized verbatim.
    const peerDone = body.events.find((e) => e.summary === "task t9c1 → Done");
    expect(peerDone).toMatchObject({ type: "task.completed", outcome: "success", agent_name: "kkk" });
    // Relay-level lines have no host — agent_name is "" (their schema
    // wants the field; the feed renders no chip).
    const connected = body.events.find((e) => e.summary.startsWith("connected ·"));
    expect(connected).toMatchObject({ type: "fleet.connected", agent_name: "" });
    expect(body.events.find((e) => e.summary.startsWith("scanned ·"))).toMatchObject({
      type: "fleet.scanned",
    });
    expect(body.events.find((e) => e.summary.startsWith("relay link lost"))).toMatchObject({
      type: "fleet.connection_lost",
      outcome: "warning",
    });
    // The id IS the journal's dedupe key (t, agent, line): the replayed
    // ending carries the SAME id — their feed dedupes by id, so a
    // replayed event never becomes a second row.
    const replay = body.events.filter((e) => e.summary === "workflow done one ended done");
    expect(replay).toHaveLength(2);
    expect(replay[0]?.id).toBe(replay[1]?.id);
    expect(new Set(body.events.map((e) => e.id)).size).toBe(8);
    // The row's own words: the line's t as their ISO stamp, the one
    // profile/workspace the journal is about.
    expect(done?.timestamp).toBe(new Date(1_700_000_120_000).toISOString());
    expect(done).toMatchObject({
      profile_id: "drover",
      workspace_id: "drover",
      spawn_depth: 0,
    });
  });

  it("filters the feed the way their shell asks: agent, class, since, error_only, limit; unknown concepts honestly empty", async () => {
    tauri.state.journal = journalFixture();
    const byAgent = await api("/api/logs?agent_name=kkk");
    const agentBody = (await byAgent.json()) as { events: Array<{ agent_name: string }> };
    expect(agentBody.events).toHaveLength(3);
    expect(agentBody.events.every((e) => e.agent_name === "kkk")).toBe(true);

    const byType = await api("/api/logs?type=task.completed");
    const typeBody = (await byType.json()) as { events: Array<{ summary: string }> };
    // The workflow's ending AND the peer's early note — the same class.
    expect(typeBody.events.map((e) => e.summary)).toEqual([
      "workflow done one ended done",
      "workflow done one ended done",
      "task t9c1 → Done",
    ]);

    const since = encodeURIComponent(new Date(1_700_000_300_000).toISOString());
    const bySince = await api(`/api/logs?since=${since}`);
    const sinceBody = (await bySince.json()) as { events: Array<{ summary: string }> };
    expect(sinceBody.events.map((e) => e.summary)).toEqual([
      "relay link lost — reconnecting",
      "scanned · 2 clis · 3 dialogs · 1 live",
    ]);

    const errOnly = await api("/api/logs?error_only=true");
    const errBody = (await errOnly.json()) as { events: Array<{ summary: string }> };
    // warning/failure outcomes only: the stall, the failed ending, the
    // lost link — the healthy majority drops out.
    expect(errBody.events.map((e) => e.summary)).toEqual([
      "relay link lost — reconnecting",
      "workflow stalled one stalled",
      "workflow failed one ended failed",
    ]);

    const limited = await api("/api/logs?limit=2");
    const limitBody = (await limited.json()) as { events: unknown[] };
    expect(limitBody.events).toHaveLength(2);

    // Selectors naming concepts the journal has no rows for honestly
    // match nothing (their own mapSessions precedent).
    const unknown = await api("/api/logs?session_id=d-live");
    expect(await unknown.json()).toEqual({ events: [] });
  });

  it("refuses the feed in their envelope when the journal door is dead", async () => {
    tauri.state.throwOnJournal = true;
    const res = await api("/api/logs");
    expect(res.status).toBe(503);
    expect(await res.json()).toEqual({ code: 503, message: "drover: journal unavailable" });
  });

  it("paints their Home from the fleet: the gate is the attention zone, the usage is honest zeros, the old journal says stale", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.journal = journalFixture(); // 2023 stamps — years old, stale is deterministic
    const res = await api("/api/observe/overview?usage_window=7");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      overview: {
        schema_version: string;
        attention: {
          total: number;
          by_kind: Record<string, number>;
          items: Array<{
            kind: string;
            title: string;
            detail: string;
            notification_id: string;
            task_id: string;
            actions: string[];
          }>;
        };
        today: { runs_completed: number; runs_failed: number; tasks_closed: number };
        outcomes: {
          window_days: number;
          days: unknown[];
          completed: number;
          failed: number;
          canceled: number;
          success_pct: number;
        };
        usage: {
          window_days: number;
          retention_days: number;
          truncated: boolean;
          total_tokens: number;
          days: unknown[];
          agent_share: unknown[];
          profiles: unknown[];
        };
        system: { hook_runs_today: number; hook_failures_today: number; retention_days: number };
        freshness: {
          latest_activity_at: string;
          stale_after_ms: number;
          stale: boolean;
          status: string;
          has_live_work: boolean;
        };
      };
    };
    const o = body.overview;
    expect(o.schema_version).toBe("observe-overview/v1");
    // The attention zone is the parked gate — the bell's rows at their
    // second door: kind approval (a gate asks approve/reject), the WHY
    // verbatim, the verbs the fleet honors riding `actions`.
    expect(o.attention.total).toBe(1);
    expect(o.attention.by_kind).toEqual({ approval: 1, failure: 0, needs_input: 0 });
    expect(o.attention.items[0]).toMatchObject({
      kind: "approval",
      title: "gated",
      notification_id: "w-gate",
      task_id: "w-gate",
      actions: ["approve", "reject"],
    });
    expect(o.attention.items[0]?.detail).toContain("the join is vacuously met");
    // History windows are the journal's memory: a 2023 tail is honestly
    // OUT of the 14-day window — no invented history behind it.
    expect(o.today).toEqual({ runs_completed: 0, runs_failed: 0, tasks_closed: 0 });
    expect(o.outcomes).toMatchObject({
      window_days: 14,
      days: [],
      completed: 0,
      failed: 0,
      canceled: 0,
      success_pct: 0,
    });
    // The fleet meters no tokens — honest zeros, the asked window echoed.
    expect(o.usage).toEqual({
      window_days: 7,
      retention_days: 0,
      truncated: false,
      total_tokens: 0,
      days: [],
      agent_share: [],
      profiles: [],
    });
    expect(o.system).toEqual({ hook_runs_today: 0, hook_failures_today: 0, retention_days: 0 });
    // Freshness: the newest line is years old → stale, but live work (the
    // fired row) keeps has_live_work true — stale feed, breathing fleet.
    expect(o.freshness.stale_after_ms).toBe(60_000);
    expect(o.freshness.stale).toBe(true);
    expect(o.freshness.status).toBe("stale");
    expect(o.freshness.has_live_work).toBe(true);
    expect(o.freshness.latest_activity_at).toBe(new Date(1_700_000_360_000).toISOString());
  });

  it("keeps Home alive when the journal side-read dies: the snapshot truth stays, the history goes honestly empty", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.throwOnJournal = true;
    const res = await api("/api/observe/overview");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      overview: {
        attention: { total: number };
        outcomes: { days: unknown[]; completed: number };
        freshness: { stale: boolean; has_live_work: boolean };
      };
    };
    const o = body.overview;
    // A failed side-read is not a failed screen: attention and freshness
    // stay true, the history windows go honestly empty.
    expect(o.attention.total).toBe(1);
    expect(o.outcomes).toMatchObject({ days: [], completed: 0 });
    expect(o.freshness.has_live_work).toBe(true);
  });

  it("refuses Home in their envelope when the snapshot is gone", async () => {
    tauri.state.throwOnState = true;
    const res = await api("/api/observe/overview");
    expect(res.status).toBe(503);
    expect(await res.json()).toEqual({ code: 503, message: "drover: no snapshot" });
  });

  it("buckets the endings the way their Home draws them (a pinned clock)", () => {
    // A pinned wall clock makes the bucketing deterministic: today starts
    // at LOCAL midnight, the window is 14 days back from that midnight.
    const now = new Date("2026-12-11T15:30:00").getTime();
    const journal: JournalLine[] = [
      { t: now - 2 * 60_000, agent: "kkk", line: "workflow loop two ended done" },
      { t: now - 2 * 3_600_000, agent: "kkk", line: "workflow gate hold ended failed" },
      { t: now - 90 * 60_000, agent: null, line: "connected · session ab12cd34" },
      { t: now - 3 * 86_400_000, agent: "local", line: "workflow old ended cancelled" },
      { t: now - 20 * 86_400_000, agent: "local", line: "workflow ancient ended done" },
    ];
    const o = overviewOf(fleetSnapshot(), journal, 30, now) as {
      today: { runs_completed: number; runs_failed: number; tasks_closed: number };
      outcomes: {
        window_days: number;
        days: Array<{ date: string; completed: number; failed: number; canceled: number }>;
        completed: number;
        failed: number;
        canceled: number;
        success_pct: number;
      };
      pulse: {
        window_days: number;
        buckets: Array<{ weekday: number; hour: number; events: number }>;
        busiest?: { weekday: number; hour: number; events: number };
      };
      freshness: { stale: boolean; status: string; has_live_work: boolean };
    };
    // Today counts the two endings after local midnight; the 20-day-old
    // ending is outside the window — no invented history behind the
    // journal.
    expect(o.today).toEqual({ runs_completed: 1, runs_failed: 1, tasks_closed: 2 });
    // Outcomes: the window's decided rows; cancelled is cancel-class.
    expect(o.outcomes).toMatchObject({
      window_days: 14,
      completed: 1,
      failed: 1,
      canceled: 1,
      success_pct: 33.3, // one of three decided — rounded to a tenth, nothing clamped
    });
    expect(o.outcomes.days).toEqual([
      { date: "2026-12-08", completed: 0, failed: 0, canceled: 1 },
      { date: "2026-12-11", completed: 1, failed: 1, canceled: 0 },
    ]);
    // The pulse is the journal's hours (weekday Sunday-first × hour),
    // every line — not only endings; the busiest cell is the first max.
    expect(o.pulse.window_days).toBe(14);
    expect(o.pulse.buckets).toEqual([
      { weekday: 5, hour: 15, events: 1 }, // Fri 15:xx — two minutes ago
      { weekday: 5, hour: 13, events: 1 }, // Fri 13:xx
      { weekday: 5, hour: 14, events: 1 }, // Fri 14:xx
      { weekday: 2, hour: 15, events: 1 }, // Tue 15:xx — three days ago
    ]);
    expect(o.pulse.busiest).toEqual({ weekday: 5, hour: 15, events: 1 });
    // Freshness off the pinned clock: the newest line is 2 minutes old —
    // past their 60 s threshold → stale, live work (the fired row) true.
    expect(o.freshness).toMatchObject({ stale: true, status: "stale", has_live_work: true });
  });

  // ---- the terminals REST depth -------------------------------------------

  it("lists the workspace's terminals off the pane cache: the desk is the fleet, a dead pane speaks exited with the boot stamp", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/workspaces/drover/terminals");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      terminals: Array<{
        id: string;
        workspace_id: string;
        profile_id: string;
        profile_name: string;
        title: string;
        shell: string;
        mode: string;
        state: string;
        viewers: number;
        bound_run: null;
        capabilities: { interactive: boolean };
        exit: unknown;
      }>;
    };
    // The desk IS the fleet (709): every pane belongs to the ONE
    // workspace, so the scoped read serves the same pool the aggregate
    // does — a host-name workspace would filter every pane away.
    expect(body.terminals.map((t) => t.id)).toEqual(["kkk:shell.0", "kkk:ask.1"]);
    expect(body.terminals[0]).toMatchObject({
      workspace_id: "drover",
      profile_id: "drover",
      // The REGISTRY'S profile word (the 1051 law — their terminal
      // consumers profile-filter by their read scope's word "default";
      // the host name rode here and every profile-scoped lookup missed).
      profile_name: "default",
      title: "shell",
      shell: "bash",
      mode: "pty",
      state: "running",
      viewers: 0,
      bound_run: null,
      exit: null,
    });
    expect(body.terminals[0]?.capabilities).toEqual({ interactive: true });

    // A dead pane (tmux's own verdict, the console's ✝) speaks their
    // run-state word "exited" with the exit payload — and the stamp is
    // the BOOT, not per-answer (a per-answer stamp would rewind their
    // "stopped Nm ago" on every refetch, the 678 class).
    const deadSnap = fleetSnapshot();
    deadSnap.agents[0]?.panes.push({ target: "kkk:gone.2", window: "gone", command: "zsh", state: "dead" });
    tauri.state.snap = deadSnap;
    const deadRes = await api("/api/workspaces/drover/terminals");
    const deadBody = (await deadRes.json()) as {
      terminals: Array<{
        id: string;
        state: string;
        created_at: string;
        exit: { at: string; cause: string; code: unknown; signal: unknown } | null;
      }>;
    };
    const gone = deadBody.terminals.find((t) => t.id === "kkk:gone.2");
    expect(gone).toMatchObject({ state: "exited", exit: { cause: "exited", code: null, signal: null } });
    expect(gone?.exit?.at).toBe(bridge.BOOTED_AT);
    expect(gone?.created_at).toBe(bridge.BOOTED_AT);

    // An unknown workspace label honestly matches nothing — the filter
    // reads the one desk's word, phantom workspaces died in 709.
    const other = await api("/api/workspaces/other/terminals");
    const otherBody = (await other.json()) as { terminals: unknown[] };
    expect(otherBody.terminals).toEqual([]);

    // No snapshot yet: their terminal envelope with their code.
    tauri.state.throwOnState = true;
    const refused = await api("/api/workspaces/drover/terminals");
    expect(refused.status).toBe(503);
    expect(((await refused.json()) as { error: { code: string } }).error.code).toBe("profile_unavailable");
  });

  it("serves one terminal by id and refuses unknown ids, pane creation in their words, ticket included", async () => {
    tauri.state.snap = fleetSnapshot();
    const one = await api("/api/workspaces/drover/terminals/kkk:ask.1");
    expect(one.status).toBe(200);
    const oneBody = (await one.json()) as {
      terminal: { id: string; state: string; profile_name: string; title: string; shell: string };
    };
    expect(oneBody.terminal).toMatchObject({
      id: "kkk:ask.1",
      state: "running",
      // The REGISTRY'S profile word (the 1051 law — see the list pin).
      profile_name: "default",
      title: "ask",
      shell: "opencode",
    });

    const missing = await api("/api/workspaces/drover/terminals/kkk:nope.9");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "terminal_not_found", message: "drover: no pane kkk:nope.9" },
    });

    // Creation is the host agent's business (ctrl+p / dispatch): the
    // refusal rides THEIR pill word for "no interactive terminal here",
    // not the generic invalid-response lie.
    const created = await api("/api/workspaces/drover/terminals", {
      method: "POST",
      body: JSON.stringify({ shell: "bash" }),
    });
    expect(created.status).toBe(503);
    const createdBody = (await created.json()) as { error: { code: string; message: string } };
    expect(createdBody.error.code).toBe("terminal_interactive_unavailable");
    expect(createdBody.error.message).toContain("tmux");

    // The attach pass names no server — the ticket is the app's own
    // event bus, minted per terminal, expiring within the hour.
    const started = Date.now();
    const ticket = await api("/api/workspaces/drover/terminals/kkk:ask.1/attach-ticket", {
      method: "POST",
    });
    expect(ticket.status).toBe(200);
    const ticketBody = (await ticket.json()) as { ticket: string; expires_at: string };
    expect(ticketBody.ticket).toBe("tok-kkk:ask.1");
    const expires = new Date(ticketBody.expires_at).getTime();
    expect(expires).toBeGreaterThan(started + 59 * 60_000);
    expect(expires).toBeLessThan(started + 61 * 60_000);
  });

  it("keeps the doors agreed on what a profile is: every terminal runs under the registry's one profile", async () => {
    // The terminal row used to claim the HOST'S name as its profile —
    // the word the registry doesn't serve (the 1057 law on the pane
    // carrier). Their terminal consumers profile-filter the rows (the
    // catalog stream's reconcileTerminalProfileSnapshot replaces "one
    // owner's rows" by profile_name, the window's app state counts the
    // profile's running terminals, the scope cleanup prunes by it) and
    // their read scope's word is PERMANENT_PROFILE "default" — every
    // fleet pane missed every profile-scoped read. The HOST's word
    // rides the id, the pane's own address.
    tauri.state.snap = fleetSnapshot();
    const terminals = await api("/api/terminals");
    const terminalsBody = (await terminals.json()) as {
      terminals: Array<{ id: string; profile_id: string; profile_name: string }>;
    };
    const profiles = await api("/api/profiles");
    const profilesBody = (await profiles.json()) as Array<{ id: string; name: string }>;
    const registry = profilesBody[0]!;
    expect(terminalsBody.terminals.length).toBeGreaterThan(0);
    for (const row of terminalsBody.terminals) {
      expect(row.profile_name).toBe(registry.name);
      expect(row.profile_name).toBe("default");
      expect(row.profile_id).toBe(registry.id);
      // The pane's own address carries the host word.
      expect(/^(kkk|local|drover):/.test(row.id)).toBe(true);
    }
  });

  it("speaks the pane's catalog word in the attach's title frame, never the id", async () => {
    // The first socket contracts in the grid. The attach sequence is
    // attached → title → the screen read; the title used to say the
    // TARGET (the id as a stand-in — their own rule refuses exactly
    // that: useKnownTerminalTitle "never the id as a stand-in"). The
    // word is the pane's window name — the same one the REST rows and
    // the catalog stream serve.
    tauri.state.snap = fleetSnapshot();
    tauri.state.scrollback["kkk:ask.1"] = "screen words";
    const frames: Uint8Array[] = [];
    const socket = new DroverTerminalSocket("/api/terminals/kkk%3Aask.1/stream", tauri.shell);
    socket.onmessage = (e: MessageEvent<unknown>) => frames.push(e.data as Uint8Array);
    await flush();
    const ops = frames.map((f) => f[0]);
    expect(ops).toEqual([
      TERMINAL_SERVER_OP.attached,
      TERMINAL_SERVER_OP.title,
      TERMINAL_SERVER_OP.output,
    ]);
    const title = JSON.parse(new TextDecoder().decode(frames[1]!.subarray(1))) as { title: string };
    expect(title.title).toBe("ask");
    // An unknown pane says NOTHING ("" — the unsaid word), not the id.
    const ghostFrames: Uint8Array[] = [];
    const ghost = new DroverTerminalSocket("/api/terminals/ghost%3Anope.9/stream", tauri.shell);
    ghost.onmessage = (e: MessageEvent<unknown>) => ghostFrames.push(e.data as Uint8Array);
    await flush();
    const ghostTitle = JSON.parse(new TextDecoder().decode(ghostFrames[1]!.subarray(1))) as { title: string };
    expect(ghostTitle.title).toBe("");
    expect(ghostTitle.title).not.toBe("ghost:nope.9");
    socket.close();
    ghost.close();
    // A closed stream stops listening (the teardown law).
    expect(tauri.state.unlistens).toBeGreaterThanOrEqual(2);
  });

  it("the attach is the from-zero branch of an interactive pane", async () => {
    // Their pty client: `truncated: true` is the RESYNC branch (the client
    // asks the daemon to replay from a byte offset and waits for an answer
    // this bridge never sends — "Connecting…" forever); `false` lets it
    // clear the screen itself and take the keyboard at once. The mode is
    // "pty" because their window body draws xterm and captures keys only
    // there — "pipe" is the read-only log (the live find, 2026-12-31: the
    // Terminal window could not take a single keystroke).
    tauri.state.snap = fleetSnapshot();
    const frames: Uint8Array[] = [];
    const socket = new DroverTerminalSocket("/api/terminals/kkk%3Aask.1/stream", tauri.shell);
    socket.onmessage = (e: MessageEvent<unknown>) => frames.push(e.data as Uint8Array);
    await flush();
    const attached = JSON.parse(new TextDecoder().decode(frames[0]!.subarray(1))) as {
      truncated: boolean;
      mode: string;
      cols: number;
      rows: number;
    };
    expect(attached.truncated).toBe(false);
    expect(attached.mode).toBe("pty");
    expect(attached.cols).toBeGreaterThan(0);
    expect(attached.rows).toBeGreaterThan(0);
    socket.close();
  });

  it("a client that wires its handlers late still gets its attach, in either dialect", async () => {
    // Their pty-mode client awaits between `new WebSocket` and its first
    // `onopen = …`; a shim that spoke into the void left it "Connecting…".
    // Its first call is `socket.addEventListener` — a shim without it died
    // in "n.addEventListener is not a function".
    tauri.state.snap = fleetSnapshot();
    tauri.state.scrollback["kkk:ask.1"] = "screen words";
    const expected = [
      TERMINAL_SERVER_OP.attached,
      TERMINAL_SERVER_OP.title,
      TERMINAL_SERVER_OP.output,
    ];
    const viaProperty: number[] = [];
    const late = new DroverTerminalSocket("/api/terminals/kkk%3Aask.1/stream", tauri.shell);
    await flush(); // everything already happened; nobody was listening
    late.onmessage = (e: MessageEvent<unknown>) => viaProperty.push((e.data as Uint8Array)[0]!);
    expect(viaProperty).toEqual(expected);
    let opened = false;
    late.onopen = () => {
      opened = true;
    };
    expect(opened).toBe(true);
    late.close();

    const viaListener: number[] = [];
    const later = new DroverTerminalSocket("/api/terminals/kkk%3Aask.1/stream", tauri.shell);
    await flush();
    later.addEventListener("message", (e: Event) => {
      viaListener.push((e as MessageEvent<Uint8Array>).data[0]!);
    });
    expect(viaListener).toEqual(expected);
    later.close();
  });

  it("the keyboard reaches the pane: an input frame is pane_send on the target", async () => {
    tauri.state.snap = fleetSnapshot();
    const socket = new DroverTerminalSocket("/api/terminals/kkk%3Aask.1/stream", tauri.shell);
    socket.onmessage = () => {};
    await flush();
    const typed = new TextEncoder().encode("ls");
    socket.send(new Uint8Array([TERMINAL_CLIENT_OP.input, ...typed]));
    // tmux owns the pane's size: a resize proposal is honestly ignored.
    socket.send(new Uint8Array([TERMINAL_CLIENT_OP.resize, 0]));
    await Promise.resolve();
    expect(tauri.state.sends).toEqual([{ target: "kkk:ask.1", text: "ls" }]);
    socket.close();
    // Nothing leaves after the attach ended.
    socket.send(new Uint8Array([TERMINAL_CLIENT_OP.input, 0x61]));
    expect(tauri.state.sends).toHaveLength(1);
  });

  it("keeps the input queue honest and the sub-path words uneaten", async () => {
    tauri.state.snap = fleetSnapshot();
    // The fleet has no structured input queue — a pane waiting on you is
    // instances.needs_attention and a loop-request gate, not this shape.
    const iq = await api("/api/workspaces/drover/terminals/input-requests");
    expect(iq.status).toBe(200);
    expect(await iq.json()).toEqual({ pending: [], resolved: [] });

    // Sub-path words (journal/recordings/stream) are NOT terminal ids —
    // eaten as one they would answer a lying terminal 404; the honest
    // fall-through is the unmapped line with its registry evidence.
    const journal = await api("/api/workspaces/drover/terminals/journal");
    expect(journal.status).toBe(503);
    expect(await journal.json()).toEqual({
      code: 503,
      message: "drover: /api/workspaces/drover/terminals/journal is not mapped yet",
    });
    expect(tauri.state.reports).toContain("unmapped GET /api/workspaces/drover/terminals/journal");
  });

  it("reads a pane's retained screen: the tail view serves the strict five keys off the real scrollback, an unreachable pane an honest empty", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.scrollback["kkk:shell.0"] = "last prompt ▏ ready\nsecond line of the tail";
    const read = await api("/api/workspaces/drover/terminals/kkk:shell.0/read?view=tail");
    expect(read.status).toBe(200);
    const readBody = (await read.json()) as Record<string, unknown>;
    // Their schema is a strictObject: these five keys and no others.
    expect(Object.keys(readBody).sort()).toEqual(["busy", "content", "seq", "truncated", "untrusted"]);
    expect(readBody).toEqual({
      busy: false,
      content: "last prompt ▏ ready\nsecond line of the tail",
      seq: "0",
      truncated: true,
      untrusted: false,
    });

    // An unreachable pane is an honest EMPTY tail — the wire shape
    // holds, their window paints nothing; a 503 here would grey their
    // body over a read that did answer.
    const dead = await api("/api/workspaces/drover/terminals/kkk:ask.1/read?view=tail");
    expect(dead.status).toBe(200);
    expect(await dead.json()).toEqual({ busy: false, content: "", seq: "0", truncated: true, untrusted: false });

    // An unknown pane refuses BEFORE the wire: their 404, no invoke.
    const missing = await api("/api/workspaces/drover/terminals/kkk:nope.9/read?view=tail");
    expect(missing.status).toBe(404);
    expect(await missing.json()).toEqual({
      error: { code: "terminal_not_found", message: "drover: no pane kkk:nope.9" },
    });
    // Only the known pane's screen was read — the 404 pre-check burned
    // no wire time on the phantom.
    expect(tauri.state.scrollCalls).toEqual(["kkk:shell.0", "kkk:ask.1"]);

    // No snapshot yet: their terminal envelope.
    tauri.state.throwOnState = true;
    const refused = await api("/api/workspaces/drover/terminals/kkk:shell.0/read?view=tail");
    expect(refused.status).toBe(503);
    expect(((await refused.json()) as { error: { code: string } }).error.code).toBe("profile_unavailable");
  });

  // ---- the account tail (behind the gate) ----------------------------------

  it("hands the shell over with the gate-off status's full word", async () => {
    // Their own rule (use-sign-in-page): gate "off" hands straight over —
    // the desktop app IS the peer, there is no cloud gate behind it.
    // The Account page's Plan meters read the SAME body (#53, the 1091
    // pixel find): their meter's own vocabulary renders `limit === 0`
    // as the locked word ("Part of Pro") — the desk pairs no remote
    // computers and hosts no cloud routes, both rows say exactly that.
    const res = await api("/api/account");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({
      signed_in: true,
      state: "signed_in",
      gate: "off",
      installation_linked: true,
      plan: "local",
      remote_computers_used: 0,
      remote_computers_limit: 0,
      cloud_routes_limit: 0,
      cloud_routes_used: 0,
      device: null,
      grace: null,
      payment_issue: false,
      pre_account_install: false,
      marketing_opt_in: false,
      recent_sign_ins: [],
      signed_out_reason: null,
      source: null,
      subscription: null,
      token_name: null,
    });
  });

  it("speaks the tail's honest words: logout, onboarding, the one desk, folders, worktrees", async () => {
    // Logout answers signed_out — and the next boot's gate-off status
    // re-enters the shell: the desktop app cannot really sign out, the
    // word is the door's own truth, not a session kill.
    const out = await api("/api/account/logout", { method: "POST" });
    expect(out.status).toBe(200);
    expect(await out.json()).toEqual({ signed_in: false });

    // The desktop ships onboarded — no first-run wizard in the way.
    const started = Date.now();
    const ob = await api("/api/onboarding");
    expect(ob.status).toBe(200);
    const obBody = (await ob.json()) as { onboarding: { completed: boolean; completed_at: string } };
    expect(obBody.onboarding.completed).toBe(true);
    const obAt = new Date(obBody.onboarding.completed_at).getTime();
    expect(obAt).toBeGreaterThan(started - 60_000);
    expect(obAt).toBeLessThan(started + 60_000);

    // One workspace: the room. The desk word is THE word every other
    // domain keys on — sessions, instances and the terminal rows speak it.
    const ws = await api("/api/workspaces");
    expect(ws.status).toBe(200);
    const wsBody = (await ws.json()) as {
      workspaces: Array<{ id: string; name: string; root_dir: string; add_dirs: string[] }>;
    };
    expect(wsBody.workspaces).toHaveLength(1);
    expect(wsBody.workspaces[0]).toMatchObject({ id: "drover", name: "drover", root_dir: "/", add_dirs: [] });
    expect(wsBody.workspaces[0]?.id).toBe(bridge.SESSION_WORKSPACE_ID);

    // The dialog index is flat — no folders exist to order.
    const folders = await api("/api/workspaces/drover/session-folders");
    expect(folders.status).toBe(200);
    expect(await folders.json()).toEqual({ folders: [] });

    // The desk is the fleet — no repository is indexed; their launcher
    // reads the honest diagnostic, not a fake repo.
    const wt = await api("/api/workspaces/drover/worktrees");
    expect(wt.status).toBe(200);
    expect(await wt.json()).toEqual({
      discovered: [],
      repo: {
        git_available: false,
        git_backed: false,
        diagnostic: "drover: the desk is the fleet — no repository is indexed",
      },
      worktrees: [],
    });
  });

  it("speaks the shell settings' defaults: compozy's shape, nothing drover overrides", async () => {
    const res = await api("/api/settings/shell");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({
      config: { appearance: null, sessions: {} },
      legacy_scope: { explicit: false, revision: 0, value: "all-workspaces" },
      scope: "user",
      available_scopes: ["user"],
      section: "general",
    });
  });

  it("speaks the daemon identity off ONE boot stamp: two calls, one word — the cache invalidator never sees a restart", async () => {
    // The hot loop of waves 676/677 lived HERE: their
    // use-runtime-reconnect-refresh invalidates the WHOLE cache when
    // pid:started_at moves — a per-call stamp made every poll look like
    // a daemon restart (~900 calls/s in a real window). The stamp is the
    // process boot, taken once.
    const first = await api("/api/status/identity");
    expect(first.status).toBe(200);
    const body = (await first.json()) as {
      daemon: {
        http_host: string;
        http_port: number;
        pid: number;
        readiness: null;
        started_at: string;
        user_home_dir: string;
        version: string;
      };
      schema_version: string;
    };
    expect(body.schema_version).toBe("v1");
    expect(body.daemon).toEqual({
      http_host: "drover",
      http_port: 0,
      pid: 0,
      readiness: null,
      started_at: bridge.BOOTED_AT,
      user_home_dir: "/",
      version: "0.3.1",
    });
    const second = await api("/api/status/identity");
    const secondBody = (await second.json()) as { daemon: { started_at: string } };
    expect(secondBody.daemon.started_at).toBe(bridge.BOOTED_AT);
  });

  // ---- the runtime status door (1079): the About dialog's one read.
  // ---- The app IS the runtime — the daemon block repeats the identity
  // ---- door's words, the counts derive from the board's snapshot, and
  // ---- the automation/skills slots repeat their settings sections.

  it("answers the About dialog with the runtime's own words", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/status");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      schema_version: string;
      daemon: Record<string, unknown>;
      config: Record<string, unknown>;
    };
    // One schema word with the identity door (their two doors cannot
    // disagree under one open About).
    expect(body.schema_version).toBe("v1");
    const identity = await api("/api/status/identity");
    expect(((await identity.json()) as { schema_version: string }).schema_version).toBe(
      body.schema_version,
    );
    // The daemon block IS the identity block plus the fleet's counts
    // and its no-socket word — one truth, two doors (the 1051 law).
    expect(body.daemon).toEqual({
      status: "running",
      version: "0.3.1",
      min_app_version: "0.3.1",
      pid: 0,
      http_host: "drover",
      http_port: 0,
      socket: "",
      started_at: bridge.BOOTED_AT,
      user_home_dir: "/",
      active_sessions: 1,
      total_sessions: 3,
      schema_streams: [],
    });
    // The config path is the console's word — unsaid, their "—"
    // fallback renders; the config itself loaded and the app runs on it.
    expect(body.config).toEqual({
      status: "ok",
      validated: true,
      restart_required: false,
      apply_state: "current",
    });
    expect("config_file" in body.config).toBe(false);
    expect(tauri.state.reports).toContain("mapped GET /api/status");
  });

  it("derives the status counts from the snapshot and agrees with the sections", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/status");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      sessions: { active: number; total: number };
      health: {
        status: string;
        version: string;
        uptime_seconds: number;
        active_agents: number;
        active_sessions: number;
      };
      automation: { enabled: boolean; scheduler_running: boolean; jobs: { total: number } };
      skills: { runtime_available: boolean; discovered_count: number };
      log_tail: { available: boolean };
      tasks: { queue_depth_total: number; recovery_since_start: Record<string, number> };
    };
    // Sessions are the dialogs (their live word "active"): one live,
    // three total; active agents are the instances door's own count
    // (the send-only peer runs nothing — it is not an instance).
    expect(body.sessions).toEqual({ active: 1, total: 3 });
    expect(body.health.active_agents).toBe(2);
    expect(body.health.active_sessions).toBe(1);
    expect(body.health.status).toBe("ok");
    expect(body.health.version).toBe("0.3.1");
    // The uptime ages with time and matches started_at by construction.
    expect(body.health.uptime_seconds).toBeGreaterThanOrEqual(0);
    expect(body.health.uptime_seconds).toBeLessThan(120);
    // The automation and skills slots repeat their sections' words
    // next door (no scheduler; discovered 0, the runtime away).
    expect(body.automation).toEqual({
      enabled: false,
      scheduler_running: false,
      jobs: { enabled: 0, total: 0 },
      triggers: { enabled: 0, total: 0 },
    });
    expect(body.skills).toEqual({ runtime_available: false, discovered_count: 0, disabled_count: 0 });
    // The journal bus exists; their scheduler's queue keeps its
    // honest zeros (the fleet dispatches from the board).
    expect(body.log_tail).toEqual({ available: true, status: "available" });
    expect(body.tasks.queue_depth_total).toBe(0);
    expect(body.tasks.recovery_since_start).toEqual({ requeued: 0, marked_running: 0, failed: 0 });
  });

  it("speaks the update sheet's checked_at off the SAME boot stamp: the settings page never diffs a partial restart", async () => {
    // Their use-settings-general-page diffs checked_at — the same law as
    // the identity stamp: one process, one word, and the two doors agree
    // with each other (a diff between them would read as a restart
    // between two polls).
    const res = await api("/api/settings/update");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({
      aggregate: "up-to-date",
      app: null,
      operation: null,
      runtime: {
        checked_at: bridge.BOOTED_AT,
        current_version: "0.3.1",
        daemon_restarted: false,
        install_method: "direct-binary",
      },
    });
    const identity = await api("/api/status/identity");
    const idBody = (await identity.json()) as { daemon: { started_at: string } };
    expect(idBody.daemon.started_at).toBe(bridge.BOOTED_AT);
  });

  it("keeps the sign-in streams warm: one SSE frame says signed_in on both doors", async () => {
    for (const path of ["/api/account/stream", "/api/account/sign-in/events"]) {
      const res = await api(path);
      expect(res.status, path).toBe(200);
      expect(res.headers.get("content-type"), path).toContain("text/event-stream");
      // The one frame, byte-exact; the line then stays warm (their
      // readers treat a closed stream as a state change) — read the
      // first chunk and cancel, never drain the beats.
      const reader = res.body?.getReader();
      const first = await reader?.read();
      expect(new TextDecoder().decode(first?.value ?? new Uint8Array()), path).toBe(
        'event: signed_in\ndata: {"state":"signed_in"}\n\n'
      );
      await reader?.cancel();
    }
  });

  // ---- the ws-seam family (the EventSource doors) --------------------------

  it("wakes the computers view only on real change: the envelope, the leaver, silence otherwise", async () => {
    tauri.state.snap = fleetSnapshot();
    const es = new DroverEventSource("/api/computers/stream", tauri.shell);
    const opens: string[] = [];
    const frames: Array<{ data: { computer: unknown; computer_id: string; removed?: boolean } }> = [];
    es.onopen = () => opens.push("open");
    es.addEventListener("computer.changed", (e) => {
      const me = e as MessageEvent;
      frames.push({ data: JSON.parse(String(me.data)) });
    });
    await flush();
    // The open event IS wired (their hooks re-read every list on open —
    // the facade has no snapshot frame; open is the re-read signal).
    expect(opens).toEqual(["open"]);
    expect(es.readyState).toBe(1);
    expect(frames).toEqual([]);

    // The same fleet again: no news, no frame (the 676 rule).
    tauri.push("state", fleetSnapshot());
    await flush();
    expect(frames).toEqual([]);

    // A REAL change — a host flips its roster word (send_only) — speaks
    // their change envelope: the row, its id.
    const changed = fleetSnapshot();
    const kkk = changed.agents[0];
    if (kkk) kkk.send_only = true;
    tauri.push("state", changed);
    await flush();
    expect(frames).toHaveLength(1);
    expect(frames[0]?.data.computer_id).toBe("kkk-id");
    expect(frames[0]?.data.computer).toMatchObject({ id: "kkk-id", status: "offline" });
    expect(frames[0]?.data.removed).toBeUndefined();

    // The LEAVER: their removed word, no row. (Built on the changed
    // roster — the previous push's truth is what "removed" diffs from.)
    const left = changed;
    left.agents.splice(1, 1); // local leaves the roster
    tauri.push("state", left);
    await flush();
    expect(frames).toHaveLength(2);
    expect(frames[1]?.data).toEqual({ computer: null, computer_id: "local-id", removed: true });

    es.close();
    expect(es.readyState).toBe(2);
    expect(tauri.state.unlistens).toBe(1); // the teardown law: closed = unsubscribed
    tauri.push("state", fleetSnapshot());
    await flush();
    expect(frames).toHaveLength(2); // a closed stream stays silent
  });

  it("never wakes the computers view on a moving stamp: the signature excludes the per-answer clocks", async () => {
    // added_at and last_connected_at are per-call nowIso() stamps — the
    // signature diffs them OUT (COMPUTER_STAMP_KEYS), so the re-mapped
    // fleet's fresh clocks are not news. The 676/677 family's second
    // carrier: a signature that included the stamps would fire their
    // computers view on every poll.
    tauri.state.snap = fleetSnapshot();
    const es = new DroverEventSource("/api/computers/stream", tauri.shell);
    const frames: unknown[] = [];
    es.addEventListener("computer.changed", (e) => {
      frames.push(JSON.parse(String((e as MessageEvent).data)));
    });
    await flush();
    tauri.push("state", fleetSnapshot()); // same fleet, fresh clocks inside
    await flush();
    expect(frames).toEqual([]);
    es.close();
  });

  it("wakes the palette catalog with the revision word only when the fleet's counts move", async () => {
    tauri.state.snap = fleetSnapshot();
    const es = new DroverEventSource("/api/cmd-palette/stream", tauri.shell);
    const frames: Array<{ workspace: string; catalog_revision: string }> = [];
    es.addEventListener("cmd_palette.catalog.changed", (e) => {
      frames.push(JSON.parse(String((e as MessageEvent).data)));
    });
    await flush();
    expect(es.readyState).toBe(1);
    // No frame at open — their handler reconciles on open by itself.
    expect(frames).toEqual([]);

    // The same fleet: silence.
    tauri.push("state", fleetSnapshot());
    await flush();
    expect(frames).toEqual([]);

    // A park MOVES the revision (parked.1.2.2 under this desk's boot
    // word): the frame speaks their parseCatalogChanged field rules
    // verbatim — workspace + catalog_revision, both non-empty.
    const parked = fleetSnapshot();
    const armed = parked.workflows.find((w) => w.id === "w-loop");
    if (armed) {
      armed.lane = "needs_you";
      armed.state = "needs_human:no sources — the join is vacuously met: approve to dispatch";
    }
    tauri.push("state", parked);
    await flush();
    expect(frames).toHaveLength(1);
    expect(frames[0]?.workspace).toBe("drover");
    expect(frames[0]?.catalog_revision).toBe(paletteRevisionOf(parked));
    expect(frames[0]?.catalog_revision).toContain(`drover-${bridge.BOOTED_AT}-`);
    es.close();
  });

  it("wakes the palette catalog on a rename: content moves the revision when counts cannot", async () => {
    // The revision is the catalog's FINGERPRINT, not a census: a rename
    // changes the dropdown's own word with no count change — a
    // count-only revision would reconcile to nothing and their palette
    // would serve the old label until another count moved.
    tauri.state.snap = fleetSnapshot();
    const before = paletteRevisionOf(fleetSnapshot());
    const es = new DroverEventSource("/api/cmd-palette/stream", tauri.shell);
    const frames: Array<{ workspace: string; catalog_revision: string }> = [];
    es.addEventListener("cmd_palette.catalog.changed", (e) => {
      frames.push(JSON.parse(String((e as MessageEvent).data)));
    });
    await flush();
    // The same fleet: silence.
    tauri.push("state", fleetSnapshot());
    await flush();
    expect(frames).toEqual([]);
    // The rename: parked 1, live 1, hosts 2 — the counts CANNOT move,
    // the catalog's word does.
    const renamed = fleetSnapshot();
    const gated = renamed.workflows.find((w) => w.id === "w-gate");
    if (gated) gated.name = "gate of the hour";
    tauri.push("state", renamed);
    await flush();
    expect(frames).toHaveLength(1);
    expect(frames[0]?.workspace).toBe("drover");
    expect(frames[0]?.catalog_revision).toBe(paletteRevisionOf(renamed));
    expect(frames[0]?.catalog_revision).not.toBe(before);
    // The frame's word names the new label — their reconciliation
    // converges on a revision that IS the renamed catalog.
    expect(frames[0]?.catalog_revision).toContain("gate of the hour");
    es.close();
  });

  it("serves the catalog's own words: the dropdown options are the rows' labels and a rename rebuilds them", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/cmd-palette/commands");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      catalog_revision: string;
      commands: Array<{
        id: string;
        arguments: Array<{ name: string; options?: string[] }>;
      }>;
    };
    expect(body.catalog_revision).toBe(paletteRevisionOf(fleetSnapshot()));
    const byId = (id: string) => body.commands.find((c) => c.id === id);
    // The approve targets speak the parked rows' labels ("name · id8" —
    // readable at the row, the id the truth at the wire).
    expect(byId("drover.workflow.approve")?.arguments[0]?.options).toEqual(["gated · w-gate"]);
    // The cancel targets are the LIVE rows by state word — an ended
    // workflow is neither parked nor live (their lane words, not ours).
    expect(byId("drover.workflow.cancel")?.arguments[0]?.options).toEqual(["looping · w-loop"]);
    // The arm form's dst offers the command-capable hosts by name — the
    // send-only peer is not a destination.
    expect(byId("drover.workflow.arm")?.arguments[1]?.options).toEqual(["kkk", "local"]);
    // The rename: the same counts, a new word — the options rebuild and
    // the revision moves with them.
    const renamed = fleetSnapshot();
    const gated = renamed.workflows.find((w) => w.id === "w-gate");
    if (gated) gated.name = "gate of the hour";
    tauri.state.snap = renamed;
    const again = await api("/api/cmd-palette/commands");
    const againBody = (await again.json()) as typeof body;
    expect(againBody.catalog_revision).not.toBe(body.catalog_revision);
    expect(againBody.catalog_revision).toContain("gate of the hour");
    const approveAgain = againBody.commands.find((c) => c.id === "drover.workflow.approve");
    expect(approveAgain?.arguments[0]?.options).toEqual(["gate of the hour · w-gate"]);
  });

  it("the catalog's search finds dialogs by their WORDS, after the titles", async () => {
    // The owner's ask (2026-12-31): the hosts' BM25 engine existed and only
    // the console used it. Title matches answer as before; content matches
    // join after them in the engine's own order (roster order, each host's
    // rank — never resorted across hosts).
    tauri.state.snap = fleetSnapshot();
    tauri.state.searchHits = {
      kkk: [{ session_id: "d-old", snippet: "…the flake is in the debug profile…" }],
      local: [{ session_id: "d-dead", snippet: "flake" }],
    };
    tauri.state.searchAsks.length = 0;
    const res = await api("/api/sessions?q=flake");
    expect(res.status).toBe(200);
    const body = (await res.json()) as { sessions: Array<{ id: string }>; page: { total: number } };
    // One order for the whole catalog — the newest first (a paged list
    // needs one order for its cursor); the hits only say WHICH rows.
    expect(body.sessions.map((r) => r.id)).toEqual(["d-dead", "d-old"], "content rows, the catalog's order");
    expect(body.page.total).toBe(2);
    expect(tauri.state.searchAsks).toEqual([{ query: "flake", limit: 20, agent: null }]);
    // A title match stands first even when the engine found the same words.
    tauri.state.searchHits = { kkk: [{ session_id: "d-old" }, { session_id: "d-live" }] };
    const mixed = (await (await api("/api/sessions?q=live")).json()) as { sessions: Array<{ id: string }> };
    expect(mixed.sessions.map((r) => r.id)).toEqual(["d-live", "d-old"], "a row both roads found stands once");
    // One character is a keystroke, not a question: no ask rides.
    tauri.state.searchAsks.length = 0;
    await api("/api/sessions?q=f");
    expect(tauri.state.searchAsks).toEqual([]);
    // The engine's silence never empties the title matches.
    bridge.clearSearchCache();
    tauri.state.searchThrow = true;
    const quiet = (await (await api("/api/sessions?q=live")).json()) as { sessions: Array<{ id: string }> };
    expect(quiet.sessions.map((r) => r.id)).toEqual(["d-live"]);
    tauri.state.searchThrow = false;
    // A hit naming a dialog the snapshot does not hold adds no row — and no crash.
    bridge.clearSearchCache();
    tauri.state.searchHits = { kkk: [{ session_id: "ghost" }] };
    const ghost = (await (await api("/api/sessions?q=ghost")).json()) as { sessions: unknown[] };
    expect(ghost.sessions).toEqual([]);
  });

  it("the palette's per-computer catalog search rides the same door, the computer's rows only", async () => {
    // Unmapped, /c/{computer}/api/sessions answered 503 and the palette
    // found no session by its words (the live find, 2026-12-31).
    tauri.state.snap = fleetSnapshot();
    tauri.state.searchHits = {
      kkk: [{ session_id: "d-old" }],
      local: [{ session_id: "d-dead" }],
    };
    tauri.state.searchAsks.length = 0;
    const kkkId = fleetSnapshot().agents[0]!.id;
    const res = await api("/c/" + kkkId + "/api/sessions?all_workspaces=true&search_fields=title_agent&skip_total=true&q=flake&limit=50");
    expect(res.status).toBe(200);
    const body = (await res.json()) as { sessions: Array<{ id: string; agent_name: string }> };
    expect(body.sessions.map((r) => r.id)).toEqual(["d-old"], "the computer's rows only");
    expect(body.sessions[0]!.agent_name).toBe("kkk");
    expect(tauri.state.searchAsks).toEqual([{ query: "flake", limit: 20, agent: "kkk" }], "one ask, to that host alone");
    // A computer the roster does not know: their empty page, no ask.
    tauri.state.searchAsks.length = 0;
    const unknown = await api("/c/nope/api/sessions?q=flake");
    expect(unknown.status).toBe(200);
    expect(((await unknown.json()) as { sessions: unknown[] }).sessions).toEqual([]);
    expect(tauri.state.searchAsks).toEqual([]);
  });

  it("their find-in-conversation speaks literal matches over the host's transcript", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.transcript["d-live"] = [
      { role: "user", text: "what blocks the release?" },
      { role: "assistant", text: "two things — the gate and the flake in the debug profile, plus a long tail of words after the match so the snippet has to be bounded on the right side of it" },
      { role: "user", text: "show me" },
      { role: "assistant", text: "the FLAKE again, in caps" },
    ];
    const res = await api("/api/workspaces/drover/sessions/d-live/transcript/search?q=flake&limit=50");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      matches: Array<{ role: string; sequence: number; snippet: string; turn_id: string; part_index: number }>;
      truncated: boolean;
    };
    expect(body.truncated).toBe(false);
    expect(body.matches.map((m) => m.sequence)).toEqual([2, 4], "case-insensitive, the host's order");
    expect(body.matches[0]).toMatchObject({ role: "assistant", sequence: 2, turn_id: "d-live-m2", part_index: 0 });
    expect(body.matches[0]!.snippet).toContain("flake");
    expect(body.matches[0]!.snippet.endsWith("…")).toBe(true);
    expect(body.matches[0]!.snippet.length).toBeLessThan(200);
    // The bound is theirs: limit caps the list and says so.
    const one = (await (await api("/api/sessions/d-live/transcript/search?q=flake&limit=1")).json()) as {
      matches: unknown[];
      truncated: boolean;
    };
    expect(one.matches).toHaveLength(1);
    expect(one.truncated).toBe(true);
    // Nothing asked, nothing found; no such dialog and a silent host keep
    // the transcript door's own words.
    const none = (await (await api("/api/sessions/d-live/transcript/search")).json()) as { matches: unknown[] };
    expect(none.matches).toEqual([]);
    expect((await api("/api/sessions/d-nope/transcript/search?q=x")).status).toBe(404);
    tauri.state.transcript["d-live"] = "throw";
    expect((await api("/api/sessions/d-live/transcript/search?q=x")).status).toBe(503);
  });

  it("the catalog is paged: a page is `limit` rows, the cursor a keyset that neither skips nor repeats", async () => {
    // The perf find (2026-12-31): 200 dialogs rendered whole cost ~600 ms
    // of main thread per change. Their catalog is cursor-paged by contract;
    // the bridge used to answer the whole index in one page.
    const base = fleetSnapshot();
    const probes = Array.from({ length: 60 }, (_, i) => ({
      provider: "opencode",
      id: `p${String(i).padStart(2, "0")}`,
      title: `page probe ${i}`,
      updated: 1_700_000_000_000 - i * 60_000,
    }));
    const many = { ...base, agents: [{ ...base.agents[0]!, dialogs: probes }] };
    tauri.state.snap = many;
    type Page = { sessions: Array<{ id: string }>; page: { has_more: boolean; limit: number; total: number; next_cursor?: string } };
    const first = (await (await api("/api/sessions?limit=50")).json()) as Page;
    // The page is capped under the ask: their list mounts a timer, an
    // observer and a scroll target per row, so the first page sets the
    // price of every change after it.
    expect(first.sessions).toHaveLength(25);
    expect(first.sessions[0]!.id).toBe("p00", "newest first");
    expect(first.page.has_more).toBe(true);
    expect(first.page.limit).toBe(25);
    expect(first.page.total).toBe(60, "the count is the index's, not the page's");
    const cursor = first.page.next_cursor;
    expect(cursor).toBeTruthy();
    // A row inserted ABOVE the cursor between the pages: the second page
    // is still p25..p49 — a keyset never repeats what page one showed and
    // never skips what was below the cursor.
    tauri.state.snap = {
      ...many,
      agents: [{ ...many.agents[0]!, dialogs: [{ provider: "opencode", id: "pnew", title: "brand new", updated: 1_700_000_000_000 + 5_000 }, ...probes] }],
    };
    const second = (await (await api(`/api/sessions?limit=50&cursor=${encodeURIComponent(cursor!)}`)).json()) as Page;
    expect(second.sessions.map((r) => r.id)).toEqual(
      Array.from({ length: 25 }, (_, i) => `p${String(25 + i).padStart(2, "0")}`),
    );
    expect(second.page.has_more).toBe(true);
    const third = (await (await api(`/api/sessions?limit=50&cursor=${encodeURIComponent(second.page.next_cursor!)}`)).json()) as Page;
    expect(third.sessions.map((r) => r.id)).toEqual(Array.from({ length: 10 }, (_, i) => `p${String(50 + i).padStart(2, "0")}`));
    expect(third.page.has_more).toBe(false);
    expect(third.page.next_cursor).toBeUndefined();
    // Without `limit` the whole index answers, as before.
    const whole = (await (await api("/api/sessions")).json()) as Page;
    expect(whole.sessions).toHaveLength(61);
    expect(whole.page.has_more).toBe(false);
    // Filters run before the cut: the words narrow the index, the page is
    // cut from what is left, and the count speaks the narrowed index.
    const narrowed = (await (await api("/api/sessions?limit=5&q=page%20probe%205")).json()) as Page;
    expect(narrowed.page.total).toBe(11, "probe 5 and the fifty series");
    expect(narrowed.sessions).toHaveLength(5);
    expect(narrowed.page.has_more).toBe(true);
    expect(narrowed.page.limit).toBe(5, "an ask under the cap is honoured as asked");
  });

  it("the history search asks the engine once per words — every observer of the page joins that answer", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.searchHits = { kkk: [{ session_id: "d-old" }] };
    tauri.state.searchAsks.length = 0;
    bridge.clearSearchCache();
    // Their catalog has several observers (list, board, groups): several
    // reads of the same page used to fan the fleet out once per read.
    await Promise.all([api("/api/sessions?q=flake"), api("/api/sessions?q=flake"), api("/api/sessions?q=flake&skip_total=true")]);
    const one = (await (await api("/api/sessions?q=flake")).json()) as { sessions: Array<{ id: string }> };
    expect(one.sessions.map((r) => r.id)).toEqual(["d-old"]);
    expect(tauri.state.searchAsks).toHaveLength(1);
    // Different words, or another host, are another question.
    await api("/api/sessions?q=gate");
    await api("/api/sessions?q=flake&agent=local");
    expect(tauri.state.searchAsks.map((a) => `${a.agent ?? "*"}:${a.query}`)).toEqual(["*:flake", "*:gate", "local:flake"]);
    bridge.clearSearchCache();
    await api("/api/sessions?q=flake");
    expect(tauri.state.searchAsks).toHaveLength(4, "a swept cache asks again");
  });

  it("a per-computer proxy read pages that computer's rows", async () => {
    // Their multi-computer pagination calls /api/computers/{id}/api/sessions;
    // the proxy strips the label, so the context carries it.
    tauri.state.snap = fleetSnapshot();
    const localId = fleetSnapshot().agents[1]!.id;
    const res = await api(`/api/computers/${localId}/sessions?limit=50`);
    expect(res.status).toBe(200);
    const body = (await res.json()) as { sessions: Array<{ id: string; agent_name: string }> };
    expect(body.sessions.map((r) => r.id)).toEqual(["d-dead"], "the computer's rows only");
    expect(body.sessions[0]!.agent_name).toBe("local");
    const nowhere = await api("/api/computers/nope/sessions?limit=50");
    expect(nowhere.status).toBe(200);
    expect(((await nowhere.json()) as { sessions: unknown[] }).sessions).toEqual([]);
  });

  it("the transcript door serves the host's own conversation, in their entry vocabulary", async () => {
    // The owner's find (2026-12-31): a dialog with a whole history behind
    // it read "Send … a message to get started" — the door was honestly
    // empty because nothing asked the host. The read is the console's own
    // (SessionGet through `session_transcript`), one per page open.
    tauri.state.snap = fleetSnapshot();
    tauri.state.transcript["d-live"] = [
      { role: "user", text: "what blocks the release?", ts: 1_700_000_000_000 },
      { role: "assistant", text: "two things — the gate and the flake", ts: 1_700_000_001_000 },
    ];
    tauri.state.transcriptReads.length = 0;
    const res = await api("/api/workspaces/drover/sessions/d-live/transcript?limit=200");
    expect(res.status).toBe(200);
    const page = (await res.json()) as {
      entries: Array<Record<string, unknown>>;
      max_sequence: number;
      limit: number;
      has_older: boolean;
      epoch: number;
    };
    expect(page.entries).toEqual([
      {
        message: {
          id: "d-live-m1",
          role: "user",
          parts: [{ type: "text", text: "what blocks the release?", state: "done" }],
        },
        sequence: 1,
        start_sequence: 1,
      },
      {
        message: {
          id: "d-live-m2",
          role: "assistant",
          parts: [{ type: "text", text: "two things — the gate and the flake", state: "done" }],
        },
        sequence: 2,
        start_sequence: 2,
      },
    ]);
    expect(page.max_sequence).toBe(2);
    expect(page.limit).toBe(200);
    expect(page.has_older).toBe(false);
    // The read rides to the dialog's OWN host with the provider's word.
    expect(tauri.state.transcriptReads).toEqual([
      { agent: "kkk", provider: "opencode", id: "d-live" },
    ]);
  });

  it("a transcript that cannot be read says so — never a fake empty conversation", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.transcriptReads.length = 0;
    // No such dialog: their 404 word.
    const unknown = await api("/api/sessions/d-nope/transcript");
    expect(unknown.status).toBe(404);
    // A host with no history answers an empty page — honestly empty.
    const quiet = await api("/api/sessions/d-old/transcript");
    expect(quiet.status).toBe(200);
    expect(((await quiet.json()) as { entries: unknown[] }).entries).toEqual([]);
    // A command-capable host that does not answer: their 503, retried by
    // their query — silence is not "no messages".
    tauri.state.transcript["d-live"] = "throw";
    const silent = await api("/api/sessions/d-live/transcript");
    expect(silent.status).toBe(503);
    expect(await silent.text()).toContain("did not answer the transcript read");
    // A send-only host is never asked: its dialog's page is the empty
    // page it always was (no transcript truth lives there to request).
    tauri.state.snap = {
      ...fleetSnapshot(),
      agents: [
        {
          ...fleetSnapshot().agents[2]!,
          dialogs: [{ provider: "opencode", id: "d-mirror", title: "mirror", updated: 1 }],
        },
      ],
    };
    tauri.state.transcriptReads.length = 0;
    const mirror = await api("/api/sessions/d-mirror/transcript");
    expect(mirror.status).toBe(200);
    expect(((await mirror.json()) as { entries: unknown[] }).entries).toEqual([]);
    expect(tauri.state.transcriptReads).toEqual([]);
  });

  it("the live-tail's snapshot frame carries the same entries the transcript door serves", async () => {
    // One read, one derivation: their merge compares the two doors'
    // epoch/generation and must never read a reset between them.
    tauri.state.snap = fleetSnapshot();
    tauri.state.transcript["d-old"] = [{ role: "user", text: "an old question" }];
    const es = new DroverEventSource("/api/workspaces/drover/sessions/d-old/stream", tauri.shell);
    const frames: Array<{ event: string; data: Record<string, unknown> }> = [];
    es.addEventListener("transcript_snapshot", (e) => {
      frames.push({ event: (e as MessageEvent).type, data: JSON.parse(String((e as MessageEvent).data)) });
    });
    await flush(); await flush();
    expect(frames).toHaveLength(1);
    const data = frames[0]!.data;
    expect(data.entries).toEqual([
      {
        message: { id: "d-old-m1", role: "user", parts: [{ type: "text", text: "an old question", state: "done" }] },
        sequence: 1,
        start_sequence: 1,
      },
    ]);
    expect(data.max_sequence).toBe(1);
    expect(data.epoch).toBe(0);
    expect(data.generation).toBe(0);
    // Not a stated rewrite: an attach re-serves the same ledger (their
    // client would otherwise say "history changed while you were away").
    expect(data.reset).toBe(false);
    es.close();
  });

  it("speaks the session live-tail's one honest reset frame and then stays quiet", async () => {
    tauri.state.snap = fleetSnapshot();
    const es = new DroverEventSource("/api/workspaces/drover/sessions/d-live/stream", tauri.shell);
    const frames: Array<{ event: string; data: Record<string, unknown> }> = [];
    es.addEventListener("transcript_snapshot", (e) => {
      frames.push({ event: (e as MessageEvent).type, data: JSON.parse(String((e as MessageEvent).data)) });
    });
    const messages: unknown[] = [];
    es.onmessage = (e) => messages.push(e);
    await flush();
    // The ONE connect frame: their snapshot vocabulary, the fleet's whole
    // transcript truth (nothing was ever sequenced — reset), the id the
    // URL named.
    expect(frames).toEqual([
      {
        event: "transcript_snapshot",
        data: {
          entries: [],
          epoch: 0,
          generation: 0,
          has_older: false,
          max_sequence: 0,
          reset: false,
          session_id: "d-live",
          reason: "boot",
        },
      },
    ]);
    // Then quiet: nothing ever sequences under this shell — pushes are
    // not news, and the unnamed channel stays empty.
    tauri.push("state", fleetSnapshot());
    tauri.push("journal", [{ t: 1, agent: null, line: "host joined" }]);
    await flush();
    expect(frames).toHaveLength(1);
    expect(messages).toEqual([]);
    es.close();
  });

  it("feeds the dashboard's live journal one unnamed row per line, nothing at open", async () => {
    tauri.state.snap = fleetSnapshot();
    const es = new DroverEventSource("/api/logs/stream", tauri.shell);
    const rows: Array<{ summary: string; type: string; agent_name: string }> = [];
    es.onmessage = (e) => {
      const me = e as MessageEvent;
      rows.push(JSON.parse(String(me.data)));
    };
    await flush();
    // No frame at open: history is the LIST's job (/api/logs) — a
    // replaying stream would double-feed rows their id-dedupe then hides.
    expect(rows).toEqual([]);
    tauri.push("journal", [
      { t: 1_700_000_000_000, agent: "kkk", line: "workflow loop two ended done" },
      { t: 1_700_000_060_000, agent: null, line: "connected · session a1b2c3d4" },
    ]);
    await flush();
    // One unnamed message per line (their SSE grammar: unnamed = onmessage),
    // each row the feed's own shape — the same words /api/logs serves.
    expect(rows.map((r) => r.summary)).toEqual(["workflow loop two ended done", "connected · session a1b2c3d4"]);
    expect(rows[0]).toMatchObject({ type: "task.completed", agent_name: "kkk" });
    expect(rows[1]).toMatchObject({ type: "fleet.connected", agent_name: "" });
    // A junk payload is silence, not a crash (the row guard).
    tauri.push("journal", "not-an-array");
    await flush();
    expect(rows).toHaveLength(2);
    es.close();
  });

  it("streams the task's own journal: history above their cursor, fresh lines after (piece Д)", async () => {
    tauri.state.snap = fleetSnapshot();
    tauri.state.journal = [
      { t: 1_700_000_120_000, agent: "kkk", line: "workflow looping ended done" },
      { t: 1_700_000_060_000, agent: "kkk", line: "workflow looping fired · iter 1/3 → task-live on kkk" },
      { t: 1_700_000_000_000, agent: "kkk", line: "workflow loop two re-fired · iter 2/3 → t9c1 on kkk" },
    ];
    const es = new DroverEventSource("/api/tasks/w-loop/stream?after_sequence=0", tauri.shell);
    const frames: Array<{
      sequence: number;
      type: string;
      timeline: { event_type: string; sequence: number; task: { id: string } };
    }> = [];
    es.onmessage = (e) => frames.push(JSON.parse(String((e as MessageEvent).data)));
    await flush();
    // The retained history above their cursor, in the tail's own order
    // (newest first — the same words and order the timeline door
    // serves); the spaced-name trap ("loop two") is silence — the
    // keyword boundary holds (1049).
    expect(frames.map((f) => [f.sequence, f.type])).toEqual([
      [1_700_000_120_000, "task.completed"],
      [1_700_000_060_000, "task.started"],
    ]);
    expect(frames[1]?.timeline).toMatchObject({
      event_type: "task.started",
      sequence: 1_700_000_060_000,
      task: { id: "w-loop" },
    });
    // Their cursor word honored: at/below it — silence.
    const es2 = new DroverEventSource(
      "/api/tasks/w-loop/stream?after_sequence=1700000120000",
      tauri.shell
    );
    const late: Array<{ sequence: number; type: string }> = [];
    es2.onmessage = (e) => late.push(JSON.parse(String((e as MessageEvent).data)));
    await flush();
    expect(late).toEqual([]);
    // Fresh lines ride the app's journal bus — THIS workflow's only;
    // another workflow's line is silence, junk is not a crash.
    tauri.push("journal", [
      { t: 1_700_000_180_000, agent: "kkk", line: "workflow looping re-fired · iter 2/3 → task-live on kkk" },
      { t: 1_700_000_190_000, agent: "local", line: "workflow done one ended done" },
    ]);
    await flush();
    expect(late).toHaveLength(1);
    expect(late[0]).toMatchObject({ sequence: 1_700_000_180_000, type: "task.started" });
    // The frame's payload slot IS the timeline item (their
    // TaskStreamEventPayload) — one derivation, whole.
    expect(late[0]?.timeline).toMatchObject({
      event_type: "task.started",
      sequence: 1_700_000_180_000,
      task: { id: "w-loop" },
    });
    tauri.push("journal", "not-an-array");
    await flush();
    expect(late).toHaveLength(1);
    es.close();
    es2.close();
  });

  it("keeps a stream for an unknown task open and silent: the board has no ledger to replay", async () => {
    tauri.state.snap = fleetSnapshot();
    const es = new DroverEventSource("/api/tasks/nope/stream", tauri.shell);
    const frames: unknown[] = [];
    let errored = false;
    es.onmessage = () => frames.push(1);
    es.onerror = () => {
      errored = true;
    };
    await flush();
    tauri.push("journal", [{ t: 1, agent: null, line: "workflow ghost fired · iter 1/1 → t1 on kkk" }]);
    await flush();
    // No history (the board has no such workflow), no frames on the bus
    // (their stream is task-scoped), and the stream IS live — no
    // network error word (the 676 rule: silence, not refusal).
    expect(errored).toBe(false);
    expect(frames).toEqual([]);
    es.close();
  });

  it("refuses an unmapped stream with the honest network word — never silence", async () => {
    const es = new DroverEventSource("/api/definitely-not-a-stream", tauri.shell);
    const events: string[] = [];
    es.onopen = () => events.push("open");
    es.onerror = () => events.push("error");
    es.onmessage = () => events.push("message");
    await flush();
    // Their EventSource consumers treat an error as "reconnect or poll"
    // — the honest refusal KEEPS THEIR POLL BEAT alive. Silence would
    // strand a waiting view.
    expect(events).toEqual(["error"]);
    expect(es.readyState).toBe(2);
  });

  it("keeps the account stream open and quiet: the desktop app IS the peer", async () => {
    const es = new DroverEventSource("/api/account/stream", tauri.shell);
    const events: string[] = [];
    es.onopen = () => events.push("open");
    es.onerror = () => events.push("error");
    es.onmessage = () => events.push("message");
    await flush();
    // Open (the transport chip comes off "Reconnecting") and quiet BY
    // TRUTH: the gate is off, the account can never change under this
    // shell — a stream that never fires is what their daemon would run.
    expect(events).toEqual(["open"]);
    tauri.push("state", fleetSnapshot());
    tauri.push("journal", []);
    await flush();
    expect(events).toEqual(["open"]);
    es.close();
  });

  // ---- the fleet's stamp words (the 677/678 law on the fleet doors) ------

  it("speaks the desk's two doors off ONE boot stamp: the list and the detail agree", async () => {
    // The desk never changes — created_at/updated_at are THE process
    // boot. The list door said "created 0m ago" on every poll (a per-call
    // nowIso) while the detail door said the boot stamp — one desk, two
    // laws; the 678 rewind class, caught by reading (wave 1053).
    tauri.state.snap = fleetSnapshot();
    const list = await api("/api/workspaces");
    expect(list.status).toBe(200);
    const listBody = (await list.json()) as {
      workspaces: Array<{
        id: string;
        name: string;
        root_dir: string;
        add_dirs: string[];
        created_at: string;
        updated_at: string;
      }>;
    };
    expect(listBody.workspaces).toEqual([
      {
        id: "drover",
        name: "drover",
        root_dir: "/",
        add_dirs: [],
        created_at: bridge.BOOTED_AT,
        updated_at: bridge.BOOTED_AT,
      },
    ]);
    // A second poll says the SAME word — the desk has no age churn.
    const again = await api("/api/workspaces");
    expect((await again.json()).workspaces[0]?.created_at).toBe(bridge.BOOTED_AT);
    // The detail door's row agrees — one desk, one stamp across doors.
    const detail = await api("/api/workspaces/drover");
    const detailBody = (await detail.json()) as {
      workspace: { id: string; created_at: string; updated_at: string; root_missing: boolean };
    };
    expect(detailBody.workspace).toMatchObject({
      id: "drover",
      created_at: bridge.BOOTED_AT,
      updated_at: bridge.BOOTED_AT,
      root_missing: false,
    });
    expect(listBody.workspaces[0]?.created_at).toBe(detailBody.workspace.created_at);
    // The one permanent profile carries the boot stamp too.
    const profiles = await api("/api/profiles");
    const profilesBody = (await profiles.json()) as Array<{ created_at: string }>;
    expect(profilesBody[0]?.created_at).toBe(bridge.BOOTED_AT);
  });

  it("speaks ONE desk truth under every computer label: the catalog's /c reads agree with the desk doors", async () => {
    // The sessions catalog asks each computer's daemon for its
    // workspaces and profiles (apiClientFor on every roster row — the
    // 1089 transport; burned live, wave 1097). The fleet has one desk
    // and one permanent profile, and the session rows we serve on EVERY
    // computer already carry workspace_id "drover" and profile_name
    // "default" — a host answering an empty roster would contradict its
    // own rows (the 1051 doors-agree law). Scope is the transport
    // label, not a different world: the per-computer doors say the
    // desk's bytes verbatim.
    const host = "057b6cd4-0ca6-4dd2-81f8-04ad348b64f7";
    tauri.state.snap = fleetSnapshot();
    const deskList = await api("/api/workspaces");
    const deskListBody = (await deskList.json()) as { workspaces: unknown[] };
    const cList = await api(`/c/${host}/api/workspaces`);
    expect(cList.status).toBe(200);
    const cListBody = (await cList.json()) as { workspaces: unknown[] };
    expect(cListBody.workspaces).toEqual(deskListBody.workspaces);
    expect(cListBody.workspaces[0]).toMatchObject({ id: "drover", name: "drover" });
    expect(tauri.state.reports).toContain(`mapped GET /c/${host}/api/workspaces`);
    // The detail door takes the label too — same desk, same boot stamp.
    const cDetail = await api(`/c/${host}/api/workspaces/drover`);
    expect(cDetail.status).toBe(200);
    const cDetailBody = (await cDetail.json()) as { workspace: { id: string; created_at: string } };
    expect(cDetailBody.workspace).toMatchObject({ id: "drover", created_at: bridge.BOOTED_AT });
    // The profile registry rides the label with its one row — the word
    // every pane's profile_name already speaks.
    const deskProfiles = await api("/api/profiles");
    const deskProfilesBody = (await deskProfiles.json()) as unknown[];
    const cProfiles = await api(`/c/${host}/api/profiles`);
    expect(cProfiles.status).toBe(200);
    const cProfilesBody = (await cProfiles.json()) as Array<{ id: string; name: string; state: string }>;
    expect(cProfilesBody).toEqual(deskProfilesBody);
    expect(cProfilesBody[0]).toMatchObject({ name: "default", state: "active" });
    expect(tauri.state.reports).toContain(`mapped GET /c/${host}/api/profiles`);
    // The selection read is the same silence under every label.
    const cSelection = await api(`/c/${host}/api/profiles/selection`);
    expect(cSelection.status).toBe(200);
    expect((await cSelection.json()) as unknown[]).toEqual([]);
  });

  it("speaks the fleet's word on the launcher's submit before any operator reaches it", async () => {
    // The New session dialog's submit door (the agent-create family
    // next door is already worded and pinned — the launcher's session
    // door was the last editor verb still on the tail). Unmapped, the
    // tail's machine word ("…is not mapped yet") or the number-word
    // fallback would have been the first thing an operator read on a
    // real submit — their dialog renders the refusal word verbatim
    // (throwSessionRequestError reads body.error — the 1082 slot law;
    // the 1095 vault precedent). The fleet spawns no sessions:
    // sessions are born on their hosts' panes, and a launched row
    // would not survive the next list of sessions (the list next door
    // is the truth — the 1051 law). 409 is theirs alone ("Max sessions
    // reached" — a world that never happened), and the /c label rides
    // the launcher's "Run on" computer.
    const createSession = await api("/api/sessions", { method: "POST", body: "{}" });
    expect(createSession.status).toBe(503);
    expect((await createSession.json()).error).toBe(
      "drover: the desk spawns no sessions — a launched session would not survive the next list of sessions; dialogs are born on their hosts' panes",
    );
    expect(tauri.state.reports).toContain("mapped POST /api/sessions");
    const scoped = await api("/c/057b6cd4-0ca6-4dd2-81f8-04ad348b64f7/api/sessions", {
      method: "POST",
      body: "{}",
    });
    expect(scoped.status).toBe(503);
    expect((await scoped.json()).error).toContain("the desk spawns no sessions");
    expect(tauri.state.reports).toContain(
      "mapped POST /c/057b6cd4-0ca6-4dd2-81f8-04ad348b64f7/api/sessions",
    );
  });

  it("refuses the registry's write verbs on the desk: the room cannot remove or archive itself", async () => {
    // The desk row's menu (settings -> projects) offers Archive/Remove,
    // and their confirm dialog renders the failure's message slot — the
    // tail's {code, message} shape has no `error` field, so the operator
    // read the number-word "Failed to delete workspace: 503". The desk
    // is the room itself: every answer the registry gives next still
    // holds it active and present (the PATCH rule), and their keyed
    // code workspace_busy would render "Stop active work…" — a world
    // that never comes — so the door speaks the desk's word at 503 and
    // borrows none of their verdict words. A foreign id is their honest
    // not-found: the registry holds nothing else.
    const remove = await api("/api/workspaces/drover", { method: "DELETE" });
    expect(remove.status).toBe(503);
    expect((await remove.json()) as { error: string }).toEqual({
      error: "drover: the desk is the room itself — it cannot be removed; the next list would still return it",
    });
    expect(tauri.state.reports).toContain("mapped DELETE /api/workspaces/drover");

    const archive = await api("/api/workspaces/drover/archive", { method: "POST" });
    expect(archive.status).toBe(503);
    expect((await archive.json()) as { error: string }).toEqual({
      error: "drover: the desk is the room itself — it cannot be archived; the next list would still return it",
    });
    const unarchive = await api("/api/workspaces/drover/unarchive", { method: "POST" });
    expect(unarchive.status).toBe(503);
    expect((await unarchive.json()) as { error: string }).toEqual({
      error: "drover: the desk is never archived — there is nothing to unarchive",
    });

    // A foreign id: the registry truly holds nothing else — their
    // not-found status, the fleet's word.
    const foreign = await api("/api/workspaces/cloud-copy", { method: "DELETE" });
    expect(foreign.status).toBe(404);
    expect((await foreign.json()) as { error: string }).toEqual({
      error: "drover: no workspace 'cloud-copy' in the registry — the fleet keeps one desk",
    });

    // The remote-computer transport label reaches the same door (the
    // 1062 law): a computer label never invents a removable desk.
    const cLabel = await api("/c/kkk-id/api/workspaces/drover/archive", { method: "POST" });
    expect(cLabel.status).toBe(503);
    expect(((await cLabel.json()) as { error: string }).error).toContain("cannot be archived");
    expect(tauri.state.reports).toContain("mapped POST /c/kkk-id/api/workspaces/drover/archive");

    // The verbs no live chrome can reach stay on the refusal tail
    // CONSCIOUSLY: create and resolve are gated behind the folder
    // field's validation (the browse door's honest refusal — wave 1081
    // — never lets the Add-project submit fire; the onboarding wizard
    // is cold behind the gate-off account) and update has no callers.
    for (const [method, path] of [
      ["POST", "/api/workspaces"],
      ["POST", "/api/workspaces/resolve"],
      ["PATCH", "/api/workspaces/drover"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("keeps the doors agreed on what a profile is: every instance runs under the registry's one profile", async () => {
    // The registry serves ONE profile ("default" — their PERMANENT_PROFILE,
    // the destination their scope filters match); the instance rows used to
    // claim the HOST'S name as their profile — a profile the registry
    // doesn't serve — so every profile-scoped lookup (the open agent's
    // instances, the in-scope binding) missed and instance links bound to a
    // phantom profile. The instance's profile word is the registry's.
    tauri.state.snap = fleetSnapshot();
    const instances = await api("/api/agent-instances");
    const instancesBody = (await instances.json()) as {
      instances: Array<{ profile_id: string; profile_name: string; agent_name: string; label: string }>;
    };
    expect(instancesBody.instances).toHaveLength(2);
    const profiles = await api("/api/profiles");
    const profilesBody = (await profiles.json()) as Array<{ id: string; name: string }>;
    expect(profilesBody).toHaveLength(1);
    const registry = profilesBody[0]!;
    for (const instance of instancesBody.instances) {
      expect(instance.profile_name).toBe(registry.name);
      expect(instance.profile_name).toBe("default");
      expect(instance.profile_id).toBe(registry.id);
      // The HOST's own name keeps riding its own words — the profile
      // word was never its label.
      expect(instance.label).toBe(instance.agent_name);
    }
  });

  // ---- the instance row speaks THEIR vocabulary (the host-entity hunt) ----
  // The row used to invent clock words where their vocabulary has other
  // words: `now` was a per-answer ISO stamp (their fixtures pin it as
  // present-progressive prose — "Waiting for your answer" is their
  // needs-you phrase, "" means nothing to say — and their crew popover,
  // hover card and profile copy render it verbatim), `state` said
  // "running" outside their enum (AgentInstanceState: starting|active|
  // paused — agentInstanceHoldsSlot counted every fleet instance as
  // holding NO slot), `last_wake_at`/`next_wake_at` said iso(0) (their
  // relative clock rendered "Checked in 20715d ago"; their word for
  // "no heartbeats" is the EMPTY string — formatRelativeClock returns
  // null for "" and their lines say "No heartbeats yet").

  it("speaks the instance row in their vocabulary: the doing-phrase, the live-state word, the empty wake words", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/agent-instances");
    const body = (await res.json()) as {
      instances: Array<{
        agent_name: string;
        now: string;
        state: string;
        last_wake_at: string;
        next_wake_at: string;
      }>;
    };
    const byName = new Map(body.instances.map((row) => [row.agent_name, row]));
    // kkk holds BOTH a waiting pane and the gated workflow: needs-you
    // leads (their URGENCY puts needs-you first) — their exact phrase.
    expect(byName.get("kkk")?.now).toBe("Waiting for your answer");
    // THEIR enum word for a live instance — the word their slot math
    // (agentInstanceHoldsSlot: active|starting) counts.
    expect(byName.get("kkk")?.state).toBe("active");
    // The fleet runs no heartbeats: THEIR empty word is "" (their type
    // docs: "Empty until the first check" / "Empty when no check is
    // scheduled") — never the epoch.
    expect(byName.get("kkk")?.last_wake_at).toBe("");
    expect(byName.get("kkk")?.next_wake_at).toBe("");
    // A waiting pane without a gate says the input phrase; a working
    // pane their own fallback word; silence ("" — their paused/idle
    // fixtures) when nothing is to say. Never a clock stamp.
    const local = byName.get("local");
    expect(local?.now).toBe("");
    expect(local?.state).toBe("active");
    const workSnap = fleetSnapshot();
    workSnap.workflows = workSnap.workflows.filter((w) => w.dst_agent !== "kkk");
    workSnap.agents[0]!.panes = [{ target: "kkk:shell.0", window: "shell", command: "bash", state: "working" }];
    tauri.state.snap = workSnap;
    const workRes = await api("/api/agent-instances");
    const workBody = (await workRes.json()) as { instances: Array<{ agent_name: string; now: string }> };
    expect(workBody.instances.find((row) => row.agent_name === "kkk")?.now).toBe("Working");
    const waitSnap = fleetSnapshot();
    waitSnap.workflows = waitSnap.workflows.filter((w) => w.dst_agent !== "kkk");
    tauri.state.snap = waitSnap;
    const waitRes = await api("/api/agent-instances");
    const waitBody = (await waitRes.json()) as { instances: Array<{ agent_name: string; now: string }> };
    expect(waitBody.instances.find((row) => row.agent_name === "kkk")?.now).toBe("Waiting for your input");
  });

  it("speaks the instance row's stamps from the boot and the snapshot's publish, and a stamp-only move is not instance news", async () => {
    // The 678 law on the row: created_at is the BOOT (the desk's word —
    // one process that never restarted), updated_at the SNAPSHOT's
    // publish stamp (the board's updated_at, moved only when the engine
    // published truth) — never a per-answer clock.
    tauri.state.snap = fleetSnapshot();
    const first = await api("/api/agent-instances");
    const firstBody = (await first.json()) as {
      instances: Array<{ agent_name: string; created_at: string; updated_at: string }>;
    };
    for (const row of firstBody.instances) {
      expect(row.created_at).toBe(bridge.BOOTED_AT);
      expect(row.updated_at).toBe(bridge.iso(1_700_000_000_000));
    }
    // A second poll says the SAME words — no age churn between reads.
    const second = await api("/api/agent-instances");
    const secondBody = (await second.json()) as typeof firstBody;
    expect(secondBody.instances[0]?.created_at).toBe(firstBody.instances[0]?.created_at);
    expect(secondBody.instances[0]?.updated_at).toBe(firstBody.instances[0]?.updated_at);
    // The fleet republishes (only the snapshot stamp moves): the row's
    // updated_at moves with it, the boot word stays — and the signature
    // does NOT move (a stamp-only move is not instance news; the
    // session-catalog stream must stay quiet).
    const republished = fleetSnapshot();
    republished.updated_at = 1_700_000_500_000;
    const before = bridge.instanceSignatures(fleetSnapshot());
    const after = bridge.instanceSignatures(republished);
    expect([...after.keys()].sort()).toEqual([...before.keys()].sort());
    for (const [id, sig] of before) expect(after.get(id)).toBe(sig);
    tauri.state.snap = republished;
    const third = await api("/api/agent-instances");
    const thirdBody = (await third.json()) as typeof firstBody;
    expect(thirdBody.instances[0]?.updated_at).toBe(bridge.iso(1_700_000_500_000));
    expect(thirdBody.instances[0]?.created_at).toBe(bridge.BOOTED_AT);
  });

  it("signs the doing-phrase: a gate over an ALREADY-waiting pane moves the instance signature", async () => {
    // The law in its own words: the doing-phrase is instance NEWS, not a
    // stamp — it stays in the signature. (The set's name is honest: only
    // stamps ride it.)
    expect(bridge.INSTANCE_STAMP_KEYS.has("now")).toBe(false);
    // The phrase table, pinned directly (their vocabulary words).
    expect(bridge.instanceNowPhrase(true, ["waiting", "working"])).toBe("Waiting for your answer");
    expect(bridge.instanceNowPhrase(false, ["working", "waiting"])).toBe("Waiting for your input");
    expect(bridge.instanceNowPhrase(false, ["working"])).toBe("Working");
    expect(bridge.instanceNowPhrase(false, [])).toBe("");
    // The move itself: the baseline pane says waiting (activity
    // "waiting", needs_attention true — both static), the gate upgrades
    // the PHRASE ("Waiting for your input" → "Waiting for your
    // answer"). Their frames carry the row — a phrase-only move must
    // wake one, so the signature moves with it.
    const baseline = fleetSnapshot();
    baseline.workflows = baseline.workflows.filter((w) => w.dst_agent !== "kkk");
    const before = bridge.instanceSignatures(baseline);
    const gated = fleetSnapshot(); // the gate on kkk is back
    const after = bridge.instanceSignatures(gated);
    const id = baseline.agents.find((a) => a.name === "kkk")!.id;
    expect(after.get(id)).not.toBe(before.get(id));
    // The same truth twice — the same signature (stable push stays quiet).
    expect(bridge.instanceSignatures(fleetSnapshot()).get(id)).toBe(after.get(id));
  });

  // ---- the WM desk's change stamp (the window-commands reading hunt) ----
  // Their runtime re-reads the desk on every poll, heartbeat and command
  // result; the snapshot's updated_at used to say "changed right now" on
  // every read (a per-call nowIso) — the 678 rewind class on the desk's
  // own schema field. The honest word is the desk's LAST CHANGE: the
  // boot until a command moves it, the bump's moment with every revision.

  it("speaks the WM desk's change stamp: updated_at moves exactly when the revision moves", async () => {
    const first = await api("/api/workspaces/drover/window-manager");
    const firstBody = (await first.json()) as { revision: number; updated_at: string };
    expect(firstBody.revision).toBe(0);
    expect(firstBody.updated_at).toBe(bridge.BOOTED_AT);
    // A second poll is the SAME word — no age churn between reads.
    const second = await api("/api/workspaces/drover/window-manager");
    const secondBody = (await second.json()) as { revision: number; updated_at: string };
    expect(secondBody.updated_at).toBe(firstBody.updated_at);
    // A command moves the desk: the revision and the stamp advance TOGETHER.
    const open = await api("/api/workspaces/drover/window-manager/commands", {
      method: "POST",
      body: JSON.stringify({
        command_id: "window.open",
        payload: { window: { id: "wm-a", app: "tasks", route: { pathname: "/tasks" } } },
      }),
    });
    const openBody = (await open.json()) as {
      applied: boolean;
      snapshot: { revision: number; updated_at: string };
    };
    expect(openBody.applied).toBe(true);
    expect(openBody.snapshot.revision).toBe(1);
    expect(openBody.snapshot.updated_at).not.toBe(firstBody.updated_at);
    // ...and the stamp holds at the moved word until the desk moves again.
    const third = await api("/api/workspaces/drover/window-manager");
    const thirdBody = (await third.json()) as { revision: number; updated_at: string };
    expect(thirdBody.revision).toBe(1);
    expect(thirdBody.updated_at).toBe(openBody.snapshot.updated_at);
  });

  it("keeps the doors agreed on the stamp: the stream's snapshot frame says what the GET door says", async () => {
    const get = await api("/api/workspaces/drover/window-manager");
    const getBody = (await get.json()) as { revision: number; updated_at: string };
    const frames: string[] = [];
    const socket = new bridge.DroverWindowManagerSocket("drover");
    socket.onmessage = (e: MessageEvent<string>) => frames.push(e.data);
    await flush();
    expect(frames).toHaveLength(1);
    const frame = JSON.parse(frames[0]!) as {
      type: string;
      revision: number;
      snapshot: { updated_at: string };
    };
    expect(frame.type).toBe("snapshot");
    expect(frame.revision).toBe(getBody.revision);
    // One desk, one stamp across transports: the socket's frame and the
    // REST door answer for the SAME desk state — at revision 0, the
    // process boot on both (a per-answer stamp would say two different
    // "right now"s, neither of them the desk's birth).
    expect(frame.snapshot.updated_at).toBe(bridge.BOOTED_AT);
    expect(frame.snapshot.updated_at).toBe(getBody.updated_at);
    socket.close();
  });

  it("keeps the no-news doors silent on the stamp: desktop.switch and the fence's 409 move nothing", async () => {
    const open = await api("/api/workspaces/drover/window-manager/commands", {
      method: "POST",
      body: JSON.stringify({
        command_id: "window.open",
        payload: { window: { id: "wm-b", app: "files", route: { pathname: "/files" } } },
      }),
    });
    const openBody = (await open.json()) as { snapshot: { revision: number; updated_at: string } };
    // The one desk is already active: applied, nothing moved — no
    // revision bump, no stamp move, no client view.
    const sw = await api("/api/workspaces/drover/window-manager/commands", {
      method: "POST",
      body: JSON.stringify({ command_id: "desktop.switch", payload: { desktop_id: "desk" } }),
    });
    const swBody = (await sw.json()) as {
      applied: boolean;
      snapshot: { revision: number; updated_at: string };
      client?: unknown;
    };
    expect(swBody.applied).toBe(true);
    expect(swBody.snapshot.revision).toBe(openBody.snapshot.revision);
    expect(swBody.snapshot.updated_at).toBe(openBody.snapshot.updated_at);
    expect(swBody.client).toBeUndefined();
    // The revision fence: a caller behind the store meets their conflict
    // word — and the refusal itself moves nothing.
    const stale = await api("/api/workspaces/drover/window-manager/commands", {
      method: "POST",
      body: JSON.stringify({
        command_id: "desktop.switch",
        payload: { desktop_id: "desk" },
        expected_revision: 0,
      }),
    });
    expect(stale.status).toBe(409);
    const staleBody = (await stale.json()) as { code: string; current_revision: number };
    expect(staleBody).toMatchObject({
      code: "window_manager_revision_conflict",
      current_revision: openBody.snapshot.revision,
    });
    const after = await api("/api/workspaces/drover/window-manager");
    const afterBody = (await after.json()) as { revision: number; updated_at: string };
    expect(afterBody.revision).toBe(openBody.snapshot.revision);
    expect(afterBody.updated_at).toBe(openBody.snapshot.updated_at);
  });

  it("speaks the providers collection off the scan stamp: last_probe_at moves only when a real probe happened", async () => {
    tauri.state.catalog.providers = [
      {
        name: "openrouter@kkk-id",
        provider: "openrouter",
        host: "kkk",
        host_id: "kkk-id",
        command_available: true,
        authenticated: true,
        default_model: "openrouter/big",
        models: ["openrouter/big"],
      },
      {
        name: "claude@local-id",
        provider: "claude",
        host: "local",
        host_id: "local-id",
        command_available: false,
        authenticated: false,
        default_model: null,
        models: [],
      },
    ];
    const res = await api("/api/settings/providers");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      scope: string;
      collection: string;
      providers: Array<{
        name: string;
        runtime_strategy: string;
        auth_status: { state: string; last_probe_at: string; message: string; login: { presence: string } };
        source_metadata: { effective_source: { agent_name: string } };
      }>;
    };
    expect(body.scope).toBe("user");
    expect(body.collection).toBe("providers");
    expect(body.providers).toHaveLength(2);
    // The scan stamp rides as last_probe_at — the catalog's own
    // updated_at (a stamp that moves only when a real probe happened,
    // the 678 rule), not a per-answer clock.
    const ok = body.providers[0];
    expect(ok).toMatchObject({
      name: "openrouter@kkk-id",
      runtime_strategy: "provider_managed",
    });
    expect(ok?.auth_status).toMatchObject({
      state: "authenticated",
      last_probe_at: new Date(1_700_000_000_000).toISOString(),
    });
    expect(ok?.auth_status.message).toContain("the host's own CLI holds the key");
    expect(ok?.source_metadata.effective_source.agent_name).toBe("kkk");
    const missing = body.providers[1];
    expect(missing?.auth_status).toMatchObject({
      state: "missing_credential",
      last_probe_at: new Date(1_700_000_000_000).toISOString(),
    });
    expect(missing?.auth_status.message).toContain("no key in the host's auth slot");
    expect(missing?.auth_status.login.presence).toBe("missing");

    // The detail door serves the SAME row (their own rule — a refetch
    // updates the open dialog from the collection); an unknown name is
    // their flat 404 word.
    const one = await api("/api/settings/providers/openrouter@kkk-id");
    expect(one.status).toBe(200);
    const oneBody = (await one.json()) as { provider: { name: string; auth_status: unknown } };
    expect(oneBody.provider).toEqual(body.providers[0]);
    const unknown = await api("/api/settings/providers/nope@x");
    expect(unknown.status).toBe(404);
    expect(await unknown.json()).toEqual({ error: "Provider not found: nope@x" });
  });

  it("answers the usage doors with the boot truth: one envelope word, their refusal words, one ready frame", async () => {
    // The fleet meters no tokens — the envelope IS the boot truth.
    const env = await api("/api/provider-usage");
    expect(env.status).toBe(200);
    expect(await env.json()).toEqual({
      profile_id: "default",
      revision: 0,
      generated_at: bridge.BOOTED_AT,
      enabled: false,
      keychain_supported: false,
      tray: null,
      targets: [],
    });
    // An explicit refresh asks for a collector that does not exist —
    // their 409 word (their adapter parses the flat {error, code} shape).
    const refresh = await api("/api/provider-usage/refresh", { method: "POST" });
    expect(refresh.status).toBe(409);
    expect(await refresh.json()).toEqual({
      error: "provider usage is turned off",
      code: "provider_usage_disabled",
    });
    // A filtered read names a row that does not exist — their 404.
    const prov = await api("/api/provider-usage/providers/openrouter");
    expect(prov.status).toBe(404);
    expect(await prov.json()).toEqual({
      error: 'provider "openrouter" not found',
      code: "provider_not_found",
    });
    // An unknown profile — their nested 404.
    const profile = await api("/api/provider-usage?profile=other");
    expect(profile.status).toBe(404);
    expect(await profile.json()).toEqual({
      error: { code: "profile_not_found", message: 'profile "other" not found' },
    });

    // The stream says ready ONCE (the boot_id word) and then stays quiet
    // — a quiet fleet sends no frames (the 676 rule).
    const sock = new DroverUsageSocket();
    const events: string[] = [];
    let frame = "";
    sock.onopen = () => events.push("open");
    sock.onmessage = (e) => {
      events.push("message");
      frame = String((e as MessageEvent).data);
    };
    sock.onerror = () => events.push("error");
    await flush();
    expect(events).toEqual(["open", "message"]);
    expect(frame).toBe(`event: ready\ndata: ${JSON.stringify({ revision: 0, boot_id: `drover-${bridge.BOOTED_AT}` })}\n\n`);
    await flush();
    expect(events).toEqual(["open", "message"]); // quiet stays quiet
    sock.close();
    expect(sock.readyState).toBe(3);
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

  it("answers the launcher's per-computer definitions read with the desk's roster", async () => {
    // The session-create dialog's agent picker asks the PICKED computer
    // for its agent definitions (apiClientFor — found live, wave 1100:
    // picking "Run on: kkk" burned GET /c/{id}/api/agents with retries).
    // The /c prefix is the transport label, not a different world: the
    // roster is the desk door's own bytes (the fleet registers no agent
    // files), and the picker's catalog read stops burning the tail.
    const desk = await api("/api/agents");
    const scoped = await api("/c/kkk-id/api/agents");
    expect(scoped.status).toBe(200);
    expect(await scoped.text()).toEqual(await desk.text());
    expect(tauri.state.reports).toContain("mapped GET /c/kkk-id/api/agents");
    // The definitions detail doors keep their per-label mapping (the
    // catalog row under the computer label too).
    tauri.state.snap = fleetSnapshot();
    const scopedDetail = await api("/c/kkk-id/api/agents/kkk");
    expect(scopedDetail.status).toBe(200);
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

  it("answers the agent detail with the catalog's own row: clicking a served row cannot say not-found", async () => {
    tauri.state.snap = fleetSnapshot();
    // Their Agents window's rows ARE the fleet's hosts, and the row
    // deep-links the detail whose loader reads /api/agents/{name}.
    // Unmapped, the read met the tail and both locations rendered
    // "Agent not found" for a row the fleet itself had just served.
    // The detail repeats the catalog's own row — one truth, N doors.
    const detail = await api("/api/agents/kkk");
    expect(detail.status).toBe(200);
    const detailBody = (await detail.json()) as { agent: Record<string, unknown> };
    expect(detailBody.agent).toMatchObject({ name: "kkk", provider: "drover" });
    expect(tauri.state.reports).toContain("mapped GET /api/agents/kkk");
    const catalog = await api("/api/agents/catalog");
    const catalogBody = (await catalog.json()) as {
      agents: Array<{ agent: Record<string, unknown> }>;
    };
    expect(detailBody.agent).toEqual(catalogBody.agents[0]?.agent);

    // A name the catalog does not serve — a foreign name or the
    // send-only peer the fleet never lists — is their honest not-found
    // (their classifier keys the 404; their empty-state then says the
    // true word). Both transports, one answer (the 1062 law).
    for (const name of ["ghost", "drover"]) {
      const miss = await api(`/api/agents/${name}`);
      expect(miss.status, name).toBe(404);
      expect(((await miss.json()) as { error: string }).error, name).toBe(
        `drover: no agent '${name}' in the fleet's rows — the catalog holds the room's hosts`,
      );
    }
    const cLabel = await api("/c/kkk-id/api/agents/kkk");
    expect(cLabel.status).toBe(200);
    expect(((await cLabel.json()) as { agent: Record<string, unknown> }).agent).toEqual(
      catalogBody.agents[0]?.agent,
    );
    expect(tauri.state.reports).toContain("mapped GET /c/kkk-id/api/agents/kkk");

    // The editors the detail page mounts and the agent-context bundle
    // stay on the refusal tail CONSCIOUSLY: the agent's authored files
    // (SOUL.md / MEMORY.md / HEARTBEAT.md) live on the hosts and no
    // protocol verb reads them; their editors render their own honest
    // load-error state for ANY failure (no body word is read), and the
    // write verbs are unreachable — an editor only renders its save
    // flow after a successful read, which the fleet never serves.
    // /api/agent/context has no callers (the machine sweep found none).
    for (const [method, path] of [
      ["GET", "/api/agents/kkk/soul"],
      ["GET", "/api/agents/kkk/memory"],
      ["GET", "/api/agents/kkk/heartbeat"],
      ["PUT", "/api/agents/kkk/heartbeat"],
      ["POST", "/api/agents/kkk/memory/entries"],
      ["GET", "/api/agent/context"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("answers the aggregate with the catalog's body and refuses the definitions registry's write verbs", async () => {
    tauri.state.snap = fleetSnapshot();
    // The OS palette's workspace catalogs read the aggregate on EVERY
    // palette open (the 1075 lesson — the hottest surface), and the
    // agents window's global view reads it too. Their schema is the
    // catalog door's own shape: the fleet answers the catalog's body —
    // one truth, N doors, the grid compares them.
    const aggregate = await api("/api/agents/aggregate?all_workspaces=true&limit=50");
    expect(aggregate.status).toBe(200);
    const catalog = await api("/api/agents/catalog");
    expect(aggregate.status).toBe(catalog.status);
    const catalogBody = await catalog.text();
    expect(await aggregate.text()).toBe(catalogBody);
    expect(tauri.state.reports).toContain("mapped GET /api/agents/aggregate");

    // The definitions registry's write verbs: the list door says
    // {agents: []} — no stored definitions exist (the catalog rows are
    // discovered hosts, a different truth), so a written definition
    // would not survive the next list (the PATCH rule). Their flows
    // render the failure's message slot; their keyed 409/404 stories
    // are false here, so the refusal speaks the registry's word at
    // 503 — their delete's own declared slot.
    const create = await api("/api/agents", { method: "POST" });
    expect(create.status).toBe(503);
    expect((await create.json()) as { error: string }).toEqual({
      error:
        "drover: the fleet registers no agent definitions — its agents are the room's discovered hosts; a stored definition would not survive the next list",
    });
    expect(tauri.state.reports).toContain("mapped POST /api/agents");
    const duplicate = await api("/api/agents/kkk/duplicate", { method: "POST" });
    expect(duplicate.status).toBe(503);
    expect((await duplicate.json()) as { error: string }).toEqual({
      error:
        "drover: the fleet registers no agent definitions — a duplicated definition has no store to live in",
    });
    const update = await api("/api/agents/kkk", { method: "PUT" });
    expect(update.status).toBe(503);
    expect((await update.json()) as { error: string }).toEqual({
      error:
        "drover: no stored definition 'kkk' to update — the fleet's rows are discovered hosts, not definitions",
    });
    const remove = await api("/api/agents/kkk", { method: "DELETE" });
    expect(remove.status).toBe(503);
    expect((await remove.json()) as { error: string }).toEqual({
      error:
        "drover: 'kkk' is a discovered host, not a stored definition — there is no definition file to remove; the roster keeps its rows",
    });

    // The remote-computer transport label reaches the same doors (the
    // 1062 law).
    const cAggregate = await api("/c/kkk-id/api/agents/aggregate");
    expect(cAggregate.status).toBe(200);
    expect(await cAggregate.text()).toBe(catalogBody);
    const cCreate = await api("/c/kkk-id/api/agents", { method: "POST" });
    expect(cCreate.status).toBe(503);
    expect(((await cCreate.json()) as { error: string }).error).toContain(
      "registers no agent definitions",
    );

    // Shapes their schema does not declare are not doors — they fall
    // through unmapped (no "mapped" registry line for a refused call).
    for (const [method, path] of [
      ["POST", "/api/agents/kkk"],
      ["DELETE", "/api/agents"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
    expect(tauri.state.reports).not.toContain(`mapped POST /api/agents/kkk`);

    // The check-ins authority and history sub-doors stay on the tail
    // CONSCIOUSLY: they live only inside the loaded check-ins editor
    // (its LoadedEditor renders only after a heartbeat read succeeds —
    // which the fleet never serves; their load-error state owns the
    // render for any failure).
    for (const [method, path] of [
      ["GET", "/api/agents/kkk/heartbeat/authority"],
      ["POST", "/api/agents/kkk/heartbeat/authority/approve"],
      ["GET", "/api/agents/kkk/heartbeat/history"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("answers the agent's activity digest with their own no-route word: the fleet keeps no digest", async () => {
    tauri.state.snap = fleetSnapshot();
    // The detail home reads the digest beside the sessions list; their
    // adapter maps 404 to `null` BY DESIGN ("no route means no digest,
    // never a made-up one") and the home hides the section — the
    // refusal IS their honest state machine's input, so the door
    // speaks 404 (their declared "no route" slot), not the tail's 503
    // that would hang the section in "loading" forever.
    const activity = await api("/api/agents/kkk/activity?days=30");
    expect(activity.status).toBe(404);
    expect((await activity.json()) as { error: string }).toEqual({
      error:
        "drover: the fleet keeps no activity digest for 'kkk' — its work is the sessions list their home reads beside it",
    });
    expect(tauri.state.reports).toContain("mapped GET /api/agents/kkk/activity");
    const cLabel = await api("/c/kkk-id/api/agents/kkk/activity");
    expect(cLabel.status).toBe(404);
    expect(((await cLabel.json()) as { error: string }).error).toContain("keeps no activity digest");
    expect(tauri.state.reports).toContain("mapped GET /c/kkk-id/api/agents/kkk/activity");
  });

  it("speaks the instance family: the findings poll reads an honest empty, ensure-main opens the host's own dialog, and the place verbs refuse by the discovered-host law", async () => {
    tauri.state.snap = fleetSnapshot();
    // The findings poll: their useFindings fires GET {id}/reports every
    // 30 s per place on the detail home (the 1085 handoff's "kind
    // absent → cold" read was wrong — `places.length > 0` wakes it
    // through the team-fallback scope). The fleet keeps NO report store
    // (a host's story is its pane — the 695 law), and their consumer
    // maps any failure to [] already: their schema's own empty roster
    // is the truth.
    const reports = await api("/api/agent-instances/kkk-id/reports?limit=10&profile=default");
    expect(reports.status).toBe(200);
    expect(await reports.json()).toEqual({ reports: [], next_cursor: "" });
    expect(tauri.state.reports).toContain("mapped GET /api/agent-instances/kkk-id/reports");
    const cReports = await api("/c/kkk-id/api/agent-instances/kkk-id/reports?limit=10");
    expect(cReports.status).toBe(200);
    expect(await cReports.json()).toEqual({ reports: [], next_cursor: "" });
    expect(tauri.state.reports).toContain(
      "mapped GET /c/kkk-id/api/agent-instances/kkk-id/reports",
    );
    const ghostReports = await api("/api/agent-instances/ghost-id/reports");
    expect(ghostReports.status).toBe(404);
    expect(((await ghostReports.json()) as { error: string }).error).toBe(
      "drover: no agent instance 'ghost-id' in the fleet's rows — the instances are the discovered hosts",
    );

    // The home's MAIN button ("Open session" / "See what it needs")
    // runs ensure-main and opens the named session. A host's main
    // session already is its freshest live dialog: kkk answers d-live;
    // every other field repeats the list door's own row (the 1051 law
    // — one derivation, N doors), and the list still says
    // main_session_id "" (nothing was pinned — a derivation, not a
    // mutation).
    const list = await api("/api/agent-instances?all_workspaces=true&limit=100");
    const listBody = (await list.json()) as { instances: Array<{ id: string }> };
    const kkkRow = listBody.instances.find((r) => r.id === "kkk-id");
    expect(kkkRow).toBeTruthy();
    const ensure = await api("/api/agent-instances/kkk-id/ensure-main", { method: "POST" });
    expect(ensure.status).toBe(200);
    const ensureBody = (await ensure.json()) as {
      instance: Record<string, unknown> & { main_session_id: string };
    };
    expect(ensureBody.instance.main_session_id).toBe("d-live");
    expect(ensureBody.instance).toEqual({ ...(kkkRow ?? {}), main_session_id: "d-live" });
    expect(tauri.state.reports).toContain("mapped POST /api/agent-instances/kkk-id/ensure-main");
    // local holds no live mark: the freshest dialog stands (d-dead).
    const ensureDead = await api("/api/agent-instances/local-id/ensure-main", { method: "POST" });
    expect(ensureDead.status).toBe(200);
    expect(
      ((await ensureDead.json()) as { instance: { main_session_id: string } }).instance
        .main_session_id,
    ).toBe("d-dead");
    // A host with no dialogs has no world to open — the refusal names it.
    const bare = fleetSnapshot();
    bare.agents = [{ ...bare.agents[1]!, dialogs: [] }];
    tauri.state.snap = bare;
    const ensureNone = await api("/api/agent-instances/local-id/ensure-main", { method: "POST" });
    expect(ensureNone.status).toBe(503);
    expect(((await ensureNone.json()) as { error: string }).error).toBe(
      "drover: 'local' keeps no dialogs to open — its panes hold no conversation yet",
    );
    tauri.state.snap = fleetSnapshot();
    const ensureGhost = await api("/api/agent-instances/ghost-id/ensure-main", { method: "POST" });
    expect(ensureGhost.status).toBe(404);
    expect(((await ensureGhost.json()) as { error: string }).error).toBe(
      "drover: no agent instance 'ghost-id' in the fleet's rows — the instances are the discovered hosts",
    );

    // The place card's verbs (pause / resume, "Remove from {label}…"):
    // a 200 would lie — the next list would still say active and still
    // return the row (the PATCH rule) — and their mutations key no
    // status, the toast renders the body's word, so the refusal speaks
    // the discovered-host law at 503 with one word per verb.
    const pause = await api("/api/agent-instances/kkk-id/pause", { method: "POST" });
    expect(pause.status).toBe(503);
    expect((await pause.json()) as { error: string }).toEqual({
      error:
        "drover: 'kkk' is a discovered host — the fleet cannot pause it; the next list would still say active",
    });
    expect(tauri.state.reports).toContain("mapped POST /api/agent-instances/kkk-id/pause");
    const resume = await api("/api/agent-instances/kkk-id/resume", { method: "POST" });
    expect(resume.status).toBe(503);
    expect((await resume.json()) as { error: string }).toEqual({
      error: "drover: 'kkk' was never paused — there is nothing for the fleet to resume",
    });
    const archive = await api("/api/agent-instances/kkk-id", { method: "DELETE" });
    expect(archive.status).toBe(503);
    expect((await archive.json()) as { error: string }).toEqual({
      error: "drover: 'kkk' cannot be archived — the next list would still return it",
    });
    expect(tauri.state.reports).toContain("mapped DELETE /api/agent-instances/kkk-id");
    const ghostPause = await api("/api/agent-instances/ghost-id/pause", { method: "POST" });
    expect(ghostPause.status).toBe(404);
    expect(((await ghostPause.json()) as { error: string }).error).toBe(
      "drover: no agent instance 'ghost-id' in the fleet's rows — the instances are the discovered hosts",
    );

    // The place card's skill switch rides the same PATCH path — one
    // field per PATCH (their comment): skill_auto_approve is live and
    // refuses with its own word; checks_enabled is unreachable (the
    // check-ins editor loads only after a heartbeat read the fleet
    // never serves — the 1084 gate) and falls through UNMAPPED (no
    // "mapped" line for a refused call).
    const skill = await api("/api/agent-instances/kkk-id?profile=default", {
      method: "PATCH",
      body: JSON.stringify({ skill_auto_approve: true }),
    });
    expect(skill.status).toBe(503);
    expect((await skill.json()) as { error: string }).toEqual({
      error: "drover: the fleet keeps no skill approvals to toggle — skills live on the hosts",
    });
    expect(tauri.state.reports).toContain("mapped PATCH /api/agent-instances/kkk-id");
    // The heartbeat body must add NO registry line of its own.
    const patched = tauri.state.reports.length;
    const heartbeat = await api("/api/agent-instances/kkk-id?profile=default", {
      method: "PATCH",
      body: JSON.stringify({ checks_enabled: true }),
    });
    expect(heartbeat.status).toBe(503);
    expect(await heartbeat.json()).toEqual({
      code: 503,
      message: "drover: /api/agent-instances/kkk-id is not mapped yet",
    });
    // The heartbeat body fell through unmapped: the one new registry
    // line is the tail's own "unmapped" word, never a "mapped" one.
    expect(tauri.state.reports.slice(patched)).toEqual([
      "unmapped PATCH /api/agent-instances/kkk-id",
    ]);

    // The create verb (the no-places branch's Add-a-place submit): the
    // fleet registers no instances — an added row would not survive the
    // next list (the PATCH rule).
    const create = await api("/api/agent-instances?profile=default", {
      method: "POST",
      body: JSON.stringify({ agent: "kkk" }),
    });
    expect(create.status).toBe(503);
    expect((await create.json()) as { error: string }).toEqual({
      error:
        "drover: the fleet registers no instances — its rows are the hosts the room discovered; an added instance would not survive the next list",
    });
    expect(tauri.state.reports).toContain("mapped POST /api/agent-instances");

    // The rest of the family stays on the tail CONSCIOUSLY, each behind
    // a gate the fleet never opens: the away pair rides a session
    // view's instance (fleet dialogs carry no instance_id), the check
    // family lives in the check-ins editor behind the heartbeat gate,
    // and no report exists to pick.
    for (const [method, path] of [
      ["GET", "/api/agent-instances/kkk-id"],
      ["GET", "/api/agent-instances/kkk-id/away"],
      ["POST", "/api/agent-instances/kkk-id/away"],
      ["POST", "/api/agent-instances/kkk-id/check"],
      ["GET", "/api/agent-instances/kkk-id/occurrences/o-1"],
      ["GET", "/api/agent-instances/kkk-id/check-ins"],
      ["POST", "/api/agent-instances/kkk-id/reports/r-1/pick"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
    expect(tauri.state.reports).not.toContain("mapped GET /api/agent-instances/kkk-id/away");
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
      sources: Array<{
        provider_id: string;
        source_id: string;
        refresh_state: string;
        row_count: number;
        last_refresh: string;
        last_success: string;
      }>;
    };
    expect(sBody.sources).toHaveLength(2);
    expect(sBody.sources[0]).toMatchObject({
      provider_id: "openrouter@kkk-id",
      source_id: "kkk-id",
      refresh_state: "ready",
      row_count: 2,
    });
    // The stamps are the SCAN stamp (the 678 rule): a word that moves
    // only when a real scan happened — their settings card renders
    // "refreshed <relative>" from it, and a per-call now would churn on
    // every poll.
    expect(sBody.sources[0]?.last_refresh).toBe("2023-11-14T22:13:20.000Z");
    expect(sBody.sources[0]?.last_success).toBe("2023-11-14T22:13:20.000Z");
    const again = await api("/api/model-catalog/sources/status");
    const aBody = (await again.json()) as typeof sBody;
    expect(aBody.sources[0]?.last_refresh).toBe(sBody.sources[0]?.last_refresh);
    expect(aBody.sources[0]?.last_success).toBe(sBody.sources[0]?.last_success);
  });

  it("speaks a provider's own source status and refuses a ghost with the detail door's word", async () => {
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
    // Their settings provider card reads exactly this door
    // (useProviderModelStatus) — the fleet half's status rows for THAT
    // provider only.
    const res = await api("/api/model-catalog/providers/openrouter%40kkk-id/models/status");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      sources: Array<{
        provider_id: string;
        source_id: string;
        refresh_state: string;
        row_count: number;
        last_refresh: string;
        last_success: string;
      }>;
    };
    expect(body.sources).toHaveLength(1);
    expect(body.sources[0]).toMatchObject({
      provider_id: "openrouter@kkk-id",
      source_id: "kkk-id",
      refresh_state: "ready",
      row_count: 2,
      last_refresh: "2023-11-14T22:13:20.000Z",
      last_success: "2023-11-14T22:13:20.000Z",
    });
    // The same entity's doors agree on their refusals (the 1051 law):
    // an unknown name is the settings detail door's own 404 word.
    const missing = await api("/api/model-catalog/providers/ghost%40x/models/status");
    expect(missing.status).toBe(404);
    expect(((await missing.json()) as { error: string }).error).toBe("Provider not found: ghost@x");
  });

  it("answers the refresh verb with the FRESH scan's source rows, not the memory's", async () => {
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
    ];
    // The scan landed: one model more, a new stamp. The door must speak
    // THESE rows — the memory's old word would answer a refresh with a
    // pre-refresh catalog (their picker's refresh and boot readiness
    // both read mutation.data.sources).
    tauri.state.catalogRefreshed = {
      updated_at: 1_700_000_060_000,
      providers: [
        {
          name: "openrouter@kkk-id",
          provider: "openrouter",
          host: "kkk",
          host_id: "kkk-id",
          command_available: true,
          authenticated: true,
          default_model: "openrouter/big",
          models: ["openrouter/big", "openrouter/small", "openrouter/new"],
        },
      ],
    };
    const res = await api("/api/model-catalog/models/refresh", { method: "POST" });
    expect(res.status).toBe(200);
    expect(tauri.state.refreshCalls).toBe(1);
    const body = (await res.json()) as {
      sources: Array<{ provider_id: string; row_count: number; last_refresh: string }>;
    };
    expect(body.sources).toHaveLength(1);
    expect(body.sources[0]).toMatchObject({
      provider_id: "openrouter@kkk-id",
      row_count: 3,
      last_refresh: "2023-11-14T22:14:20.000Z",
    });
  });

  it("answers the per-provider refresh with that provider's fresh rows and burns no scan for a ghost", async () => {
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
    tauri.state.catalogRefreshed = {
      updated_at: 1_700_000_060_000,
      providers: [
        {
          name: "openrouter@kkk-id",
          provider: "openrouter",
          host: "kkk",
          host_id: "kkk-id",
          command_available: true,
          authenticated: true,
          default_model: "openrouter/big",
          models: ["openrouter/big", "openrouter/small", "openrouter/new"],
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
      ],
    };
    // Their settings provider card's button rides exactly this door.
    const res = await api("/api/model-catalog/providers/openrouter%40kkk-id/models/refresh", {
      method: "POST",
    });
    expect(res.status).toBe(200);
    expect(tauri.state.refreshCalls).toBe(1);
    const body = (await res.json()) as {
      sources: Array<{ provider_id: string; row_count: number }>;
    };
    expect(body.sources).toHaveLength(1);
    expect(body.sources[0]).toMatchObject({
      provider_id: "openrouter@kkk-id",
      row_count: 3,
    });
    // A ghost is refused against the memory BEFORE any wire burn — no
    // scan rides for a name the catalog doesn't serve.
    const ghost = await api("/api/model-catalog/providers/ghost%40x/models/refresh", {
      method: "POST",
    });
    expect(ghost.status).toBe(404);
    expect(((await ghost.json()) as { error: string }).error).toBe("Provider not found: ghost@x");
    expect(tauri.state.refreshCalls).toBe(1);
  });

  it("answers the model catalog with an honest empty before the first scan", async () => {
    // A cold cache is "not scanned yet", not a failure — the picker
    // renders the empty state, no 503 noise.
    const res = await api("/api/model-catalog/models");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ models: [] });
  });
});

// The live find (2026-12-30, a real browser against the real dist): the
// agent-scoped session page — where every catalog-row click lands — died
// in their error boundary. Two doors were missing: the per-session status
// (its `pending_interactions` is what their chrome `.filter`s) and the
// computer-scoped proxy form of the detail read.
describe("the session page's own reads (the live find, 2026-12-30)", () => {
  beforeAll(() => {
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = tauri.shell;
    bridge.installDroverBridge();
  });

  beforeEach(() => {
    tauri.state.reports.length = 0;
    tauri.state.throwOnState = false;
    tauri.state.snap = fleetSnapshot();
  });

  it("answers the session status in their SessionStatusResponse shape", async () => {
    const res = await api("/api/sessions/d-live/status");
    expect(res.status).toBe(200);
    const body = (await res.json()) as Record<string, unknown>;
    // The field their query-options filter — present, an array, empty.
    expect(body.pending_interactions).toEqual([]);
    expect(body.session_id).toBe("d-live");
    expect(body.agent_name).toBe("kkk");
    // The status dialect: alive-but-quiet is "idle", not the detail's "active".
    expect(body.state).toBe("idle");
    expect(body.badge).toBe("idle");
    expect(body.health).toBe("healthy");
    expect(body.active_prompt).toBe(false);
    // The attach truth (0.17, the live find: their composer's gate
    // reads this word): a live dialog's pane is what the console
    // attaches to — false was the «Session is not active» lie.
    expect(body.attachable).toBe(true);
    expect(body.eligible_for_wake).toBe(false);
    expect(body.workspace_id).toBe("drover");
  });

  it("a gone dialog's status says stopped; an unknown one is their not-found", async () => {
    const old = (await (await api("/api/sessions/d-old/status")).json()) as Record<string, unknown>;
    expect(old.state).toBe("stopped");
    expect(old.badge).toBe("stopped");
    expect(old.health).toBe("unknown");
    const missing = await api("/api/sessions/nope/status");
    expect(missing.status).toBe(404);
  });

  it("the workspace-dialect status rides the same door", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/status");
    expect(res.status).toBe(200);
  });

  it("catalog rows carry the whole SessionPayload — their code reads a row through the detail lens", async () => {
    // `sessions: Array<SessionPayload>` is the generated contract, and
    // their session-pending-interactions reads `row.pending_interactions`
    // off EVERY payload (the live find: rows carried 9 of 21 fields and
    // the session page died on the `.filter`). The type carries the law;
    // this pin keeps a cast from quietly dropping it again.
    const REQUIRED = [
      "agent_name", "archived_at", "attachable", "available_commands", "badge",
      "board_column", "created_at", "effective_permissions", "effective_workspace_access",
      "id", "pending_interactions", "permission_mode_degraded", "profile_id", "profile_name",
      "pull_request", "pull_request_lookup", "runtime", "scope", "state", "supervision", "type", "updated_at",
    ];
    const body = (await (await api("/api/sessions")).json()) as {
      sessions: Array<Record<string, unknown>>;
    };
    expect(body.sessions.length).toBeGreaterThan(0);
    for (const row of body.sessions) {
      for (const key of REQUIRED) expect(row, `${String(row.id)}.${key}`).toHaveProperty(key);
      expect(Array.isArray(row.pending_interactions)).toBe(true);
      expect(row.workspace_id).toBe("drover");
    }
    // The detail speaks the same fields (under the envelope).
    const detail = (await (await api("/api/workspaces/drover/sessions/d-live")).json()) as {
      session: Record<string, unknown>;
    };
    for (const key of REQUIRED) expect(detail.session, `detail.${key}`).toHaveProperty(key);
  });

  it("the workspace-dialect DETAIL answers in their SessionResponse envelope", async () => {
    // The pin the grid never had: `GET /api/workspaces/{ws}/sessions/{id}`
    // is SessionResponse — `{ session: SessionPayload }` — because their
    // fetchSession reads `requireResponseData(…).session`. A bare payload
    // here reads as `undefined` and kills the agent-scoped session page.
    const res = await api("/api/workspaces/drover/sessions/d-live?include_health=true&all_profiles=true");
    expect(res.status).toBe(200);
    const body = (await res.json()) as Record<string, unknown>;
    const session = body.session as Record<string, unknown>;
    expect(session.id).toBe("d-live");
    expect(session.agent_name).toBe("kkk");
    expect(session.pending_interactions).toEqual([]);
    expect(body.id).toBeUndefined();
    // The by-id dialect carries the same envelope.
    const byId = (await (await api("/api/sessions/d-live")).json()) as { session: { id: string } };
    expect(byId.session.id).toBe("d-live");
    // An unknown dialog is their not-found on both dialects.
    expect((await api("/api/workspaces/drover/sessions/nope")).status).toBe(404);
  });

  it("the computer-scoped proxy reads the same detail as the plain route", async () => {
    const res = await api("/api/computers/local/sessions/d-dead");
    expect(res.status).toBe(200);
    const body = (await res.json()) as { session: { id: string; agent_name: string } };
    expect(body.session.id).toBe("d-dead");
    expect(body.session.agent_name).toBe("local");
    // The registry speaks the stripped path — the door that actually answered.
    expect(tauri.state.reports.some((r) => r.includes("mapped GET /api/sessions/d-dead"))).toBe(true);
  });

  it("the proxy carries the status read too", async () => {
    const res = await api("/api/computers/kkk/sessions/d-live/status");
    expect(res.status).toBe(200);
    expect(((await res.json()) as { session_id: string }).session_id).toBe("d-live");
  });

  it("the computer's own routes keep their path", async () => {
    // `local` (two segments) is their real route for THIS computer — not a
    // proxy of `/api/` (which has no route at all).
    await api("/api/computers/local");
    expect(tauri.state.reports.some((r) => r.includes("/api/computers/local"))).toBe(true);
    expect(tauri.state.reports.some((r) => r.includes("mapped GET /api/ "))).toBe(false);
    // The setups flow and the route/update sub-routes are not stripped either.
    for (const p of [
      "/api/computers/setups/s1/answer",
      "/api/computers/local/routes/r1",
      "/api/computers/local/update",
    ]) {
      await api(p);
    }
    expect(tauri.state.reports.some((r) => r.includes("/api/s1/answer"))).toBe(false);
    expect(tauri.state.reports.some((r) => r.includes("/api/routes/r1"))).toBe(false);
    expect(tauri.state.reports.some((r) => r.includes("mapped GET /api/update"))).toBe(false);
  });
});

// The live find's second tier (2026-12-30): the session page opened, but
// nine of its reads still answered the honest 503 — the page's standing
// notices ("Couldn't load the goal / the pending questions", "Failed to
// load providers"). Each door now answers THEIR generated contract shape;
// where the fleet holds no truth the body is their own empty word.
describe("the session page's second-tier reads answer their contracts (0.16)", () => {
  beforeAll(() => {
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = tauri.shell;
    bridge.installDroverBridge();
  });

  beforeEach(() => {
    tauri.state.reports.length = 0;
    tauri.state.throwOnState = false;
    tauri.state.snap = fleetSnapshot();
  });

  it("goal answers their SessionGoalResponse — goal:null is their own none", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/goal");
    expect(res.status).toBe(200);
    const body = (await res.json()) as { goal: unknown };
    expect(body).toHaveProperty("goal");
    expect(body.goal).toBeNull();
    // The plain dialect rides the same door.
    expect((await (await api("/api/sessions/d-live/goal")).json()) as { goal: unknown }).toEqual({
      goal: null,
    });
  });

  it("clarifications answer their ClarificationsResponse — no pending asks", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/clarifications");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ clarifications: [] });
  });

  it("sides answer their SessionSidesResponse — no side chats, archived included", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/sides");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ sides: [] });
    expect(await (await api("/api/sessions/d-live/sides?archived=true")).json()).toEqual({
      sides: [],
    });
  });

  it("subagents answer their SubagentListPayload — a fleet dialog is one pane", async () => {
    // The stopped page's inspector poll (the desk-boot pass, 1375): a
    // fleet dialog has no structured subagent tree behind it — their
    // empty speaks, next_cursor null = nothing was ever sequenced.
    const res = await api("/api/workspaces/drover/sessions/d-dead/subagents");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ next_cursor: null, subagents: [] });
    // The plain and computer-scope dialects ride the same door.
    expect((await (await api("/api/sessions/d-dead/subagents")).json()) as unknown).toEqual({
      next_cursor: null,
      subagents: [],
    });
    expect(
      (await (await api("/api/computers/local/sessions/d-dead/subagents")).json()) as unknown
    ).toEqual({ next_cursor: null, subagents: [] });
  });

  it("usage carries their required words — context.state and turn_count", async () => {
    // SessionUsagePayload REQUIRES context (SessionContextPayload with a
    // state enum) and turn_count; "unavailable" is their word for a
    // session that never reported context.
    const res = await api("/api/workspaces/drover/sessions/d-live/usage");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      usage: { context: { state: string }; turn_count: number };
    };
    expect(body.usage.context.state).toBe("unavailable");
    expect(body.usage.turn_count).toBe(0);
  });

  it("usage/turns answers their SessionUsageTurnsResponse — no turns, no compactions", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/usage/turns");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ compactions: [], turns: [] });
  });

  it("commands answer their SessionCommandsResponse with a stable revision", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/commands");
    expect(res.status).toBe(200);
    const body = (await res.json()) as { commands: unknown[]; revision: string };
    expect(body.commands).toEqual([]);
    expect(typeof body.revision).toBe("string");
  });

  it("linked work answers their SessionLinkedWorkResponse — refresh included", async () => {
    const res = await api("/api/workspaces/drover/sessions/d-live/links");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ items: [] });
    const refresh = await api("/api/workspaces/drover/sessions/d-live/links/refresh", {
      method: "POST",
    });
    expect(refresh.status).toBe(200);
    expect(await refresh.json()).toEqual({ items: [] });
  });

  it("presence acquires an inert lease and renews it with their 204", async () => {
    // Acquire: SessionPresenceResponse. The fleet has no seen-lease
    // semantics — a turn ends by its own wire — so the lease changes
    // nothing; renew and release (a body carrying the lease_id) take
    // their declared 204 void.
    const acquire = await api("/api/workspaces/drover/sessions/d-live/presence", {
      method: "POST",
      body: JSON.stringify({ visible: true }),
    });
    expect(acquire.status).toBe(200);
    const lease = (await acquire.json()) as { lease_id: string };
    expect(lease.lease_id.length).toBeGreaterThan(0);
    const renew = await api("/api/workspaces/drover/sessions/d-live/presence", {
      method: "POST",
      body: JSON.stringify({ visible: true, lease_id: lease.lease_id }),
    });
    expect(renew.status).toBe(204);
    const release = await api("/api/workspaces/drover/sessions/d-live/presence", {
      method: "POST",
      body: JSON.stringify({ visible: false, lease_id: lease.lease_id }),
    });
    expect(release.status).toBe(204);
  });

  it("the daemon-scoped provider registry answers their ProviderListResponse — empty", async () => {
    // The composer's runtime picker reads /api/providers; a fabricated
    // auth_status would invent words no host said, so the registry is
    // their empty and the picker renders its own empty state. The
    // fleet's per-host truth stays at /api/settings/providers.
    const res = await api("/api/providers");
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ providers: [] });
  });

  it("a live dialog speaks attachable and names its provider runtime — the composer's gate words", async () => {
    // 0.17 (the live find): the rows said "Runtime not selected" and the
    // composer said "Session is not active" — the runtime carried no
    // effective word and attachable lied false on a dialog the console
    // attaches to right now. Their canPromptSession gates on state +
    // attachable; their row label projects runtime.effective.
    const detail = (await (await api("/api/sessions/d-live")).json()) as {
      session: {
        state: string;
        attachable: boolean;
        runtime: { status: string; effective?: { provider: string } | null };
      };
    };
    expect(detail.session.state).toBe("active");
    expect(detail.session.attachable).toBe(true);
    expect(detail.session.runtime.status).toBe("ready");
    expect(detail.session.runtime.effective?.provider).toBe("opencode");
    // The catalog row carries the same words.
    const rows = (await (await api("/api/sessions")).json()) as {
      sessions: Array<{
        id: string;
        attachable: boolean;
        runtime: { effective?: { provider: string } | null };
      }>;
    };
    const live = rows.sessions.find((r) => r.id === "d-live");
    const dead = rows.sessions.find((r) => r.id === "d-dead");
    expect(live?.attachable).toBe(true);
    expect(live?.runtime.effective?.provider).toBe("opencode");
    expect(dead?.attachable).toBe(false);
    expect(dead?.runtime.effective ?? null).toBeNull();
  });

  it("their composer gate opens on the projection — the payload carries the kind word the gate demands", async () => {
    // 0.17 piece 2 (the composerProbe find): the live dialog's composer
    // rendered `inert` — «Session is not active» — with state active,
    // attachable true and runtime ready. The gate lives one word deeper:
    // canPromptSession → isPublicSession requires session.type PRESENT
    // and in their closed set; an absent type read as non-public. The
    // fleet's dialogs are user-driven sessions (their own controllability
    // default `session.type ?? "user"`), so the payload speaks "user" —
    // and their OWN predicate now reads true on the words the bridge
    // answers (the pin imports their gate, not a copy of it).
    const detail = (await (await api("/api/sessions/d-live")).json()) as {
      session: Record<string, unknown>;
    };
    expect(detail.session.type).toBe("user");
    const payload = detail.session as unknown as Parameters<typeof canPromptSession>[0];
    expect(canPromptSession(payload)).toBe(true);
    // A stopped dialog is resumable in their gate semantics (no failure
    // word, not unrecoverable) — the composer opens and its send rides
    // the fleet's own resume door (prompt → dialog_resume).
    const stopped = (await (await api("/api/sessions/d-dead")).json()) as {
      session: Record<string, unknown>;
    };
    expect(canPromptSession(stopped.session as unknown as Parameters<typeof canPromptSession>[0])).toBe(true);
  });
});
