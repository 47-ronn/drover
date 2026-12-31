// The SSE/WS seam shared by the shim families: honest network failure keeps their poll beat.
// Cut verbatim from drover-bridge.ts (0.11 slice 4). Zero behavior change.
import type { Listen, Snapshot, Tauri } from "./bridge-core";
import { report, tauri } from "./bridge-core";
import { computerRows } from "./bridge-fleet";
import type { JournalLine } from "./bridge-observe";
import { activityRow } from "./bridge-observe";
import { journalLineForWorkflow, journalTail, taskStreamFrameOf } from "./bridge-tasks";
import { paletteRevisionOf } from "./bridge-palette";
import {
  SESSION_WORKSPACE_ID,
  paletteStreamScope,
  readTranscript,
  sessionStreamScope,
  sessionStreamSnapshotFrame,
} from "./bridge-sessions";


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

export const COMPUTER_STAMP_KEYS = new Set(["added_at", "last_connected_at"]);

export function computerSignatures(snap: Snapshot | null): Map<string, string> {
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
export function eventSourceDoor(
  pathname: string,
  url: string,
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
  // (paletteRevisionOf: the catalog's own words — the dropdown labels
  // and the host names — with their counts), so a park, a fire or a
  // RENAME wakes their invalidateQueries and the arg-bar options
  // rebuild before the palette is even opened. A push that moves no
  // catalog word is silence (the 676 rule), and the OPEN event carries
  // no frame — their handler reconciles on open by itself. The payload
  // speaks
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
  // the transcript's WHOLE truth once — the host's own conversation
  // (readTranscript: the same entries the transcript door serves, the
  // live find of 2026-12-31 — it used to be an honest empty snapshot,
  // and the page read "Send … a message to get started" over a full
  // history) — then stays quiet: nothing sequences under this shell
  // after the attach (the 676 rule). Their transport chip comes off
  // "Reconnecting" because the stream IS live — truthfully carrying no
  // further news.
  const sessionStream = sessionStreamScope(pathname);
  if (sessionStream) {
    return (async () => {
      const snap = (await t.core.invoke("state").catch(() => null)) as Snapshot | null;
      const read = snap ? await readTranscript(snap, sessionStream.sessionId) : { entries: [] };
      const frame = sessionStreamSnapshotFrame(
        sessionStream.sessionId,
        read.entries ?? []
      );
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
  // The task detail's live stream (piece Д, 1073): their page opens
  // /api/tasks/{id}/stream seeded with the task's latest_event_seq (the
  // board's word: 0 — the board keeps no event ledger) and rebuilds its
  // live state from the frames — every frame pings their refresh
  // coordinator, so the detail's queries re-read on each fleet event.
  // A frame speaks the SAME derivation the timeline door serves
  // (taskStreamFrameOf → taskTimelineItemOf, agreement by
  // construction): the journal's own lines for this workflow's name,
  // sequence riding the journal's clock. At open the retained history
  // speaks frames above their cursor (after_sequence — their daemon
  // replays a cursor-0 stream the same way, and the timeline door next
  // door serves the same list anyway); after that the app's own
  // "journal" event feeds fresh lines, and another workflow's lines are
  // silence (their stream is task-scoped). An unknown task keeps the
  // stream open and silent — the board has no ledger to replay (the
  // 676 rule), and their chrome only opens this door for a row the
  // board itself rendered.
  const taskStream = /^\/api\/tasks\/([^/]+)\/stream$/.exec(pathname);
  if (taskStream) {
    return (async () => {
      const taskId = decodeURIComponent(taskStream[1] ?? "");
      let after = 0;
      try {
        const raw = Number(new URL(url, "http://drover.local").searchParams.get("after_sequence"));
        if (Number.isFinite(raw) && raw > 0) after = raw;
      } catch {
        after = 0;
      }
      const s = (await t.core.invoke("state").catch(() => null)) as Snapshot | null;
      const wf = s?.workflows.find((w) => w.id === taskId) ?? null;
      if (wf !== null) {
        // The retained history above their cursor: the journal's own
        // tail, filtered to the workflow's name (the keyword boundary
        // keeps "loop" from matching "loop two", the 1049 lesson).
        const journal = await journalTail();
        for (const line of journal) {
          if (!journalLineForWorkflow(line.line, wf.name)) continue;
          if (line.t <= after) continue;
          emit("message", taskStreamFrameOf(wf, line));
        }
      }
      return await listen("journal", (e) => {
        if (wf === null) return;
        const lines = Array.isArray(e.payload) ? (e.payload as JournalLine[]) : [];
        for (const line of lines) {
          if (line === null || typeof line !== "object" || typeof line.line !== "string") continue;
          if (!journalLineForWorkflow(line.line, wf.name)) continue;
          emit("message", taskStreamFrameOf(wf, line));
        }
      });
    })();
  }
  return null;
}

// Their EventSource surface: named listeners dispatched per event,
// onmessage only for the unnamed channel (the "message" type — the real
// grammar dispatches named events to THEIR listeners alone; a consumer
// could never have relied on a named event landing in onmessage, a real
// daemon never sends it there — the grid caught the drift, wave 1052),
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
        : eventSourceDoor(this.pathname, this.url, this.t, (type, data) =>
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
    const handler =
      type === "open"
        ? this.onopen
        : type === "error"
          ? this.onerror
          : type === "message"
            ? this.onmessage
            : null; // a named event rides ITS listener — never onmessage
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
      // The task detail's own stream. Its door (eventSourceDoor, piece Д)
      // has been written since 1073 — but this router never named it, so
      // every task page opened a NATIVE EventSource, got the SPA's HTML
      // back ("MIME type text/html… Aborting") and sat on "Loading
      // activity" forever (the live find, 2026-12-31).
      const taskStream = pathname !== null && /^\/api\/tasks\/[^/]+\/stream$/.test(pathname);
      if (
        pathname !== null &&
        shell !== null &&
        (pathname === "/api/computers/stream" ||
          pathname === "/api/account/stream" ||
          pathname === "/api/cmd-palette/stream" ||
          sessionStream !== null ||
          taskStream ||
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

