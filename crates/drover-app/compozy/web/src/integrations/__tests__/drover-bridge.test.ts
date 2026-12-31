// The bridge's contract grid (BACKLOG 0.10): every mapped door answers
// in THEIR schema (the OpenAPI types their views read), refusals ride
// THEIR error envelope, the data source is drover's `state` snapshot —
// and non-API traffic keeps their daemon rule untouched. The transport
// seam is their own design ("globalThis.fetch at call time — so tests
// can stub it after module import"): the native fetch is captured at
// module load, so the stub goes up BEFORE the import and the bridge is
// imported dynamically once.
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import type { components } from "../../../../packages/client/src/generated/openapi/compozy-openapi";

type ComputerListResponse = components["schemas"]["ComputerListResponse"];
type AgentInstanceListResponse = components["schemas"]["AgentInstanceListResponse"];

// The native fetch every passthrough lands on — captured by the bridge
// at module load, so it is OUR stub, not jsdom's network.
const nativeFetch = vi.hoisted(() => vi.fn(async () => new Response("native-ok")));

// The shell seam: `state` returns the fleet snapshot, `front_report`
// collects the registry lines (mapped/unmapped) for assertion.
const tauri = vi.hoisted(() => {
  const state: {
    snap: unknown;
    throwOnState: boolean;
    reports: string[];
    stateCalls: number;
    pins: string[];
    pinLog: Array<{ id: string; pinned: boolean }>;
    terminates: string[];
    terminateFails: boolean;
  } = {
    snap: null,
    throwOnState: false,
    reports: [],
    stateCalls: 0,
    pins: [],
    pinLog: [],
    terminates: [],
    terminateFails: false,
  };
  const shell = {
    core: {
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "state") {
          state.stateCalls += 1;
          if (state.throwOnState) throw new Error("dead wire");
          return state.snap;
        }
        if (cmd === "front_report") {
          state.reports.push(String(args?.detail ?? ""));
          return null;
        }
        // The app's own pin store (0.18 piece 4) and the row Stop's
        // wire verb — the bridge treats both as app commands.
        if (cmd === "session_pins") return [...state.pins];
        if (cmd === "session_pin_set") {
          const id = String(args?.id ?? "");
          const pinned = args?.pinned === true;
          state.pinLog.push({ id, pinned });
          if (pinned && !state.pins.includes(id)) state.pins.push(id);
          if (!pinned) state.pins = state.pins.filter((p) => p !== id);
          return [...state.pins];
        }
        if (cmd === "session_terminate") {
          if (state.terminateFails) throw new Error("host went away");
          state.terminates.push(`${String(args?.agent ?? "")}:${String(args?.id ?? "")}`);
          return null;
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

// A fleet of three: kkk works with a waiting pane and live dialogs,
// local idles, drover is the send-only peer that runs nothing. One
// gated workflow aims at kkk (NEEDS YOU), one is done.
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
        // The wire's own words (ApiWorkflow, state.rs): the state is the
        // STORE's park reason verbatim — the bell, the loop-requests and
        // the dashboard all read THIS word (a renamed "parked" is a word
        // the wire never sends, and a fixture teaching it hides every
        // state-word door behind a green grid).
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

describe("drover-bridge contracts", () => {
  beforeAll(() => {
    (globalThis as { __TAURI__?: unknown }).__TAURI__ = tauri.shell;
    bridge.installDroverBridge();
  });

  // Order-independent tests: every test starts with no snapshot and a
  // clean registry — the data source is set (or deliberately refused)
  // BY the test that asserts it.
  beforeEach(() => {
    tauri.state.reports.length = 0;
    tauri.state.throwOnState = false;
    tauri.state.stateCalls = 0;
    tauri.state.snap = null;
    tauri.state.pins.length = 0;
    tauri.state.pinLog.length = 0;
    tauri.state.terminates.length = 0;
    tauri.state.terminateFails = false;
  });

  it("hands non-API traffic to the native fetch untouched", async () => {
    nativeFetch.mockClear();
    const res = await api("/about");
    expect(res.status).toBe(200);
    expect(await res.text()).toBe("native-ok");
    expect(nativeFetch).toHaveBeenCalledTimes(1);
  });

  it("keeps the plain-browser dev rule: no shell, /api goes to the proxy", async () => {
    const real = (globalThis as { __TAURI__?: unknown }).__TAURI__;
    delete (globalThis as { __TAURI__?: unknown }).__TAURI__;
    try {
      nativeFetch.mockClear();
      await api("/api/computers");
      expect(nativeFetch).toHaveBeenCalledTimes(1);
    } finally {
      (globalThis as { __TAURI__?: unknown }).__TAURI__ = real;
    }
  });

  it("answers the account gate with their sign-in hand-over word", async () => {
    const res = await api("/api/account");
    expect(res.status).toBe(200);
    const body = (await res.json()) as components["schemas"]["AccountStatusResponse"];
    // Their own rule (use-sign-in-page): gate "off" hands straight over.
    expect(body.gate).toBe("off");
    expect(body.state).toBe("signed_in");
  });

  it("maps computers off the fleet snapshot and speaks their schema", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/computers");
    expect(res.status).toBe(200);
    const body = (await res.json()) as ComputerListResponse;
    expect(body.computers).toHaveLength(3);
    const kkk = body.computers.find((c) => c.name === "kkk");
    expect(kkk).toMatchObject({ id: "kkk-id", platform: "linux", status: "connected", enabled: true });
    const sendOnly = body.computers.find((c) => c.name === "drover");
    expect(sendOnly).toMatchObject({ status: "offline", enabled: false });
    for (const c of body.computers) {
      expect(typeof c.id).toBe("string");
      expect(typeof c.added_at).toBe("string");
      expect(Array.isArray(c.routes)).toBe(true);
      expect(c.diagnosis).toBeNull();
      // The host row's stamps speak the BOOT (the 1053 law — one process
      // that never restarted): the fleet's computers were "added" when
      // this process learned the roster, the current link began at the
      // boot. A per-call stamp said "added 0m ago · connected 0m ago" on
      // every refetch (the 678 rewind class) — their computers view
      // renders formatRelativeLabel from last_connected_at.
      expect(c.added_at).toBe(bridge.BOOTED_AT);
      expect(c.last_connected_at).toBe(bridge.BOOTED_AT);
    }
    // A second poll says the SAME words — no age churn on the host row.
    const again = await api("/api/computers");
    const againBody = (await again.json()) as ComputerListResponse;
    expect(againBody.computers[0]?.added_at).toBe(bridge.BOOTED_AT);
    expect(againBody.computers[0]?.last_connected_at).toBe(bridge.BOOTED_AT);
    // The link down → their nullable word: null (their label says
    // "never"), not a stamp pretending a connection.
    const downSnap = fleetSnapshot();
    downSnap.connected = false;
    tauri.state.snap = downSnap;
    const down = await api("/api/computers");
    const downBody = (await down.json()) as ComputerListResponse;
    expect(downBody.computers[0]?.last_connected_at).toBeNull();
    expect(body.local).toEqual({ load_balancing: false, load_balancing_weight: 1, run_agents: true });
    // The data source is drover's state snapshot, not a wire read.
    expect(tauri.state.stateCalls).toBeGreaterThan(0);
  });

  // ---- the host-sample door (1077): the settings computers page
  // ---- polls /api/host/resources every 10 s per machine while open.
  // ---- The fleet meters no load — and their own meter rule says an
  // ---- unsampled machine reads "Unsampled", never "0%" (their words
  // ---- in computer-load-meter). The unmeasured words live in their
  // ---- schema itself: nullable meters and cpu_count 0 null the view
  // ---- in their toHostLoadView.

  it("answers the host sample with the unmeasured words, never a 0%", async () => {
    const res = await api("/api/host/resources");
    expect(res.status).toBe(200);
    const body = (await res.json()) as components["schemas"]["HostResourcesResponse"];
    // No protocol verb reads a host's CPU or memory: the meters stay
    // null (their nullable word for "no measurement"), cpu_count is
    // their UNSAMPLED 0, and the stamp is the boot (the 1053 law — it
    // moves never, and toHostLoadView never reads it while the
    // readings are null). Their view renders "Unsampled".
    expect(body).toEqual({
      cpu_count: 0,
      cpu_util: null,
      mem_available: null,
      mem_total: null,
      sampled_at: bridge.BOOTED_AT,
    });
    // No churn: a second poll says the same words.
    const again = await api("/api/host/resources");
    expect(await again.json()).toEqual(body);
    expect(tauri.state.reports).toContain("mapped GET /api/host/resources");
  });

  it("answers the host sample under a computer label with the same words", async () => {
    // Their per-computer daemon transport (`/c/{id}/api/...`) reaches
    // the same door — ONE fleet answers every transport label (the
    // 1062 law); the label invents no per-host meter.
    const desk = await api("/api/host/resources");
    const scoped = await api("/c/kkk-id/api/host/resources");
    expect(scoped.status).toBe(200);
    expect(await scoped.json()).toEqual(await desk.json());
    expect(tauri.state.reports).toContain("mapped GET /c/kkk-id/api/host/resources");
  });

  // ---- the computers family's registry doors (1080): the settings
  // ---- computers page reads /api/computers/available at load, and
  // ---- their 503 classifier calls a refusal "cloud unreachable" —
  // ---- the empty roster un-lies that banner. The Auto placement
  // ---- preview speaks their deterministic 409 word, which their
  // ---- render distinguishes from a bare failure.

  it("answers the available registry with the honest empty", async () => {
    const res = await api("/api/computers/available");
    expect(res.status).toBe(200);
    // The fleet keeps no cloud registry: every machine the room knows
    // already rides the roster door — nothing is unadded, nothing is
    // unreachable (their "cloud unreachable" banner never fires).
    expect(await res.json()).toEqual({ computers: [] });
    expect(tauri.state.reports).toContain("mapped GET /api/computers/available");
  });

  it("speaks the Auto word their render distinguishes", async () => {
    const res = await api("/api/computers/placement", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ workspace: "drover" }),
    });
    expect(res.status).toBe(409);
    // The fleet holds no least-busy picker: where a dispatch runs is
    // the operator's dst word. Their 409 + code is the word their
    // Run-on render keys on ("No computer can run this project.").
    expect(await res.json()).toEqual({
      error: "drover: the fleet holds no auto-picker — the operator aims the dispatch",
      code: "no_eligible_computer",
    });
    expect(tauri.state.reports).toContain("mapped POST /api/computers/placement");
  });

  it("leaves the add-machine flow doors on the honest tail", async () => {
    // The SSH/setup/update flow only fires inside their add-computer
    // wizard — a flow for machines NOT in a registry, and the room's
    // machines are all in the roster already. Pinned consciously so
    // the next sweep flips them only deliberately.
    for (const [method, path] of [
      ["GET", "/api/computers/ssh-hosts"],
      ["GET", "/api/computers/setups/s1"],
      ["GET", "/api/computers/kkk-id"],
      ["PATCH", "/api/computers/local"],
      ["POST", "/api/computers/kkk-id/update"],
    ] as const) {
      const res = await api(path, { method });
      expect(res.status, `${method} ${path}`).toBe(503);
      expect(await res.json(), `${method} ${path}`).toEqual({
        code: 503,
        message: `drover: ${path} is not mapped yet`,
      });
    }
  });

  it("answers computers with the wire error when the snapshot is gone", async () => {
    tauri.state.snap = null;
    tauri.state.throwOnState = true;
    const res = await api("/api/computers");
    expect(res.status).toBe(503);
    const body = (await res.json()) as components["schemas"]["ErrorPayload"];
    expect(body.message).toBe("drover: no snapshot");
    expect(body.code).toBeDefined();
  });

  it("maps agent-instances with activity and attention from the panes", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/agent-instances");
    expect(res.status).toBe(200);
    const body = (await res.json()) as AgentInstanceListResponse;
    // The send-only peer runs nothing — it is not an instance.
    expect(body.instances).toHaveLength(2);
    const kkk = body.instances.find((i) => i.agent_name === "kkk");
    expect(kkk).toMatchObject({
      // THEIR enum word for a live instance (starting|active|paused):
      // agentInstanceHoldsSlot counts slots from "active" — "running"
      // matched nothing of theirs and every fleet instance claimed to
      // hold NO slot (the pin corrected — it pinned the lie).
      state: "active",
      activity: "waiting",
      needs_attention: true,
      // kkk holds BOTH a waiting pane and the gated workflow: a NEEDS YOU
      // the fleet holds is not dismissible (`!gated` wins).
      attention_dismissible: false,
      // The profile word is the REGISTRY'S one permanent profile, not
      // the host's name — their scope filters match it (the 1051 law).
      profile_name: "default",
    });
    const local = body.instances.find((i) => i.agent_name === "local");
    expect(local).toMatchObject({ activity: "idle", needs_attention: false });
  });

  it("marks the gated host's attention as theirs (not dismissible)", async () => {
    // The gated flag rides the workflow lane, not a pane: the dismiss
    // affordance must not offer itself for a NEEDS YOU the fleet holds.
    const snap = fleetSnapshot();
    snap.agents = snap.agents.filter((a) => a.name !== "drover");
    snap.agents[0].panes = []; // no pane says waiting; only the gate speaks
    tauri.state.snap = snap;
    const res = await api("/api/agent-instances");
    const body = (await res.json()) as AgentInstanceListResponse;
    const kkk = body.instances.find((i) => i.agent_name === "kkk");
    expect(kkk?.needs_attention).toBe(true);
    expect(kkk?.attention_dismissible).toBe(false);
  });

  it("refuses terminal creation in their envelope with their code", async () => {
    const res = await api("/api/workspaces/drover/terminals", { method: "POST" });
    expect(res.status).toBe(503);
    const body = (await res.json()) as { error: { code: string; message: string } };
    // Their parseTerminalResponse accepts exactly this shape — the pill
    // must say the honest word, not "invalid terminal response".
    expect(body.error.code).toBe("terminal_interactive_unavailable");
    expect(body.error.message).toContain("tmux");
  });

  it("answers unmapped doors with the wire's own error shape", async () => {
    const res = await api("/api/definitely-not-mapped");
    expect(res.status).toBe(503);
    const body = (await res.json()) as components["schemas"]["ErrorPayload"];
    expect(body.message).toBe("drover: /api/definitely-not-mapped is not mapped yet");
    // The registry line is the evidence the next mapping chunk reads.
    expect(tauri.state.reports.some((r) => r.includes("/api/definitely-not-mapped"))).toBe(true);
  });

  it("maps the session catalog off the dialogs with the envelope counts", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/sessions");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      page: { has_more: boolean; total: number; needs_you: number; working: number };
      sessions: Array<{ id: string; name: string; agent_name: string; state: string; updated_at: string }>;
    };
    expect(body.page.has_more).toBe(false);
    expect(body.page.total).toBe(3);
    expect(body.page.needs_you).toBe(1);
    expect(body.page.working).toBe(1);
    // The row's agent is the host whose autoscan holds the dialog —
    // their render crashes without it (wave 760's live find).
    const live = body.sessions.find((s) => s.id === "d-live");
    expect(live).toMatchObject({ agent_name: "kkk", state: "active" });
    // Newest activity first — their list is a "what moved last" board.
    const times = body.sessions.map((s) => s.updated_at);
    expect([...times].sort().reverse()).toEqual(times);
  });

  it("honors the session list's agent filter: an agent with dialogs has work", async () => {
    tauri.state.snap = fleetSnapshot();
    // Their agent pages read this door filtered by agent (the detail
    // home's recent-work items, the permissions page's running-session
    // check) — answering an empty list claimed an agent with live
    // dialogs had never worked. The filter is the row's own word
    // (agent_name — the host whose autoscan holds the dialog).
    const kkk = await api("/api/sessions?agent=kkk");
    expect(kkk.status).toBe(200);
    const kkkBody = (await kkk.json()) as {
      sessions: Array<{ id: string; agent_name: string }>;
      page: { total: number };
    };
    expect(kkkBody.page.total).toBe(2);
    expect(kkkBody.sessions.map((s) => s.id).sort()).toEqual(["d-live", "d-old"]);
    expect(kkkBody.sessions.every((s) => s.agent_name === "kkk")).toBe(true);
    const local = await api("/api/sessions?agent=local");
    const localBody = (await local.json()) as {
      sessions: Array<{ id: string; agent_name: string }>;
      page: { total: number };
    };
    expect(localBody.page.total).toBe(1);
    expect(localBody.sessions[0]).toMatchObject({ id: "d-dead", agent_name: "local" });
    const ghost = await api("/api/sessions?agent=ghost");
    expect(((await ghost.json()) as { page: { total: number } }).page.total).toBe(0);

    // Their `type` classes stay refused as empty (the fleet derives
    // none of their session types), and the archive tab is their
    // daemon's own store — the fleet archives nothing.
    const typed = await api("/api/sessions?type=live");
    expect(((await typed.json()) as { page: { total: number } }).page.total).toBe(0);
    const archived = await api("/api/sessions?agent=kkk&archive=only");
    expect(((await archived.json()) as { page: { total: number } }).page.total).toBe(0);
  });

  it("keeps the Pinned section fed from the app's own pins (0.18 piece 4)", async () => {
    tauri.state.snap = fleetSnapshot();
    // Their list reads pins apart: pinned=only IS the Pinned section's
    // own catalog, pinned=exclude keeps the groups pin-free. The pins
    // are the APP'S OWN state (the owner's word, 2026-12-31: "Pin =
    // local application state, persisted in the config dir" — the wave
    // 1376 refusal answered a store the fleet never had): the doors
    // ride the app's `session_pin_set`, the catalog reads ride
    // `session_pins`, and a fleet with no pins yet still reads honestly
    // empty (no section, no badge — the 1376 fabrication law holds).
    const pins = await api("/api/sessions?pinned=only");
    expect(pins.status).toBe(200);
    const pinsBody = (await pins.json()) as { sessions: unknown[]; page: { total: number } };
    expect(pinsBody.sessions).toEqual([]);
    expect(pinsBody.page.total).toBe(0);
    const excluded = await api("/api/sessions?pinned=exclude");
    expect(excluded.status).toBe(200);
    const excludedBody = (await excluded.json()) as {
      sessions: Array<{ id: string }>;
      page: { total: number };
    };
    expect(excludedBody.page.total).toBe(3);
    expect(excludedBody.sessions.map((s) => s.id).sort()).toEqual(["d-dead", "d-live", "d-old"]);

    // The pin button PINS: the id rides to the app's store, the ack is
    // their SessionResponse (the row's own words), and the Pinned
    // section's read now carries the row — while the groups read
    // (exclude) drops it there.
    const pin = await api("/api/workspaces/drover/sessions/d-live/pin", { method: "PUT" });
    expect(pin.status).toBe(200);
    const pinBody = (await pin.json()) as { session: { id: string } };
    expect(pinBody.session.id).toBe("d-live");
    expect(tauri.state.pinLog).toEqual([{ id: "d-live", pinned: true }]);
    const only = await api("/api/sessions?pinned=only");
    const onlyBody = (await only.json()) as { sessions: Array<{ id: string }>; page: { total: number } };
    expect(onlyBody.page.total).toBe(1);
    expect(onlyBody.sessions.map((s) => s.id)).toEqual(["d-live"]);
    const gone = await api("/api/sessions?pinned=exclude");
    const goneBody = (await gone.json()) as { sessions: Array<{ id: string }> };
    expect(goneBody.sessions.map((s) => s.id)).not.toContain("d-live");

    // Unpin removes it the same way; a pin on a dialog the fleet cannot
    // see refuses with their session_not_found BEFORE the store.
    const unpin = await api("/api/workspaces/drover/sessions/d-live/pin", { method: "DELETE" });
    expect(unpin.status).toBe(200);
    expect(tauri.state.pinLog).toEqual([
      { id: "d-live", pinned: true },
      { id: "d-live", pinned: false },
    ]);
    const after = await api("/api/sessions?pinned=only");
    expect(((await after.json()) as { page: { total: number } }).page.total).toBe(0);
    const ghost = await api("/api/workspaces/drover/sessions/d-ghost/pin", { method: "PUT" });
    expect(ghost.status).toBe(404);
    expect(tauri.state.pinLog).toEqual([
      { id: "d-live", pinned: true },
      { id: "d-live", pinned: false },
    ]);
  });

  it("stops a dialog's session on its host — the row's Stop is SessionTerminate (0.18 piece 4)", async () => {
    tauri.state.snap = fleetSnapshot();
    // The settled stop: their SessionStopPayload — the host's Ok is the
    // protocol's kill-confirmed word, so `verified` rides true.
    const stop = await api("/api/workspaces/drover/sessions/d-live/stop", { method: "POST" });
    expect(stop.status).toBe(200);
    expect((await stop.json()) as Record<string, unknown>).toEqual({
      session_id: "d-live",
      state: "stopped",
      status: "stopped",
      escalated: false,
      verified: true,
    });
    expect(tauri.state.terminates).toEqual(["kkk:d-live"]);

    // A dialog the fleet cannot see: their session_not_found, no wire.
    tauri.state.terminates.length = 0;
    const ghost = await api("/api/workspaces/drover/sessions/d-ghost/stop", { method: "POST" });
    expect(ghost.status).toBe(404);
    expect(tauri.state.terminates).toEqual([]);

    // A send-only host is never asked — the door edition's guard, the
    // refusal rides BEFORE the wire (the resume door's own class). The
    // fixture's send-only peer carries no dialogs, so this snapshot
    // gives it one — the row exists, the wire must not.
    const snap = fleetSnapshot() as {
      agents: Array<{ send_only: boolean; dialogs?: Array<Record<string, unknown>> }>;
    };
    snap.agents[2].dialogs = [
      { provider: "opencode", id: "d-so", title: "so chat", updated: 3_000 },
    ];
    tauri.state.snap = snap;
    const so = await api("/api/workspaces/drover/sessions/d-so/stop", { method: "POST" });
    expect(so.status).toBe(409);
    expect(((await so.json()) as { error: { message: string } }).error.message).toBe(
      "drover: drover is send-only (it runs nothing)",
    );
    expect(tauri.state.terminates).toEqual([]);

    // A host that does not answer the terminate: their 503, the word
    // says what failed — never a fabricated verified stop.
    tauri.state.terminateFails = true;
    const dead = await api("/api/workspaces/drover/sessions/d-live/stop", { method: "POST" });
    expect(dead.status).toBe(503);
    expect(((await dead.json()) as { message: string }).message).toContain("session stop failed");
    tauri.state.terminateFails = false;
  });

  it("refuses the rename with the host's ownership word (0.18 piece 4)", async () => {
    tauri.state.snap = fleetSnapshot();
    // The verb is not ours while the protocol carries no rename word:
    // the name lives on the host, the fleet only carries the host's
    // title. Honest 409, their envelope, our word — the sentence their
    // dialog renders verbatim (the 1082 slot law).
    const rename = await api("/api/workspaces/drover/sessions/d-live", {
      method: "PATCH",
      body: JSON.stringify({ name: "renamed" }),
    });
    expect(rename.status).toBe(409);
    const body = (await rename.json()) as { error: { code: string; message: string } };
    expect(body.error.code).toBe("rename_not_ours");
    expect(body.error.message).toContain("kkk owns the title");

    // An unknown dialog: their session_not_found, like every door.
    const ghost = await api("/api/workspaces/drover/sessions/d-ghost", {
      method: "PATCH",
      body: JSON.stringify({ name: "renamed" }),
    });
    expect(ghost.status).toBe(404);
    expect(((await ghost.json()) as { error: { code: string } }).error.code).toBe(
      "session_not_found",
    );
  });

  it("counts the fleet's lanes and live dialogs", () => {
    const snap = fleetSnapshot();
    const counts = bridge.fleetCounts(snap);
    expect(counts).toEqual({
      needs_you: 1,
      working: 1,
      waiting: 1,
      done: 1,
      live_dialogs: 1,
      instances_needing_attention: 1,
    });
  });

  it("speaks the one workspace under every scope label", () => {
    const detail = bridge.workspaceDetailOf(fleetSnapshot()) as {
      workspace: { id: string; name: string };
    };
    expect(detail.workspace).toMatchObject({ id: "drover", name: "drover" });
  });

  it("lists terminals as the fleet's interactive panes", async () => {
    tauri.state.snap = fleetSnapshot();
    const res = await api("/api/terminals");
    expect(res.status).toBe(200);
    const body = (await res.json()) as {
      terminals: Array<{ id: string; mode: string; state: string; profile_name: string }>;
    };
    // "pty": their window body draws xterm and takes the keyboard only in
    // this mode ("pipe" is the read-only log — the pane could not be typed
    // into, the live find of 2026-12-31). The pane IS drivable through
    // pane_send; what stays with tmux is its size.
    expect(body.terminals).toHaveLength(2);
    const deadPane = body.terminals.find((t) => t.id === "kkk:shell.0");
    // The profile word is the REGISTRY'S ("default" — the word their
    // terminal consumers profile-filter by; the 1051 law, the 1057
    // precedent). The pin carried the HOST'S name and pinned the lie.
    // The host word rides the id — the pane's own address.
    expect(deadPane).toMatchObject({ mode: "pty", state: "running", profile_name: "default" });
  });

  it("reads the terminal read door as the tail view only", async () => {
    // The read door serves view=tail alone; any other view word refuses
    // in their envelope with their journal code.
    const res = await api("/api/workspaces/drover/terminals/t1/read?view=intro");
    expect(res.status).toBe(503);
    const body = (await res.json()) as { error: { code: string; message: string } };
    expect(body.error.code).toBe("journal_unavailable");
    expect(body.error.message).toContain("tail view");
  });
});
