// Wave 988 seam probe (0.11 slice 1): every name the entry imports from the
// cut modules must be a REAL binding there — vite-node destructures silently,
// so a missing export would surface only as undefined at call time. The name
// lists are the generated import lines, kept literal: a drift on either side
// fails this probe loudly.
import { describe, expect, it } from "vitest";
import * as core from "../bridge-core";
import * as sessions from "../bridge-sessions";

const CORE_VALS = [
  "BOOTED_AT",
  "errorPayload",
  "instanceRows",
  "iso",
  "json",
  "nowIso",
  "report",
  "snapshot",
  "sse",
  "sseFrame",
  "tauri",
  "terminalError",
];
const CORE_TYPES = ["Listen", "Snapshot", "Tauri"];
const SESS_NAMES = [
  "DroverSessionCatalogSocket",
  "SESSION_PROFILE_ID",
  "SESSION_PROFILE_NAME",
  "SESSION_WORKSPACE_ID",
  "catalogCursorOf",
  "catalogKeyOf",
  "clearSearchCache",
  "compareCatalogKey",
  "dialogTaskOf",
  "dialogTasks",
  "emptyCatalogPage",
  "findDialog",
  "isSessionCatalogStreamUrl",
  "mapAttentionSummary",
  "mapSessionById",
  "mapSessionDetail",
  "mapSessionFacets",
  "mapSessionOwner",
  "mapSessionTranscript",
  "mapSessionTranscriptSearch",
  "mapSessions",
  "mapSessionsWithContent",
  "pageOf",
  "paletteStreamScope",
  "parseCatalogCursor",
  "promptTextOf",
  "queuedPromptEnvelopeOf",
  "readTranscript",
  "rememberDialogTask",
  "scopeToComputer",
  "searchCacheKey",
  "sessionDetailOf",
  "sessionInputRowOf",
  "sessionRows",
  "sessionStreamScope",
  "sessionStreamSnapshotFrame",
  "transcriptEntriesOf",
  "transcriptMatchesOf",
  "transcriptPageOf",
];
const SESS_NEEDS_CORE = ["instanceRows", "iso", "json", "sseFrame"];

describe("the cut modules carry every binding the seams import", () => {
  it("bridge-core exports everything the entry and sessions import", () => {
    const ns = core as Record<string, unknown>;
    // value bindings only — types (Listen/Snapshot/Tauri) are erased at
    // runtime and live under the type-level import, checked by the build
    for (const n of [...CORE_VALS, ...SESS_NEEDS_CORE]) {
      expect(ns[n], `bridge-core.${n}`).toBeDefined();
    }
  });
  it("bridge-sessions exports everything the entry imports", () => {
    const ns = sessions as Record<string, unknown>;
    for (const n of SESS_NAMES) {
      expect(ns[n], `bridge-sessions.${n}`).toBeDefined();
    }
  });
  it("the entry still answers for the whole surface (re-export chain intact)", async () => {
    const entry = (await import("../drover-bridge")) as Record<string, unknown>;
    for (const n of SESS_NAMES) expect(entry[n], `entry.${n}`).toBeDefined();
    for (const n of CORE_VALS) expect(entry[n], `entry.${n}`).toBeDefined();
  });
  it("the dispatch table answers the moved domains before the inline tail", async () => {
    const tauriFake = {
      core: {
        invoke: async (cmd: string) => {
          if (cmd !== "state") return null;
          return {
            room: "drover",
            connected: true,
            me: "drover",
            updated_at: Date.now(),
            agents: [],
            workflows: [],
          };
        },
      },
    };
    (globalThis as Record<string, unknown>).__TAURI__ = tauriFake;
    try {
      const { droverFetch } = (await import("../drover-bridge")) as typeof import("../drover-bridge");
      const account = await droverFetch("http://local/api/account");
      expect(account.status, "account answers through routeAccount").toBe(200);
      const sessions = await droverFetch("http://local/api/sessions");
      expect(sessions.status, "sessions answer through routeSessions").toBe(200);
      const dashboard = await droverFetch("http://local/api/observe/tasks/dashboard");
      expect(dashboard.status, "dashboard answers through routeObserve").toBe(200);
      const palette = await droverFetch("http://local/api/cmd-palette/commands");
      expect(palette.status, "palette answers through routePalette").toBe(200);
      const loop = await droverFetch("http://local/api/loop-requests");
      expect(loop.status, "loop-requests answer through routeObserve").toBe(200);
      const computers = await droverFetch("http://local/api/computers");
      expect(computers.status, "computers answer through routeFleet").toBe(200);
      const terminals = await droverFetch("http://local/api/terminals");
      expect(terminals.status, "terminals answer through routeTerminals").toBe(200);
      const scheduler = await droverFetch("http://local/api/scheduler");
      expect(scheduler.status, "scheduler answers through routeDaemon").toBe(200);
      const catalog = await droverFetch("http://local/api/tasks");
      expect(catalog.status, "catalog answers through routeTasks").toBe(200);
      const unmapped = await droverFetch("http://local/api/definitely-not-mapped");
      expect(unmapped.status, "the honest tail still refuses").toBe(503);
    } finally {
      delete (globalThis as Record<string, unknown>).__TAURI__;
    }
  });
});
