// The bridge's pure layer, tested the way the front's own suite would —
// node --test against the REAL bridge module (node ≥22 strips the types).
// The mapping contract: rows ← dialogs (the hosts' autoscan index),
// counts ← the fleet's own words (workflow lanes, pane states). Nothing
// clamps, nothing invents; the shapes are the wire's own (compozy
// openapi: SessionCatalogResponse / SessionCatalogFacetsPayload /
// SessionAttentionSummaryPayload).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  sessionRows,
  fleetCounts,
  mapSessions,
  mapSessionFacets,
  mapAttentionSummary,
  windowManagerRevision,
  droverFetch,
} from "../compozy/web/src/integrations/drover-bridge.ts";

const STATE = {
  room: "drover",
  connected: true,
  me: "drover-kkk",
  updated_at: 1764763200000,
  agents: [
    {
      id: "aaaa1111",
      name: "kkk",
      hostname: "k",
      os: "linux",
      send_only: false,
      autonomous: true,
      panes: [
        { target: "kkk:bash.0", window: "bash", command: "bash", state: "idle" },
        { target: "kkk:opencode.0", window: "opencode", command: "opencode", state: "working" },
        { target: "kkk:review.0", window: "review", command: "opencode", state: "waiting" },
      ],
      dialogs: [
        { provider: "opencode", id: "ses_a", title: "fix the build", updated: 1764762000000, live: true },
        { provider: "claude", id: "ses_b", title: "review notes", updated: 1764758000000 },
        { provider: "opencode", id: "ses_c", title: "w674 dialogs", updated: 1764761000000, live: true },
      ],
    },
    {
      id: "bbbb2222",
      name: "host-b",
      hostname: "vm",
      os: "linux",
      send_only: false,
      autonomous: false,
      panes: [{ target: "host-b:shell.0", window: "shell", command: "bash", state: "idle" }],
      dialogs: [{ provider: "codex", id: "ses_d", title: "mirror the tree", updated: 1764763000000, live: true }],
    },
    {
      id: "cccc3333",
      name: "relay-only",
      hostname: "r",
      os: "linux",
      send_only: true,
      autonomous: false,
      panes: [],
    },
  ],
  workflows: [
    { id: "w1", name: "ship-release", lane: "needs_you", state: "needs_human:gate", dst_agent: "kkk", note: null },
    { id: "w2", name: "nightly-audit", lane: "done", state: "ended:Done", dst_agent: "host-b", note: "ok" },
    { id: "w3", name: "carry", lane: "active", state: "fired", dst_agent: "kkk", note: null },
  ],
};

const SP = new URLSearchParams("");

test("rows come from the dialogs index, newest activity first", () => {
  const rows = sessionRows(STATE);
  assert.equal(rows.length, 4);
  assert.deepEqual(
    rows.map(r => r.id),
    ["ses_d", "ses_a", "ses_c", "ses_b"],
  );
  const live = rows.find(r => r.id === "ses_a");
  assert.equal(live.state, "active");
  const closed = rows.find(r => r.id === "ses_b");
  assert.equal(closed.state, "stopped");
  assert.equal(live.name, "fix the build");
  // the required birth-time field carries the same last-activity word —
  // the index has no birth time, and nothing invents one
  assert.equal(live.created_at, live.updated_at);
});

test("counts are the fleet's own words, each with its source", () => {
  const c = fleetCounts(STATE);
  assert.equal(c.needs_you, 1); // workflows parked on the human
  assert.equal(c.working, 1); // panes working
  assert.equal(c.waiting, 1); // panes waiting
  assert.equal(c.done, 1); // the Done lane
  assert.equal(c.live_dialogs, 3); // open provider sessions
  // gated at kkk (needs_you aimed at the host) — the waiting pane also
  // sits there; the send-only peer is never an instance
  assert.equal(c.instances_needing_attention, 1);
});

test("the catalog page carries the whole index in one honest page", async () => {
  const res = mapSessions(STATE, SP);
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.sessions.length, 4);
  assert.equal(body.page.has_more, false);
  assert.equal(body.page.total, 4);
  assert.equal(body.page.limit, 4); // the page size IS the row count — no clamp
  assert.equal(body.page.needs_you, 1);
  assert.equal(body.page.working, 1);
  assert.ok(!("next_cursor" in body.page));
  // wire rows stay lean: only the fields the openapi says
  assert.deepEqual(Object.keys(body.sessions[0]).sort(), ["created_at", "id", "name", "state", "updated_at"]);
});

test("q searches name, id, provider and host; state filters exactly", () => {
  const byName = mapSessions(STATE, new URLSearchParams("q=review"));
  return byName.json().then(b => {
    assert.deepEqual(b.sessions.map(r => r.id), ["ses_b"]); // "review notes"
    const byProvider = mapSessions(STATE, new URLSearchParams("q=codex"));
    return byProvider.json().then(b2 => {
      assert.deepEqual(b2.sessions.map(r => r.id), ["ses_d"]);
      const byHost = mapSessions(STATE, new URLSearchParams("q=host-b"));
      return byHost.json().then(b3 => {
        assert.deepEqual(b3.sessions.map(r => r.id), ["ses_d"]);
        const active = mapSessions(STATE, new URLSearchParams("state=active"));
        return active.json().then(b4 => {
          assert.equal(b4.page.total, 3);
          assert.ok(b4.sessions.every(r => r.state === "active"));
        });
      });
    });
  });
});

test("filters the fleet has no rows for match nothing — honestly empty", async () => {
  const body = await mapSessions(STATE, new URLSearchParams("type=user")).json();
  assert.deepEqual(body.sessions, []);
});

test("skip_total is honored; the counted list path still gets its total", async () => {
  const skipped = await mapSessions(STATE, new URLSearchParams("skip_total=true")).json();
  assert.ok(!("total" in skipped.page));
  const counted = await mapSessions(STATE, SP).json();
  assert.equal(counted.page.total, 4);
});

test("facets speak the tab-badge contract — counts, per workspace, per profile", async () => {
  const body = await mapSessionFacets(STATE).json();
  assert.equal(body.facets.all, 4); // the session population
  assert.deepEqual(body.facets.board, { done: 1, in_review: 0, needs_you: 1, waiting: 1, working: 1 });
  assert.equal(body.facets.finished, 1);
  assert.equal(body.facets.idle, 3); // open provider sessions
  assert.equal(body.facets.instances_needing_attention, 1);
  assert.equal(body.facets.needs_you, 1);
  assert.equal(body.facets.working, 1);
  assert.equal(body.facets.terminal_approvals, 1); // panes waiting on input
  // the sidebar reads by_workspace rows (row.facets.all) and the profile
  // lens reads by_profile — one workspace, one profile, same truth
  assert.deepEqual(body.by_workspace, [{ workspace_id: "drover", facets: body.facets }]);
  assert.deepEqual(body.by_profile, [{ profile_id: "drover", facets: body.facets }]);
});

test("the attention summary is one workspace and one needs_you everywhere", async () => {
  const body = await mapAttentionSummary(STATE).json();
  assert.deepEqual(body.by_workspace, [{ workspace_id: "drover", needs_you: 1, finished: 1 }]);
  assert.equal(body.needs_you, 1);
  assert.equal(body.finished, 1);
});

test("the routes answer mapped; an empty snapshot fails honestly", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const res = await droverFetch("http://local/api/sessions");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.sessions.length, 4);
  const facets = await droverFetch("http://local/api/sessions/facets");
  assert.equal(facets.status, 200);
  const summary = await droverFetch("http://local/api/sessions/attention-summary");
  assert.equal(summary.status, 200);
  // the catalog SSE stays unmapped on purpose (a silent stream would
  // slow their polling); the registry line is the evidence
  const stream = await droverFetch("http://local/api/sessions/catalog-stream");
  assert.equal(stream.status, 503);
  delete globalThis.__TAURI__;
});

test("no shell, no bridge: the plain browser keeps its own fetch", async () => {
  // with __TAURI__ absent the API path rides native fetch — a network
  // error, not a bridged answer, proves the pass-through
  await assert.rejects(
    droverFetch("http://127.0.0.1:9/api/sessions", { method: "GET" }),
  );
});

// ---- the window-manager layer (0.6 chunk 3): the OS shell's desks. The
// ---- shapes below are the wire's own (windowManagerSnapshotSchema /
// ---- windowManagerClientViewSchema / parseWindowManagerLayoutApply) —
// ---- strict objects: an extra or missing field is their parse failure.

// Each bridged test installs the shell itself (node --test runs these in
// order in one module; nothing leaks in or out).
function shell() {
  globalThis.__TAURI__ = {
    core: { invoke: (cmd) => (cmd === "front_report" ? Promise.resolve(null) : Promise.reject(new Error("no such command"))) },
  };
}

test("the snapshot is one empty desk at the store's revision", async () => {
  shell();
  const res = await droverFetch("http://local/api/workspaces/global/window-manager?profile=default");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.version, 6);
  assert.equal(body.workspace_id, "global"); // their id echoed, not rewritten
  assert.equal(body.revision, windowManagerRevision());
  assert.deepEqual(body.desktops, [
    { id: "desk", name: "drover", order: 0, tabs: [], active_tab_id: "" },
  ]);
  assert.deepEqual(body.windows, {});
  assert.equal(body.closed_entry_count, 0);
  assert.deepEqual(body.overrides, {}); // every config key optional — the desk has none
  assert.equal(body.migration, null);
  assert.match(body.updated_at, /^20\d\d-/);
  delete globalThis.__TAURI__;
});

test("a save advances the revision; the next read carries it; a stale one is refused their way", async () => {
  shell();
  const apply = (expected) =>
    droverFetch("http://local/api/workspaces/global/window-manager/layout?profile=default", {
      method: "PUT",
      body: JSON.stringify({
        workspace_id: "global",
        expected_revision: expected,
        actor: { kind: "web", id: "settings" },
        origin: "web-settings",
        document: { version: 6, workspace_id: "global", desktops: [] },
      }),
    });
  const before = windowManagerRevision();
  const first = await apply(before);
  assert.equal(first.status, 200);
  const body = await first.json();
  assert.equal(body.applied, true);
  assert.equal(body.snapshot.revision, before + 1);
  assert.deepEqual(body.diagnostics, []);
  const reread = await droverFetch("http://local/api/workspaces/global/window-manager?profile=default").then((r) => r.json());
  assert.equal(reread.revision, before + 1); // the store keeps what it accepted
  const stale = await apply(0); // behind the store on purpose
  assert.equal(stale.status, 409);
  const refused = await stale.json();
  assert.equal(refused.code, "window_manager_revision_conflict");
  assert.equal(refused.current_revision, windowManagerRevision());
});

test("registration answers who the client is, with the attachment token", async () => {
  shell();
  const res = await droverFetch("http://local/api/workspaces/global/window-manager/clients?profile=default", {
    method: "POST",
    body: JSON.stringify({
      workspace_id: "global",
      client_id: "c-abc",
      kind: "shell",
      context: { workspace_trusted: true },
    }),
  });
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.workspace_id, "global");
  assert.equal(body.client_id, "c-abc");
  assert.equal(body.kind, "shell"); // the request's own kind echoed
  assert.equal(body.active_desktop_id, "desk");
  assert.deepEqual(body.focus_order, []);
  assert.deepEqual(body.active_tab, {});
  assert.deepEqual(body.palette_context, {
    window_focused: false,
    window_in_split: false,
    desktop_window_count: 0,
    scope_global: true,
    shell_desktop: true,
    workspace_trusted: true,
  });
  assert.match(body.connected_at, /^20\d\d-/);
  assert.deepEqual(body.global_shortcuts, []);
  assert.equal(body.attachment_token, "tok-c-abc");
});

test("migration has nothing to migrate; the stream door stays honestly unmapped", async () => {
  shell();
  const migration = await droverFetch("http://local/api/workspaces/global/window-manager/migration?profile=default", {
    method: "POST",
    body: JSON.stringify({ action: "ack" }),
  });
  assert.equal(migration.status, 200);
  const body = await migration.json();
  assert.equal(body.state, "completed");
  assert.equal(body.acknowledged, true);
  // the WS cannot ride fetch: the bridge stays pull-based and says so
  const stream = await droverFetch("http://local/api/workspaces/global/window-manager/stream?profile=default&after_revision=0&client_id=c-abc");
  assert.equal(stream.status, 503);
  const refused = await stream.json();
  assert.match(refused.message, /not mapped/);
});

test("identity and update-check stamps are ONE process — stable across answers", async () => {
  // their reconnect-refresh invalidates the whole cache when pid:started_at
  // moves; a per-call stamp made every answer look like a daemon restart —
  // the ~900 calls/s storm of waves 676/677. Two reads, one stamp, or it loops.
  shell();
  const a = await droverFetch("http://local/api/status/identity").then((r) => r.json());
  const b = await droverFetch("http://local/api/status/identity").then((r) => r.json());
  assert.equal(a.daemon.started_at, b.daemon.started_at);
  assert.match(a.daemon.started_at, /^20\d\d-/);
  assert.equal(a.daemon.pid, b.daemon.pid); // half of the same equality key
  const u1 = await droverFetch("http://local/api/settings/update").then((r) => r.json());
  const u2 = await droverFetch("http://local/api/settings/update").then((r) => r.json());
  assert.equal(u1.runtime.checked_at, u2.runtime.checked_at);
  delete globalThis.__TAURI__;
});
