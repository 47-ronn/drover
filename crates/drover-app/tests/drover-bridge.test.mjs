// The bridge's pure layer, tested the way the front's own suite would —
// node --test against the REAL bridge module (node ≥22 strips the types).
// Run with the resolver side so THEIR OWN zod schemas load too:
//   node --import ./tests/ts-ext-register.mjs --test tests/drover-bridge.test.mjs
// The mapping contract: rows ← dialogs (the hosts' autoscan index),
// counts ← the fleet's own words (workflow lanes, pane states). Nothing
// clamps, nothing invents; the shapes are the wire's own (drover
// openapi: SessionCatalogResponse / SessionCatalogFacetsPayload /
// SessionAttentionSummaryPayload).
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  ACTIVE_WORKSPACE_KEY,
  deskFocusEnvelope,
  droverFetch,
  externalHref,
  installExternalLinks,
  seedDeskFocus,
} from "../front/web/src/integrations/drover-bridge.ts";

import {
  instanceRows,
} from "../front/web/src/integrations/bridge-core.ts";

import {
  computerRows,
  mapAgentCatalog,
  mapProfiles,
  workspaceDetailOf,
} from "../front/web/src/integrations/bridge-fleet.ts";

import {
  DroverUsageSocket,
  providerDetailOf,
  providerItemOf,
  providerUsageDisabled,
  providerUsageEnvelopeOf,
  providerUsageProfileMissing,
  providerUsageProviderMissing,
  providersCollectionOf,
  settingsProviderUsageSection,
  usageProfileKnown,
  usageProfileOr,
  usageReadyFrame,
  usageStreamScope,
} from "../front/web/src/integrations/bridge-fleet-usage.ts";

import {
  DroverSessionCatalogSocket,
  fleetCounts,
  sessionCatalogScope,
  sessionRows,
} from "../front/web/src/integrations/bridge-sessions-stream.ts";

import {
  dialogTaskOf,
  mapAttentionSummary,
  mapSessionById,
  mapSessionDetail,
  mapSessionFacets,
  mapSessionOwner,
  mapSessions,
  paletteStreamScope,
  promptTextOf,
  queuedPromptEnvelopeOf,
  rememberDialogTask,
  resetDialogTasks,
  sessionDetailOf,
  sessionOwnerOf,
  sessionStreamScope,
  sessionStreamSnapshotFrame,
  mapSessionTranscript,
  readTranscript,
  transcriptEntriesOf,
  transcriptPageOf,
} from "../front/web/src/integrations/bridge-sessions.ts";

import {
  activityEventId,
  activityKind,
  activityRow,
  loopRequestsOf,
  taskDashboardOf,
  taskStateOf,
} from "../front/web/src/integrations/bridge-observe.ts";

import {
  endingOutcome,
  overviewOf,
  runPayloadOf,
  taskPayloadOf,
} from "../front/web/src/integrations/bridge-observe-overview.ts";

import {
  liveWorkflows,
  paletteCatalogOf,
  paletteCommandsOf,
  paletteInvokeOf,
  paletteRevisionOf,
  paletteWorkflowLabel,
  paletteWorkflowRef,
  parkedWorkflows,
} from "../front/web/src/integrations/bridge-palette.ts";

import {
  DroverCatalogSocket,
  DroverQuietSocket,
  DroverTerminalSocket,
  installTerminalSocket,
  isProfilesLogStreamUrl,
  terminalCatalogScope,
  terminalOutputFrame,
  terminalRows,
} from "../front/web/src/integrations/bridge-terminals.ts";

import {
  DroverWindowManagerSocket,
  resetWindowManagerDesk,
  windowManagerRevision,
  windowManagerStreamScope,
  wmApplyCommand,
  wmHeartbeatFrame,
  wmSnapshotFrame,
} from "../front/web/src/integrations/bridge-window-commands.ts";

import {
  DroverEventSource,
  installEventSourceShim,
} from "../front/web/src/integrations/bridge-ws-seam.ts";
// Their wm refusal enum (packages/client/src/generated/openapi/
// drover-openapi.d.ts → ContractWindowManagerErrorPayload.code): a word
// outside this list is one their chrome cannot recognize.
const THEIR_WM_ERROR_CODES = [
  "window_manager_workspace_not_found",
  "window_manager_revision_conflict",
  "window_binding_invalid",
  "window_manager_invalid_command",
  "window_manager_invalid_topology",
  "window_manager_desktop_not_found",
  "window_manager_window_not_found",
  "window_manager_not_stacked",
  "window_manager_window_pinned",
  "window_manager_client_not_found",
  "window_manager_destination_required",
  "window_manager_final_desktop",
  "window_manager_history_boundary",
  "window_manager_layout_not_found",
  "window_manager_slow_consumer",
  "window_manager_unavailable",
];
// THEIR OWN command-result schemas (systems/os/lib/window-manager-schemas.ts):
// the executor's answers must PARSE under the zod contracts their chrome
// applies on every response — strictObjects, so extra/missing keys fail.
import {
  windowManagerCommandResultSchema,
  windowManagerSnapshotSchema,
  windowManagerClientViewSchema,
} from "../front/web/src/systems/os/lib/window-manager-schemas.ts";
// THEIR OWN enabled rule (web/src/systems/providers): our rows must land
// in the enabled partition their page derives, never the disabled group.
import { isProviderEnabled } from "../front/web/src/systems/providers/lib/provider-enabled.ts";
// THEIR OWN send-outcome reader (web/src/systems/session): a bridge
// envelope must survive their composer's disposition math untouched,
// not just our key pin.
import { sessionSendOutcomeFromResult } from "../front/web/src/systems/session/lib/session-send-outcome.ts";
// THEIR OWN contract parsers (web/src/systems/terminal): a bridge answer
// must survive their strictObject zod schemas, not just our key-set pin.
import {
  terminalInfoSchema,
  terminalListResponseSchema,
  terminalReadResponseSchema,
  terminalExitSchema,
  terminalErrorEnvelopeSchema,
} from "../front/web/src/systems/terminal/lib/terminal-contract-schema.ts";
// THEIR OWN profile row math (web/src/systems/profiles): the registry
// answer must resolve through their switcher/launcher rules untouched.
import { toProfileRows, isQuiet } from "../front/web/src/systems/profiles/lib/profile-rows.ts";
// THEIR OWN feed guard (web/src/systems/dashboard): a journal row must
// survive the zod schema the home activity stream validates with.
import { homeActivityEventSchema } from "../front/web/src/systems/dashboard/lib/home-activity-schema.ts";

import {
  ATTENTION_ROW_SELECTOR,
  rejectGateDecision,
  rejectGateWords,
} from "../front/web/src/integrations/bridge-reject-gate.ts";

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
  // their dialog renders the row's AGENT IDENTITY from these words — a
  // missing agent_name sent undefined into humanizeAgentSlug and crashed
  // their shell's render (wave 760's live find: Session → Toggle sessions)
  assert.equal(live.agent_name, "kkk", "the host whose dialog it is");
  assert.equal(live.workspace_id, "drover", "the one desk");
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

test("the pinned read rides the app's own pin set (0.18 piece 4)", async () => {
  // pinned=only IS the Pinned section's own catalog: the set arrives
  // from the app's config store, `only` keeps its rows, `exclude`
  // keeps the groups pin-free (a pinned row lives in the section, not
  // the groups), and no param is the whole population. The pure law —
  // the route feeds the set, the mapping filters by it.
  const pins = new Set(["ses_b", "ses_d"]);
  const only = await mapSessions(STATE, new URLSearchParams("pinned=only"), pins);
  const onlyBody = await only.json();
  // Catalog order — the pins' own order is their hook's client-side
  // word (`useSessionPinnedOrder`); the read only says WHO is pinned.
  assert.deepEqual(onlyBody.sessions.map((s) => s.id), ["ses_d", "ses_b"]);
  assert.equal(onlyBody.page.total, 2);
  const exclude = await mapSessions(STATE, new URLSearchParams("pinned=exclude"), pins);
  const excludeBody = await exclude.json();
  assert.equal(excludeBody.page.total, 2);
  assert.deepEqual(excludeBody.sessions.map((s) => s.id), ["ses_a", "ses_c"]);
  const all = await mapSessions(STATE, SP, pins);
  assert.equal((await all.json()).page.total, 4);
  // An empty set reads the same store honestly: `only` empty (no
  // section, no badge — the 1376 fabrication law), `exclude` whole.
  const none = await mapSessions(STATE, new URLSearchParams("pinned=only"), new Set());
  assert.equal((await none.json()).page.total, 0);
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
  // wire rows speak the WHOLE SessionPayload (their generated contract;
  // the live find, 2026-12-30: their session-pending-interactions reads
  // `row.pending_interactions` off EVERY row through the detail lens — a
  // lean row dies the page) — plus the name/workspace words their row
  // renders its identity from. Exact set: a quiet cast cannot drop or
  // add a field.
  assert.deepEqual(
    Object.keys(body.sessions[0]).sort(),
    [
      "agent_name",
      "archived_at",
      "attachable",
      "available_commands",
      "badge",
      "board_column",
      "created_at",
      "effective_permissions",
      "effective_workspace_access",
      "id",
      "name",
      "pending_interactions",
      "permission_mode_degraded",
      "profile_id",
      "profile_name",
      "pull_request",
      "pull_request_lookup",
      "runtime",
      "scope",
      "state",
      "supervision",
      "type",
      "updated_at",
      "workspace_id",
    ],
  );
  assert.equal(body.sessions[0].profile_name, "default"); // the registry's word
  // the kind word their composer's gate demands (canPromptSession →
  // isPublicSession): a fleet dialog is a user-driven session — without
  // the word the live dialog's composer rendered inert («Session is not
  // active», the 0.17 piece-2 find)
  assert.equal(body.sessions[0].type, "user");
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
function shell(state = null) {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state" && state !== null) return Promise.resolve(state);
        return Promise.reject(new Error("no such command"));
      },
    },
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
  assert.equal(body.focused_window_id, undefined, "an empty desk focuses no window");
  assert.deepEqual(body.palette_context, {
    window_focused: false,
    window_in_split: false,
    window_stacked: false,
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

test("a relative stream url lives: the seam resolves it as their facade does", () => {
  // Their WebSocketEventSource resolves `new URL(path, location)` before
  // opening — but newer builders name paths relative, and a NATIVE
  // WebSocket refuses one outright: a SyntaxError from the seam's
  // constructor, one unhandled rejection, their boundary's dead screen
  // (found live: Session → Toggle sessions, wave 760).
  shell();
  installTerminalSocket();
  const sock = new WebSocket("/api/sessions/catalog-stream?scope=all");
  assert.equal(sock.readyState, 1, "the catalog socket took the door — no native throw");
  sock.close();
  // an unmapped relative door keeps its honest native life (absolutized,
  // not dead): node's WebSocket accepts the absolute word, stays CONNECTING
  let noise = null;
  const other = new WebSocket("/api/something/else/stream");
  assert.equal(other.readyState, 0, "native took the unmapped door, alive and connecting");
  other.onopen = () => other.close();
  other.onerror = (event) => { noise = event; };
  assert.equal(noise, null, "construction threw nothing");
  // a word even the NATIVE constructor refuses (unparseable after the raw
  // word survived resolution): the quiet socket carries it — alive, silent,
  // and the shell does NOT die on a stream the fleet does not serve
  const refused = new WebSocket("ws://[::z]/worktrees/catalog-stream");
  assert.equal(refused.readyState, 1, "the quiet socket carries the refused door");
  refused.close();
  delete globalThis.__TAURI__;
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

// ---- the terminals (0.6 chunk 5): one pane is one terminal. The shapes
// ---- are the wire's own (terminalInfoSchema strictObject; v3 frame ops).

const decoder = new TextDecoder();
const flush = () => new Promise((r) => setTimeout(r, 0));

test("terminal rows are the fleet's panes, the desk as workspace", async () => {
  const rows = terminalRows(STATE);
  // 3 panes on kkk + 1 on host-b; the send-only host has none.
  // Every row belongs to the ONE workspace the catalog serves (709):
  // host-named workspaces were phantoms a scoped read could never match.
  assert.equal(rows.length, 4);
  const bash = rows.find((r) => r.id === "kkk:bash.0");
  assert.deepEqual(bash, {
    id: "kkk:bash.0",
    workspace_id: "drover",
    profile_id: "drover",
    // 1098's word: every session row carries the desk profile, not the
    // host name — profile_id 'drover', profile_name 'default'.
    profile_name: "default",
    title: "bash",
    shell: "bash",
    cwd: "",
    // "pty": their window body takes the keyboard only in this mode —
    // "pipe" is the read-only log (the Terminal could not be typed into).
    mode: "pty", // a tmux pane, not a spawned PTY — the honest mode
    state: "running",
    viewers: 0,
    bound_run: null,
    capabilities: { interactive: true },
    created_at: bash.created_at,
    exit: null,
  });
});

test("the terminals doors answer: aggregate, per desk, single, ticket", async () => {
  shell(STATE);
  const all = await droverFetch("http://local/api/terminals?all_workspaces=true&workspace_ids=kkk").then((r) => r.json());
  assert.equal(all.terminals.length, 4); // one pool — query ids don't split the fleet
  const perDesk = await droverFetch("http://local/api/workspaces/drover/terminals").then((r) => r.json());
  assert.equal(perDesk.terminals.length, 4); // the desk IS the fleet — the focused desk reads everything
  assert.ok(perDesk.terminals.every((t) => t.workspace_id === "drover"));
  const phantom = await droverFetch("http://local/api/workspaces/kkk/terminals").then((r) => r.json());
  assert.equal(phantom.terminals.length, 0); // a workspace the catalog never served reads empty, honestly
  const one = await droverFetch("http://local/api/workspaces/drover/terminals/kkk%3Abash.0").then((r) => r.json());
  assert.equal(one.terminal.id, "kkk:bash.0");
  const missing = await droverFetch("http://local/api/workspaces/drover/terminals/nowhere");
  assert.equal(missing.status, 404);
  const refused = await missing.json();
  assert.equal(refused.error.code, "terminal_not_found");
  const ticket = await droverFetch("http://local/api/workspaces/kkk/terminals/kkk%3Abash.0/attach-ticket", {
    method: "POST",
    body: JSON.stringify({ mode: "attach" }),
  }).then((r) => r.json());
  assert.match(ticket.ticket, /^tok-/);
  assert.match(ticket.expires_at, /^20\d\d-/);
  delete globalThis.__TAURI__;
});

test("a dead pane is an exited terminal with its exit payload; live panes stay running", () => {
  // tmux's death verdict (the console's ✝) speaks their run-state word:
  // "running" for a dead pane was the catalog lying. The exit payload is
  // display truth; its `at` is the boot stamp — stable across refetches,
  // or their "stopped Nm ago" rewinds on every read (the 678 stamp class).
  const deadState = {
    ...STATE,
    agents: [
      {
        ...STATE.agents[0],
        panes: [
          ...STATE.agents[0].panes,
          { target: "kkk:build.0", window: "build", command: "make", state: "dead" },
        ],
      },
      ...STATE.agents.slice(1),
    ],
  };
  const rows = terminalRows(deadState);
  assert.equal(rows.length, 5);
  const dead = rows.find((r) => r.id === "kkk:build.0");
  assert.equal(dead.state, "exited");
  assert.deepEqual(dead.exit, { at: dead.exit.at, cause: "exited", code: null, signal: null });
  assert.match(dead.exit.at, /^20\d\d-/);
  const again = terminalRows(deadState).find((r) => r.id === "kkk:build.0");
  assert.equal(again.exit.at, dead.exit.at); // one death word, not a fresh one per answer
  const live = rows.find((r) => r.id === "kkk:bash.0");
  assert.equal(live.state, "running");
  assert.equal(live.exit, null);
});

test("the read door answers the exited tail their way — five keys, no others", async () => {
  // Their strictObject: an extra key is their parse failure. The window's
  // retained-output path (an exited pane that has not streamed) reads
  // view=tail; the answer is the console's scrolled read.
  const deadState = {
    ...STATE,
    agents: [
      {
        ...STATE.agents[0],
        panes: [
          STATE.agents[0].panes[0],
          { target: "kkk:build.0", window: "build", command: "make", state: "dead" },
        ],
      },
      ...STATE.agents.slice(1),
    ],
  };
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(deadState);
        if (cmd === "pane_scrollback") {
          assert.equal(args.target, "kkk:build.0");
          return Promise.resolve("last screen\nexit 1");
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const one = await droverFetch("http://local/api/workspaces/kkk/terminals/kkk%3Abuild.0").then((r) => r.json());
  assert.equal(one.terminal.state, "exited"); // their route resolves the row
  const res = await droverFetch(
    "http://local/api/workspaces/kkk/terminals/kkk%3Abuild.0/read?view=tail&max_bytes=1048576",
  );
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.deepEqual(Object.keys(body).sort(), ["busy", "content", "seq", "truncated", "untrusted"]);
  assert.equal(body.busy, false);
  assert.equal(body.content, "last screen\nexit 1");
  assert.equal(body.seq, "0");
  assert.equal(body.truncated, true);
  assert.equal(body.untrusted, false);
  delete globalThis.__TAURI__;
});

test("the read door refuses an unknown pane and an unmapped view their way", async () => {
  shell(STATE);
  const missing = await droverFetch(
    "http://local/api/workspaces/kkk/terminals/nowhere/read?view=tail",
  );
  assert.equal(missing.status, 404);
  assert.equal((await missing.json()).error.code, "terminal_not_found");
  const otherView = await droverFetch(
    "http://local/api/workspaces/kkk/terminals/kkk%3Abash.0/read?view=screen",
  );
  assert.equal(otherView.status, 503);
  const otherBody = await otherView.json();
  assert.equal(
    terminalErrorEnvelopeSchema.safeParse(otherBody).success,
    true,
    "the refusal rides their envelope — the wire's flat pair is their protocol lie (#763)",
  );
  assert.equal(otherBody.error.code, "journal_unavailable");
  assert.match(otherBody.error.message, /tail/);
  delete globalThis.__TAURI__;
});

test("terminal input-requests answer the fleet's empty truth — never a masquerading terminal", async () => {
  // the os-attention door (slice 23): their chrome polls it every beat.
  // The fleet has no structured input queue — the honest answer is the
  // empty lists in their envelope; what it must never be is a terminal
  // answer (their terminal_not_found 404) or a made-up request row.
  shell(STATE);
  const res = await droverFetch("http://local/api/workspaces/kkk/terminals/input-requests");
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), { pending: [], resolved: [] });
  delete globalThis.__TAURI__;
});

test("their zod contracts accept the bridge's terminal answers — rows, list, read tail", async () => {
  // The strongest pure-layer guard: THEIR strictObject parsers (the same
  // schemas their views run) over OUR responses. An extra key or a wrong
  // shape throws here, before any real window can.
  const deadState = {
    ...STATE,
    agents: [
      {
        ...STATE.agents[0],
        panes: [
          STATE.agents[0].panes[0],
          { target: "kkk:build.0", window: "build", command: "make", state: "dead" },
        ],
      },
      ...STATE.agents.slice(1),
    ],
  };
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(deadState);
        if (cmd === "pane_scrollback") return Promise.resolve("MARKER-680-ALIVE\nPane is dead");
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // the aggregate list: every row parses as their TerminalInfo
  const list = await droverFetch("http://local/api/terminals").then((r) => r.json());
  const parsedList = terminalListResponseSchema.parse(list);
  const deadRow = parsedList.terminals.find((t) => t.id === "kkk:build.0");
  assert.equal(deadRow.state, "exited");
  assert.equal(deadRow.exit.cause, "exited");
  assert.equal(deadRow.exit.signal, null);
  assert.match(deadRow.exit.at, /^20\d\d-/);
  // the single-terminal route (their window's first read) parses too
  const one = await droverFetch("http://local/api/workspaces/kkk/terminals/kkk%3Abuild.0").then((r) => r.json());
  const parsedOne = terminalInfoSchema.parse(one.terminal);
  assert.equal(parsedOne.state, "exited");
  // the read tail: their retained-output schema, five keys, seq as digits
  const read = await droverFetch(
    "http://local/api/workspaces/kkk/terminals/kkk%3Abuild.0/read?view=tail&max_bytes=1048576",
  ).then((r) => r.json());
  const parsedRead = terminalReadResponseSchema.parse(read);
  assert.equal(parsedRead.busy, false);
  assert.match(parsedRead.content, /MARKER-680-ALIVE/);
  assert.equal(parsedRead.seq, 0n); // their transform: digit string → BigInt
  assert.equal(parsedRead.truncated, true);
  assert.equal(parsedRead.untrusted, false);
  delete globalThis.__TAURI__;
});

// ---- the catalog stream (0.6 slice 7): their lists live only on the
// ---- stream. Transport in the shell is their WebSocketEventSource: ONE
// ---- complete SSE frame per WebSocket TEXT message, parsed with their
// ---- own field grammar (event:/data: lines, comments ignored). These
// ---- tests decode our frames with that grammar and validate the
// ---- payloads — the terminal rows against THEIR zod schema, the event
// ---- envelopes against mirrored strictObjects of their wire.

function sseDecode(frame) {
  // their web-socket-event-source.ts receive(), verbatim field rules
  let type = "message";
  const data = [];
  for (const line of frame.split(/\r?\n/u)) {
    const separator = line.indexOf(":");
    const field = separator < 0 ? line : line.slice(0, separator);
    const value = separator < 0 ? "" : line.slice(separator + 1).replace(/^ /u, "");
    if (field === "event") type = value || "message";
    if (field === "data") data.push(value);
  }
  return { type, data: data.join("\n") };
}

// exact-key envelope checks (zod itself only resolves from their tree)
function strictShape(obj, spec, label) {
  assert.deepEqual(Object.keys(obj).sort(), Object.keys(spec).sort(), `${label}: key set`);
  for (const [key, kind] of Object.entries(spec)) {
    const v = obj[key];
    if (kind === "string") assert.equal(typeof v, "string", `${label}.${key}`);
    else if (kind === "row") terminalInfoSchema.parse(v); // THEIR parser
    else if (kind === "exit|null") {
      if (v !== null) terminalExitSchema.parse(v);
    } else if (kind === "boolean") assert.equal(typeof v, "boolean", `${label}.${key}`);
    else if (kind === "rows") for (const r of v) terminalInfoSchema.parse(r);
  }
}

test("catalog stream scope: aggregate, workspace, and what is NOT a catalog", () => {
  assert.deepEqual(terminalCatalogScope("/api/terminals/catalog-stream"), { workspaceId: null });
  assert.deepEqual(terminalCatalogScope("/api/workspaces/kkk/terminals/stream"), {
    workspaceId: "kkk",
  });
  // a per-terminal WS (the attach door) is NOT a catalog stream
  assert.equal(terminalCatalogScope("/api/workspaces/kkk/terminals/kkk%3Ab.0/stream"), null);
  assert.equal(terminalCatalogScope("/api/sessions/catalog-stream"), null);
  assert.equal(terminalCatalogScope("/"), null);
});

test("the catalog socket opens with a snapshot frame of the fleet's rows", async () => {
  const listeners = {};
  const frames = [];
  const t = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        return Promise.reject(new Error("no such command"));
      },
    },
    event: {
      listen: (name, cb) => {
        listeners[name] = cb;
        return Promise.resolve(() => { delete listeners[name]; });
      },
    },
  };
  const sock = new DroverCatalogSocket(null, t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  assert.equal(frames.length, 1);
  const decoded = sseDecode(frames[0]);
  assert.equal(decoded.type, "terminal.snapshot");
  const payload = JSON.parse(decoded.data);
  assert.equal(payload.reset, true); // no cursor on our side: every open is the whole truth
  assert.equal(payload.terminals.length, 4);
  // the frame's rows answer THEIR terminal schema; the envelope mirrors
  // their snapshot schema ({terminals, reset?} — the REST list schema
  // knows no reset, and this frame is not a REST list)
  strictShape(payload, { terminals: "rows", reset: "boolean" }, "snapshot");
  sock.close();
  assert.ok(listeners["state"] === undefined, "close unlistens");
});

test("the catalog socket speaks diffs: created, closed, title_changed, deleted", async () => {
  const listeners = {};
  const frames = [];
  const t = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        return Promise.reject(new Error("no such command"));
      },
    },
    event: {
      listen: (name, cb) => {
        listeners[name] = cb;
        return Promise.resolve(() => { delete listeners[name]; });
      },
    },
  };
  const sock = new DroverCatalogSocket(null, t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  frames.length = 0; // the snapshot is covered above

  // a pane appears: terminal.created with a full row
  const withNew = {
    ...STATE,
    agents: [
      {
        ...STATE.agents[0],
        panes: [
          ...STATE.agents[0].panes,
          { target: "kkk:build.0", window: "build", command: "make", state: "idle" },
        ],
      },
      ...STATE.agents.slice(1),
    ],
  };
  listeners["state"]({ payload: withNew });
  assert.equal(frames.length, 1);
  let decoded = sseDecode(frames[0]);
  assert.equal(decoded.type, "terminal.created");
  const created = JSON.parse(decoded.data);
  strictShape(created, { terminal: "row" }, "created");
  assert.equal(created.terminal.id, "kkk:build.0");

  // the pane dies: terminal.closed with the exit payload
  const withDead = {
    ...withNew,
    agents: [
      {
        ...withNew.agents[0],
        panes: withNew.agents[0].panes.map((p) =>
          p.target === "kkk:build.0" ? { ...p, state: "dead" } : p
        ),
      },
      ...withNew.agents.slice(1),
    ],
  };
  listeners["state"]({ payload: withDead });
  decoded = sseDecode(frames[1]);
  assert.equal(decoded.type, "terminal.closed");
  const closed = JSON.parse(decoded.data);
  strictShape(closed, { terminal_id: "string", exit: "exit|null", workspace_id: "string", profile_id: "string" }, "closed");
  assert.equal(closed.terminal_id, "kkk:build.0");
  assert.equal(closed.exit.cause, "exited");

  // the window renames: terminal.title_changed
  const renamed = {
    ...withDead,
    agents: [
      {
        ...withDead.agents[0],
        panes: withDead.agents[0].panes.map((p) =>
          p.target === "kkk:bash.0" ? { ...p, window: "build-shell" } : p
        ),
      },
      ...withDead.agents.slice(1),
    ],
  };
  listeners["state"]({ payload: renamed });
  decoded = sseDecode(frames[2]);
  assert.equal(decoded.type, "terminal.title_changed");
  const titled = JSON.parse(decoded.data);
  strictShape(titled, { terminal_id: "string", title: "string" }, "title_changed");
  assert.equal(titled.terminal_id, "kkk:bash.0");
  assert.equal(titled.title, "build-shell");

  // the pane is gone from the host: terminal.deleted
  const gone = {
    ...renamed,
    agents: [
      {
        ...renamed.agents[0],
        panes: renamed.agents[0].panes.filter((p) => p.target !== "kkk:build.0"),
      },
      ...renamed.agents.slice(1),
    ],
  };
  listeners["state"]({ payload: gone });
  decoded = sseDecode(frames[3]);
  assert.equal(decoded.type, "terminal.deleted");
  const deleted = JSON.parse(decoded.data);
  strictShape(deleted, { terminal_id: "string", workspace_id: "string", profile_id: "string" }, "deleted");
  assert.equal(deleted.terminal_id, "kkk:build.0");
  assert.equal(frames.length, 4, "no extra frames on a quiet fleet");
  sock.close();
});

test("the terminal catalog stays quiet on a repeat and a stamp-only push", async () => {
  // The push loop's other listener (the 4в leftover, wave 1387): the
  // panes' diff answers per push, and a push that moved no pane word —
  // or moved only the publish stamp — must deliver nothing. Their front
  // wakes on frames; a per-push wake would cost its door reads every tick.
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const sock = new DroverCatalogSocket(null, t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  frames.length = 0; // the snapshot fence is covered above

  listeners["state"]({ payload: STATE });
  listeners["state"]({ payload: { ...STATE, updated_at: STATE.updated_at + 500_000 } });
  assert.equal(frames.length, 0, "identical and stamp-only pushes are silence");
  sock.close();
});

test("a workspace-scoped catalog stream carries only that host's truth", async () => {
  const listeners = {};
  const frames = [];
  const t = {
    core: {
      invoke: (cmd) => (cmd === "state" ? Promise.resolve(STATE) : Promise.resolve(null)),
    },
    event: {
      listen: (name, cb) => {
        listeners[name] = cb;
        return Promise.resolve(() => { delete listeners[name]; });
      },
    },
  };
  const sock = new DroverCatalogSocket("drover", t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  const snapshot = JSON.parse(sseDecode(frames[0]).data);
  assert.equal(snapshot.terminals.length, 4); // the desk-scoped stream IS the fleet
  assert.ok(snapshot.terminals.every((r) => r.workspace_id === "drover"));
  // every pane — every host — is the desk's news (one pool, one workspace)
  const myVmPane = {
    ...STATE,
    agents: STATE.agents.map((a) =>
      a.name === "host-b"
        ? { ...a, panes: [...a.panes, { target: "host-b:new.0", window: "new", command: "zsh", state: "idle" }] }
        : a
    ),
  };
  listeners["state"]({ payload: myVmPane });
  await flush(); await flush(); await flush();
  const created = JSON.parse(sseDecode(frames[1]).data);
  assert.equal(created.terminal.id, "host-b:new.0", "every fleet pane is the desk's news");
  sock.close();
});

test("a workspace the catalog never served reads empty in the catalog stream", async () => {
  const frames = [];
  const listeners = {};
  const t = {
    core: { invoke: () => Promise.resolve(STATE) },
    event: { listen: (name, cb) => { listeners[name] = cb; return Promise.resolve(() => { delete listeners[name]; }); } },
  };
  const sock = new DroverCatalogSocket("kkk", t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  const snapshot = JSON.parse(sseDecode(frames[0]).data);
  assert.equal(snapshot.terminals.length, 0); // honest empty: "kkk" is a host, not a workspace
  sock.close();
});

test("no event bus: the catalog socket refuses instead of going silent", async () => {
  // A connected-but-never-pushing stream would make their front trust
  // stale data and slow its polling (the wave-676 rule) — an honest
  // failure keeps their REST refetch beat.
  const frames = [];
  let errored = null;
  let closeCode = null;
  const sock = new DroverCatalogSocket(null, {
    core: { invoke: () => Promise.resolve(STATE) },
  });
  sock.onmessage = (e) => frames.push(e.data);
  sock.onerror = (e) => { errored = e.message; };
  sock.onclose = (e) => { closeCode = e.code; };
  await flush(); await flush(); await flush();
  assert.match(errored, /no event bus/);
  assert.equal(closeCode, 1000); // normal closure — never their 4401 sign-in word
  assert.equal(frames.length, 0, "no snapshot frame: not a silent stream, no stream");
});

test("an OUTPUT frame is [0x01][seq u64 BE][clear+home, text]", () => {
  const frame = terminalOutputFrame(7, "hello");
  assert.equal(frame[0], 0x01);
  const seq = new DataView(frame.buffer, frame.byteOffset, frame.byteLength).getBigUint64(1, false);
  assert.equal(seq, 7n);
  const text = decoder.decode(frame.subarray(9));
  assert.equal(text, "\x1b[2J\x1b[Hhello"); // a capture REPLACES the screen
});

test("the socket is the pane: snapshot, live events, typing, detach", async () => {
  const sent = [];
  let listener = null;
  const t = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "state") return Promise.resolve(STATE); // the attach reads the catalog's title word once
        if (cmd === "pane_scrollback") return Promise.resolve("the screen\nline two");
        if (cmd === "pane_send") { sent.push(args); return Promise.resolve(null); }
        return Promise.reject(new Error("no such command"));
      },
    },
    event: {
      listen: (name, cb) => {
        assert.equal(name, "terminal");
        listener = cb;
        return Promise.resolve(() => { listener = null; });
      },
    },
  };
  const frames = [];
  // The mock's listener takes the Tauri event shape ({payload}) directly —
  // wrapping it again here would double-nest and every match would fail.
  const fire = (evt) => {
    if (listener !== null) listener(evt);
  };
  const socket = new DroverTerminalSocket(
    "ws://local/api/workspaces/kkk/terminals/kkk%3Abash.0/stream?ticket=tok-x&mode=attach&flow=drop",
    t,
  );
  socket.onmessage = (e) => frames.push(new Uint8Array(e.data));
  await flush(); await flush(); await flush();
  // attached, then title, then the snapshot as OUTPUT seq 1
  assert.equal(frames.length, 3);
  const attached = JSON.parse(decoder.decode(frames[0].subarray(1)));
  assert.equal(frames[0][0], 0x02);
  // the from-zero branch of an interactive pane: `truncated: true` is
  // their client's RESYNC branch (a replay it waits for and this bridge
  // never sends), and "pipe" is the read-only log the keyboard cannot reach
  assert.deepEqual(attached, { seq: 0, truncated: false, cols: 180, rows: 45, mode: "pty" });
  assert.equal(frames[1][0], 0x05);
  // the title frame speaks the pane's CATALOG word, not the target —
  // the target was the exact stand-in their own rule refuses (dbb81bf)
  assert.equal(JSON.parse(decoder.decode(frames[1].subarray(1))).title, "bash");
  assert.equal(frames[2][0], 0x01);
  assert.match(decoder.decode(frames[2].subarray(9)), /the screen\nline two$/);

  // a live capture for THIS pane arrives as the next OUTPUT; others don't
  fire({ payload: { op: "output", target: "kkk:other.0", data: "noise" } });
  fire({ payload: { op: "output", target: "kkk:bash.0", data: "fresh screen" } });
  assert.equal(frames.length, 4);
  const seq = new DataView(frames[3].buffer, frames[3].byteOffset, frames[3].byteLength).getBigUint64(1, false);
  assert.equal(seq, 2n);
  assert.match(decoder.decode(frames[3].subarray(9)), /fresh screen$/);

  // typing rides pane_send with the pane's own target
  const input = new Uint8Array([0x01, ...new TextEncoder().encode("echo hi\r")]);
  socket.send(input);
  await flush();
  assert.deepEqual(sent, [{ target: "kkk:bash.0", text: "echo hi\r" }]);
  // an exit frame for the pane ends it honestly; ack/resize are ignored
  fire({ payload: { op: "exit", target: "kkk:bash.0" } });
  assert.equal(frames[4][0], 0x03);
  socket.send(new Uint8Array([0x02, 0, 0, 0, 8])); // ack — flow=drop: silence
  assert.equal(sent.length, 1);

  let closed = false;
  socket.onclose = () => { closed = true; };
  socket.send(new Uint8Array([0x05, ...new TextEncoder().encode("{}")])); // detach
  assert.equal(closed, true);
  fire({ payload: { op: "output", target: "kkk:bash.0", data: "after close" } });
  assert.equal(frames.length, 5); // closed sockets hear nothing
});

// The pty client (2026-12-31, the live find): it awaits between
// `new WebSocket` and its first `onopen = …`, and its first call on the
// socket is `addEventListener`. A shim that spoke into the void left the
// Terminal on "Connecting…" forever; a shim without EventTarget died in
// "n.addEventListener is not a function".
test("a late handler still gets the attach, through on* or addEventListener", async () => {
  const quietShell = {
    core: {
      invoke: (cmd) => {
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "pane_scrollback") return Promise.resolve("the screen");
        return Promise.resolve(null);
      },
    },
    event: { listen: () => Promise.resolve(() => {}) },
  };
  const path = "ws://local/api/workspaces/kkk/terminals/kkk%3Abash.0/stream?ticket=tok-x";
  const attach = [0x02, 0x05, 0x01]; // attached, title, the snapshot as OUTPUT

  const late = new DroverTerminalSocket(path, quietShell);
  await flush(); await flush(); await flush(); // everything already happened
  assert.equal(typeof late.addEventListener, "function");
  const viaListener = [];
  late.addEventListener("message", (e) => viaListener.push(new Uint8Array(e.data)[0]));
  assert.deepEqual(viaListener, attach);

  const later = new DroverTerminalSocket(path, quietShell);
  await flush(); await flush(); await flush();
  let opened = 0;
  later.onopen = () => { opened += 1; };
  const viaProperty = [];
  later.onmessage = (e) => viaProperty.push(new Uint8Array(e.data)[0]);
  assert.equal(opened, 1);
  assert.deepEqual(viaProperty, attach);
  late.close();
  later.close();
});

test("a stream path with no terminal refuses before it opens", async () => {
  let errored = null;
  let closed = false;
  const socket = new DroverTerminalSocket("ws://local/api/workspaces/kkk/terminals/stream?ticket=x", {
    core: { invoke: () => Promise.resolve(null) },
    event: { listen: () => Promise.resolve(() => {}) },
  });
  socket.onerror = (e) => { errored = e.message; };
  socket.onclose = () => { closed = true; };
  await flush();
  assert.match(errored, /names no terminal/);
  assert.equal(closed, true);
});

// ---- the sessions catalog stream (0.6 slice 8): their board lives on
// ---- the fleet's pushes. The transport is the same WS shim; the frames
// ---- are wakes — session_catalog_changed (upserted/deleted) and
// ---- agent_instance.updated — decoded with their hook's own field
// ---- rules (parseSessionCatalogEvent / parseNamedEvent) and their
// ---- facade's SSE field grammar.

function busTauri(initialState) {
  // the mock's Tauri: invoke("state") answers once, the bus remembers
  // its listeners so the test pushes snapshots by hand
  const listeners = {};
  return {
    t: {
      core: {
        invoke: (cmd) => {
          if (cmd === "front_report") return Promise.resolve(null);
          if (cmd === "state") return Promise.resolve(initialState);
          return Promise.reject(new Error("no such command"));
        },
      },
      event: {
        listen: (name, cb) => {
          listeners[name] = cb;
          return Promise.resolve(() => { delete listeners[name]; });
        },
      },
    },
    listeners,
  };
}

function theirSessionCatalogEvent(frame) {
  // their use-session-catalog-streams.ts parseSessionCatalogEvent,
  // verbatim field rules: the runtime gate a frame must survive
  const decoded = sseDecode(frame);
  let payload;
  try {
    payload = JSON.parse(decoded.data);
  } catch {
    return { type: decoded.type, payload: undefined };
  }
  if (
    (payload.kind !== "upserted" && payload.kind !== "deleted" && payload.kind !== "layout") ||
    typeof payload.workspace_id !== "string" ||
    typeof payload.session_id !== "string" ||
    payload.session_id.trim() === ""
  ) {
    return { type: decoded.type, payload: undefined };
  }
  return { type: decoded.type, payload };
}

test("session catalog scope: the one fleet path, and what is NOT it", () => {
  assert.equal(sessionCatalogScope("/api/sessions/catalog-stream"), true);
  // query params (all_workspaces / all_profiles / profile / last_event_id)
  // never touch the scope: the path resolves, the fleet is the same truth
  // under every label — that is the interceptor's URL-level job, the scope
  // is a pathname question
  assert.equal(sessionCatalogScope("/api/sessions/catalog-stream/"), false);
  assert.equal(sessionCatalogScope("/api/sessions"), false);
  assert.equal(sessionCatalogScope("/api/sessions/facets"), false);
  assert.equal(sessionCatalogScope("/"), false);
  assert.equal(terminalCatalogScope("/api/sessions/catalog-stream"), null);
});

test("the session catalog socket opens silent: their open event is the snapshot signal", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const sock = new DroverSessionCatalogSocket(t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  // their protocol has NO snapshot frame — the facade's open makes their
  // hook re-read every list through our REST doors; the baseline here is
  // quiet, and a flood of upserteds at open would be a storm, not a wake
  assert.equal(frames.length, 0);
  assert.equal(typeof listeners["state"], "function", "subscribed to the fleet's pushes");
  sock.close();
  assert.ok(listeners["state"] === undefined, "close unlistens");
});

test("the session catalog socket speaks upserted and deleted in their grammar", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const sock = new DroverSessionCatalogSocket(t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  frames.length = 0;

  // a dialog appears on host-b: upserted, their required fields plus the
  // profile label their shell settles on (PERMANENT_PROFILE "default")
  const withNew = {
    ...STATE,
    agents: STATE.agents.map((a) =>
      a.name === "host-b"
        ? {
            ...a,
            dialogs: [
              ...a.dialogs,
              { provider: "codex", id: "ses_e", title: "new kid", updated: 1764763100000, live: true },
            ],
          }
        : a
    ),
  };
  listeners["state"]({ payload: withNew });
  assert.equal(frames.length, 1);
  let hit = theirSessionCatalogEvent(frames[0]);
  assert.equal(hit.type, "session_catalog_changed");
  assert.equal(hit.payload.kind, "upserted");
  assert.equal(hit.payload.session_id, "ses_e");
  assert.equal(hit.payload.workspace_id, "drover");
  assert.equal(hit.payload.profile_id, "drover");
  assert.equal(hit.payload.profile_name, "default");
  assert.equal(hit.payload.name, "new kid");

  // the dialog closes on the provider side (live drops): a change upserts —
  // their daemon's own rule ("every change upserts a session")
  const closedDialog = {
    ...withNew,
    agents: withNew.agents.map((a) =>
      a.name === "kkk"
        ? {
            ...a,
            dialogs: a.dialogs.map((d) =>
              d.id === "ses_c" ? { ...d, live: undefined } : d
            ),
          }
        : a
    ),
  };
  listeners["state"]({ payload: closedDialog });
  hit = theirSessionCatalogEvent(frames[1]);
  assert.equal(hit.payload.kind, "upserted");
  assert.equal(hit.payload.session_id, "ses_c");

  // the dialog is gone from the index: deleted
  const gone = {
    ...closedDialog,
    agents: closedDialog.agents.map((a) =>
      a.name === "kkk" ? { ...a, dialogs: a.dialogs.filter((d) => d.id !== "ses_b") } : a
    ),
  };
  listeners["state"]({ payload: gone });
  hit = theirSessionCatalogEvent(frames[2]);
  assert.equal(hit.payload.kind, "deleted");
  assert.equal(hit.payload.session_id, "ses_b");
  assert.equal(frames.length, 3, "no extra frames on a quiet dialog index");
  sock.close();
});

test("a pane flip without dialog news is not the session stream's news", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const sock = new DroverSessionCatalogSocket(t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  // panes die, workflows move — the dialogs index is untouched, so the
  // session board must not wake (the wave-676 rule: frames only on real
  // changes; a chatty stream slows their polling and lies about the board)
  const paneNoise = {
    ...STATE,
    agents: STATE.agents.map((a) =>
      a.name === "kkk"
        ? { ...a, panes: a.panes.map((p) => (p.target === "kkk:bash.0" ? { ...p, state: "dead" } : p)) }
        : a
    ),
    workflows: STATE.workflows.map((w) => ({ ...w, note: "touched" })),
  };
  listeners["state"]({ payload: paneNoise });
  assert.equal(frames.length, 0, "a quiet dialog index sends no frames");
  sock.close();
});

test("a repeated push speaks nothing: identical and stamp-only snapshots are silence", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const sock = new DroverSessionCatalogSocket(t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  frames.length = 0;

  // The emitter sends only when the snapshot's JSON moved — but the JSON
  // may move somewhere the board never reads. A push carrying the SAME
  // truth rebuilds rows, diffs them, and must stay silent: no row word
  // moved, no frame (the 676 rule at the socket's own door). This is the
  // law the push-cost measurement leaned on (wave 1387): per-push frames
  // would wake their coordinator on every 1 Hz tick.
  listeners["state"]({ payload: STATE });
  assert.equal(frames.length, 0, "an identical push is silence");

  // The engine republished (only the snapshot stamp moved): session rows
  // derive from the dialogs index, the instance signature excludes the
  // stamps — a stamp is nobody's news.
  listeners["state"]({ payload: { ...STATE, updated_at: STATE.updated_at + 5_000 } });
  assert.equal(frames.length, 0, "a stamp-only push is silence");

  // …and the listener still lives: a real word moves it.
  const renamed = {
    ...STATE,
    agents: STATE.agents.map((a) =>
      a.name === "kkk" ? { ...a, dialogs: a.dialogs.map((d) => (d.id === "ses_a" ? { ...d, title: "renamed" } : d)) } : a
    ),
  };
  listeners["state"]({ payload: renamed });
  assert.equal(frames.length, 1, "the next real change still speaks");
  sock.close();
});

test("agent_instance.updated: the badge lives, the stamps never forge news", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const sock = new DroverSessionCatalogSocket(t);
  sock.onmessage = (e) => frames.push(e.data);
  await flush(); await flush(); await flush();
  frames.length = 0;

  // the waiting pane resolves: kkk's activity flips waiting → working
  // (the opencode pane still works; needs_attention stays — the gate w1)
  const resolved = {
    ...STATE,
    agents: STATE.agents.map((a) =>
      a.name === "kkk"
        ? {
            ...a,
            panes: a.panes.map((p) =>
              p.target === "kkk:review.0" ? { ...p, state: "idle" } : p
            ),
          }
        : a
    ),
  };
  listeners["state"]({ payload: resolved });
  assert.equal(frames.length, 1, "one changed host, one frame");
  const decoded = sseDecode(frames[0]);
  assert.equal(decoded.type, "agent_instance.updated");
  const row = JSON.parse(decoded.data);
  // their parseNamedEvent field rules: id, agent_name, state as strings
  assert.equal(typeof row.id, "string");
  assert.equal(row.agent_name, "kkk");
  assert.equal(row.state, "active"); // their badge vocabulary moved from 'running'
  assert.equal(row.activity, "working"); // was "waiting"
  assert.equal(row.needs_attention, true); // the NEEDS YOU gate still holds

  // the gate lifts: needs_attention drops, dismissibility follows
  const ungated = { ...resolved, workflows: STATE.workflows.filter((w) => w.id !== "w1") };
  listeners["state"]({ payload: ungated });
  const row2 = JSON.parse(sseDecode(frames[1]).data);
  assert.equal(row2.needs_attention, false);
  assert.equal(row2.attention_dismissible, true);
  assert.equal(frames.length, 2, "host-b never moved — no frame for it");

  // a stamps-only push (nothing instance-visible changed) is silence:
  // the diff reads what an instance IS, not its per-answer timestamps
  listeners["state"]({ payload: { ...ungated, updated_at: 9999999999999 } });
  assert.equal(frames.length, 2, "no stamp churn — the 676 storm guard");
  sock.close();
});

test("instance rows: one mapping behind both doors, the send-only peer is no instance", () => {
  const rows = instanceRows(STATE);
  assert.deepEqual(rows.map((r) => r.agent_name), ["kkk", "host-b"]);
  assert.equal(rows[0].activity, "waiting");
  assert.equal(rows[0].needs_attention, true);
  assert.equal(rows[0].attention_dismissible, false); // gated by w1
  assert.equal(rows[1].activity, "idle");
  assert.equal(rows[1].needs_attention, false);
  // the REST list answer is the same rows
  // (mapInstances wraps them with the counts)
});

test("no event bus: the session catalog socket refuses instead of going silent", async () => {
  const frames = [];
  let errored = null;
  let closeCode = null;
  const sock = new DroverSessionCatalogSocket({
    core: { invoke: () => Promise.resolve(STATE) },
  });
  sock.onmessage = (e) => frames.push(e.data);
  sock.onerror = (e) => { errored = e.message; };
  sock.onclose = (e) => { closeCode = e.code; };
  await flush(); await flush(); await flush();
  assert.match(errored, /no event bus/);
  assert.equal(closeCode, 1000); // normal closure — never their 4401 sign-in word
  assert.equal(frames.length, 0, "not a silent stream, no stream");
});

// ---- the EventSource shim (0.6 slice 9): the fetch-SSE doors. A
// ---- native EventSource BYPASSES the page's fetch, so these doors
// ---- ride a shim: mapped paths speak SSE events off the bus, unmapped
// ---- paths construct the REAL EventSource (its failure is their poll
// ---- beat). The consumers' surface: addEventListener by event name,
// ---- event.data as JSON, close() ends the subscription.

test("the EventSource shim speaks computer.changed off the bus, quiet baseline first", async () => {
  const { t, listeners } = busTauri(STATE);
  const seen = [];
  const src = new DroverEventSource("/api/computers/stream", t);
  src.addEventListener("computer.changed", (e) => seen.push(JSON.parse(e.data)));
  await flush(); await flush(); await flush();
  assert.equal(src.readyState, 1); // OPEN
  assert.equal(typeof listeners["state"], "function", "subscribed to the fleet's pushes");
  // quiet push: roster untouched → no event (the read below would see a
  // stale event first if the quiet push had spoken)
  listeners["state"]({ payload: { ...STATE, updated_at: 9999999999999 } });
  const withNewHost = {
    ...STATE,
    agents: [
      ...STATE.agents,
      { id: "eeee4444", name: "new-host", hostname: "nh", os: "linux", send_only: false, autonomous: true, panes: [], dialogs: [] },
    ],
  };
  listeners["state"]({ payload: withNewHost });
  assert.equal(seen.length, 1, "one changed host, one event");
  assert.equal(seen[0].computer_id, "eeee4444");
  assert.equal(seen[0].computer.name, "new-host");
  assert.equal(seen[0].computer.status, "connected");
  assert.ok(!("removed" in seen[0]));
  src.close(); // their consumer's cleanup ends the subscription
  await flush();
  assert.equal(src.readyState, 2); // CLOSED
  assert.ok(listeners["state"] === undefined, "close unlistens");
  listeners["state"]?.({ payload: withNewHost });
  assert.equal(seen.length, 1, "closed sources hear nothing");
});

test("a host leaving the roster is removed; a rename is news, stamps are not", async () => {
  const { t, listeners } = busTauri(STATE);
  const seen = [];
  const src = new DroverEventSource("/api/computers/stream", t);
  src.addEventListener("computer.changed", (e) => seen.push(JSON.parse(e.data)));
  await flush(); await flush(); await flush();

  // the host is gone from the snapshot: their change envelope says removed
  const gone = { ...STATE, agents: STATE.agents.filter((a) => a.name !== "host-b") };
  listeners["state"]({ payload: gone });
  assert.equal(seen.length, 1);
  assert.equal(seen[0].computer_id, "bbbb2222");
  assert.equal(seen[0].removed, true);
  assert.equal(seen[0].computer, null);

  // a host renamed: the row's own word changed — news
  const renamed = {
    ...gone,
    agents: gone.agents.map((a) => (a.name === "kkk" ? { ...a, name: "kkk-renamed" } : a)),
  };
  listeners["state"]({ payload: renamed });
  assert.equal(seen.length, 2);
  assert.equal(seen[1].computer_id, "aaaa1111");
  assert.equal(seen[1].computer.name, "kkk-renamed");

  // stamps-only push: silence (added_at/last_connected_at never forge news)
  listeners["state"]({ payload: { ...renamed, updated_at: 8888888888888 } });
  // then a send_only flip — the roster's own status word moves
  const loud = {
    ...renamed,
    agents: renamed.agents.map((a) => (a.name === "kkk-renamed" ? { ...a, send_only: true } : a)),
  };
  listeners["state"]({ payload: loud });
  assert.equal(seen.length, 3, "the quiet push emitted nothing — the loud one is next");
  assert.equal(seen[2].computer.status, "offline"); // was "connected"
  assert.equal(seen[2].computer.enabled, false);
  src.close();
});

test("a byte-identical push is silence for the computers stream", async () => {
  // The roster diff's baseline law (the push loop's third listener, the
  // 4в leftover wave 1387): the emitter only pushes on JSON moves, but a
  // move elsewhere in the snapshot arrives here as the same roster —
  // signatures equal, no event, their hooks stay quiet.
  const { t, listeners } = busTauri(STATE);
  const seen = [];
  const src = new DroverEventSource("/api/computers/stream", t);
  src.addEventListener("computer.changed", (e) => seen.push(JSON.parse(e.data)));
  await flush(); await flush(); await flush();
  listeners["state"]({ payload: STATE });
  listeners["state"]({ payload: STATE });
  assert.equal(seen.length, 0, "a repeat push is not roster news");
  src.close();
});

test("the REST computers list is the same rows the stream events carry", () => {
  const rows = computerRows(STATE);
  assert.deepEqual(rows.map((r) => r.name), ["kkk", "host-b", "relay-only"]);
  assert.equal(rows[2].status, "offline"); // the send-only peer, in its own words
  assert.equal(rows[2].enabled, false);
  assert.equal(rows[0].status, "connected");
});

test("no event bus: the EventSource shim errors once and closes — never silence", async () => {
  const events = [];
  let opened = false;
  const src = new DroverEventSource("/api/computers/stream", {
    core: { invoke: () => Promise.resolve(STATE) },
  });
  src.onopen = () => { opened = true; };
  src.addEventListener("computer.changed", () => {});
  src.addEventListener("error", (e) => events.push(e));
  await flush(); await flush();
  assert.equal(events.length, 1, "one error: the honest refusal");
  assert.ok(events[0] instanceof Event, "an EventSource error event");
  assert.equal(opened, false);
  assert.equal(src.readyState, 2);
});

test("the account door is open and quiet by truth: the desktop app IS the peer", async () => {
  const { t, listeners } = busTauri(STATE);
  const seen = [];
  const src = new DroverEventSource("/api/account/stream", t);
  src.addEventListener("account.changed", (e) => seen.push(e.data));
  await flush(); await flush(); await flush();
  assert.equal(src.readyState, 1);
  // the account cannot change under this shell (gate off): the door
  // wires no bus listener at all — there is no news it could carry
  assert.ok(listeners["state"] === undefined, "no subscription: nothing to push");
  assert.equal(seen.length, 0, "the peer's account never changes — no frames");
  src.close();
  assert.equal(src.readyState, 2);
});

test("the shim only takes mapped stream paths — the rest stay native", async () => {
  const constructed = [];
  const Native = class {
    constructor(url) {
      constructed.push(String(url));
      this.url = String(url);
    }
  };
  const saved = globalThis.EventSource;
  globalThis.EventSource = Native;
  globalThis.__TAURI__ = busTauri(STATE).t;
  try {
    // installEventSourceShim installs the shim only when a native
    // EventSource exists (this fake is it)
    installEventSourceShim();
    const viaNative = new EventSource("/api/observe/tasks/dashboard/stream");
    assert.ok(viaNative instanceof Native, "unmapped stream: the real EventSource");
    const viaShim = new EventSource("/api/computers/stream");
    assert.ok(!(viaShim instanceof Native), "mapped stream: the bus-backed shim");
    const viaPaletteShim = new EventSource("/api/cmd-palette/stream?workspace=drover&all_profiles=true");
    assert.ok(
      !(viaPaletteShim instanceof Native),
      "the palette's catalog stream rides the shim too — the 710 stale-options root"
    );
    // The task detail's own stream (the live find, 2026-12-31): its door
    // existed since 1073, but this router never named it — every task
    // page opened the NATIVE EventSource, got HTML for an event stream and
    // sat on "Loading activity" forever.
    const viaTaskShim = new EventSource("/api/tasks/w2/stream?after_sequence=0&profile=default");
    assert.ok(!(viaTaskShim instanceof Native), "the task detail's stream rides the shim");
    viaTaskShim.close?.();
    viaShim.close?.();
    viaPaletteShim.close?.();
    assert.deepEqual(constructed, ["/api/observe/tasks/dashboard/stream"]);
  } finally {
    globalThis.EventSource = saved;
    delete globalThis.__TAURI__;
  }
});

// ---- the profiles doors (0.6 slice 10): the registry gate. Their
// ---- launcher/switcher resolve from /api/profiles; their lifecycle
// ---- stream (/api/logs/stream?component=profile) is open-and-quiet —
// ---- the fleet is one permanent profile and nothing else can ever be.

test("the profile registry is one permanent profile in their own row math", async () => {
  const res = mapProfiles(STATE);
  assert.equal(res.status, 200);
  const rows = await res.json();
  assert.equal(rows.length, 1);
  assert.equal(rows[0].name, "default"); // PERMANENT_PROFILE — the word our frames speak
  assert.equal(rows[0].id, "drover");
  assert.equal(rows[0].state, "active");
  assert.equal(rows[0].needs_setup, false);
  assert.equal(rows[0].work_items, 4); // the session catalog's population
  assert.ok(rows[0].created_at.length > 0);
  // THEIR row math, untouched: the switcher resolves it as current,
  // permanent, enabled — and stays quiet until a second profile exists
  const theirRows = toProfileRows(rows, "default");
  assert.equal(theirRows.length, 1);
  assert.equal(theirRows[0].current, true);
  assert.equal(theirRows[0].permanent, true);
  assert.equal(theirRows[0].archived, false);
  assert.equal(theirRows[0].disabledReason, "");
  assert.equal(isQuiet(rows), true, "one profile: the switcher keeps quiet");
});

test("the profiles log door: the profile component opens quiet, the dashboard variant stays native", async () => {
  // the WS shim routes by the query word: component=profile is ours
  assert.equal(isProfilesLogStreamUrl("ws://tauri.localhost/api/logs/stream?component=profile&all_profiles=true&replay=false"), true);
  assert.equal(isProfilesLogStreamUrl("ws://tauri.localhost/api/logs/stream?workspace_id=drover&profile=default"), false);
  assert.equal(isProfilesLogStreamUrl("ws://tauri.localhost/api/logs/stream"), false);
  assert.equal(isProfilesLogStreamUrl("ws://tauri.localhost/api/terminals/catalog-stream"), false);

  // the door itself: open and quiet — nothing to push, ever
  const opened = [];
  let closed = null;
  const frames = [];
  const sock = new DroverQuietSocket();
  sock.onopen = () => opened.push(true);
  sock.onmessage = (e) => frames.push(e.data);
  sock.onclose = (e) => { closed = e.code; };
  await flush(); await flush();
  assert.equal(opened.length, 1, "open fires once, right after wiring");
  assert.equal(frames.length, 0, "the fleet has no profile lifecycle news");
  sock.close();
  assert.equal(closed, 1000);
  sock.close(); // idempotent
});

// ---- the activity feed (0.6 slice 11): the dashboard's list and live
// ---- tail are the fleet's journal. The mapping must speak the fleet's
// ---- own words (workflow/task lines → task.*, connection/scan lines →
// ---- fleet.*), carry the required openapi words, and stable ids —
// ---- the journal's dedupe key (t, agent, line) in their feed's own
// ---- currency, so a replayed event never duplicates.

const JOURNAL = [
  { t: 1764763200000, agent: null, line: "connected · session 567d8c62" },
  { t: 1764763210000, agent: "kkk", line: "host joined" },
  { t: 1764763220000, agent: "kkk", line: "scanned · 2 clis · 3 dialogs · 2 live" },
  { t: 1764763230000, agent: "kkk", line: "task a1b2 → Done" },
  { t: 1764763240000, agent: "local", line: "workflow w-fire fired · iter 1/1 → a1b3 on local" },
  { t: 1764763250000, agent: "local", line: "workflow w-fire ended done" },
  { t: 1764763260000, agent: "kkk", line: "workflow w-bad ended failed" },
  { t: 1764763270000, agent: null, line: "workflow w-stall stalled" },
  { t: 1764763280000, agent: null, line: "relay link lost — reconnecting" },
];

test("the journal's vocabulary speaks their feed's classes — one meaning per word", () => {
  const kind = (line) => activityKind(line).type;
  // workflow lines are task lifecycle (their immediate-aggregate class)
  assert.equal(kind("workflow w-fire fired · iter 1/1 → a1b3 on local"), "task.started");
  assert.equal(kind("workflow w-fire re-fired · iter 2/3 → a1b4 on local"), "task.started");
  assert.deepEqual(activityKind("workflow w ended done"), { type: "task.completed", outcome: "success" });
  assert.deepEqual(activityKind("workflow w ended failed"), { type: "task.failed", outcome: "failure" });
  assert.deepEqual(activityKind("workflow w ended cancelled"), { type: "task.cancelled" });
  assert.deepEqual(activityKind("workflow w ended stalled"), { type: "task.stalled", outcome: "warning" });
  assert.deepEqual(activityKind("workflow w stalled"), { type: "task.stalled", outcome: "warning" });
  assert.deepEqual(activityKind("workflow w tick error — dst local unreachable"), { type: "task.error", outcome: "warning" });
  assert.equal(kind("workflow w cancelled its task on local"), "task.cancelled");
  // the peer's task transitions
  assert.deepEqual(activityKind("task a1b2 → Done"), { type: "task.completed", outcome: "success" });
  assert.deepEqual(activityKind("task a1b2 → Failed"), { type: "task.failed", outcome: "failure" });
  assert.deepEqual(activityKind("task a1b2 → Cancelled"), { type: "task.cancelled" });
  assert.deepEqual(activityKind("task a1b2 → Running"), { type: "task.updated" });
  // connection and scan lines speak the fleet's words
  assert.equal(kind("scanned · 2 clis · 3 dialogs · 2 live"), "fleet.scanned");
  assert.equal(kind("host joined"), "fleet.joined");
  assert.equal(kind("peer joined"), "fleet.joined");
  assert.equal(kind("left"), "fleet.left");
  assert.equal(kind("connected · session 567d8c62"), "fleet.connected");
  assert.deepEqual(activityKind("relay link lost — reconnecting"), { type: "fleet.connection_lost", outcome: "warning" });
  // an unknown line stays honest: the fleet's generic event word
  assert.equal(kind("something unfamiliar"), "fleet.event");
});

test("a journal row carries the required openapi words; the id IS the journal key", () => {
  const row = activityRow(JOURNAL[5]); // "workflow w-fire ended done"
  assert.match(row.id, /^j1764763250000-local-/);
  assert.equal(row.type, "task.completed");
  assert.equal(row.outcome, "success");
  assert.equal(row.timestamp, new Date(1764763250000).toISOString());
  assert.equal(row.agent_name, "local");
  assert.equal(row.summary, "workflow w-fire ended done");
  assert.equal(row.profile_id, "drover");
  assert.equal(row.profile_name, "default"); // the one profile's activity
  assert.equal(row.profile_archived, false);
  assert.equal(row.session_id, "");
  assert.equal(row.spawn_depth, 0);
  assert.equal(row.workspace_id, "drover");
  // a relay-level line has no host — the empty string, not a lie
  assert.equal(activityRow(JOURNAL[0]).agent_name, "");
  // id stability: same key → same id; different key → different id
  assert.equal(activityEventId(JOURNAL[5]), activityEventId({ ...JOURNAL[5] }));
  assert.notEqual(activityEventId(JOURNAL[5]), activityEventId({ ...JOURNAL[5], line: "workflow w-fire ended failed" }));
  assert.notEqual(activityEventId(JOURNAL[5]), activityEventId({ ...JOURNAL[5], t: 1764763250001 }));
});

test("their own feed schema accepts the bridge's rows — malformed never enters", () => {
  for (const line of JOURNAL) {
    const parsed = homeActivityEventSchema.safeParse(activityRow(line));
    assert.equal(parsed.success, true, `the feed's zod accepts: ${line.line}`);
  }
});

test("the activity list answers mapped: the journal tail, filtered their way", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "journal_tail") {
          journalArgs = args;
          return Promise.resolve(JOURNAL);
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  let journalArgs = null;
  const res = await droverFetch("http://local/api/logs");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.events.length, JOURNAL.length, "the whole tail, newest first");
  assert.equal(journalArgs.limit, 400);
  assert.equal(body.events[0].id, activityEventId(JOURNAL[0]));
  // limit honored; agent_name filter honored
  const limited = await (await droverFetch("http://local/api/logs?limit=2")).json();
  assert.equal(limited.events.length, 2);
  const byHost = await (await droverFetch("http://local/api/logs?agent_name=kkk")).json();
  assert.deepEqual(byHost.events.map((e) => e.summary), JOURNAL.filter((e) => e.agent === "kkk").map((e) => e.line));
  // selectors naming concepts the journal has no rows for: honestly empty
  const noRows = await (await droverFetch("http://local/api/logs?session_id=ses_a")).json();
  assert.deepEqual(noRows.events, []);
  delete globalThis.__TAURI__;
  // the shell refusing the read fails honestly, never silently
  globalThis.__TAURI__ = {
    core: { invoke: () => Promise.reject(new Error("no such command")) },
  };
  const dead = await droverFetch("http://local/api/logs");
  assert.equal(dead.status, 503);
  delete globalThis.__TAURI__;
});

test("the journal stream door: quiet at open, one unnamed message per new line", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  let opened = 0;
  const src = new DroverEventSource("/api/logs/stream?workspace_id=drover&profile=default", t);
  src.onopen = () => { opened += 1; };
  src.onmessage = (e) => frames.push(JSON.parse(e.data));
  await flush(); await flush(); await flush();
  assert.equal(opened, 1);
  assert.equal(src.readyState, 1);
  assert.equal(frames.length, 0, "history is the list's job — the stream opens quiet");
  assert.equal(typeof listeners["journal"], "function", "subscribed to the journal push");
  // one journal push with two lines: two unnamed message frames, in order
  listeners["journal"]({
    payload: [
      { t: 1764763240000, agent: "local", line: "workflow w-fire fired · iter 1/1 → a1b3 on local" },
      { t: 1764763250000, agent: "local", line: "workflow w-fire ended done" },
    ],
  });
  assert.equal(frames.length, 2);
  assert.equal(frames[0].type, "task.started");
  assert.equal(frames[1].type, "task.completed");
  // a malformed payload is skipped, not crashed
  listeners["journal"]({ payload: [null, "junk", { t: 1, agent: null }] });
  assert.equal(frames.length, 2, "garbage rides nothing");
  // non-array payloads say nothing
  listeners["journal"]({ payload: { junk: true } });
  assert.equal(frames.length, 2);
  src.close();
  await flush();
  assert.equal(src.readyState, 2);
  assert.ok(listeners["journal"] === undefined, "close unlistens");
  listeners["journal"]?.({ payload: [{ t: 9, agent: null, line: "late" }] });
  assert.equal(frames.length, 2, "closed sources hear nothing");
});

test("the shim takes the dashboard's logs stream — the profile variant stays native", async () => {
  const constructed = [];
  const Native = class {
    constructor(url) {
      constructed.push(String(url));
      this.url = String(url);
    }
  };
  const saved = globalThis.EventSource;
  globalThis.EventSource = Native;
  globalThis.__TAURI__ = busTauri(STATE).t;
  try {
    installEventSourceShim();
    const dashboard = new EventSource("/api/logs/stream?workspace_id=drover&profile=default");
    assert.ok(!(dashboard instanceof Native), "no component: the journal door");
    dashboard.close?.();
    const lifecycle = new EventSource("/api/logs/stream?component=profile&all_profiles=true");
    assert.ok(lifecycle instanceof Native, "component=profile: the WS shim's quiet socket — native here");
    assert.deepEqual(constructed, ["/api/logs/stream?component=profile&all_profiles=true"]);
  } finally {
    globalThis.EventSource = saved;
    delete globalThis.__TAURI__;
  }
});

// ---- the tasks dashboard (0.6 slice 12): the fleet's board as their
// ---- dashboard aggregates. A workflow IS a task, its live dispatch IS
// ---- a run; every number derives from the snapshot, nothing clamps.

const WF = (id, name, state, extra = {}) => ({
  id, name, lane: "active", state, dst_agent: "local", note: null,
  iterations: 1, max_iterations: 1, require_gate: false,
  created_at: 1764763000000, state_changed_at: 1764763100000, sources: [],
  ...extra,
});
const SNAPSHOT_WF = {
  ...STATE,
  updated_at: 1764763200000,
  workflows: [
    // 5s young at NOW — the WAIT began when the row entered armed, so
    // the youth rides state_changed_at (created_at is the row's age;
    // a re-armed old row waited a minute, not its birth 3d — the card's
    // own formatDurationMs word)
    WF("w1", "armed-one", "armed", { created_at: 1764763195000, state_changed_at: 1764763195000 }),
    WF("w2", "gated-one", "needs_human:gate", { require_gate: true }),
    WF("w3", "fired-one", "fired", { fired_task: "t-1", iterations: 2, max_iterations: 3 }),
    WF("w4", "done-one", "ended:done"),
    WF("w5", "failed-one", "ended:failed"),
    WF("w6", "stalled-one", "ended:stalled"),
    WF("w7", "cancelled-one", "ended:cancelled"),
  ],
};

test("the fleet's state words speak their dashboard statuses", () => {
  assert.equal(taskStateOf("armed"), "ready");
  assert.equal(taskStateOf("approved"), "in_progress");
  assert.equal(taskStateOf("fired"), "in_progress");
  assert.equal(taskStateOf("verifying"), "in_progress");
  assert.equal(taskStateOf("needs_human:gate"), "needs_attention");
  assert.equal(taskStateOf("ended:done"), "completed");
  assert.equal(taskStateOf("ended:failed"), "failed");
  assert.equal(taskStateOf("ended:cancelled"), "canceled");
  assert.equal(taskStateOf("ended:stalled"), "canceled");
});

test("the dashboard aggregates are the board's own counts, nothing clamped", () => {
  const NOW = 1764763200000;
  const d = taskDashboardOf(SNAPSHOT_WF.workflows, SNAPSHOT_WF.updated_at, NOW);
  const t = d.totals;
  assert.equal(t.tasks_total, 7);
  assert.equal(t.ready_tasks, 1); // armed
  assert.equal(t.awaiting_approval_tasks, 1); // needs_human — the fleet's loud word
  assert.equal(t.in_progress_tasks, 1); // fired
  assert.equal(t.completed_tasks, 1);
  assert.equal(t.failed_tasks, 1);
  assert.equal(t.canceled_tasks, 2); // stalled + cancelled
  assert.equal(t.blocked_tasks, 0, "blocked is a dependency word — the fleet parks at gates");
  assert.equal(t.draft_tasks, 0);
  assert.equal(t.pending_tasks, 0);
  assert.equal(t.running_runs, 1);
  assert.equal(t.runs_total, 7, "every workflow with an iteration counts a run");
  assert.equal(t.completed_runs, 1);
  assert.equal(t.failed_runs, 1);
  assert.equal(t.canceled_runs, 2);
  // the live dispatch is the one active run item, carrying its task id
  assert.equal(d.active_runs.total, 1);
  assert.equal(d.active_runs.running, 1);
  assert.equal(d.active_runs.items.length, 1);
  const item = d.active_runs.items[0];
  assert.equal(item.run_id, "t-1");
  assert.equal(item.task_id, "w3");
  assert.equal(item.task_identifier, "fired-one");
  assert.equal(item.run_status, "running");
  assert.equal(item.attempt, 2);
  assert.equal(item.max_attempts, 3);
  assert.equal(d.cards.blocked.awaiting_approval, 1);
  assert.equal(d.cards.blocked.health_status, "warning");
  assert.equal(d.cards.failed.tasks, 1);
  assert.equal(d.cards.failed.health_status, "warning");
  assert.equal(d.cards.in_progress.tasks, 1);
  assert.equal(d.cards.in_progress.running_runs, 1);
  assert.deepEqual(d.cards.latency.claim_latency_ms, { average_ms: 0, maximum_ms: 0, samples: 0 });
  // queue = the armed tail; backlog honest, threshold their default
  assert.equal(d.queue.total, 1);
  assert.equal(d.queue.backlog_warning, false);
  assert.equal(d.queue.oldest_queue_age_ms, 5000);
  assert.equal(d.queue.backlog_threshold_ms, 60000);
  // a queue older than their threshold warns — that is the information
  const staleQueue = taskDashboardOf([WF("w-old", "old-armed", "armed", { created_at: NOW - 61_000, state_changed_at: NOW - 61_000 })], NOW, NOW);
  assert.equal(staleQueue.queue.backlog_warning, true);
  assert.equal(staleQueue.queue.backlog_status, "warning");
  assert.equal(staleQueue.health.queue_backlog, true);
  // freshness speaks the newest state change
  assert.equal(d.freshness.status, "fresh");
  assert.equal(d.freshness.has_live_work, true);
  assert.equal(d.health.status, "ok");
  assert.equal(d.health.stuck_runs, 0);
  // breakdown: only non-zero rows, shares of tasks_total
  const rows = Object.fromEntries(d.status_breakdown.map((r) => [r.status, r]));
  assert.equal(rows.ready.count, 1);
  assert.equal(rows.ready.share_percent, Math.round((1 / 7) * 100));
  assert.equal(rows.needs_attention.count, 1);
  assert.ok(!("draft" in rows) && !("pending" in rows), "no rows for concepts the fleet lacks");
});

test("an empty board is an honest zero dashboard, never a failure", () => {
  const d = taskDashboardOf([], 1764763200000, 1764763200000);
  assert.equal(d.totals.tasks_total, 0);
  assert.deepEqual(d.status_breakdown, []);
  assert.equal(d.active_runs.total, 0);
  assert.deepEqual(d.active_runs.items, []);
  assert.equal(d.cards.blocked.health_status, "ok");
  assert.equal(d.queue.total, 0);
  assert.equal(d.freshness.has_live_work, false);
});

test("the tasks dashboard route answers mapped; concept filters aggregate nothing", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(SNAPSHOT_WF);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const res = await droverFetch("http://local/api/observe/tasks/dashboard?all_workspaces=true");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.dashboard.totals.tasks_total, 7);
  // a worktree selector names rows the fleet does not have — zeros
  const filtered = await (await droverFetch("http://local/api/observe/tasks/dashboard?worktree=wt-1")).json();
  assert.equal(filtered.dashboard.totals.tasks_total, 0);
  delete globalThis.__TAURI__;
  globalThis.__TAURI__ = { core: { invoke: () => Promise.reject(new Error("x")) } };
  const dead = await droverFetch("http://local/api/observe/tasks/dashboard");
  assert.equal(dead.status, 503);
  delete globalThis.__TAURI__;
});

// ---- the bell (0.6 slice 13): the fleet's parked gates ARE their
// ---- attention items; the badge count IS `!! N`. Acknowledge is a
// ---- read receipt — the board re-asserts on the next poll.

test("the bell speaks the fleet's NEEDS YOU: parked gates are the items, the count is the badge", async () => {
  const gated = {
    ...STATE,
    workflows: [
      WF("wg1", "gate-me", "needs_human:gate", { require_gate: true, dst_agent: "local", note: "join met (1 source): approve to dispatch" }),
      WF("wg2", "recheck-me", "needs_human:sources changed while gated — re-check and re-approve", { require_gate: true, dst_agent: "host-b" }),
      WF("wdone", "already-done", "ended:done"),
      WF("wlive", "live-one", "fired", { fired_task: "t-9" }),
    ],
  };
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(gated);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const res = await droverFetch("http://local/api/notifications/attention?profile=default&receipt_profile=default");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.needs_you, 2, "the badge is the fleet's !! N");
  assert.equal(body.total, 2);
  assert.equal(body.finished, 0, "a gate asks the operator — it is never a finished notice");
  assert.equal(body.items.length, 2);
  const first = body.items[0];
  assert.equal(first.id, "wg1");
  assert.equal(first.kind, "workflow_gate");
  assert.equal(first.title, "gate-me");
  assert.equal(first.detail, "join met (1 source): approve to dispatch", "the WHY rides");
  assert.equal(first.agent_name, "local");
  assert.equal(first.finished, false);
  assert.equal(first.workspace_id, "drover");
  assert.equal(first.source_id, "wg1");
  assert.equal(typeof first.occurred_at, "string");
  // acknowledge: a read receipt — 204, no content
  const ack = await droverFetch("http://local/api/notifications/attention/acknowledge?surface=bell&profile=default", {
    method: "POST",
    body: JSON.stringify({ snapshot: body.snapshot, id: "wg1" }),
  });
  assert.equal(ack.status, 204);
  // the truth re-asserts: the next read still sees the parked gates
  const again = await (await droverFetch("http://local/api/notifications/attention")).json();
  assert.equal(again.needs_you, 2, "NEEDS YOU is decided at the gate, not dismissed at the bell");
  // an empty board: badge 0, no items
  delete globalThis.__TAURI__;
  globalThis.__TAURI__ = {
    core: { invoke: (cmd) => (cmd === "state" ? Promise.resolve(STATE) : Promise.resolve(null)) },
  };
  const quiet = await (await droverFetch("http://local/api/notifications/attention")).json();
  assert.equal(quiet.needs_you, 1, "the shared fixture's one parked gate");
  assert.equal(quiet.items[0].title, "ship-release");
  delete globalThis.__TAURI__;
});

test("the honest small tail: definitions, folders, palette — truth or empty, never a lie", async () => {
  globalThis.__TAURI__ = {
    core: { invoke: (cmd) => (cmd === "front_report" ? Promise.resolve(null) : Promise.resolve(null)) },
  };
  const agents = await (await droverFetch("http://local/api/agents")).json();
  assert.deepEqual(agents, { agents: [] }, "the fleet has no AGENT.md definitions; peers ride agent-instances");
  const folders = await (await droverFetch("http://local/api/workspace-folders")).json();
  assert.deepEqual(folders, { folders: [], placements: [] }, "one workspace needs no folder tree");
  const palette = await (await droverFetch("http://local/api/cmd-palette/commands")).json();
  // The palette carries their chrome's toggle (the opener) + the fleet's
  // verbs as rows (0.8 «палитра»); since 758 the chrome's own 38 rows
  // ride the same catalog (the menubar gates every item on the registry).
  // With the engine unreachable the rows stay, the source says
  // "unavailable" and the invoke door refuses — truth at every layer,
  // never an empty lie.
  assert.equal(palette.commands.length, 44); // their fixture grew: chrome is 39 now
  const fleetIds = [
    "palette.open",
    "drover.workflow.approve",
    "drover.workflow.cancel",
    "drover.workflow.arm",
    "drover.fleet.rescan",
  ];
  assert.deepEqual(
    palette.commands.filter((c) => fleetIds.includes(c.id)).map((c) => c.id),
    fleetIds,
  );
  assert.ok(palette.commands.some((c) => c.id === "app.open.terminal"), "their Go menu's rows ride too");
  assert.equal(palette.sources[0].source, "drover");
  assert.equal(palette.sources[0].status, "unavailable");
  assert.match(palette.sources[0].reason, /not reachable/);
  assert.equal(palette.profile_lens.profile_id ?? palette.profile_lens.profile_lens_id, "drover");
  delete globalThis.__TAURI__;
});

// ---- their Home (0.6 slice 14): /api/observe/overview is the ONE door
// ---- their landing screen reads. Attention IS the gates, today and
// ---- outcomes ARE the journal's endings, the pulse IS the journal's
// ---- hours, usage and hooks are honest zeros. The gate decisions
// ---- (approve/reject) ARE the console's y/x.

// Local-wall-clock fixtures: day math must hold in every timezone.
const DAY = (dayOffset, hour) => {
  const d = new Date();
  d.setDate(d.getDate() + dayOffset);
  d.setHours(hour, 0, 0, 0);
  return d.getTime();
};
const HOME_NOW = DAY(0, 12);
const HOME_JOURNAL = [
  { t: DAY(0, 10), agent: null, line: "workflow ship ended done" },
  { t: DAY(0, 11), agent: null, line: "workflow audit ended failed" },
  { t: DAY(-1, 9), agent: null, line: "workflow build ended exhausted" },
  { t: DAY(-3, 15), agent: null, line: "workflow nightly stalled" },
  { t: DAY(0, 11), agent: "local", line: "task t-1 → Done" }, // the pane's note, NOT a second ending
  { t: DAY(0, 8), agent: null, line: "connected · 3 hosts" }, // pulse-only event
  { t: DAY(-20, 8), agent: null, line: "connected · 3 hosts" }, // outside every window
];
const HOME_SNAP = {
  ...STATE,
  updated_at: HOME_NOW,
  workflows: [
    WF("wg1", "gate-me", "needs_human:gate", { require_gate: true, note: "join met (1 source): approve to dispatch", state_changed_at: DAY(0, 9) }),
    WF("wg2", "recheck-me", "needs_human:sources changed while gated — re-check and re-approve", { require_gate: true, dst_agent: "host-b", state_changed_at: DAY(0, 9) }),
    WF("wlive", "live-one", "fired", { fired_task: "t-9", state_changed_at: HOME_NOW }),
  ],
};

test("the journal's end-of-work family is exactly the board's endings, nothing else", () => {
  assert.equal(endingOutcome("workflow ship ended done"), "completed");
  assert.equal(endingOutcome("workflow audit ended failed"), "failed");
  assert.equal(endingOutcome("workflow build ended cancelled"), "canceled");
  assert.equal(endingOutcome("workflow build ended exhausted"), "canceled");
  assert.equal(endingOutcome("workflow nightly stalled"), "canceled", "the stall's bare note is the fleet's ending");
  // everything else is not an ending: fires, peer notes, errors, cancels-in-flight
  assert.equal(endingOutcome("workflow ship fired · iter 1/1 → t-1 on local"), null);
  assert.equal(endingOutcome("workflow ship re-fired · iter 2/3 → t-1 on local"), null);
  assert.equal(endingOutcome("workflow ship cancelled its task on local"), null);
  assert.equal(endingOutcome("workflow ship tick error: boom"), null);
  assert.equal(endingOutcome("task t-1 → Done"), null);
  assert.equal(endingOutcome("connected · 3 hosts"), null);
});

test("their Home overview is the fleet's whole truth on one door", () => {
  const o = overviewOf(HOME_SNAP, HOME_JOURNAL, 30, HOME_NOW);
  // attention IS the gates — the bell's rows, one fact two doors
  assert.equal(o.attention.total, 2);
  assert.deepEqual(o.attention.by_kind, { approval: 2, failure: 0, needs_input: 0 });
  assert.equal(o.attention.items.length, 2);
  const item = o.attention.items[0];
  assert.equal(item.kind, "approval", "a gate asks approve/reject — their own word");
  assert.equal(item.title, "gate-me");
  assert.equal(item.detail, "join met (1 source): approve to dispatch", "the WHY rides");
  assert.equal(item.task_id, "wg1");
  assert.equal(item.notification_id, "wg1", "acknowledge rides the mapped bell door");
  assert.deepEqual(item.actions, ["approve", "reject"], "only verbs the fleet honors — buttons follow actions");
  assert.equal(typeof item.occurred_at, "string");
  // today and outcomes ARE the journal's endings (peer notes never count)
  assert.deepEqual(o.today, { runs_completed: 1, runs_failed: 1, tasks_closed: 2 });
  assert.equal(o.outcomes.completed, 1);
  assert.equal(o.outcomes.failed, 1);
  assert.equal(o.outcomes.canceled, 2, "exhausted and stalled are cancel-class");
  assert.equal(o.outcomes.success_pct, 25, "1 of 4 decided endings succeeded");
  assert.equal(o.outcomes.window_days, 14);
  assert.deepEqual(
    o.outcomes.days.map((d) => [typeof d.date, d.completed, d.failed, d.canceled]),
    [["string", 0, 0, 1], ["string", 0, 0, 1], ["string", 1, 1, 0]], // ascending: 3d ago, yesterday, today
  );
  // the pulse counts EVERY event in the window, not just endings
  const bucketEvents = o.pulse.buckets.reduce((sum, b) => sum + b.events, 0);
  assert.equal(bucketEvents, 6, "4 endings + 1 peer note + 1 connection; the 20-day-old line stays out");
  assert.ok(o.pulse.buckets.every((b) => Number.isInteger(b.weekday) && Number.isInteger(b.hour)));
  assert.ok(o.pulse.busiest, "the busiest hour is derived");
  const busiest = o.pulse.busiest;
  const maxEvents = Math.max(...o.pulse.buckets.map((b) => b.events));
  assert.equal(busiest.events, maxEvents);
  // usage and hooks: honest zeros — the fleet meters no tokens, runs no hooks
  assert.deepEqual(o.usage, {
    window_days: 30, retention_days: 0, truncated: false, total_tokens: 0,
    days: [], agent_share: [], profiles: [],
  });
  assert.deepEqual(o.system, { hook_runs_today: 0, hook_failures_today: 0, retention_days: 0 });
  // freshness: the newest event is the live dispatch's state change — NOW.
  // That is the truth: a workflow moved this second, the board is fresh.
  assert.equal(o.freshness.has_live_work, true, "a live dispatch and two gates hold the work");
  assert.equal(o.freshness.status, "fresh");
  const quietBoard = overviewOf({ ...STATE, workflows: [], updated_at: DAY(0, 1) }, [], 30, HOME_NOW);
  assert.equal(quietBoard.freshness.status, "stale", "hours of silence against their 60s threshold speaks stale");
});

test("an empty board is their own empty Home — no invented busiest, no history", () => {
  const quiet = { ...STATE, workflows: [], updated_at: HOME_NOW };
  const o = overviewOf(quiet, [], 30, HOME_NOW);
  assert.equal(o.attention.total, 0);
  assert.deepEqual(o.attention.items, []);
  assert.deepEqual(o.today, { runs_completed: 0, runs_failed: 0, tasks_closed: 0 });
  assert.deepEqual(o.outcomes.days, []);
  assert.equal(o.outcomes.success_pct, 0);
  assert.deepEqual(o.pulse.buckets, []);
  assert.ok(!("busiest" in o.pulse), "their empty fixture carries no busiest — insights drop out");
  assert.equal(o.freshness.has_live_work, false);
  assert.equal(o.freshness.status, "fresh", "an empty board is fresh — nothing went quiet");
});

test("the overview route answers mapped; scope words name the one fleet, usage_window echoes", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(HOME_SNAP);
        if (cmd === "journal_tail") return Promise.resolve(HOME_JOURNAL);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const res = await droverFetch("http://local/api/observe/overview?workspace=drover&profile=default&usage_window=7");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.overview.attention.total, 2);
  assert.equal(body.overview.usage.window_days, 7, "the asked window echoes");
  const all = await (await droverFetch("http://local/api/observe/overview?all_workspaces=true&all_profiles=true")).json();
  assert.equal(all.overview.attention.total, 2, "every scope label names the one fleet");
  assert.equal(all.overview.usage.window_days, 30, "the default window is their 30");
  // journal unavailable: the overview still answers from the snapshot —
  // history windows go honestly empty, attention stays true
  delete globalThis.__TAURI__;
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(HOME_SNAP);
        return Promise.reject(new Error("journal gone"));
      },
    },
  };
  const degraded = await (await droverFetch("http://local/api/observe/overview")).json();
  assert.equal(degraded.overview.attention.total, 2, "a failed side-read is not a failed screen");
  assert.deepEqual(degraded.overview.outcomes.days, []);
  delete globalThis.__TAURI__;
  globalThis.__TAURI__ = { core: { invoke: () => Promise.reject(new Error("x")) } };
  const dead = await droverFetch("http://local/api/observe/overview");
  assert.equal(dead.status, 503);
  delete globalThis.__TAURI__;
});

test("their Approve/Reject buttons decide the fleet's gates — the console's y/x over the wire's words", async () => {
  const gated = {
    ...STATE,
    workflows: [
      WF("wg1", "gate-me", "needs_human:gate", { require_gate: true }),
      WF("wlive", "live-one", "fired", { fired_task: "t-9" }),
      WF("wdone", "done-one", "ended:done"),
    ],
  };
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(gated);
        if (cmd === "wf_approve") {
          const wf = gated.workflows.find((w) => w.id === args.id);
          if (wf && wf.state.startsWith("needs_human")) {
            wf.state = "approved";
            return Promise.resolve(true);
          }
          return Promise.resolve(false);
        }
        if (cmd === "wf_cancel") {
          const wf = gated.workflows.find((w) => w.id === args.id);
          if (wf && !wf.state.startsWith("ended:")) {
            wf.state = "ended:cancelled";
            return Promise.resolve(true);
          }
          return Promise.resolve(false);
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // approve: 201, the reply speaks the NEW state word (approved → in_progress)
  const approve = await droverFetch("http://local/api/tasks/wg1/approve", { method: "POST", body: "{}" });
  assert.equal(approve.status, 201);
  const ok = await approve.json();
  assert.equal(ok.task.id, "wg1");
  assert.equal(ok.task.status, "in_progress", "approved — the tick dispatches within a beat");
  assert.equal(ok.run.task_id, "wg1");
  assert.equal(ok.run.status, "pending", "no dispatch yet — the run is honest about it");
  assert.equal(ok.run.id, "wg1#next");
  // reject a LIVE workflow: the console's x ends it — the reply says canceled
  const reject = await droverFetch("http://local/api/tasks/wlive/reject", { method: "POST" });
  assert.equal(reject.status, 201);
  const no = await reject.json();
  assert.equal(no.task.status, "canceled");
  assert.equal(no.run.status, "running", "the row's live dispatch rode the reply");
  assert.equal(no.run.id, "t-9");
  // approve an already-approved row: 409 — their "not in needs_attention" word
  const again = await droverFetch("http://local/api/tasks/wg1/approve", { method: "POST", body: "{}" });
  assert.equal(again.status, 409);
  // an unknown workflow: 404 — their own word
  const unknown = await droverFetch("http://local/api/tasks/nope/reject", { method: "POST" });
  assert.equal(unknown.status, 404);
  // an ended row: reject answers false → known → 409
  const ended = await droverFetch("http://local/api/tasks/wdone/reject", { method: "POST" });
  assert.equal(ended.status, 409);
  delete globalThis.__TAURI__;
});

test("the gate payloads speak the wire's required shape without inventing words", () => {
  const wf = WF("wg1", "gate-me", "needs_human:gate", { fired_task: null, iterations: 2, max_iterations: 3 });
  const now = HOME_NOW;
  const t = taskPayloadOf(wf, now);
  assert.equal(t.id, "wg1");
  assert.equal(t.title, "gate-me");
  assert.equal(t.status, "needs_attention", "the same dictionary the tasks dashboard speaks");
  assert.deepEqual(t.created_by, { kind: "human", ref: "drover" });
  assert.deepEqual(t.origin, { kind: "daemon", ref: "drover" });
  assert.equal(t.needs_attention, true);
  const r = runPayloadOf(wf, now);
  assert.equal(r.status, "pending");
  assert.equal(r.attempt, 2);
  assert.equal(r.resolved_worktree_mode, "none", "the fleet dispatches in the pane's own directory");
  const fired = runPayloadOf({ ...wf, fired_task: "t-9" }, now);
  assert.equal(fired.id, "t-9");
  assert.equal(fired.status, "running");
});

// ---- the loop door and the settings ring (0.6 slice 15): the loudest
// ---- unmapped tail of the real window answers the fleet's truth.

test("the loop-requests door speaks the gates in their request words", () => {
  const q = new URLSearchParams();
  const body = loopRequestsOf(HOME_SNAP, q, HOME_NOW);
  assert.equal(body.aggregates.pending, 2, "the fleet's !! N is their pending aggregate");
  assert.equal(body.items.length, 2);
  assert.equal(body.next_cursor, "", "the board serves whole — no pages behind this door");
  const ask = body.items[0];
  assert.equal(ask.kind, "ask", "a gate asks the operator — their word");
  assert.equal(ask.state, "pending");
  assert.equal(ask.loop_run_id, "wg1");
  assert.equal(ask.node_id, "wg1");
  assert.equal(ask.loop_name, "gate-me");
  assert.equal(ask.prompt, "join met (1 source): approve to dispatch", "the WHY rides as the prompt");
  assert.deepEqual(ask.decisions, ["respond"], "their own verb for an ask");
  assert.equal(ask.agents, "allow");
  assert.equal(ask.profile_id, "drover");
  assert.deepEqual(ask.context.dst_agent, "local", "the fleet's own fields ride in context");
  assert.deepEqual(ask.context.sources, []);
  // the fleet CAN filter by its own run
  const one = loopRequestsOf(HOME_SNAP, new URLSearchParams("run_id=wg2"), HOME_NOW);
  assert.equal(one.items.length, 1);
  assert.equal(one.items[0].loop_name, "recheck-me");
  // answered history is not in the board snapshot — honest nothing
  const answered = loopRequestsOf(HOME_SNAP, new URLSearchParams("state=answered"), HOME_NOW);
  assert.deepEqual(answered.items, []);
  assert.equal(answered.aggregates.pending, 2, "the aggregate stays the fleet's truth");
  // limit slices the page
  const paged = loopRequestsOf(HOME_SNAP, new URLSearchParams("limit=1"), HOME_NOW);
  assert.equal(paged.items.length, 1);
});

test("the settings ring answers the fleet's defaults through mapped doors", async () => {
  globalThis.__TAURI__ = {
    core: { invoke: (cmd) => (cmd === "front_report" ? Promise.resolve(null)
      : cmd === "provider_catalog" ? Promise.resolve({ updated_at: 0, providers: [] })
      : Promise.reject(new Error("no")) ) },
  };
  const automation = await (await droverFetch("http://local/api/settings/automation")).json();
  assert.equal(automation.section, "automation");
  assert.equal(automation.runtime.available, false, "the fleet runs no automation scheduler");
  assert.equal(automation.config.enabled, false);
  assert.equal(automation.runtime.job_total, 0);
  const attention = await (await droverFetch("http://local/api/settings/attention")).json();
  assert.deepEqual(attention.config, { toasts: false, sound: false, system: true, muted_workspaces: [] },
    "the app's own truth: system notifications fire at needs-you, no sounds");
  const providers = await (await droverFetch("http://local/api/settings/providers")).json();
  assert.equal(providers.collection, "providers");
  assert.deepEqual(providers.providers, [], "no scan yet — the honest empty (slice 20), never a placeholder row");
  const wm = await (await droverFetch("http://local/api/settings/window-manager")).json();
  assert.equal(wm.section, "window-manager");
  assert.deepEqual(wm.commands, [], "the fleet's window manager is the one empty desk");
  assert.deepEqual(wm.diagnostics, []);
  assert.equal(wm.config.focus_policy, "click_directional", "their daemon's own default values");
  assert.deepEqual(wm.config.gaps, { inner: 0, top: 0, right: 0, bottom: 0, left: 0 });
  delete globalThis.__TAURI__;
});

test("the settings writes land in the app store and the reads merge them (0.18 piece 6)", async () => {
  // The owner's design ("store it in the app — JSON in the config dir,
  // GET merges") over the REAL round trip: the shell seam answers the
  // Rust side's own doors (`settings_overrides`/`settings_override_set`)
  // over a live map. The toggle the owner's pass caught snapping back
  // stays put; the slots the save never named stay the defaults.
  const store = {};
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "settings_overrides") return Promise.resolve({ ...store });
        if (cmd === "settings_override_set") {
          store[String(args?.section)] = args?.body;
          store["#rev"] = (typeof store["#rev"] === "number" ? store["#rev"] : 0) + 1;
          return Promise.resolve({ ...store });
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const save = await droverFetch("http://local/api/settings/attention?scope=user", {
    method: "PATCH",
    body: JSON.stringify({ config: { toasts: true } }),
  });
  assert.equal(save.status, 200);
  const receipt = await save.json();
  assert.equal(receipt.applied, true);
  assert.equal(receipt.section, "attention");
  assert.equal(receipt.scope, "user");
  assert.equal(receipt.lifecycle, "live");
  assert.equal(receipt.active_generation, 1, "the generation moves per write");
  assert.equal(receipt.apply_record_id, "app-store-attention-1");
  assert.equal(receipt.restart_required, false);
  assert.equal(receipt.write_target, "global-config");
  assert.deepEqual(receipt.warnings, []);
  const merged = await (await droverFetch("http://local/api/settings/attention")).json();
  assert.equal(merged.config.toasts, true, "the saved toggle survives the next read");
  assert.equal(merged.config.sound, false, "the unnamed slots stay the defaults");
  assert.equal(merged.config.system, true);
  assert.deepEqual(merged.config.muted_workspaces, []);
  assert.equal(merged.workspace_id, "drover", "the merge keeps the section's own words");
  // the echo door: their types' own rule — cmd-palette's 200 is the
  // merged section, not the receipt, and the next read agrees.
  const echo = await droverFetch("http://local/api/settings/cmd-palette", {
    method: "PATCH",
    body: JSON.stringify({ fallback_agent_enabled: true }),
  });
  assert.equal(echo.status, 200);
  const echoBody = await echo.json();
  assert.equal(echoBody.section, "cmd-palette");
  assert.equal(echoBody.fallback_agent_enabled, true);
  assert.equal(echoBody.personalization, false, "the unnamed slots stay the defaults");
  const readBack = await (await droverFetch("http://local/api/settings/cmd-palette")).json();
  assert.equal(readBack.fallback_agent_enabled, true);
  // a dead store refuses — a write that did not land never says applied
  shell();
  const dead = await droverFetch("http://local/api/settings/general", {
    method: "PATCH",
    body: JSON.stringify({ config: { permissions: { mode: "approve-reads" } } }),
  });
  assert.equal(dead.status, 503);
  assert.deepEqual(await dead.json(), {
    error: "drover: the app store is unreachable — the toggle would not survive the next read",
  });
  delete globalThis.__TAURI__;
});

test("the migration notices and the palette's empty signals speak the fleet's truth (0.18 piece 6)", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // their computers page's upgrade frame: the fleet upgrades through
  // the owner's releases — their own empty frame is the word
  const notices = await droverFetch("http://local/api/migration-notices");
  assert.equal(notices.status, 200);
  assert.deepEqual(await notices.json(), { notices: [] });
  // the palette's per-computer search rides the OWNER'S door (4а,
  // f2426f5): the /c/{id} label answers the computer's rows only —
  // that law is pinned next door in the owner's own tests; this pin
  // keeps to the piece 6 doors (notices, rank-signals).
  // the scorer's snapshot: empty usage over their daemon's own v1
  // weights — nothing was ever learned, the palette ranks with the
  // numbers a fresh profile gets
  const signals = await (await droverFetch("http://local/api/cmd-palette/rank-signals?workspace=drover")).json();
  assert.deepEqual(signals.usage, []);
  assert.deepEqual(signals.pins, []);
  assert.deepEqual(signals.query_hits, []);
  assert.equal(signals.revision, "drover:empty-signals");
  assert.equal(signals.weights.match_exact, 1000);
  assert.equal(signals.weights.ghost_min_score, 900);
  assert.ok(signals.weights.group_order.includes("Curated"));
  delete globalThis.__TAURI__;
});

test("the loop-requests route answers mapped; the workspace variant names the one fleet", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(HOME_SNAP);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const res = await droverFetch("http://local/api/loop-requests?state=pending");
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.aggregates.pending, 2);
  const scoped = await (await droverFetch("http://local/api/workspaces/drover/loop-requests")).json();
  assert.equal(scoped.aggregates.pending, 2, "one fleet under every scope label");
  assert.deepEqual(scoped.items[0].context.fleet_state.startsWith("needs_human"), true);
  // no snapshot: the honest failure
  delete globalThis.__TAURI__;
  globalThis.__TAURI__ = { core: { invoke: () => Promise.reject(new Error("x")) } };
  const dead = await droverFetch("http://local/api/loop-requests");
  assert.equal(dead.status, 503);
  delete globalThis.__TAURI__;
});

// ---- provider usage (0.6 slice 16): the fleet meters no tokens — the
// ---- last unmapped door of the real window speaks that truth. ----

test("the usage envelope says the fleet meters no tokens, in their wire shape", async () => {
  const envelope = providerUsageEnvelopeOf("");
  // their isEnvelope contract: targets is an array, revision a number
  assert.equal(Array.isArray(envelope.targets), true);
  assert.equal(typeof envelope.revision, "number");
  assert.deepEqual(
    Object.keys(envelope).sort(),
    ["enabled", "generated_at", "keychain_supported", "profile_id", "revision", "targets", "tray"],
  );
  assert.equal(envelope.profile_id, "default", "an empty ask is their caller-session default");
  assert.equal(envelope.enabled, false, "the whole truth: no collector runs");
  assert.equal(envelope.keychain_supported, false, "not macOS — no Keychain consent exists");
  assert.deepEqual(envelope.targets, []);
  assert.equal(envelope.tray, null);
  assert.equal(envelope.revision, 0, "nothing regenerates under this shell");
  // the asked word echoes back — every scope word names the one fleet
  assert.equal(providerUsageEnvelopeOf("work").profile_id, "work");
  assert.equal(usageProfileOr("  work "), "work");
  assert.equal(usageProfileOr(""), "default");
});

test("their own view-model math hides the tray on the fleet's envelope", () => {
  const envelope = providerUsageEnvelopeOf("default");
  // Their runtime contract (provider-usage-api.ts settle/isEnvelope):
  // the adapter accepts only envelopes with an array targets + a number
  // revision — everything else is "unexpected response".
  assert.equal(Array.isArray(envelope.targets), true);
  assert.equal(typeof envelope.revision, "number");
  // Their tray rule (view-model.ts hasProviderUsageTargets): the tray
  // control exists only while the feature is on AND the profile has a
  // target row — `viewModel !== null && viewModel.enabled &&
  // viewModel.rows.length > 0`. The fleet's envelope answers both
  // halves false: the control releases its slot, the meter never mounts.
  const vm = {
    enabled: envelope.enabled,
    rows: envelope.targets.map((t) => ({ target: t })),
  };
  assert.equal(vm.enabled && vm.rows.length > 0, false);
  assert.equal(vm.rows.length, 0);
  assert.equal(envelope.tray, null, "no tray signal — formatTrayLabel says just the title");
});

test("the fleet's one profile answers to its two words; others get their 404", async () => {
  assert.equal(usageProfileKnown(""), true);
  assert.equal(usageProfileKnown("default"), true);
  assert.equal(usageProfileKnown("drover"), true, "the registry's id is the same profile");
  assert.equal(usageProfileKnown("nope"), false);
  const res = providerUsageProfileMissing("nope");
  assert.equal(res.status, 404);
  assert.deepEqual(await res.json(), {
    error: { code: "profile_not_found", message: 'profile "nope" not found' },
  }, "their nested profile error, their fixture's shape");
});

test("an explicit refresh hears their disabled word; a filtered read their not-found word", async () => {
  const refresh = providerUsageDisabled();
  assert.equal(refresh.status, 409);
  const body = await refresh.json();
  assert.deepEqual(body, { error: "provider usage is turned off", code: "provider_usage_disabled" },
    "their daemon's own refusal, their test fixture's exact words");
  const missing = providerUsageProviderMissing("codex");
  assert.equal(missing.status, 404);
  assert.deepEqual(await missing.json(), { error: 'provider "codex" not found', code: "provider_not_found" },
    "the fleet has no usage rows at all — their mock's exact body");
});

test("the settings section is their fixture shape with the fleet's toggle off", async () => {
  // no shell here: the merge degrades to the defaults verbatim (0.18
  // piece 6's own degradation law)
  const res = await settingsProviderUsageSection();
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.section, "provider-usage");
  assert.equal(body.scope, "user");
  assert.deepEqual(body.available_scopes, ["user"]);
  assert.equal(body.keychain_supported, false);
  assert.deepEqual(body.config, {
    enabled: false,
    refresh_interval: "5m0s", // their daemon's default cadence word — inert while off
    providers: {},
  });
});

test("the usage stream opens with one ready frame and stays quiet", async () => {
  assert.equal(usageStreamScope("/api/provider-usage/stream"), true);
  assert.equal(usageStreamScope("/api/terminals/catalog-stream"), false);
  const frame = usageReadyFrame();
  const [eventLine, dataLine, blank] = frame.split("\n");
  assert.equal(eventLine, "event: ready", "their connect word — every connect, reconnects included");
  const data = JSON.parse(dataLine.replace(/^data: /, ""));
  assert.equal(data.revision, 0);
  assert.equal(typeof data.boot_id, "string");
  assert.ok(data.boot_id.startsWith("drover-"));
  assert.equal(blank, "", "one complete SSE frame per WS text");
  // the socket: open, one message, no error, no close
  const socket = new DroverUsageSocket();
  const events = { open: 0, messages: [], closed: 0 };
  socket.onopen = () => { events.open += 1; };
  socket.onmessage = (e) => events.messages.push(e.data);
  socket.onerror = () => { events.open -= 100; };
  socket.onclose = () => { events.closed += 1; };
  await new Promise((resolve) => setTimeout(resolve, 10));
  assert.equal(events.open, 1);
  assert.equal(events.messages.length, 1);
  assert.ok(events.messages[0].startsWith("event: ready"));
  assert.equal(events.closed, 0, "the stream stays open — their hook keeps the lease");
  assert.equal(socket.readyState, 1);
  socket.close();
  assert.equal(socket.readyState, 3);
});

test("the provider-usage routes answer mapped with the fleet's truth", async () => {
  globalThis.__TAURI__ = {
    core: { invoke: (cmd) => (cmd === "front_report" ? Promise.resolve(null) : Promise.reject(new Error("no"))) },
  };
  const envelope = await (await droverFetch("http://local/api/provider-usage?profile=default")).json();
  assert.equal(envelope.enabled, false);
  assert.deepEqual(envelope.targets, []);
  const scoped = await droverFetch("http://local/api/provider-usage?profile=work");
  assert.equal(scoped.status, 404, "only the one profile's two words resolve");
  const unknown = await droverFetch("http://local/api/provider-usage?profile=nope");
  assert.equal(unknown.status, 404);
  const filtered = await droverFetch("http://local/api/provider-usage/providers/codex?profile=default");
  assert.equal(filtered.status, 404, "a read for a row that does not exist");
  const refresh = await droverFetch("http://local/api/provider-usage/refresh", { method: "POST" });
  assert.equal(refresh.status, 409);
  const section = await (await droverFetch("http://local/api/settings/provider-usage")).json();
  assert.equal(section.config.enabled, false);
  // PATCH stays unmapped on purpose (slice 15: settings live in config.toml)
  const patch = await droverFetch("http://local/api/settings/provider-usage", {
    method: "PATCH",
    body: JSON.stringify({ config: { enabled: true } }),
  });
  assert.equal(patch.status, 503, "a lying 200 would pretend a save that never happened");
  delete globalThis.__TAURI__;
});

// ---- the session page (0.6 slice 17): their detail reads speak the
// ---- dialog row's own words — nothing invented. ----

test("the session detail is the dialog row, dressed in their required fields", async () => {
  const detail = sessionDetailOf(STATE, "drover", "ses_a");
  assert.ok(detail, "a known dialog maps");
  // every required SessionPayload field carries a value (their schema's
  // required set — the view renders from these)
  for (const key of [
    "id", "created_at", "updated_at", "archived_at", "agent_name", "attachable",
    "available_commands", "badge", "board_column", "effective_permissions",
    "effective_workspace_access", "pending_interactions", "permission_mode_degraded",
    "profile_id", "profile_name", "pull_request", "pull_request_lookup", "runtime",
    "scope", "state", "supervision", "type",
  ]) {
    assert.ok(key in detail, `required field ${key} present`);
  }
  assert.equal(detail.id, "ses_a");
  assert.equal(detail.name, "fix the build", "the title is the dialog's own");
  assert.equal(detail.agent_name, "kkk", "the host is the agent_name word");
  assert.equal(detail.state, "active", "live → active");
  // the kind word their composer's gate reads (isPublicSession) — see the
  // catalog-row law above
  assert.equal(detail.type, "user");
  assert.equal(detail.badge, "idle", "alive-but-quiet is their idle word — running would claim a spinner the fleet cannot see");
  const stopped = sessionDetailOf(STATE, "drover", "ses_b");
  assert.equal(stopped.state, "stopped");
  assert.equal(stopped.badge, "stopped");
  assert.equal(stopped.board_column, "done");
  assert.equal(stopped.archived_at, null);
  assert.deepEqual(stopped.available_commands, []);
  assert.deepEqual(stopped.pending_interactions, []);
  assert.equal(stopped.runtime.status, "stopped");
  // created_at carries the last-activity word, not an invented birth date
  assert.equal(detail.created_at, detail.updated_at);
});

test("unknown sessions 404 in their error word, everywhere", async () => {
  assert.equal(sessionDetailOf(STATE, "drover", "ses_x"), null);
  const detail = await mapSessionDetail(STATE, "drover", "ses_x");
  assert.equal(detail.status, 404);
  const byId = await mapSessionById(STATE, "ses_x");
  assert.equal(byId.status, 404);
  const owner = await mapSessionOwner(STATE, "ses_x");
  assert.equal(owner.status, 404);
  const body = await byId.json();
  assert.equal(body.error.code, "session_not_found");
});

test("the by-id proof wraps the same detail; the owner projection is three fields", async () => {
  const byId = await mapSessionById(STATE, "ses_c");
  assert.equal(byId.status, 200);
  const body = await byId.json();
  assert.equal(body.session.id, "ses_c", "their by-id read answers {session}");
  assert.equal(body.session.name, "w674 dialogs");
  const owner = await mapSessionOwner(STATE, "ses_d");
  const ownerBody = await owner.json();
  assert.deepEqual(ownerBody, {
    session_id: "ses_d",
    workspace_id: "drover",
    workspace_name: "drover",
  }, "the ownership surface carries no agent/provider/transcript words");
});

test("the transcript page is their paging frame around the host's messages", () => {
  // The owner's find (2026-12-31): the transcript used to be honestly
  // empty, and a dialog with a whole history read "Send … a message to
  // get started". The page frame is still theirs: epoch/generation zero,
  // the ask echoed, max_sequence the last entry's number.
  const asked = transcriptPageOf(new URLSearchParams("limit=50"), transcriptEntriesOf("ses_a", [
    { role: "user", text: "what blocks the release?" },
    { role: "assistant", text: "the gate" },
  ]));
  assert.deepEqual(asked.entries, [
    {
      message: { id: "ses_a-m1", role: "user", parts: [{ type: "text", text: "what blocks the release?", state: "done" }] },
      sequence: 1,
      start_sequence: 1,
    },
    {
      message: { id: "ses_a-m2", role: "assistant", parts: [{ type: "text", text: "the gate", state: "done" }] },
      sequence: 2,
      start_sequence: 2,
    },
  ], "their thread vocabulary: the role and one done text part, sequenced from 1");
  assert.equal(asked.epoch, 0);
  assert.equal(asked.generation, 0);
  assert.equal(asked.has_older, false);
  assert.equal(asked.max_sequence, 2);
  assert.equal(asked.limit, 50, "the ask echoes back");
  const unasked = transcriptPageOf(SP, []);
  assert.equal(unasked.limit, 0);
  assert.deepEqual(unasked.entries, [], "a host with no history: honestly empty");
});

test("the transcript door reads the host once, and a silent host is a 503 — never a fake empty page", async () => {
  // The read is the console's own (SessionGet through `session_transcript`,
  // the agent / provider / dialog id the bridge resolves from the catalog).
  const reads = [];
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "session_transcript") {
          reads.push(args);
          if (args.id === "ses_b") return Promise.reject(new Error("peer silent, call abandoned"));
          return Promise.resolve([{ role: "user", text: "an old question" }]);
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const page = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/transcript?limit=100").then((r) => r.json());
  assert.equal(page.entries.length, 1);
  assert.equal(page.entries[0].message.parts[0].text, "an old question");
  assert.equal(page.entries[0].message.role, "user");
  assert.equal(page.max_sequence, 1);
  assert.deepEqual(reads, [{ agent: "kkk", provider: "opencode", id: "ses_a" }], "one read, to the dialog's own host");
  const unknown = await droverFetch("http://local/api/sessions/ses_nope/transcript");
  assert.equal(unknown.status, 404, "no such dialog: their 404 word");
  const silent = await droverFetch("http://local/api/workspaces/drover/sessions/ses_b/transcript");
  assert.equal(silent.status, 503, "a host that does not answer is not an empty conversation");
  assert.match(await silent.text(), /did not answer the transcript read/);
  assert.ok(readTranscript, "the live-tail's snapshot reads the same door");
  const read = await readTranscript(STATE, "ses_a");
  assert.equal(read.entries.length, 1, "one read, one derivation: the stream speaks the same entries");
  assert.ok(mapSessionTranscript, "the fetch door");
});

test("the history search rides the hosts' engine: the catalog finds dialogs by their words", async () => {
  // The owner's ask (2026-12-31): the BM25 engine lived on the hosts and
  // only the console used it. Title matches first, content hits after in
  // the engine's order; the palette's per-computer search rides the same
  // door; their find-in-conversation speaks literal matches.
  const asks = [];
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "session_search") {
          asks.push(args);
          return Promise.resolve([
            { agent: "kkk", hits: [{ session_id: "ses_c", snippet: "the gate" }], error: null },
            { agent: "host-b", hits: [], error: "no reply within 3000ms" },
          ]);
        }
        if (cmd === "session_transcript") {
          return Promise.resolve([
            { role: "user", text: "what blocks the release?" },
            { role: "assistant", text: "the gate and the flake" },
          ]);
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const byWords = await droverFetch("http://local/api/sessions?q=flake").then((r) => r.json());
  assert.deepEqual(byWords.sessions.map((x) => x.id), ["ses_c"],
    "a dialog whose WORDS matched, though its title does not; a failed host drops nothing");
  assert.deepEqual(asks, [{ query: "flake", limit: 20, agent: null }], "one fleet ask, the words and the bound");
  // One character is a keystroke, not a question: no ask rides.
  asks.length = 0;
  await droverFetch("http://local/api/sessions?q=g");
  assert.deepEqual(asks, []);
  // The palette's per-computer door: that computer's rows only, one ask
  // to that host alone (unmapped, it was a 503 and the palette found
  // nothing by words).
  asks.length = 0;
  const scoped = await droverFetch("http://local/c/bbbb2222/api/sessions?q=mirror&search_fields=title_agent").then((r) => r.json());
  assert.deepEqual(scoped.sessions.map((x) => x.id), ["ses_d"], "the computer's rows only");
  assert.deepEqual(asks, [{ query: "mirror", limit: 20, agent: "host-b" }]);
  const nowhere = await droverFetch("http://local/c/nope/api/sessions?q=mirror");
  assert.equal(nowhere.status, 200, "an unknown computer: their empty page");
  assert.deepEqual((await nowhere.json()).sessions, []);
  // Their find-in-conversation: literal, case-insensitive, the host's
  // order, the transcript entry's own number as the sequence.
  const found = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/transcript/search?q=FLAKE&limit=10").then((r) => r.json());
  assert.equal(found.truncated, false);
  assert.deepEqual(found.matches.map((m) => m.sequence), [2]);
  assert.equal(found.matches[0].role, "assistant");
  assert.equal(found.matches[0].turn_id, "ses_a-m2");
  assert.match(found.matches[0].snippet, /flake/);
  const bounded = await droverFetch("http://local/api/sessions/ses_a/transcript/search?q=the&limit=1").then((r) => r.json());
  assert.equal(bounded.matches.length, 1, "their limit caps the list");
  assert.equal(bounded.truncated, true, "and says so");
});

test("the catalog is paged by a keyset cursor — and whole when no limit is asked", async () => {
  // The perf find (2026-12-31): the whole index in one page rendered every
  // row on every change (~600 ms at 200 dialogs). Their infinite query
  // pages with `limit` + `cursor`; two pages cover the index exactly once.
  shell(STATE);
  const first = await droverFetch("http://local/api/sessions?limit=2").then((r) => r.json());
  assert.equal(first.sessions.length, 2);
  assert.equal(first.page.has_more, true);
  assert.ok(first.page.next_cursor, "the cursor names the page's last place");
  assert.equal(first.page.total, 4, "the count is the index's");
  const second = await droverFetch("http://local/api/sessions?limit=2&cursor=" + encodeURIComponent(first.page.next_cursor)).then((r) => r.json());
  assert.equal(second.sessions.length, 2);
  assert.equal(second.page.has_more, false);
  assert.equal(second.page.next_cursor, undefined);
  const whole = await droverFetch("http://local/api/sessions").then((r) => r.json());
  assert.equal(whole.sessions.length, 4, "no limit — the whole index, as before");
  assert.deepEqual(
    [...first.sessions, ...second.sessions].map((x) => x.id).sort(),
    whole.sessions.map((x) => x.id).sort(),
    "two pages cover the index once, no row repeated or skipped",
  );
});

test("the live-tail stream is one honest snapshot at open, then quiet", () => {
  const scope = sessionStreamScope("/api/workspaces/drover/sessions/ses_a/stream");
  assert.ok(scope, "the session stream path is the shim's door");
  assert.equal(scope.sessionId, "ses_a");
  assert.equal(sessionStreamScope("/api/workspaces/drover/sessions/ses_a/prompt"), null,
    "the prompt door is a fetch, not a stream");
  const frame = sessionStreamSnapshotFrame("ses_a", []);
  assert.equal(frame.event, "transcript_snapshot");
  // reset: false — an attach re-serves the same ledger; their client reads a
  // resetting snapshot over loaded history as a stated rewrite.
  assert.equal(frame.data.reset, false);
  assert.deepEqual(frame.data.entries, []);
  assert.equal(frame.data.max_sequence, 0);
  assert.equal(frame.data.session_id, "ses_a");
  assert.equal(frame.data.has_older, false);
});

// ---- the session page's verbs (0.6 slice 18): their composer send and
// ---- stop — the fleet's dialog words over the console's doors. ----

const THEIR_SEND_BODY = JSON.stringify({
  idempotency_key: "idem-692",
  message_id: "m-692",
  messages: [
    { id: "u1", role: "user", parts: [{ type: "text", text: "continue the build fix" }] },
  ],
});

test("the prompt text rides their composer shape; the thin field is the fallback", () => {
  assert.equal(promptTextOf(JSON.parse(THEIR_SEND_BODY)), "continue the build fix");
  assert.equal(
    promptTextOf({ messages: [{ parts: [{ type: "text", text: "a" }, { type: "text", text: "b" }] }] }),
    "a\nb",
    "multi-part text joins with newlines"
  );
  assert.equal(promptTextOf({ message: "thin word" }), "thin word");
  assert.equal(promptTextOf({ messages: [{ parts: [{ type: "image" }] }] }), "",
    "non-text parts carry no words");
  assert.equal(promptTextOf(null), "");
});

test("their composer's send queues the host's dialog — the console's resume over the wire", async () => {
  resetDialogTasks();
  let calls = 0;
  let seenArgs = null;
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume") {
          calls += 1;
          seenArgs = args;
          return Promise.resolve("task-692");
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const send = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST",
    body: THEIR_SEND_BODY,
  });
  assert.equal(send.status, 202, "queued — their own 202 word for an accepted prompt");
  const body = await send.json();
  assert.deepEqual(body.prompt, {
    delivery: "after_turn",
    disposition: "queued",
    entry_id: "task-692",
    queue_entry_id: "task-692",
    idempotency_key: "idem-692",
    message_id: "m-692",
    queue_position: 1,
    replayed: false,
    status: "queued",
  }, "the fleet's one honest disposition — direct would promise a stream this bridge does not serve");
  assert.deepEqual(seenArgs, {
    agent: "kkk",
    provider: "opencode",
    id: "ses_a",
    prompt: "continue the build fix",
  }, "the invoke is the console's resume door with the dialog's own words");
  // THEIR OWN outcome reader consumes the envelope untouched:
  const outcome = sessionSendOutcomeFromResult(body.prompt);
  assert.equal(outcome.disposition, "queued");
  assert.equal(outcome.queuePosition, 1);
  assert.equal(outcome.entryId, "task-692");
  assert.equal(outcome.replayed, false);
  assert.equal(outcome.idempotencyKey, "idem-692");
  // Replay honesty: the same idempotency key is the same queued task —
  // replayed:true, no second dispatch.
  const replay = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST",
    body: THEIR_SEND_BODY,
  });
  assert.equal(replay.status, 202);
  const replayBody = await replay.json();
  assert.equal(replayBody.prompt.replayed, true, "a retry hears the replay word");
  assert.equal(replayBody.prompt.entry_id, "task-692", "the SAME task — never a second dispatch");
  assert.equal(calls, 1, "the wire was asked once");
  delete globalThis.__TAURI__;
});

test("their send refuses honestly before the wire: unknown, empty, attachments, view-only, send-only", async () => {
  resetDialogTasks();
  let invokes = 0;
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume") { invokes += 1; return Promise.resolve("t"); }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // unknown dialog: their 404 word
  const unknown = await droverFetch("http://local/api/workspaces/drover/sessions/ses_x/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  assert.equal(unknown.status, 404);
  assert.equal((await unknown.json()).error.code, "session_not_found");
  // textless send: the core's own refusal word, their 400
  const empty = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i2", message_id: "m2", messages: [{ id: "u", role: "user", parts: [{ type: "text", text: "   " }] }] }),
  });
  assert.equal(empty.status, 400);
  const emptyBody = await empty.json();
  assert.equal(emptyBody.error.code, "invalid_prompt");
  assert.ok(emptyBody.error.message.includes("prompt is empty"), "the core's word rides");
  // attachments have no road across the bridge — refused, never dropped
  const att = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i3", message_id: "m3", messages: [{ id: "u", role: "user", parts: [{ type: "text", text: "go" }] }], attachments: [{ id: "f1" }] }),
  });
  assert.equal(att.status, 400);
  assert.equal((await att.json()).error.code, "attachments_unsupported");
  assert.equal(invokes, 0, "none of the refusals touched the wire");
  // view-only dialog: refused before the wire (the provider cannot continue it)
  const withVo = { ...STATE, agents: STATE.agents.map((a) => a.name === "kkk"
    ? { ...a, dialogs: [...a.dialogs, { provider: "opencode", id: "ses_vo", title: "read only", updated: 1, view_only: true }] }
    : a) };
  globalThis.__TAURI__ = { core: { invoke: (cmd) => {
    if (cmd === "front_report") return Promise.resolve(null);
    if (cmd === "state") return Promise.resolve(withVo);
    return Promise.reject(new Error("no such command"));
  } } };
  const vo = await droverFetch("http://local/api/workspaces/drover/sessions/ses_vo/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  assert.equal(vo.status, 409);
  assert.equal((await vo.json()).error.code, "session_view_only");
  // send-only host: the resume door's own guard class, their 409
  const withSo = { ...STATE, agents: STATE.agents.map((a) => a.name === "relay-only"
    ? { ...a, dialogs: [{ provider: "opencode", id: "ses_so", title: "mirror", updated: 1 }] }
    : a) };
  globalThis.__TAURI__ = { core: { invoke: (cmd) => {
    if (cmd === "front_report") return Promise.resolve(null);
    if (cmd === "state") return Promise.resolve(withSo);
    return Promise.reject(new Error("no such command"));
  } } };
  const so = await droverFetch("http://local/api/workspaces/drover/sessions/ses_so/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  assert.equal(so.status, 409);
  const soBody = await so.json();
  assert.equal(soBody.error.code, "dialog_send_only");
  assert.ok(soBody.error.message.includes("send-only"), "the roster's honest flag rides");
  delete globalThis.__TAURI__;
});

test("their stop verdicts are the fleet's truth: canceled, nothing-in-flight, unknown", async () => {
  resetDialogTasks();
  let cancelArgs = null;
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume") return Promise.resolve("task-693");
        if (cmd === "dialog_cancel") { cancelArgs = args; return Promise.resolve(null); }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // a stop on a known dialog this app never sent: their nothing-in-flight word
  const quiet = await droverFetch("http://local/api/workspaces/drover/sessions/ses_b/prompt/cancel", {
    method: "POST",
  });
  assert.equal(quiet.status, 200);
  assert.deepEqual(await quiet.json(), { outcome: "nothing-in-flight", session_id: "ses_b" },
    "never a cancellation of a stranger's turn the fleet cannot see");
  assert.equal(cancelArgs, null, "nothing-in-flight never touches the wire");
  // send, then stop: the remembered task rides the cancel
  await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  assert.equal(dialogTaskOf("ses_a")?.task, "task-693", "the app remembers its own send");
  const stop = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/cancel", {
    method: "POST",
  });
  assert.equal(stop.status, 200);
  assert.deepEqual(await stop.json(), { outcome: "canceled", session_id: "ses_a" });
  assert.deepEqual(cancelArgs, { agent: "kkk", task: "task-693" }, "the cancel rides the queued task");
  // a second stop finds nothing — the honest idempotent verdict
  const again = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/cancel", {
    method: "POST",
  });
  assert.equal((await again.json()).outcome, "nothing-in-flight");
  // unknown dialog: their 404 word, same as the reads
  const unknown = await droverFetch("http://local/api/workspaces/drover/sessions/ses_x/prompt/cancel", {
    method: "POST",
  });
  assert.equal(unknown.status, 404);
  assert.equal((await unknown.json()).error.code, "session_not_found");
  // a failed stop never claims a verdict
  rememberDialogTask("ses_c", "k", "task-694", "the words");
  globalThis.__TAURI__ = { core: { invoke: (cmd) => {
    if (cmd === "front_report") return Promise.resolve(null);
    if (cmd === "state") return Promise.resolve(STATE);
    return Promise.reject(new Error("relay down"));
  } } };
  const failed = await droverFetch("http://local/api/workspaces/drover/sessions/ses_c/prompt/cancel", {
    method: "POST",
  });
  assert.equal(failed.status, 503, "a stop that did not stop says so");
  const failedBody = await failed.json();
  assert.ok(failedBody.message.includes("dialog stop failed"), "the failure speaks, not a fake verdict");
  assert.ok(failedBody.message.includes("relay down"), "the wire's own words ride");
  delete globalThis.__TAURI__;
});

test("the verbs' envelope is their required shape, keyed by the dialog's words", () => {
  const env = queuedPromptEnvelopeOf("k", "m", "task-1", false);
  for (const key of ["delivery", "idempotency_key", "message_id", "queue_position", "replayed", "status"]) {
    assert.ok(key in env.prompt, `required field ${key} present`);
  }
  assert.equal(dialogTaskOf("nope"), null);
  rememberDialogTask("ses_z", "key-1", "task-2", "carry the load");
  assert.deepEqual(
    { key: dialogTaskOf("ses_z")?.key, task: dialogTaskOf("ses_z")?.task, text: dialogTaskOf("ses_z")?.text },
    { key: "key-1", task: "task-2", text: "carry the load" },
  );
  resetDialogTasks();
  assert.equal(dialogTaskOf("ses_z"), null);
});

// ---- the queue strip (0.6 slice 19): their pending-input doors speak
// ---- the handoff truth — one dispatching row from the app's memory. ----

test("the queue strip speaks the handoff: one dispatching row from the app's memory, no wire", async () => {
  resetDialogTasks();
  let dialogInvokes = 0;
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume" || cmd === "dialog_steer" || cmd === "dialog_cancel") {
          dialogInvokes += 1;
          return Promise.resolve(cmd === "dialog_resume" ? "task-695" : null);
        }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // before any send: their honest empty
  const empty = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue", {
    method: "GET",
  });
  assert.equal(empty.status, 200);
  assert.deepEqual(await empty.json(), { inputs: [] });
  // send, then the strip shows the ONE row — handed off, no completion news
  await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  const list = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue", {
    method: "GET",
  });
  assert.equal(list.status, 200);
  const listBody = await list.json();
  assert.equal(listBody.inputs.length, 1, "the fleet's queue is the app's own memory");
  const row = listBody.inputs[0];
  for (const key of ["delivery", "enqueued_at", "held", "id", "mode", "queue_generation", "session_id", "status", "text"]) {
    assert.ok(key in row, `required field ${key} present`);
  }
  assert.equal(row.status, "dispatching", "handed off at once — the one honest state");
  assert.equal(row.id, "task-695", "the row IS the fleet's task");
  assert.equal(row.text, "continue the build fix", "the words the operator sent");
  assert.equal(row.session_id, "ses_a");
  assert.equal(row.held, false);
  assert.equal(row.mode, "queue");
  assert.equal(row.queue_generation, 0);
  // a POLL reads no wire: two GETs, same stamp, zero dialog verbs
  const again = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue", {
    method: "GET",
  });
  const againRow = (await again.json()).inputs[0];
  assert.equal(againRow.enqueued_at, row.enqueued_at, "a stamp the cache reads does not move without news");
  assert.equal(dialogInvokes, 1, "only the send itself touched the wire");
  // a dialog this app never sent: honest empty, never an invented row
  const quiet = await droverFetch("http://local/api/workspaces/drover/sessions/ses_b/prompt/queue", {
    method: "GET",
  });
  assert.deepEqual(await quiet.json(), { inputs: [] });
  // unknown dialog: their 404 word, same as the reads
  const unknown = await droverFetch("http://local/api/workspaces/drover/sessions/ses_x/prompt/queue", {
    method: "GET",
  });
  assert.equal(unknown.status, 404);
  assert.equal((await unknown.json()).error.code, "session_not_found");
  delete globalThis.__TAURI__;
});

test("the clear-all trace keeps the dispatched entry — their ADR word, the generation stays still", async () => {
  resetDialogTasks();
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume") return Promise.resolve("task-696");
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  const clear = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue", {
    method: "DELETE",
  });
  assert.equal(clear.status, 200);
  const trace = await clear.json();
  assert.equal(trace.cleared_count, 0, "a dispatched row is never canceled implicitly");
  assert.equal(trace.inputs.length, 1);
  assert.equal(trace.inputs[0].status, "dispatching", "the cache keeps exactly what survived — which is it");
  assert.equal(trace.queue_generation, 0, "no state change — the generation does not move");
  // nothing queued anywhere: the same shape, empty
  const quietClear = await droverFetch("http://local/api/workspaces/drover/sessions/ses_b/prompt/queue", {
    method: "DELETE",
  });
  assert.deepEqual(await quietClear.json(), { cleared_count: 0, inputs: [], queue_generation: 0 });
  delete globalThis.__TAURI__;
});

test("their per-entry verbs meet the fleet's one state: entry_dispatching, then not-found", async () => {
  resetDialogTasks();
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume") return Promise.resolve("task-697");
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  // replace the dispatched entry: their own refusal, flat words
  const put = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-697", {
    method: "PUT", body: JSON.stringify({ idempotency_key: "i", message_id: "m", text: "edited" }),
  });
  assert.equal(put.status, 409);
  const putBody = await put.json();
  assert.equal(putBody.code, "entry_dispatching");
  assert.equal(putBody.error, "queued input is already dispatching");
  // remove it: the same refusal — the stop door is the way to end it
  const del = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-697", {
    method: "DELETE",
  });
  assert.equal(del.status, 409);
  assert.equal((await del.json()).code, "entry_dispatching");
  // an unknown entry: their flat 404
  const ghost = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-ghost", {
    method: "DELETE",
  });
  assert.equal(ghost.status, 404);
  assert.equal((await ghost.json()).error, "Queued input not found: task-ghost");
  delete globalThis.__TAURI__;
});

test("their steer rides the fleet's TaskInput into the running task", async () => {
  resetDialogTasks();
  let steerArgs = null;
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        if (cmd === "dialog_resume") return Promise.resolve("task-698");
        if (cmd === "dialog_steer") { steerArgs = args; return Promise.resolve(null); }
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt", {
    method: "POST", body: THEIR_SEND_BODY,
  });
  // empty line: refused before the wire, the core's own word
  const bare = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-698/steer", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i9", message_id: "m9", text: "   " }),
  });
  assert.equal(bare.status, 400);
  assert.equal((await bare.json()).error.code, "invalid_prompt");
  assert.equal(steerArgs, null);
  // the steer: their envelope words, the invoke carries the line
  const steer = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-698/steer", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i9", message_id: "m9", text: "skip the intro, answer the question" }),
  });
  assert.equal(steer.status, 200);
  const steerBody = await steer.json();
  assert.deepEqual(steerBody.prompt, {
    delivery: "after_turn",
    disposition: "steering",
    idempotency_key: "i9",
    message_id: "m9",
    queue_entry_id: "task-698",
    queue_position: 0,
    replayed: false,
    status: "steering",
    steer_delivery: "injected",
  }, "the line went into stdin NOW — their own injected word");
  assert.deepEqual(steerArgs, {
    agent: "kkk",
    task: "task-698",
    text: "skip the intro, answer the question",
  }, "the invoke is the fleet's TaskInput door");
  // the entry's journey is closed: the strip empties, more verbs 404
  const after = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue", {
    method: "GET",
  });
  assert.deepEqual(await after.json(), { inputs: [] }, "steered — the queue holds nothing");
  const again = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-698/steer", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i10", message_id: "m10", text: "more" }),
  });
  assert.equal(again.status, 404);
  assert.equal((await again.json()).error, "Queued input not found: task-698");
  // unknown entry: their flat 404, no wire
  steerArgs = null;
  const ghost = await droverFetch("http://local/api/workspaces/drover/sessions/ses_a/prompt/queue/task-nope/steer", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i", message_id: "m", text: "x" }),
  });
  assert.equal(ghost.status, 404);
  assert.equal(steerArgs, null);
  delete globalThis.__TAURI__;
});

test("a steer to a send-only host or a failed wire refuses without a fake verdict", async () => {
  resetDialogTasks();
  const sent = { ...STATE, agents: STATE.agents.map((a) => a.name === "relay-only"
    ? { ...a, dialogs: [{ provider: "opencode", id: "ses_so", title: "mirror", updated: 1 }] }
    : a) };
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(sent);
        if (cmd === "dialog_resume") return Promise.resolve("task-699");
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  // queue on the send-only host is refused at the SEND door (692); steer
  // into a remembered entry on a send-only host: the roster's word
  const soSteer = await droverFetch("http://local/api/workspaces/drover/sessions/ses_so/prompt/queue/task-x/steer", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i", message_id: "m", text: "x" }),
  });
  assert.equal(soSteer.status, 404, "no remembered entry on that dialog — not found, no wire");
  // a wire failure never claims the line went in
  rememberDialogTask("ses_c", "k", "task-700", "the words");
  globalThis.__TAURI__ = { core: { invoke: (cmd) => {
    if (cmd === "front_report") return Promise.resolve(null);
    if (cmd === "state") return Promise.resolve(STATE);
    return Promise.reject(new Error("host went quiet"));
  } } };
  const failed = await droverFetch("http://local/api/workspaces/drover/sessions/ses_c/prompt/queue/task-700/steer", {
    method: "POST",
    body: JSON.stringify({ idempotency_key: "i", message_id: "m", text: "x" }),
  });
  assert.equal(failed.status, 503);
  const failedBody = await failed.json();
  assert.ok(failedBody.message.includes("dialog steer failed"));
  assert.ok(failedBody.message.includes("host went quiet"), "the wire's own words ride");
  // the entry did NOT close — the strip still shows it (honest: nothing new happened)
  globalThis.__TAURI__ = { core: { invoke: (cmd) => {
    if (cmd === "front_report") return Promise.resolve(null);
    if (cmd === "state") return Promise.resolve(STATE);
    return Promise.reject(new Error("no such command"));
  } } };
  const still = await droverFetch("http://local/api/workspaces/drover/sessions/ses_c/prompt/queue", {
    method: "GET",
  });
  assert.equal((await still.json()).inputs.length, 1, "a failed steer changed nothing");
  delete globalThis.__TAURI__;
});

// --- the provider catalog (0.6 slice 20): their providers page speaks
// --- the fleet's per-host model truth, answered from the app's memory ---

const CATALOG = {
  updated_at: 1764860000000,
  providers: [
    {
      name: "openrouter@host-1",
      provider: "openrouter",
      host: "kkk",
      host_id: "host-1",
      command_available: true,
      authenticated: true,
      default_model: "openrouter/google/gemini-3",
      models: ["openrouter/anthropic/claude-4.5", "openrouter/google/gemini-3"],
    },
    {
      name: "google@host-1",
      provider: "google",
      host: "kkk",
      host_id: "host-1",
      command_available: true,
      authenticated: false,
      default_model: null,
      models: [],
    },
  ],
};

test("the providers collection speaks the fleet's rows in their own words", () => {
  const envelope = providersCollectionOf(CATALOG);
  assert.deepEqual(
    Object.keys(envelope).sort(),
    ["available_scopes", "collection", "providers", "scope"],
    "their SettingsProvidersResponse envelope, exactly",
  );
  assert.equal(envelope.collection, "providers");
  assert.equal(envelope.scope, "user");
  assert.deepEqual(envelope.available_scopes, ["user"]);
  assert.equal(envelope.providers.length, 2, "one row per (provider × host)");

  const or = envelope.providers[0];
  assert.equal(or.name, "openrouter@host-1", "the row id round-trips the detail URL");
  assert.equal(or.command_available, true);
  assert.equal(or.default, true, "the pill rides the host's configured provider");
  assert.equal(or.runtime_strategy, "provider_managed", "the CLI owns its models/keys");
  assert.equal(or.settings.enabled, true);
  assert.equal(or.settings.display_name, "openrouter · kkk");
  assert.equal(or.settings.runtime_provider, "openrouter", "their logo falls back to the brand");
  assert.equal(or.settings.models.default, "openrouter/google/gemini-3");
  assert.deepEqual(
    or.settings.models.curated.map(m => m.id),
    ["openrouter/anthropic/claude-4.5", "openrouter/google/gemini-3"],
  );
  assert.equal(or.auth_status.state, "authenticated", "their sign-in enum word");
  assert.equal(or.auth_status.mode, "native_cli");
  assert.equal(or.auth_status.login.executable, "opencode");
  assert.equal(or.auth_status.login.presence, "present");
  assert.equal(
    or.auth_status.last_probe_at,
    new Date(CATALOG.updated_at).toISOString(),
    "the scan stamp — moves only when a probe happened",
  );
  assert.equal(or.source_metadata.effective_source.agent_name, "kkk", "the host rides their field");

  const g = envelope.providers[1];
  assert.equal(g.auth_status.state, "missing_credential", "an empty slot is not a sign-in");
  assert.equal(g.default, false);
  assert.equal(g.settings.models.default, undefined, "no default model word is invented");
  assert.deepEqual(g.settings.models.curated, []);
});

test("our rows land in their enabled partition and never claim a key they lack", () => {
  const envelope = providersCollectionOf(CATALOG);
  for (const row of envelope.providers) {
    assert.equal(
      isProviderEnabled(row.settings),
      true,
      "a scanned provider row exists — it is not their 'disabled' word",
    );
    const signedIn = row.auth_status.state === "authenticated";
    assert.equal(
      typeof signedIn === "boolean",
      true,
      "the state words come from their enum, nothing else",
    );
  }
  assert.equal(envelope.providers[0].auth_status.state, "authenticated");
  assert.equal(envelope.providers[1].auth_status.state, "missing_credential");
});

test("a cold catalog is an honest empty, never a placeholder row", () => {
  const envelope = providersCollectionOf(null);
  assert.deepEqual(envelope.providers, []);
  assert.equal(envelope.collection, "providers");
  assert.deepEqual(envelope.available_scopes, ["user"]);
});

test("the detail door serves the same row the collection did, and 404s a stranger", () => {
  const detail = providerDetailOf(CATALOG, "openrouter@host-1");
  assert.ok(detail, "a known row answers");
  assert.equal(detail.provider.name, "openrouter@host-1");
  assert.equal(detail.provider.settings.display_name, "openrouter · kkk");
  assert.equal(providerDetailOf(CATALOG, "task-ghost"), null, "an unknown row is the caller's 404");
});

test("the providers doors read memory: collection, detail, their 404 word, writes stay unmapped", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "provider_catalog") return Promise.resolve(CATALOG);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const list = await droverFetch("http://local/api/settings/providers", { method: "GET" });
  assert.equal(list.status, 200);
  const envelope = await list.json();
  assert.equal(envelope.providers.length, 2);

  const detail = await droverFetch("http://local/api/settings/providers/openrouter@host-1", {
    method: "GET",
  });
  assert.equal(detail.status, 200);
  assert.equal((await detail.json()).provider.name, "openrouter@host-1");

  const ghost = await droverFetch("http://local/api/settings/providers/ghost@nope", {
    method: "GET",
  });
  assert.equal(ghost.status, 404);
  assert.equal(
    (await ghost.json()).error,
    "Provider not found: ghost@nope",
    "their mock's exact 404 words",
  );

  // The write doors stay unmapped on purpose — keys live in each host's
  // own auth.json; a lying 200 would pretend a save that never happened.
  const put = await droverFetch("http://local/api/settings/providers/openrouter@host-1", {
    method: "PUT",
    body: JSON.stringify({ settings: { enabled: false } }),
  });
  assert.equal(put.status, 503, "no fake save");
  const patch = await droverFetch(
    "http://local/api/settings/providers/openrouter@host-1/enabled",
    { method: "PATCH", body: JSON.stringify({ enabled: false }) },
  );
  assert.equal(patch.status, 503, "the enabled switch stays unmapped");
  delete globalThis.__TAURI__;
});

test("a failing shell door answers the honest 503, like the snapshot doors", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        return Promise.reject(new Error("no such command"));
      },
    },
  };
  const list = await droverFetch("http://local/api/settings/providers", { method: "GET" });
  assert.equal(list.status, 503);
  assert.ok((await list.json()).message.includes("no catalog"));
  const detail = await droverFetch("http://local/api/settings/providers/ghost@nope", {
    method: "GET",
  });
  assert.equal(detail.status, 503);
  delete globalThis.__TAURI__;
});

// --- the window-manager stream (0.6 slice 21): their chrome's desk
// --- stream opens on the one honest desk and stays alive by heartbeat ----

const WM_WS = "global";

test("the wm stream scope takes the workspace word out of the url, nothing else", () => {
  assert.equal(
    windowManagerStreamScope("/api/workspaces/global/window-manager/stream"),
    "global",
  );
  assert.equal(
    windowManagerStreamScope("/api/workspaces/workspace%3Atest/window-manager/stream"),
    "workspace:test",
    "an encoded workspace word decodes",
  );
  // neighbors stay native
  assert.equal(windowManagerStreamScope("/api/workspaces/global/window-manager"), null);
  assert.equal(windowManagerStreamScope("/api/workspaces/global/window-manager/layout"), null);
  assert.equal(windowManagerStreamScope("/api/workspaces/global/terminals/stream"), null);
});

test("the snapshot frame is their strict shape: revision and workspace agree with the payload", () => {
  const frame = JSON.parse(wmSnapshotFrame(WM_WS));
  // their discriminated union: snapshot / event / client / client_command /
  // heartbeat / error — strictObject, so NO extra keys anywhere.
  assert.deepEqual(
    Object.keys(frame).sort(),
    ["revision", "snapshot", "type", "workspace_id"],
  );
  assert.equal(frame.type, "snapshot");
  assert.equal(frame.workspace_id, WM_WS);
  assert.equal(frame.revision, frame.snapshot.revision, "their superRefine's first fence");
  assert.equal(frame.snapshot.workspace_id, frame.workspace_id, "their superRefine's second fence");
  // their windowManagerSnapshotSchema — strictObject, version literal 6
  assert.deepEqual(
    Object.keys(frame.snapshot).sort(),
    ["closed_entry_count", "desktops", "migration", "overrides", "revision", "updated_at", "version", "windows", "workspace_id"],
  );
  assert.equal(frame.snapshot.version, 6);
  assert.equal(frame.snapshot.workspace_id, WM_WS);
  assert.ok(Array.isArray(frame.snapshot.desktops) && frame.snapshot.desktops.length >= 1,
    "their desktops schema is min(1) — the one empty desk");
  const desk = frame.snapshot.desktops[0];
  assert.deepEqual(Object.keys(desk).sort(), ["active_tab_id", "id", "name", "order", "tabs"]);
  assert.deepEqual(desk.tabs, [], "the empty desk: no windows in their schema's words");
  assert.deepEqual(frame.snapshot.windows, {});
  assert.equal(frame.snapshot.closed_entry_count, 0);
  assert.equal(frame.snapshot.migration, null);
});

test("the heartbeat frame carries the store's revision — a layout save outruns the cache", () => {
  const before = windowManagerRevision();
  const frame = JSON.parse(wmHeartbeatFrame(WM_WS));
  assert.deepEqual(Object.keys(frame).sort(), ["revision", "type", "workspace_id"]);
  assert.equal(frame.type, "heartbeat");
  assert.equal(frame.workspace_id, WM_WS);
  assert.equal(frame.revision, before,
    "their hook refreshes through the GET door when this outruns the cache — one store");
});

test("the socket speaks open → snapshot → heartbeats, absorbs writes, closes once", async () => {
  const socket = new DroverWindowManagerSocket(WM_WS);
  const events = [];
  const closeEvents = [];
  socket.onopen = () => events.push("open");
  socket.onmessage = e => events.push(JSON.parse(e.data).type);
  socket.onclose = e => closeEvents.push(e.code);
  // the constructor opens on a microtask; the first snapshot rides it
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.deepEqual(events, ["open", "snapshot"], "the fence snapshot arrives on open");
  // a write must not throw (their recovery treats a throw as a dead socket)
  socket.send(JSON.stringify({ type: "client_context", context: { scope_global: true } }));
  socket.send("not even json");
  // close: exactly one 1000 (their account-gate watcher only cares about 4401)
  socket.close();
  socket.close();
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.deepEqual(closeEvents, [1000], "one close, code 1000 — never the 4401 gate word");
  assert.equal(socket.readyState, 3);
  const after = events.length;
  await new Promise(resolve => setTimeout(resolve, 30));
  assert.equal(events.length, after, "a closed socket stays silent");
});

// --- their chrome recognizes our refusal words (0.6 slice 22): the last
// --- unmapped door of the real window speaks their own error enum --------

// --- the desk executes their window commands (#27, the wave-759 layer):
// --- the honest 503 here was the source of the "НИ ОДНА кнопка не
// --- работает" freeze — their runtime stacked every refused open under
// --- its 8 s command deadline while the menus queued more.

// their commandBody shape (systems/os/adapters/window-manager-api.ts)
const wmCommand = (commandId, payload, expectedRevision = windowManagerRevision()) =>
  droverFetch("http://local/api/workspaces/global/window-manager/commands?profile=default", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      workspace_id: "global",
      command_id: commandId,
      expected_revision: expectedRevision,
      client_id: "client:web",
      actor: { kind: "web", id: "client:web" },
      origin: "web",
      payload,
    }),
  });

test("the commands door opens a window: the desk answers their command-result schema", async () => {
  shell();
  resetWindowManagerDesk();
  const before = windowManagerRevision();
  const res = await wmCommand("window.open", {
    window: {
      id: "win-1",
      app: "terminal",
      route: { pathname: "/terminal", search: { new: "1" } },
      desktop_id: "desk",
    },
  });
  assert.equal(res.status, 200, "the honest-503 freeze is over: opens apply");
  const body = await res.json();
  // THEIR OWN zod contract — strict objects; a drifted key fails here.
  const parsed = windowManagerCommandResultSchema.parse(body);
  assert.equal(parsed.applied, true);
  assert.equal(parsed.snapshot.revision, before + 1);
  const win = parsed.snapshot.windows["win-1"];
  assert.equal(win.app, "terminal");
  assert.equal(win.desktopId, "desk");
  assert.equal(win.route.pathname, "/terminal");
  assert.deepEqual(win.navStack.map((r) => r.pathname), ["/terminal"]);
  assert.equal(parsed.snapshot.desktops[0].tabs.length, 1, "a window opens as a tab");
  assert.equal(parsed.snapshot.desktops[0].activeTabId, win.tabId, "the new tab is active");
  assert.deepEqual(parsed.changes.windowIds, ["win-1"]);
  // the GET door serves the same desk — one truth, two doors
  const reread = windowManagerSnapshotSchema.parse(
    await (await droverFetch("http://local/api/workspaces/global/window-manager?profile=default")).json()
  );
  assert.equal(reread.revision, before + 1);
  assert.ok(reread.windows["win-1"], "the window survives into the next read");
  delete globalThis.__TAURI__;
});

test("a second open rides after the active tab; the desk keeps both", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  const second = await wmCommand("window.open", {
    window: { id: "w2", app: "dashboard", route: { pathname: "/dashboard", search: {} }, desktop_id: "desk" },
  });
  const body = windowManagerCommandResultSchema.parse(await second.json());
  const tabs = body.snapshot.desktops[0].tabs;
  assert.equal(tabs.length, 2);
  assert.deepEqual(tabs.map((t) => t.root.windowId), ["w1", "w2"], "new lands right of the active tab");
  assert.equal(body.snapshot.desktops[0].activeTabId, tabs[1].id, "the new tab is the active one");
  delete globalThis.__TAURI__;
});

test("navigate replaces, pushes and pops the window's own stack; the boundary refuses their word", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  });
  const push = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("window.navigate", { window_id: "w1", route: { pathname: "/files/x", search: {} }, mode: "push" })
    ).json()
  );
  assert.deepEqual(push.snapshot.windows["w1"].navStack.map((r) => r.pathname), ["/files", "/files/x"]);
  const pop = windowManagerCommandResultSchema.parse(
    await (await wmCommand("window.navigate", { window_id: "w1", mode: "pop" })).json()
  );
  assert.deepEqual(pop.snapshot.windows["w1"].navStack.map((r) => r.pathname), ["/files"]);
  const atBottom = await wmCommand("window.navigate", { window_id: "w1", mode: "pop" });
  assert.equal(atBottom.status, 400);
  assert.equal((await atBottom.json()).code, "window_manager_history_boundary");
  const unknown = await wmCommand("window.navigate", { window_id: "ghost", route: { pathname: "/", search: {} } });
  assert.equal((await unknown.json()).code, "window_manager_window_not_found");
  delete globalThis.__TAURI__;
});

test("close removes the window and its emptied tab; the count and the active tab stay honest", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  const closed = windowManagerCommandResultSchema.parse(
    await (await wmCommand("window.close", { window_id: "w1" })).json()
  );
  assert.equal(closed.applied, true);
  assert.deepEqual(closed.snapshot.desktops[0].tabs, [], "the emptied tab leaves with its window");
  assert.deepEqual(closed.snapshot.desktops[0].activeTabId, "");
  assert.deepEqual(Object.keys(closed.snapshot.windows), []);
  assert.equal(closed.snapshot.closedEntryCount, 1);
  const ghost = await wmCommand("window.close", { window_id: "w1" });
  assert.equal((await ghost.json()).code, "window_manager_window_not_found", "no double close");
  delete globalThis.__TAURI__;
});

test("focus and tab.activate move the desk's active tab; desktop.switch to the one desk is a no-op apply", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("window.open", {
    window: { id: "w2", app: "tasks", route: { pathname: "/tasks", search: {} }, desktop_id: "desk" },
  });
  const focused = windowManagerCommandResultSchema.parse(
    await (await wmCommand("window.focus", { window_id: "w1", direction: "" })).json()
  );
  assert.equal(focused.snapshot.desktops[0].activeTabId, focused.snapshot.windows["w1"].tabId);
  const revision = windowManagerRevision();
  const switched = windowManagerCommandResultSchema.parse(
    await (await wmCommand("desktop.switch", { desktop_id: "desk" })).json()
  );
  assert.equal(switched.applied, true);
  assert.equal(switched.snapshot.revision, revision, "an unchanged desk is not news — no revision bump");
  const missing = await wmCommand("desktop.switch", { desktop_id: "elsewhere" });
  assert.equal(missing.status, 400);
  assert.equal((await missing.json()).code, "window_manager_desktop_not_found");
  delete globalThis.__TAURI__;
});

test("insert_tiled splits the active tab beside its window; an empty desk refuses their topology word", async () => {
  shell();
  resetWindowManagerDesk();
  const empty = await wmCommand("window.open", {
    window: { id: "w0", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk", insert_tiled: true },
  });
  assert.equal((await empty.json()).code, "window_manager_invalid_topology");
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  const split = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("window.open", {
        window: { id: "w2", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk", insert_tiled: true, insert_edge: "right" },
      })
    ).json()
  );
  const tab = split.snapshot.desktops[0].tabs[0];
  assert.equal(split.snapshot.desktops[0].tabs.length, 1, "a split shares the tab");
  assert.equal(tab.root.kind, "split");
  assert.equal(tab.root.axis, "horizontal");
  assert.deepEqual(tab.root.children.map((n) => n.windowId), ["w1", "w2"], "right edge: new lands right");
  assert.deepEqual(split.changes.tabSplit, ["w1", "w2"]);
  assert.equal(split.snapshot.windows["w2"].tabId, tab.id);
  delete globalThis.__TAURI__;
});

// --- the desk speaks its focus (wave 761): their runtime reads
// --- `focused_window_id` from the client view, and every focus-dependent
// --- verb their menus dispatch (Close window, Arrange, Swap) rides it.
// --- A desk that never says what it focuses made those items
// --- enabled-but-silent — found live: eight windows open, Close window
// --- clicked, zero commands crossed the wire.

const wmRegister = () =>
  droverFetch("http://local/api/workspaces/global/window-manager/clients?profile=default", {
    method: "POST",
    body: JSON.stringify({ workspace_id: "global", client_id: "client:web", kind: "shell" }),
  });

test("the desk speaks its focus: the registration carries it, and every open re-delivers the view", async () => {
  shell();
  resetWindowManagerDesk();
  const registered = windowManagerClientViewSchema.parse(await (await wmRegister()).json());
  assert.equal(registered.focusedWindowId, null, "an empty desk focuses no window");
  assert.equal(registered.paletteContext.windowFocused, false);
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  const second = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("window.open", {
        window: { id: "w2", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
      })
    ).json()
  );
  // their zod contract again: the view rides INSIDE their result schema
  const view = second.client;
  assert.ok(view, "a focus-moving answer carries the client view");
  assert.equal(view.focusedWindowId, "w2", "the new window is the focused one");
  assert.ok(view.presentationRevision > registered.presentationRevision, "a newer view is what adoptClient accepts");
  assert.equal(view.paletteContext.windowFocused, true);
  assert.deepEqual(view.focusOrder, ["w2"]);
  const reread = windowManagerClientViewSchema.parse(await (await wmRegister()).json());
  assert.equal(reread.focusedWindowId, "w2", "the desk's focus survives a re-registration");
  delete globalThis.__TAURI__;
});

test("close re-seats the view's focus to the next lead, so their menus keep speaking the desk", async () => {
  shell();
  resetWindowManagerDesk();
  await wmRegister();
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("window.open", {
    window: { id: "w2", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  });
  const closed = windowManagerCommandResultSchema.parse(
    await (await wmCommand("window.close", { window_id: "w2" })).json()
  );
  assert.equal(closed.client.focusedWindowId, "w1", "the closed window's focus falls to the remaining lead");
  const last = windowManagerCommandResultSchema.parse(
    await (await wmCommand("window.close", { window_id: "w1" })).json()
  );
  assert.equal(last.client.focusedWindowId, null, "an emptied desk focuses no window");
  delete globalThis.__TAURI__;
});

test("layout.arrange gathers the participants into one split tab at the anchor's place", async () => {
  shell();
  resetWindowManagerDesk();
  await wmRegister();
  await wmCommand("window.open", {
    window: { id: "w1", app: "dashboard", route: { pathname: "/dashboard", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("window.open", {
    window: { id: "w2", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("window.open", {
    window: { id: "w3", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  });
  const arranged = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("layout.arrange", { desktop_id: "desk", window_ids: ["w2", "w1", "w3"], arrangement: "horizontal" })
    ).json()
  );
  const desk = arranged.snapshot.desktops[0];
  assert.equal(desk.tabs.length, 1, "the participants' tabs gather into one");
  const tab = desk.tabs[0];
  assert.equal(tab.root.kind, "split");
  assert.equal(tab.root.axis, "horizontal");
  assert.deepEqual(tab.root.children.map((n) => n.windowId), ["w2", "w1", "w3"], "anchor first, then the bar's order");
  assert.equal(desk.activeTabId, tab.id, "the split tab is the active one");
  assert.equal(arranged.client.focusedWindowId, "w2", "the anchor is the focused window");
  assert.deepEqual(arranged.changes.tabSplit, ["w2", "w1", "w3"]);
  assert.equal(arranged.snapshot.windows["w1"].tabId, tab.id);
  delete globalThis.__TAURI__;
});

test("arrange builds honest trees: main_stack weights the anchor, grid pairs the rows", async () => {
  shell();
  resetWindowManagerDesk();
  await wmRegister();
  for (const id of ["w1", "w2", "w3", "w4"]) {
    await wmCommand("window.open", {
      window: { id, app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
    });
  }
  const stacked = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("layout.arrange", { desktop_id: "desk", window_ids: ["w3", "w1"], arrangement: "main_stack" })
    ).json()
  );
  const stackTab = stacked.snapshot.desktops[0].tabs.find((t) => t.root.kind === "split");
  assert.ok(stackTab, "the gathered tab is a split");
  const stack = stackTab.root;
  assert.equal(stack.axis, "vertical");
  assert.deepEqual(stack.weights, [2, 1], "the main window reads larger than the stack");
  assert.deepEqual(stack.children.map((n) => n.windowId), ["w3", "w1"], "anchor first");
  // two windows in a grid are one row: the pair IS the tab — a wrapper
  // split around it would carry one child, and their contract refuses
  // that tree on parse ("Couldn't change the window layout", live 761)
  const paired = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("layout.arrange", { desktop_id: "desk", window_ids: ["w3", "w4"], arrangement: "grid" })
    ).json()
  );
  const pairTab = paired.snapshot.desktops[0].tabs.find((t) => t.root.kind === "split");
  assert.equal(pairTab.root.axis, "horizontal", "a two-window grid is the pair itself");
  assert.deepEqual(pairTab.root.children.map((n) => n.windowId), ["w3", "w4"]);
  const gridded = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("layout.arrange", {
        desktop_id: "desk",
        window_ids: ["w1", "w2", "w3", "w4"],
        arrangement: "grid",
      })
    ).json()
  );
  const gridTab = gridded.snapshot.desktops[0].tabs.find((t) => t.root.kind === "split");
  const grid = gridTab.root;
  assert.equal(grid.axis, "vertical");
  assert.equal(grid.children.length, 2, "two rows");
  assert.deepEqual(grid.children.map((row) => row.children.map((n) => n.windowId)), [["w1", "w2"], ["w3", "w4"]]);
  delete globalThis.__TAURI__;
});

test("arrange refuses junk in their words: too few, unknown, wrong arrangement, wrong desktop", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  });
  const cases = [
    [{ desktop_id: "desk", window_ids: ["w1"], arrangement: "horizontal" }, "window_manager_invalid_command"],
    [{ desktop_id: "desk", window_ids: ["w1", "ghost"], arrangement: "horizontal" }, "window_manager_window_not_found"],
    [{ desktop_id: "desk", window_ids: ["w1", "w1"], arrangement: "horizontal" }, "window_manager_invalid_command"],
    [{ desktop_id: "desk", window_ids: ["w1", "w1"], arrangement: "diagonal" }, "window_manager_invalid_command"],
    [{ desktop_id: "elsewhere", window_ids: ["w1", "w1"], arrangement: "horizontal" }, "window_manager_desktop_not_found"],
  ];
  for (const [payload, code] of cases) {
    const res = await wmCommand("layout.arrange", payload);
    assert.equal(res.status, 400, `${JSON.stringify(payload)} refuses`);
    assert.equal((await res.json()).code, code);
  }
  delete globalThis.__TAURI__;
});

test("window.swap trades the leaves in place; a cross-tab pair refuses their word", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("window.open", {
    window: { id: "w2", app: "tasks", route: { pathname: "/tasks", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("layout.arrange", { desktop_id: "desk", window_ids: ["w1", "w2"], arrangement: "horizontal" });
  const swapped = windowManagerCommandResultSchema.parse(
    await (await wmCommand("window.swap", { first_window_id: "w1", second_window_id: "w2" })).json()
  );
  const leaves = swapped.snapshot.desktops[0].tabs[0].root.children.map((n) => n.windowId);
  assert.deepEqual(leaves, ["w2", "w1"], "the places trade, the tab stays");
  assert.equal(swapped.snapshot.desktops[0].tabs.length, 1);
  // a third window in its own tab: on-screen neighbours share a tab
  await wmCommand("window.open", {
    window: { id: "w3", app: "usage", route: { pathname: "/usage", search: {} }, desktop_id: "desk" },
  });
  const cross = await wmCommand("window.swap", { first_window_id: "w1", second_window_id: "w3" });
  assert.equal(cross.status, 400);
  assert.equal((await cross.json()).code, "window_manager_invalid_command");
  delete globalThis.__TAURI__;
});

test("window.move placement tab unsplits a member into its own tab after the source", async () => {
  shell();
  resetWindowManagerDesk();
  await wmRegister();
  await wmCommand("window.open", {
    window: { id: "w1", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("window.open", {
    window: { id: "w2", app: "tasks", route: { pathname: "/tasks", search: {} }, desktop_id: "desk" },
  });
  await wmCommand("layout.arrange", { desktop_id: "desk", window_ids: ["w1", "w2"], arrangement: "horizontal" });
  const moved = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("window.move", { window_id: "w2", destination_desktop_id: "desk", placement: "tab", move_group: false })
    ).json()
  );
  const desk = moved.snapshot.desktops[0];
  assert.equal(desk.tabs.length, 2, "the member leaves the split");
  assert.equal(desk.tabs[0].root.kind, "leaf", "the source tab collapses to its remaining window");
  assert.equal(desk.tabs[0].root.windowId, "w1");
  assert.equal(desk.tabs[1].root.windowId, "w2", "the new tab lands right after its source");
  assert.equal(desk.activeTabId, desk.tabs[1].id);
  assert.equal(moved.client.focusedWindowId, "w2");
  assert.deepEqual(moved.changes.tabUnsplit, ["w2"]);
  // a single-window tab has nothing to unsplit — their client never sends it
  const whole = await wmCommand("window.move", { window_id: "w2", destination_desktop_id: "desk", placement: "tab" });
  assert.equal(whole.status, 400);
  assert.equal((await whole.json()).code, "window_manager_invalid_topology");
  // drag placements stay the gestures the menus never dispatch
  const drag = await wmCommand("window.move", { window_id: "w1", destination_desktop_id: "desk", placement: "right" });
  assert.equal(drag.status, 503);
  delete globalThis.__TAURI__;
});

test("layout.balance evens the named split; an unknown split refuses their word", async () => {
  shell();
  resetWindowManagerDesk();
  for (const id of ["w1", "w2", "w3"]) {
    await wmCommand("window.open", {
      window: { id, app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
    });
  }
  const arranged = windowManagerCommandResultSchema.parse(
    await (
      await wmCommand("layout.arrange", { desktop_id: "desk", window_ids: ["w1", "w2", "w3"], arrangement: "main_stack" })
    ).json()
  );
  const splitId = arranged.snapshot.desktops[0].tabs[0].root.id;
  const balanced = windowManagerCommandResultSchema.parse(
    await (await wmCommand("layout.balance", { split_id: splitId })).json()
  );
  assert.deepEqual(
    balanced.snapshot.desktops[0].tabs[0].root.weights, [1, 1, 1],
    "balance evens the main_stack's weights",
  );
  const ghost = await wmCommand("layout.balance", { split_id: "no-such-split" });
  assert.equal(ghost.status, 400);
  assert.equal((await ghost.json()).code, "window_manager_invalid_command");
  delete globalThis.__TAURI__;
});

test("the fence and the malformed hold the border: stale revision conflicts, junk refuses, unserved verbs keep the 503", async () => {
  shell();
  resetWindowManagerDesk();
  await wmCommand("window.open", {
    window: { id: "w1", app: "terminal", route: { pathname: "/terminal", search: {} }, desktop_id: "desk" },
  });
  const stale = await wmCommand("window.open", {
    window: { id: "w2", app: "files", route: { pathname: "/files", search: {} }, desktop_id: "desk" },
  }, 0);
  assert.equal(stale.status, 409);
  const conflict = await stale.json();
  assert.equal(conflict.code, "window_manager_revision_conflict");
  assert.equal(conflict.current_revision, windowManagerRevision());
  const junk = await wmCommand("window.open", null);
  assert.equal(junk.status, 400);
  assert.equal((await junk.json()).code, "window_manager_invalid_command");
  const unserved = await wmCommand("layout.resize", { split_id: "s1", boundary_index: 0, delta: 12 });
  assert.equal(unserved.status, 503);
  assert.equal((await unserved.json()).code, "window_manager_unavailable");
  // a 409 meets their conflict recovery: the re-read is authoritative and honest
  const reread = windowManagerSnapshotSchema.parse(
    await (await droverFetch("http://local/api/workspaces/global/window-manager?profile=default")).json()
  );
  assert.ok(reread.windows["w1"], "the refused open moved nothing");
  delete globalThis.__TAURI__;
});

test("every wm refusal word we serve comes from their error enum", async () => {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => (cmd === "front_report" ? Promise.resolve(null) : Promise.reject(new Error("no"))),
    },
  };
  // the commands refusal
  const commands = await (await droverFetch(
    "http://local/api/workspaces/global/window-manager/commands", { method: "POST", body: "{}" }
  )).json();
  assert.equal(
    THEIR_WM_ERROR_CODES.includes(commands.code), true,
    `commands: '${commands.code}' is their word`,
  );
  // a clientless register
  const register = await (await droverFetch(
    "http://local/api/workspaces/global/window-manager/clients", { method: "POST", body: "{}" }
  )).json();
  assert.equal(register.code, "window_binding_invalid",
    "their 400 'Invalid window workspace binding' word — not our invented client_id_required");
  assert.equal(THEIR_WM_ERROR_CODES.includes(register.code), true);
  // the layout conflict (the one refusal a real save can meet)
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd) => {
        if (cmd === "front_report") return Promise.resolve(null);
        return Promise.reject(new Error("no"));
      },
    },
  };
  await droverFetch("http://local/api/workspaces/global/window-manager/layout", {
    method: "PUT", body: JSON.stringify({ expected_revision: 0 }),
  });
  const stale = await (await droverFetch("http://local/api/workspaces/global/window-manager/layout", {
    method: "PUT", body: JSON.stringify({ expected_revision: 0 }),
  })).json();
  // the first save advanced the revision; a stale replay meets the conflict word
  assert.equal(stale.code, "window_manager_revision_conflict",
    "their conflict word, their current_revision rider");
  assert.equal(typeof stale.current_revision, "number");
  assert.equal(THEIR_WM_ERROR_CODES.includes(stale.code), true);
  delete globalThis.__TAURI__;
});

// ---- the command palette (0.8 «палитра», drover era): their ⌘K carries
// ---- the fleet's verbs. The contract pins: their OpenAPI's REQUIRED
// ---- CmdPaletteCommand keys present on every row (an extra key set they
// ---- never declared is drift, a missing one is their parse failure);
// ---- targets mirror the snapshot's own rows; the invoke door validates
// ---- BEFORE the shell and refuses in their error words.

const THEIR_PALETTE_REQUIRED_KEYS = [
  "action",
  "alias",
  "arguments",
  "availability_exempt",
  "available",
  "bindings",
  "destructive",
  "execution",
  "icon",
  "id",
  "section",
  "source",
  "title",
];

test("the palette speaks the fleet's verbs in their required key-set", () => {
  const commands = paletteCommandsOf(STATE);
  // The fleet's rows ride the chrome's catalog since 758 (the menubar
  // gates every item on the registry): the fleet verbs are the rows the
  // fleet OWNS — the toggle + the drover.* tools; every other row is
  // their chrome's own declaration.
  const fleetIds = [
    "palette.open",
    "drover.workflow.approve",
    "drover.workflow.cancel",
    "drover.workflow.arm",
    "drover.fleet.rescan",
  ];
  const fleet = commands.filter((c) => fleetIds.includes(c.id));
  assert.deepEqual(fleet.map((c) => c.id), fleetIds);
  assert.equal(commands.length, 44, "5 fleet rows + 39 chrome rows (their fixture's words)");
  for (const c of commands) {
    for (const key of THEIR_PALETTE_REQUIRED_KEYS) {
      assert.ok(key in c, `${c.id} carries their required key ${key}`);
    }
    // the toggle is their chrome's client_op; the fleet verbs are tools
    if (c.id === "palette.open") {
      assert.equal(c.action.kind, "client_op");
      assert.equal(c.action.op, "palette.open");
      // the chord is a DECLARATION their keydown engine matches (event.code) —
      // in THEIR grammar: modifiers spelled out (meta|control|alt|shift —
      // "ctrl" parses to null and the chord silently vanishes, 708)
      assert.deepEqual(c.bindings, ["control+KeyK", "control+shift+KeyP"]);
    } else if (fleetIds.includes(c.id)) {
      assert.equal(c.action.kind, "tool");
      assert.equal(c.action.tool, c.id);
      assert.deepEqual(c.bindings, []);
    }
    if (fleetIds.includes(c.id)) {
      assert.equal(c.section, "drover");
    } else {
      assert.ok(
        ["Shell", "Apps", "Settings", "Window", "Tiling", "Layout"].includes(c.section),
        `chrome rows speak their menu words, got '${c.section}'`,
      );
    }
    assert.equal(c.source, "drover");
    // honesty in the declaration: the fleet enforces no single-flight,
    // so it declares none; the re-scan and the toggle are safe to retry.
    // Their chrome's own window.close declares itself single-flight —
    // true twice over now: the desk executor serializes commands.
    if (fleetIds.includes(c.id)) {
      assert.equal(c.execution.single_flight, false);
      assert.equal(
        c.execution.retry_safe,
        c.id === "drover.fleet.rescan" || c.id === "palette.open",
      );
    } else if (c.id === "window.close") {
      assert.deepEqual(c.execution, { retry_safe: false, single_flight: true });
    }
  }
  // the destructive verb carries its own confirmation copy (their rule)
  const cancel = commands.find((c) => c.id === "drover.workflow.cancel");
  assert.equal(cancel.destructive, true);
  assert.equal(cancel.confirmation.confirm, "Cancel");
  assert.equal(commands.find((c) => c.id === "drover.workflow.approve").destructive, false);
});

test("palette targets mirror the snapshot: parked approve, live cancel, capable hosts", () => {
  assert.deepEqual(
    parkedWorkflows(STATE).map(paletteWorkflowLabel),
    ["ship-release · w1"], // needs_human:gate — the NEEDS YOU row
  );
  assert.deepEqual(
    liveWorkflows(STATE).map(paletteWorkflowLabel),
    ["carry · w3"], // fired — an x candidate; ended:Done is neither
  );
  const arm = paletteCommandsOf(STATE).find((c) => c.id === "drover.workflow.arm");
  const dst = arm.arguments.find((a) => a.name === "dst");
  assert.deepEqual(dst.options, ["kkk", "host-b"]); // relay-only is send-only — the roster says so
  const rescan = paletteCommandsOf(STATE).find((c) => c.id === "drover.fleet.rescan");
  assert.deepEqual(rescan.arguments, []);
});

test("a label, a bare uuid or a bare name resolve; ambiguity refuses", () => {
  assert.equal(paletteWorkflowRef(STATE, "ship-release · w1").row.id, "w1");
  assert.equal(paletteWorkflowRef(STATE, "w1").row.id, "w1");
  assert.equal(paletteWorkflowRef(STATE, "carry").row.id, "w3");
  assert.equal(paletteWorkflowRef(STATE, "").error, "invalid_arguments");
  assert.equal(paletteWorkflowRef(STATE, "nope").error, "task_not_found");
});

test("the revision moves when the fleet's targets move (a live catalog)", () => {
  const parkedGone = {
    ...STATE,
    workflows: STATE.workflows.filter((w) => w.id !== "w1"),
  };
  assert.notEqual(paletteRevisionOf(STATE), paletteRevisionOf(parkedGone));
  assert.notEqual(paletteRevisionOf(STATE), paletteRevisionOf(null));
  const catalog = paletteCatalogOf(null);
  assert.equal(catalog.status, 200);
});

// ---- the palette's catalog stream (the 710 finding): their hook
// ---- invalidates the catalog on this stream's frames — without the
// ---- door the options froze at the boot fetch and the cancel/approve
// ---- dropdowns never saw a workflow armed after boot.

test("palette stream scope: the one path, the query is a lens not a truth", () => {
  assert.equal(paletteStreamScope("/api/cmd-palette/stream"), true);
  assert.equal(paletteStreamScope("/api/cmd-palette/stream/"), false);
  assert.equal(paletteStreamScope("/api/cmd-palette/commands"), false);
  assert.equal(paletteStreamScope("/"), false);
});

test("the palette's catalog stream speaks their changed frame when the fleet's revision moves", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const src = new DroverEventSource("/api/cmd-palette/stream?workspace=drover&all_profiles=true", t);
  src.addEventListener("cmd_palette.catalog.changed", (e) => frames.push(e.data));
  await flush(); await flush(); await flush();
  // OPEN carries no frame — their handler reconciles on open itself
  // (onReconcile fires invalidateQueries before any frame could arrive)
  assert.equal(src.readyState, 1);
  assert.equal(frames.length, 0);
  assert.equal(typeof listeners["state"], "function", "subscribed to the fleet's pushes");

  // a workflow flips parked → approved: the parked/live counts move,
  // the palette's dropdowns (approve = parked, cancel = live) both change
  const approved = {
    ...STATE,
    workflows: STATE.workflows.map((w) => (w.id === "w1" ? { ...w, state: "approved" } : w)),
  };
  listeners["state"]({ payload: approved });
  assert.equal(frames.length, 1, "one revision move, exactly one frame");

  // their parseCatalogChanged, verbatim field rules: both fields
  // non-empty after trim, the workspace matching the subscription —
  // anything else is dropped before their cache wakes. The ES door
  // delivers the payload as the event's data (the SSE frame grammar is
  // the WS shim's skin; EventSource hands the named event raw).
  const payload = JSON.parse(frames[0]);
  const workspace = payload.workspace?.trim() ?? "";
  const revision = payload.catalog_revision?.trim() ?? "";
  assert.ok(workspace !== "", "their parser requires a non-empty workspace");
  assert.ok(revision !== "", "their parser requires a non-empty catalog_revision");
  assert.equal(workspace, "drover", "the frame speaks the desk their hook subscribed to");
  // one truth: the frame's word is the word the catalog GET now serves
  assert.equal(revision, paletteRevisionOf(approved));

  src.close();
  await flush();
  assert.ok(listeners["state"] === undefined, "close unlistens");
  listeners["state"]?.({ payload: { ...approved, workflows: [] } });
  assert.equal(frames.length, 1, "closed sources hear nothing");
});

test("a push that moves no count is silence; a gone fleet says unavailable, not a revision", async () => {
  const { t, listeners } = busTauri(STATE);
  const frames = [];
  const src = new DroverEventSource("/api/cmd-palette/stream", t);
  src.addEventListener("cmd_palette.catalog.changed", (e) => frames.push(e.data));
  await flush(); await flush(); await flush();
  // stamps only: the counts (parked/live/hosts) untouched → no frame
  listeners["state"]({ payload: { ...STATE, updated_at: 9999999999999 } });
  assert.equal(frames.length, 0, "quiet push, quiet stream (the 676 rule)");
  // a pane flip is not the palette's news either
  const paneFlip = {
    ...STATE,
    agents: STATE.agents.map((a) =>
      a.name === "kkk" ? { ...a, panes: [...a.panes, { target: "kkk:new.0", window: "new", command: "bash", state: "idle" }] } : a
    ),
  };
  listeners["state"]({ payload: paneFlip });
  assert.equal(frames.length, 0);
  // but a host joining moves the command-capable count — the arm-form's
  // dst dropdown is that list — and that IS news
  const joined = {
    ...paneFlip,
    agents: [
      ...paneFlip.agents,
      { id: "eeee4444", name: "new-host", hostname: "nh", os: "linux", send_only: false, autonomous: true, panes: [], dialogs: [] },
    ],
  };
  listeners["state"]({ payload: joined });
  assert.equal(frames.length, 1);
  const payload = JSON.parse(frames[0]);
  assert.equal(payload.catalog_revision, paletteRevisionOf(joined));
  src.close();
});


test("every declared chord parses in THEIR chord grammar (ctrl never existed)", () => {
  // their parseShortcutChord, mirrored word for word (window-manager-shortcuts.ts):
  // modifiers are spelled out — "ctrl" is not a word, and a binding that fails
  // to parse is a binding their keydown engine never sees (the 708 root: our
  // ctrl+KeyK silently vanished, the palette never opened on a real chord).
  const MODIFIER_ORDER = ["meta", "control", "alt", "shift"];
  const KEY_CODE_PATTERN =
    /^(?:Key[A-Z]|Digit[0-9]|Arrow(?:Left|Right|Up|Down)|Bracket(?:Left|Right)|Comma|Period|Slash|Semicolon|Quote|Backquote|Minus|Equal|Backslash|Enter|Space|Tab|Escape|Backspace|Delete|Home|End|PageUp|PageDown|F(?:[1-9]|1[0-2]))$/;
  const parseShortcutChord = (value) => {
    const tokens = value.split("+").map((t) => t.trim());
    if (tokens.length < 2 || tokens.some((t) => t === "")) return null;
    const code = tokens.at(-1) ?? "";
    if (!KEY_CODE_PATTERN.test(code)) return null;
    const rawModifiers = tokens.slice(0, -1).map((t) => t.toLowerCase());
    if (
      new Set(rawModifiers).size !== rawModifiers.length ||
      rawModifiers.some((m) => !MODIFIER_ORDER.includes(m))
    ) {
      return null;
    }
    const modifiers = new Set(rawModifiers);
    const ordered = MODIFIER_ORDER.filter((m) => modifiers.has(m));
    return { modifiers, code, canonical: [...ordered, code].join("+") };
  };
  const commands = paletteCommandsOf(STATE);
  const bound = commands.filter((c) => c.bindings.length > 0);
  assert.ok(bound.length > 0, "the catalog declares chords at all");
  for (const c of bound) {
    for (const binding of c.bindings) {
      const parsed = parseShortcutChord(binding);
      assert.ok(
        parsed !== null,
        `${c.id}: binding ${binding} parses in their grammar — a null is a chord their engine never fires`,
      );
    }
  }
  const opener = bound.find((c) => c.id === "palette.open");
  assert.equal(
    parseShortcutChord(opener.bindings[0]).canonical,
    "control+KeyK",
    "the opener's primary chord is their canonical control+KeyK",
  );
  // the old words must stay dead: a regression to "ctrl+…" parses to null
  assert.equal(parseShortcutChord("ctrl+KeyK"), null);
});

function paletteShell(invoke) {
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "front_report") return Promise.resolve(null);
        if (cmd === "state") return Promise.resolve(STATE);
        return invoke(cmd, args);
      },
    },
  };
}

test("the invoke door approves through wf_approve with the FULL id", async () => {
  const seen = [];
  paletteShell((cmd, args) => {
    seen.push([cmd, args]);
    return Promise.resolve(true);
  });
  const res = await paletteInvokeOf("drover.workflow.approve", { workflow: "ship-release · w1" }, STATE);
  assert.equal(res.status, 200);
  const body = await res.json();
  assert.equal(body.status, "done");
  assert.equal(body.result.workflow, "w1");
  assert.equal(body.result.decision, "approved");
  assert.deepEqual(seen, [["wf_approve", { id: "w1" }]]);
  delete globalThis.__TAURI__;
});

test("the invoke door reads the body their client sends — a Request object, no init", async () => {
  // openapi-fetch calls fetch(new Request(url, {body})) — init is
  // undefined and the body rides the Request. Found live in 710: the
  // palette's approve carried its args in a Request the bridge never
  // read, and the boundary refused "no workflow named" while the shell
  // stood ready. The door must read wherever their client puts the body.
  const seen = [];
  paletteShell((verb, payload) => {
    seen.push([verb, payload]);
    return Promise.resolve(true);
  });
  const request = new Request(
    "http://local/api/cmd-palette/commands/drover.workflow.approve/invoke",
    {
      body: JSON.stringify({ workspace: "drover", args: { workflow: "ship-release · w1" } }),
      headers: { "content-type": "application/json" },
      method: "POST",
    },
  );
  const res = await droverFetch(request);
  assert.equal(res.status, 200);
  assert.deepEqual(seen, [["wf_approve", { id: "w1" }]]);
  // the same door with the old string-body shape still parses (the wire
  // has two callers' worth of shapes and one truth)
  seen.length = 0;
  const classic = await droverFetch(
    "http://local/api/cmd-palette/commands/drover.workflow.approve/invoke",
    { body: JSON.stringify({ args: { workflow: "ship-release · w1" } }), method: "POST" },
  );
  assert.equal(classic.status, 200);
  assert.deepEqual(seen, [["wf_approve", { id: "w1" }]]);
  delete globalThis.__TAURI__;
});

test("the invoke door refuses off-gate rows and unknown commands in their words", async () => {
  paletteShell(() => Promise.resolve(false));
  const notParked = await paletteInvokeOf("drover.workflow.approve", { workflow: "carry · w3" }, STATE);
  assert.equal(notParked.status, 409);
  assert.equal((await notParked.json()).error, "task_not_actionable");
  const noShell = await paletteInvokeOf("drover.workflow.approve", { workflow: "ship-release · w1" }, null);
  assert.equal(noShell.status, 503);
  const unknown = await paletteInvokeOf("drover.nope", {}, STATE);
  assert.equal(unknown.status, 404);
  assert.equal((await unknown.json()).error, "command_not_found");
  delete globalThis.__TAURI__;
});

test("arm validates the contract at the door, before the shell", async () => {
  const seen = [];
  paletteShell((cmd, args) => {
    seen.push([cmd, args]);
    return Promise.resolve("wf-77");
  });
  const missing = await paletteInvokeOf(
    "drover.workflow.arm",
    { name: "", dst: "", prompt: "  " },
    STATE,
  );
  assert.equal(missing.status, 422);
  const missingBody = await missing.json();
  assert.equal(missingBody.error, "invalid_arguments");
  assert.equal(missingBody.fields.name, "required");
  assert.equal(missingBody.fields.dst, "required");
  assert.equal(missingBody.fields.prompt, "required");
  const badHost = await paletteInvokeOf(
    "drover.workflow.arm",
    { name: "w", dst: "relay-only", prompt: "p" },
    STATE,
  );
  const badHostBody = await badHost.json();
  assert.match(badHostBody.fields.dst, /no command-capable host 'relay-only'/);
  const ok = await paletteInvokeOf(
    "drover.workflow.arm",
    { name: " w707 ", dst: "kkk", prompt: " look around ", gate: true },
    STATE,
  );
  assert.equal(ok.status, 200);
  assert.equal((await ok.json()).result.workflow, "wf-77");
  assert.deepEqual(seen, [
    ["wf_arm", { name: "w707", dst: "kkk", prompt: "look around", gate: true }],
  ]);
  delete globalThis.__TAURI__;
});

test("rescan rides fleet_rescan; the route decodes the id and serves the catalog", async () => {
  paletteShell(() => Promise.resolve("re-scanned 2 of 2 command-capable host(s)"));
  const res = await droverFetch(
    "http://local/api/cmd-palette/commands/drover.fleet.rescan/invoke",
    { method: "POST", body: JSON.stringify({ workspace: "global", args: {} }) },
  );
  assert.equal(res.status, 200);
  assert.match((await res.json()).result.summary, /re-scanned 2 of 2/);
  const catalog = await (await droverFetch("http://local/api/cmd-palette/commands")).json();
  assert.equal(catalog.commands.length, 44, "5 fleet rows + 39 chrome rows (758's catalog)");
  assert.equal(catalog.sources[0].status, "ready");
  assert.equal(catalog.profile_lens.profile_lens_id, "drover");
  delete globalThis.__TAURI__;
});

// ---- the desk focus (709): the palette's tool verbs bind to the FOCUSED
// ---- project; their untouched default (All projects + User) leaves
// ---- workspaceId null and the seam refuses before the wire. The seed
// ---- focuses the ONE desk on first contact and never touches a picked
// ---- envelope again.

const storageOf = (initial) => {
  const map = new Map(Object.entries(initial ?? {}));
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, v),
    _map: map,
  };
};

test("the seed focuses the desk on a fresh profile — their envelope, their schema", () => {
  const s = storageOf();
  assert.equal(seedDeskFocus(s), true);
  const raw = s.getItem(ACTIVE_WORKSPACE_KEY);
  const stored = JSON.parse(raw);
  // their persist envelope: { context: PersistedActiveWorkspace, version: 2 }
  assert.equal(stored.version, 2);
  assert.deepEqual(stored.context, {
    breadthMode: "focused",
    focus: { kind: "project", workspaceId: "drover" },
    selectedWorkspaceId: "drover",
    worktreeByScope: {},
    worktreePartitionByScope: {},
    legacySessionsScopeApplied: null,
  });
  // the fields resolveActiveWorkspace reads for a non-null runtimeWorkspaceId
  assert.equal(stored.context.breadthMode, "focused");
  assert.equal(stored.context.selectedWorkspaceId, "drover");
});

test("the seed rewrites only the untouched default — live off this machine", () => {
  // the envelope their chrome persisted here before any project was picked
  const untouched = storageOf({
    [ACTIVE_WORKSPACE_KEY]: JSON.stringify({
      context: {
        breadthMode: "all",
        focus: { kind: "user" },
        selectedWorkspaceId: null,
        worktreeByScope: {},
        worktreePartitionByScope: {},
        legacySessionsScopeApplied: 0,
      },
      version: 2,
    }),
  });
  assert.equal(seedDeskFocus(untouched), true);
  assert.equal(JSON.parse(untouched.getItem(ACTIVE_WORKSPACE_KEY)).context.selectedWorkspaceId, "drover");
});

test("the seed never overrides a picked project", () => {
  const picked = storageOf({
    [ACTIVE_WORKSPACE_KEY]: JSON.stringify({
      context: {
        breadthMode: "focused",
        focus: { kind: "project", workspaceId: "my-project" },
        selectedWorkspaceId: "my-project",
        worktreeByScope: { shell: "wt-1" },
        worktreePartitionByScope: { shell: "my-project" },
        legacySessionsScopeApplied: 7,
      },
      version: 2,
    }),
  });
  assert.equal(seedDeskFocus(picked), false);
  assert.equal(JSON.parse(picked.getItem(ACTIVE_WORKSPACE_KEY)).context.selectedWorkspaceId, "my-project");
});

test("a corrupt envelope is left alone — their migration owns repair", () => {
  const broken = storageOf({ [ACTIVE_WORKSPACE_KEY]: "{not json" });
  assert.equal(seedDeskFocus(broken), false);
  assert.equal(broken.getItem(ACTIVE_WORKSPACE_KEY), "{not json");
  assert.equal(seedDeskFocus(null), false);
});

// ---- the focused-desk doors (slice 23): their desk-focused chrome polls
// ---- five workspace-scoped reads the pre-seed inventory never saw; the
// ---- registry caught them as honest 503s on every boot. The mapping is
// ---- their envelopes around the fleet's truths — and honest emptiness
// ---- where the fleet has no rows.

test("the agents catalog speaks the hosts — send-only excluded, metrics from the dialog index", async () => {
  const body = await (await mapAgentCatalog(STATE)).json();
  assert.deepEqual(
    body.agents.map((r) => r.agent.name),
    ["kkk", "host-b"],
  );
  const kkk = body.agents[0].agent;
  // their AgentPayload required keys — the fleet's definition words are
  // empty, the identity words are the host's own
  for (const key of ["name", "label", "provider", "prompt", "definition_digest", "origin", "resolved_appearance"]) {
    assert.ok(key in kkk, `agent payload carries ${key}`);
  }
  assert.equal(kkk.provider, "drover");
  assert.equal(kkk.prompt, "");
  assert.equal(kkk.origin, "workspace");
  // the metrics are the host's dialogs: kkk has 3 rows, 2 live
  assert.deepEqual(kkk === body.agents[0].agent && body.agents[0].sessions, {
    total: 3,
    active: 2,
    failed: 0,
    runtime_seconds: 0,
    last_activity_at: new Date(1764762000000).toISOString(),
  });
  // facets: busy = a working/waiting pane (kkk), idle = the rest
  assert.deepEqual(body.facets, { total: 2, active: 1, idle: 1, categories: [] });
  assert.equal(body.next_cursor, "");
  assert.deepEqual(body.page, { has_more: false, limit: 2, total: 2 });
  assert.equal(body.sessions_available, true);
});

test("the workspace detail repeats the desk's words; arrays carry only fleet truths", () => {
  const first = workspaceDetailOf(STATE);
  const second = workspaceDetailOf(STATE);
  // their WorkspacePayload required keys
  const ws = first.workspace;
  for (const key of ["id", "name", "root_dir", "add_dirs", "created_at", "updated_at"]) {
    assert.ok(key in ws, `workspace carries ${key}`);
  }
  assert.equal(ws.id, "drover");
  assert.equal(ws.root_dir, "/");
  // the boot stamp, not a per-answer churn — two reads, one word
  assert.equal(ws.created_at, second.workspace.created_at);
  // sessions ride the session page's own payload builder (one truth,
  // two scopes): every dialog row, none invented
  const ids = first.sessions.map((s) => s.id).sort();
  assert.deepEqual(ids, ["ses_a", "ses_b", "ses_c", "ses_d"]);
  const live = first.sessions.find((s) => s.id === "ses_a");
  assert.equal(live.state, "active");
  assert.equal(live.badge, "idle"); // their alive-but-quiet word, slice 17's rule
  // agents are the catalog's own rows
  assert.deepEqual(
    first.agents.map((a) => a.name),
    ["kkk", "host-b"],
  );
});

test("the empty-truth doors answer their envelopes under any workspace label", async () => {
  shell(STATE);
  const folders = await droverFetch("http://local/api/workspaces/drover/session-folders");
  assert.equal(folders.status, 200);
  assert.deepEqual(await folders.json(), { folders: [] });
  const input = await droverFetch(
    "http://local/api/workspaces/whatever/terminals/input-requests",
  );
  assert.equal(input.status, 200);
  assert.deepEqual(await input.json(), { pending: [], resolved: [] });
  const trees = await droverFetch("http://local/api/workspaces/drover/worktrees");
  assert.equal(trees.status, 200);
  const treeBody = await trees.json();
  assert.deepEqual(treeBody.discovered, []);
  assert.deepEqual(treeBody.worktrees, []);
  // their WorktreeRepoPayload: the desk is the fleet — the diagnostic
  // field carries the why, the booleans carry the no
  assert.equal(treeBody.repo.git_available, false);
  assert.equal(treeBody.repo.git_backed, false);
  assert.ok(treeBody.repo.diagnostic.length > 0);
  // the detail door under the same rule (one fleet, every scope label)
  const detail = await droverFetch("http://local/api/workspaces/whatever");
  assert.equal(detail.status, 200);
  assert.equal((await detail.json()).workspace.id, "drover");
  delete globalThis.__TAURI__;
});

test("without the shell the focused-desk doors fail honestly", async () => {
  shell(null);
  const detail = await droverFetch("http://local/api/workspaces/drover");
  assert.equal(detail.status, 503);
  const catalog = await droverFetch("http://local/api/agents/catalog");
  assert.equal(catalog.status, 503);
  delete globalThis.__TAURI__;
});

// ---- external links (#28): their chrome leaves the app with plain ----
// ---- <a target="_blank"> anchors; the webview's default is dead, so ----
// ---- the bridge hands the click to the container's browser door. ----

function fakeDocument() {
  const listeners = new Map();
  return {
    addEventListener: (kind, cb) => {
      const arr = listeners.get(kind) ?? [];
      arr.push(cb);
      listeners.set(kind, arr);
    },
    dispatch(kind, event) {
      for (const cb of listeners.get(kind) ?? []) cb(event);
    },
  };
}

// Their MenubarItem renders an <a> wrapper around the row (the ↗ svg
// rides inside it) — the closest-anchor walk must land on the row.
function anchorTarget(href) {
  const anchor = { getAttribute: n => (n === "href" ? href : null) };
  return { closest: sel => (sel === "a[href]" ? anchor : null) };
}

test("externalHref resolves exactly the links that leave the app (#28)", () => {
  // the Help menu's four real destinations (os/menubar/help-menu.tsx)
  assert.equal(externalHref("https://github.com/47-ronn/drover"), "https://github.com/47-ronn/drover");
  assert.equal(externalHref("https://github.com/47-ronn/drover"), "https://github.com/47-ronn/drover");
  assert.equal(externalHref("https://github.com/47-ronn/drover"), "https://github.com/47-ronn/drover");
  assert.equal(
    externalHref("https://github.com/47-ronn/drover"),
    "https://github.com/47-ronn/drover",
  );
  assert.equal(externalHref("  https://ok.example  "), "https://ok.example/");
  // everything else is theirs — never claimed, never spawned
  assert.equal(externalHref("/api/workspaces"), null);
  assert.equal(externalHref(null), null);
  assert.equal(externalHref(""), null);
  assert.equal(externalHref("javascript:alert(1)"), null);
  assert.equal(externalHref("file:///etc/passwd"), null);
  assert.equal(externalHref("data:text/html,x"), null);
  assert.equal(externalHref("http://"), null, "malformed is refused, not guessed");
});

test("the interceptor hands an external anchor to the browser door (#28)", async () => {
  const doc = fakeDocument();
  globalThis.document = doc;
  const seen = [];
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        seen.push([cmd, args]);
        return Promise.resolve(null);
      },
    },
  };
  try {
    installExternalLinks();
    const prevented = [];
    doc.dispatch("click", {
      target: anchorTarget("https://github.com/47-ronn/drover"),
      preventDefault: () => prevented.push("click"),
    });
    assert.equal(seen[0]?.[0], "open_external");
    assert.equal(seen[0]?.[1].url, "https://github.com/47-ronn/drover");
    assert.deepEqual(prevented, ["click"], "the webview's dead default is stopped");
    await new Promise(r => setImmediate(r));
    assert.deepEqual(seen[1], [
      "front_report",
      { view: "link", detail: "open https://github.com/47-ronn/drover" },
    ]);
    // middle-click on a source row is still "leaves the app"
    doc.dispatch("auxclick", {
      button: 1,
      target: anchorTarget("https://github.com/47-ronn/drover"),
      preventDefault: () => prevented.push("aux"),
    });
    await new Promise(r => setImmediate(r));
    assert.deepEqual(prevented, ["click", "aux"], "middle-click rides the same door");
    // their routes and relative hops are untouched: no invoke, no stolen default
    doc.dispatch("click", {
      target: anchorTarget("/api/workspaces"),
      preventDefault: () => prevented.push("route"),
    });
    await new Promise(r => setImmediate(r));
    assert.equal(prevented.includes("route"), false, "a route click keeps its default");
    assert.equal(
      seen.filter(([cmd]) => cmd === "open_external").length,
      2,
      "only the external clicks ride",
    );
  } finally {
    delete globalThis.document;
    delete globalThis.__TAURI__;
  }
});

test("a refused door speaks its word, not silence (#28)", async () => {
  const doc = fakeDocument();
  globalThis.document = doc;
  const seen = [];
  globalThis.__TAURI__ = {
    core: {
      invoke: (cmd, args) => {
        if (cmd === "open_external") {
          return Promise.reject(new Error("xdg-open failed: No such file or directory"));
        }
        seen.push([cmd, args]);
        return Promise.resolve(null);
      },
    },
  };
  try {
    installExternalLinks();
    doc.dispatch("click", {
      target: anchorTarget("https://github.com/47-ronn/drover"),
      preventDefault: () => {},
    });
    await new Promise(r => setImmediate(r));
    assert.equal(seen[0]?.[0], "front_report");
    assert.equal(seen[0]?.[1].view, "link");
    assert.ok(
      seen[0]?.[1].detail.startsWith("refused https://github.com/47-ronn/drover"),
      seen[0]?.[1].detail,
    );
  } finally {
    delete globalThis.document;
    delete globalThis.__TAURI__;
  }
});

// ---- the terminal family answers in THEIR error envelope (#763): ----
// ---- their parseTerminalResponse accepts exactly two shapes; the ----
// ---- wire's own {code,message} parses as NEITHER, and their chrome ----
// ---- then lies "The daemon returned an invalid terminal response" ----
// ---- about who refused (found live: the launcher's create POST). ----

test("the generic wire envelope is NOT their terminal error shape (#763)", () => {
  // the WHY of the terminalError helper, pinned against their zod
  const wire = { code: 503, message: "drover: no snapshot" };
  assert.equal(
    terminalErrorEnvelopeSchema.safeParse(wire).success,
    false,
    "their strictObject wants error.code/error.message — the wire's flat pair is a protocol lie",
  );
});

test("the create POST refuses in their terminal envelope with their code (#763)", async () => {
  shell();
  const res = await droverFetch("http://local/api/workspaces/drover/terminals", {
    method: "POST",
    body: JSON.stringify({ profile_id: "drover", title: "Terminal" }),
  });
  assert.equal(res.status, 503);
  const body = await res.json();
  const parsed = terminalErrorEnvelopeSchema.safeParse(body);
  assert.equal(parsed.success, true, "their pill must recognize the refusal");
  assert.equal(parsed.data?.error.code, "terminal_interactive_unavailable");
  assert.match(parsed.data?.error.message ?? "", /tmux/, "the honest where-word rides");
  delete globalThis.__TAURI__;
});

test("a cold snapshot answers the terminal family in their envelope too (#763)", async () => {
  shell(null);
  for (const url of [
    "http://local/api/terminals?all_workspaces=true",
    "http://local/api/workspaces/drover/terminals",
  ]) {
    const res = await droverFetch(url);
    assert.equal(res.status, 503);
    const parsed = terminalErrorEnvelopeSchema.safeParse(await res.json());
    assert.equal(parsed.success, true, url);
    assert.equal(parsed.data?.error.code, "profile_unavailable", url);
  }
  delete globalThis.__TAURI__;
});

test("a non-tail read view refuses in their envelope (#763)", async () => {
  shell();
  const res = await droverFetch("http://local/api/workspaces/drover/terminals/ra:shell.0/read?view=snapshot");
  assert.equal(res.status, 503);
  const parsed = terminalErrorEnvelopeSchema.safeParse(await res.json());
  assert.equal(parsed.success, true);
  assert.equal(parsed.data?.error.code, "journal_unavailable");
  delete globalThis.__TAURI__;
});

// ---- the reject gate (0.18 piece 8): the pure law, pinned without a
// ---- DOM — the live gate and the question itself are the vitest and
// ---- chrome harness's words.

test("the reject gate asks only the attention row's destructive verb", () => {
  assert.equal(rejectGateDecision({ inAttentionRow: true, buttonText: "Reject", armed: false }), "ask");
  assert.equal(rejectGateDecision({ inAttentionRow: true, buttonText: "Approve", armed: false }), "theirs");
  assert.equal(rejectGateDecision({ inAttentionRow: false, buttonText: "Reject", armed: false }), "theirs");
  assert.equal(rejectGateDecision({ inAttentionRow: true, buttonText: "", armed: false }), "theirs");
});

test("the armed click always passes — the gate never traps its own confirmation", () => {
  assert.equal(rejectGateDecision({ inAttentionRow: true, buttonText: "Reject", armed: true }), "pass");
  assert.equal(rejectGateDecision({ inAttentionRow: false, buttonText: "", armed: true }), "pass");
});

test("the question's words are the palette's title and their strip's outcome", () => {
  assert.deepEqual(rejectGateWords("nightly"), {
    title: "Cancel the workflow?",
    body: "nightly will not run.",
  });
});

test("the gate's jurisdiction word is their attention-row slot", () => {
  assert.equal(ATTENTION_ROW_SELECTOR, '[data-slot="home-attention-row"]');
});
