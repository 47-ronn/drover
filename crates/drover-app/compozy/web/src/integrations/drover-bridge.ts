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
import { routeAccount } from "./bridge-account";
import type { Listen, RouteCtx, Snapshot, Tauri } from "./bridge-core";
import { BOOTED_AT, errorPayload, instanceRows, iso, json, nowIso, parseBody, report, snapshot, sse, sseFrame, tauri, terminalError } from "./bridge-core";
import { computerRows, fleetCatalogRows, fleetModelEntries, fleetModelSources, mapAgentCatalog, mapComputers, mapInstances, mapProfiles, workspaceDetailOf } from "./bridge-fleet";
import type { JournalLine } from "./bridge-observe";
import { activityRow, routeObserve } from "./bridge-observe";
import { paletteRevisionOf, routePalette } from "./bridge-palette";
import { DroverSessionCatalogSocket, SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID, dialogTaskOf, dialogTasks, findDialog, isSessionCatalogStreamUrl, mapAttentionSummary, mapSessionById, mapSessionDetail, mapSessionFacets, mapSessionOwner, mapSessions, paletteStreamScope, promptTextOf, queuedPromptEnvelopeOf, rememberDialogTask, routeSessions, sessionDetailOf, sessionInputRowOf, sessionRows, sessionStreamScope, sessionStreamSnapshotFrame, sessionTranscriptOf } from "./bridge-sessions";
import type { WmNode, WmTab, WmWindow } from "./bridge-window-commands";
import { DroverWindowManagerSocket, WM_DESKTOP_ID, mapWindowManagerLayoutApply, mapWindowManagerMigration, mapWindowManagerRegister, mapWindowManagerSnapshot, settingsWindowManagerSection, windowManagerSnapshotPayload, wmActiveTabId, wmApplyCommand, wmClientConnectedAt, wmClientId, wmClientKind, wmClientViewPayload, wmClientViewRevision, wmClosedEntries, wmError, wmErrorBody, wmFocusedWindowId, wmLeafIds, wmLiveFocusedId, wmNextId, wmRemoveLeaf, wmRevision, wmRouteOf, wmTabs, wmWindows } from "./bridge-window-commands";

export * from "./bridge-core";
export * from "./bridge-account";
export * from "./bridge-fleet";
export * from "./bridge-window-commands";

export * from "./bridge-sessions";
async function requestBodyText(
  input: RequestInfo | URL,
  init: RequestInit | undefined
): Promise<string | undefined> {
  if (typeof init?.body === "string" && init.body !== "") return init.body;
  if (typeof init?.body === "object" && init.body !== null) {
    try {
      return await new Response(init.body).text();
    } catch {
      return undefined;
    }
  }
  if (input instanceof Request) {
    try {
      return await input.clone().text();
    } catch {
      return undefined;
    }
  }
  return undefined;
}

type TerminalExit = {
  at: string;
  cause: "exited";
  code: null;
  signal: null;
};

type TerminalRow = {
  id: string;
  workspace_id: string;
  profile_id: string;
  profile_name: string;
  title: string;
  shell: string;
  cwd: string;
  mode: "pty" | "pipe";
  state: "running" | "exited";
  viewers: number;
  bound_run: null;
  capabilities: { interactive: boolean };
  created_at: string;
  exit: TerminalExit | null;
};

export function terminalRows(snap: Snapshot): TerminalRow[] {
  const rows: TerminalRow[] = [];
  for (const agent of snap.agents) {
    for (const p of agent.panes) {
      // tmux's own death verdict (the console's ✝ dot) speaks their
      // run-state word "exited", and the exit payload is the display
      // truth. The bridge cannot know the real clock, so the boot stamp
      // says "dead since this bridge booted" — a per-answer stamp would
      // rewind their "stopped Nm ago" on every refetch (the 678 class).
      const dead = p.state === "dead";
      rows.push({
        id: p.target,
        // The desk IS the fleet (709): every pane belongs to the ONE
        // workspace the catalog carries — the same word sessions, instances
        // and computers already speak (SESSION_WORKSPACE_ID). The old
        // host-name workspaces were phantoms the catalog never served;
        // under the focused desk their scoped reads would filter every
        // pane away ("still connecting" was only the first symptom).
        workspace_id: SESSION_WORKSPACE_ID,
        profile_id: "drover",
        profile_name: agent.name,
        title: p.window,
        shell: p.command,
        cwd: "",
        mode: "pipe",
        state: dead ? "exited" : "running",
        viewers: 0,
        bound_run: null,
        capabilities: { interactive: true },
        created_at: BOOTED_AT,
        exit: dead
          ? { at: BOOTED_AT, cause: "exited", code: null, signal: null }
          : null,
      });
    }
  }
  return rows;
}

export function mapTerminals(snap: Snapshot, workspaceId: string | null): Response {
  const rows = workspaceId === null
    ? terminalRows(snap)
    : terminalRows(snap).filter((r) => r.workspace_id === workspaceId);
  return json(200, { terminals: rows });
}

// ---- the terminal stream: v3 frames over the app's own event bus. ----
// Their client opens `ws://…/terminals/{id}/stream?…` expecting the
// compozy.terminal.v3 wire (OUTPUT = [0x01][seq u64 BE][bytes], control =
// [op][JSON]; ops from their generated terminal-wire.ts). In the app there
// is no WS server: this socket IS the pane — `terminal` events (the
// engine's emitter) arrive as OUTPUT frames with a clear+home before each
// full screen (a capture REPLACES, a terminal writes), the first read is
// pane_scrollback, and typing is pane_send. ack is nothing (their client
// attaches flow=drop), resize stays with tmux, signal is a v2.

const TERMINAL_SERVER_OP = { output: 0x01, attached: 0x02, exit: 0x03, error: 0x04, title: 0x05 };
const TERMINAL_CLIENT_OP = { input: 0x01, ack: 0x02, resize: 0x03, signal: 0x04, detach: 0x05 };
const TERMINAL_COLS = 180;
const TERMINAL_ROWS = 45;

export function terminalOutputFrame(seq: number, text: string): Uint8Array {
  const body = new TextEncoder().encode("\x1b[2J\x1b[H" + text);
  const frame = new Uint8Array(body.byteLength + 9);
  frame[0] = TERMINAL_SERVER_OP.output;
  new DataView(frame.buffer).setBigUint64(1, BigInt(seq), false);
  frame.set(body, 9);
  return frame;
}

function terminalControlFrame(op: number, payload: unknown): Uint8Array {
  const body = new TextEncoder().encode(JSON.stringify(payload));
  const frame = new Uint8Array(body.byteLength + 1);
  frame[0] = op;
  frame.set(body, 1);
  return frame;
}

type TerminalEventPayload = { op: string; target: string; data?: string };
export class DroverTerminalSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<unknown>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // The socket rides the app's event bus: once constructed it is open.
  readyState = 1;

  private readonly target: string;
  private readonly t: Tauri;
  private seq = 0;
  private unlisten: (() => void) | null = null;
  private closed = false;

  constructor(path: string, t: Tauri) {
    this.t = t;
    const m = /\/terminals\/([^/]+)\/stream/.exec(path);
    this.target = m?.[1] ? decodeURIComponent(m[1]) : "";
    // The caller attaches its handlers right after `new` — the same beat
    // their protocol client does (openTerminalStream returns, then the
    // client wires onmessage). Opening on a microtask keeps every early
    // frame (attached, title, snapshot) after the wiring, not before it.
    queueMicrotask(() => void this.open());
  }

  private async open(): Promise<void> {
    if (this.target === "") {
      this.refuse("drover: the stream path names no terminal");
      return;
    }
    const listen: Listen | null = this.t.event?.listen ?? null;
    if (listen === null) {
      this.refuse("drover: the shell exposes no event bus");
      return;
    }
    this.fire(this.onopen, new Event("open"));
    // The snapshot marker: history before it is truncated; the mode is the
    // pane's truth (a tmux pane, not a spawned PTY).
    this.deliver(
      terminalControlFrame(TERMINAL_SERVER_OP.attached, {
        seq: this.seq,
        truncated: true,
        cols: TERMINAL_COLS,
        rows: TERMINAL_ROWS,
        mode: "pipe",
      }),
    );
    this.deliver(terminalControlFrame(TERMINAL_SERVER_OP.title, { title: this.target }));
    try {
      const text = (await this.t.core.invoke("pane_scrollback", {
        target: this.target,
        history: 500,
      })) as string;
      if (this.closed) return;
      this.pushOutput(typeof text === "string" ? text : "");
    } catch {
      // The pane is unreachable right now — an honest empty screen; the
      // events still flow and the next capture paints what the pane has.
    }
    this.unlisten = await listen("terminal", (e) => this.onTerminalEvent(e.payload));
  }

  private onTerminalEvent(payload: unknown): void {
    if (this.closed || payload === null || typeof payload !== "object") return;
    const frame = payload as TerminalEventPayload;
    if (frame.target !== this.target) return;
    if (frame.op === "output") {
      this.pushOutput(frame.data ?? "");
      return;
    }
    if (frame.op === "exit") {
      this.deliver(
        terminalControlFrame(TERMINAL_SERVER_OP.exit, {
          cause: "exited",
          exit_code: null,
          signal: null,
          seq: this.seq,
        }),
      );
    }
  }

  private pushOutput(text: string): void {
    this.seq += 1;
    this.deliver(terminalOutputFrame(this.seq, text));
  }

  private deliver(bytes: Uint8Array): void {
    this.fire(this.onmessage as ((event: Event) => void) | null, new MessageEvent("message", { data: bytes }));
  }

  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
  }

  private refuse(message: string): void {
    const event =
      typeof ErrorEvent === "function"
        ? new ErrorEvent("error", { message })
        : Object.assign(new Event("error"), { message });
    this.fire(this.onerror, event);
    this.close();
  }

  send(data: Uint8Array): void {
    if (this.closed || data.byteLength === 0) return;
    const op = data[0];
    if (op === TERMINAL_CLIENT_OP.input) {
      const text = new TextDecoder().decode(data.subarray(1));
      void this.t.core.invoke("pane_send", { target: this.target, text }).catch(() => {});
      return;
    }
    // ack (flow=drop needs no credit), resize (tmux owns the pane's size),
    // signal (v2) — received and honestly ignored; detach ends the attach.
    if (op === TERMINAL_CLIENT_OP.detach) this.close();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    const unlisten = this.unlisten;
    this.unlisten = null;
    if (unlisten !== null) unlisten();
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close")
        : (new Event("close") as CloseEvent),
    );
  }
}

function isTerminalStreamUrl(url: string): boolean {
  return /\/terminals\/[^/?]+\/stream\?/.test(url);
}

// ---- the catalog stream (0.6 slice 7): their lists live only on the stream. ----
// Their facade rides WebSocketEventSource: ONE complete SSE frame per
// WebSocket text message ("event: X\ndata: {...}\n\n" — the same field
// grammar their receive() parses; comments never become application data).
// The bridge rides the app's own event bus — "state" is pushed only when
// the snapshot changes — and speaks diffs: a snapshot at open (their reset
// fence: our stream keeps no cursor, every open is the whole truth), then
// created / closed / title_changed / deleted as panes come, die, rename
// and vanish. A stream without the bus would be a SILENT stream — their
// front would trust stale data and slow its polling (the wave-676 rule),
// so no bus is an honest refusal, not a quiet socket.

export function terminalCatalogScope(pathname: string): { workspaceId: string | null } | null {
  if (pathname === "/api/terminals/catalog-stream") return { workspaceId: null };
  const m = /^\/api\/workspaces\/([^/]+)\/terminals\/stream$/.exec(pathname);
  if (m) return { workspaceId: decodeURIComponent(m[1] ?? "") };
  return null;
}

export class DroverCatalogSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private readonly workspaceId: string | null;
  private readonly t: Tauri;
  private closed = false;
  private unlisten: (() => void) | null = null;
  private last: TerminalRow[] | null = null;

  constructor(workspaceId: string | null, t: Tauri) {
    this.workspaceId = workspaceId;
    this.t = t;
    queueMicrotask(() => void this.open());
  }

  private inScope(rows: TerminalRow[]): TerminalRow[] {
    return this.workspaceId === null
      ? rows
      : rows.filter((r) => r.workspace_id === this.workspaceId);
  }

  private async open(): Promise<void> {
    const listen: Listen | null = this.t.event?.listen ?? null;
    if (listen === null) {
      this.refuse("drover: the shell exposes no event bus — a silent catalog stream serves nobody");
      return;
    }
    this.fire(this.onopen, new Event("open"));
    try {
      const s = (await this.t.core.invoke("state").catch(() => null)) as Snapshot | null;
      const rows = s ? this.inScope(terminalRows(s)) : [];
      if (this.closed) return;
      this.last = rows;
      this.deliver(sseFrame("terminal.snapshot", { terminals: rows, reset: true }));
    } catch {
      if (this.closed) return;
      this.last = [];
      this.deliver(sseFrame("terminal.snapshot", { terminals: [], reset: true }));
    }
    this.unlisten = await listen("state", (e) => this.onState(e.payload));
  }

  private onState(payload: unknown): void {
    if (this.closed || this.last === null) return;
    if (payload === null || typeof payload !== "object") return;
    const rows = this.inScope(terminalRows(payload as Snapshot));
    const prevById = new Map(this.last.map((r) => [r.id, r]));
    const nextIds = new Set(rows.map((r) => r.id));
    for (const row of rows) {
      const prev = prevById.get(row.id);
      if (prev === undefined) {
        this.deliver(sseFrame("terminal.created", { terminal: row }));
        continue;
      }
      if (prev.state === "running" && row.state === "exited") {
        this.deliver(
          sseFrame("terminal.closed", {
            terminal_id: row.id,
            exit: row.exit,
            workspace_id: row.workspace_id,
            profile_id: row.profile_id,
          }),
        );
      }
      if (prev.title !== row.title) {
        this.deliver(sseFrame("terminal.title_changed", { terminal_id: row.id, title: row.title }));
      }
    }
    for (const prev of this.last) {
      if (!nextIds.has(prev.id)) {
        this.deliver(
          sseFrame("terminal.deleted", {
            terminal_id: prev.id,
            workspace_id: prev.workspace_id,
            profile_id: prev.profile_id,
          }),
        );
      }
    }
    this.last = rows;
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

  private refuse(message: string): void {
    const event =
      typeof ErrorEvent === "function"
        ? new ErrorEvent("error", { message })
        : Object.assign(new Event("error"), { message });
    this.fire(this.onerror, event);
    this.close();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    const unlisten = this.unlisten;
    this.unlisten = null;
    if (unlisten !== null) unlisten();
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (new Event("close") as CloseEvent),
    );
  }
}


function isTerminalCatalogStreamUrl(url: string): { workspaceId: string | null } | null {
  try {
    return terminalCatalogScope(new URL(url).pathname);
  } catch {
    return null;
  }
}

// The one transport seam: terminal stream upgrades ride the event bus,
// every other WebSocket stays native — except the doors mapped below
// (usage ready-quiet, the window-manager stream's one desk, the catalogs).
// An unmapped door is reported once per path — the registry line is the
// inventory of the doors the fleet does not serve.
const unmappedWsPaths = new Set<string>();

export function installTerminalSocket(): void {
  const Native = globalThis.WebSocket;
  if (!Native || (Native as unknown as { __drover?: boolean }).__drover) return;
  class DroverWebSocket extends Native {
    constructor(url: string | URL, protocols?: string | string[]) {
      // Their stream builders name paths RELATIVE (`/api/sessions/catalog-
      // stream?…` — their WebSocketEventSource resolves against the page
      // before opening). A native WebSocket refuses a relative url outright
      // — a SyntaxError thrown from THIS constructor, one unhandled
      // rejection, and their boundary paints the dead "route stopped"
      // screen (found live: Session → Toggle sessions, wave 760). The seam
      // resolves exactly as their facade does and speaks its scheme rule
      // too (not https: dials ws:) — the page scheme (tauri://) has no
      // websocket twin, and a url that skips the facade's normalization
      // dies the same death. The fallback keeps its honest native life:
      // the connect fails, their facade backs off, their poll fallback
      // carries the door.
      let u = String(url);
      try {
        const resolved = new URL(u, globalThis.location?.href ?? "http://drover.local");
        resolved.protocol =
          resolved.protocol === "https:" ? "wss:" : resolved.protocol === "wss:" ? "wss:" : "ws:";
        u = resolved.toString();
      } catch {
        // keep the raw word — the native constructor's refusal is honest
      }
      if (isProfilesLogStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverQuietSocket() as unknown as DroverWebSocket;
        }
      }
      if (isUsageStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverUsageSocket() as unknown as DroverWebSocket;
        }
      }
      const wmStream = isWindowManagerStreamUrl(u);
      if (wmStream) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverWindowManagerSocket(wmStream.workspaceId) as unknown as DroverWebSocket;
        }
      }
      if (isSessionCatalogStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverSessionCatalogSocket(shell) as unknown as DroverWebSocket;
        }
      }
      const catalog = isTerminalCatalogStreamUrl(u);
      if (catalog) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          return new DroverCatalogSocket(catalog.workspaceId, shell) as unknown as DroverWebSocket;
        }
      }
      if (isTerminalStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          return new DroverTerminalSocket(u, shell) as unknown as DroverWebSocket;
        }
      }
      // the unmapped door gets its registry line ONCE per path (their
      // facade retries with backoff — a line per retry would drown the
      // log). Then the honest native life: connect fails, they back off.
      // If even the native constructor refuses the word (WebKit won't dial
      // a ws:// url from a tauri:// page — found live, wave 760), the
      // quiet socket carries the door: alive, nothing to say — a stream
      // of a door the fleet does not serve IS silence.
      let path = u;
      try {
        path = new URL(u).pathname;
      } catch {
        // the raw word then
      }
      if (!unmappedWsPaths.has(path)) {
        unmappedWsPaths.add(path);
        report(`WS ${path}`, "unmapped");
      }
      try {
        super(u, protocols);
      } catch {
        return new DroverQuietSocket() as unknown as DroverWebSocket;
      }
    }
  }
  (DroverWebSocket as unknown as { __drover?: boolean }).__drover = true;
  globalThis.WebSocket = DroverWebSocket as unknown as typeof WebSocket;
}

// ---- the sessions catalog stream (0.6 slice 8): their board lives on
// ---- the fleet's pushes. ----
// Their session hook (use-session-catalog-streams) opens
// `/api/sessions/catalog-stream` over the same WebSocketEventSource
// facade: one SSE frame per WS text. Their protocol has NO snapshot
// frame — the facade's `open` event makes the hook re-read every list
// through our REST doors, and frames after that are wakes: the
// `session_catalog_changed` event with kind upserted/deleted (their
// parseSessionCatalogEvent field rules), and `agent_instance.updated`
// carrying the full mapped instance row (their patch keeps the cached
// profile_name, so the row is exactly what our REST list serves). The
// frames never patch state — they wake reads; a wake without a frame is
// a slower beat, a frame without a wake is a missed toast, so the only
// sin is silence (the wave-676 rule): no bus is a refusal, and a quiet
// fleet sends no frames.

// The scope labels the frames carry. The workspace is the room (the
// one workspace /api/workspaces serves); the profile word is the one
// their shell settles on — PERMANENT_PROFILE ("default", their own
// fixtures' DEFAULT_PROFILE_LABEL) — because catalogReadAffected
// compares a frame's profile_name to the list scope's profile, and our
// /api/profiles stays their gate: the view is "default", so the frames
// must speak the view their shell sits in.
export function isProfilesLogStreamUrl(url: string): boolean {
  try {
    const parsed = new URL(url, "http://drover.local");
    return (
      parsed.pathname === "/api/logs/stream" &&
      parsed.searchParams.get("component") === "profile"
    );
  } catch {
    return false;
  }
}

// A socket that only opens: the bus carries no profile news, and their
// daemon's own stream would say nothing here either.
export class DroverQuietSocket {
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
export function emptyAgents(): Response {
  // Agent DEFINITIONS (their AGENT.md files) — the fleet has none;
  // the peers themselves ride /api/agent-instances and /api/computers.
  return json(200, { agents: [] });
}

export function emptyWorkspaceFolders(): Response {
  // The profile's folder tree and manual order — the fleet's one
  // workspace needs neither.
  return json(200, { folders: [], placements: [] });
}
type CatalogRow = {
  name: string; // "provider@host-id" — the row's id, round-trips the detail URL
  provider: string;
  host: string; // the roster's display name
  host_id: string;
  command_available: boolean;
  authenticated: boolean; // the auth slot holds a key
  default_model: string | null; // the host's configured model, when it rides this provider
  models: string[]; // "provider/…" lines, as `opencode models` printed them
};

type Catalog = {
  updated_at: number;
  providers: CatalogRow[];
};

// The app's catalog memory (invoke "provider_catalog"). Null = no shell —
// the caller answers their honest 503, like the snapshot doors.
async function providerCatalog(): Promise<Catalog | null> {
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

function isUsageStreamUrl(url: string): boolean {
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

const COMPUTER_STAMP_KEYS = new Set(["added_at", "last_connected_at"]);

function computerSignatures(snap: Snapshot | null): Map<string, string> {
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
function eventSourceDoor(
  pathname: string,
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
  // (paletteRevisionOf: parked/live/hosts counts), so a park or a fire
  // wakes their invalidateQueries and the arg-bar options rebuild
  // before the palette is even opened. A push that moves no count is
  // silence (the 676 rule), and the OPEN event carries no frame —
  // their handler reconciles on open by itself. The payload speaks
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
  // the transcript's WHOLE truth once — an honest empty snapshot
  // (reset: no structured conversation lives in the fleet; the live
  // screen already speaks through the terminals doors, slice 5) — then
  // stays quiet: nothing ever sequences under this shell (the 676
  // rule). Their transport chip comes off "Reconnecting" because the
  // stream IS live — truthfully carrying no news.
  const sessionStream = sessionStreamScope(pathname);
  if (sessionStream) {
    return (async () => {
      const frame = sessionStreamSnapshotFrame(sessionStream.sessionId);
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
  return null;
}

// Their EventSource surface: named listeners dispatched per event,
// onmessage only for unnamed events (our doors never send those),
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
        : eventSourceDoor(this.pathname, this.t, (type, data) =>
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
    const handler = type === "open" ? this.onopen : type === "error" ? this.onerror : this.onmessage;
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
      if (
        pathname !== null &&
        shell !== null &&
        (pathname === "/api/computers/stream" ||
          pathname === "/api/account/stream" ||
          pathname === "/api/cmd-palette/stream" ||
          sessionStream !== null ||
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

const nativeFetch = globalThis.fetch.bind(globalThis);

export async function droverFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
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
  const rawBody = await requestBodyText(input, init);

  // The dispatch table (0.11 slice 2): the moved domains answer first. The
  // doors are exact-path disjoint across domains, so handler order is free;
  // the contract grid pins the answers either way.
  const ctx: RouteCtx = { method, path, key, query, rawBody };
  for (const route of [routeAccount, routeSessions, routeObserve, routePalette]) {
    const answered = await route(ctx);
    if (answered) return answered;
  }
  if (method === "GET" && path === "/api/computers") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapComputers(s) : errorPayload(503, "drover: no snapshot")));
  }
  if (method === "GET" && path === "/api/agent-instances") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapInstances(s) : errorPayload(503, "drover: no snapshot")));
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
  const wsInputRequests = /^\/api\/workspaces\/([^/]+)\/terminals\/input-requests$/.exec(path);
  if (wsInputRequests && method === "GET") {
    // The fleet has no structured input queue — a pane waiting on you is
    // instances.needs_attention and a loop-request gate, not this shape.
    report(key, "mapped");
    return Promise.resolve(json(200, { pending: [], resolved: [] }));
  }
  if (method === "GET" && path === "/api/agents/catalog") {
    report(key, "mapped");
    return snapshot().then((s) => (s ? mapAgentCatalog(s) : errorPayload(503, "drover: no snapshot")));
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
  if (method === "GET" && path === "/api/settings/window-manager") {
    report(key, "mapped");
    return Promise.resolve(settingsWindowManagerSection());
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
    return fleetCatalogRows().then((rows) => json(200, { sources: fleetModelSources(rows) }));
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
      const body = parseBody(rawBody);
      const expected = typeof body?.expected_revision === "number" ? body.expected_revision : null;
      return Promise.resolve(mapWindowManagerLayoutApply(wsId, expected));
    }
    if (suffix === "/clients" && method === "POST") {
      report(key, "mapped");
      const body = parseBody(rawBody);
      const clientId = typeof body?.client_id === "string" ? body.client_id : "";
      const kind = typeof body?.kind === "string" ? body.kind : "browser";
      if (clientId.trim() === "") {
        // Their enum word (400 "Invalid window workspace binding"): a
        // refusal their chrome cannot recognize is noise, not a word.
        return Promise.resolve(wmError(400, "window_binding_invalid", wsId, {}));
      }
      return Promise.resolve(mapWindowManagerRegister(wsId, clientId.trim(), kind));
    }
    if (suffix === "/commands" && method === "POST") {
      // #27: the desk executes the window verbs their chrome dispatches
      // (Go menu, dock, session surfaces, tab bar). Their runtime applies
      // the RESULT itself (reconcileWindowManagerSnapshot, runtime-core),
      // so the answer carries the whole post-command snapshot at a new
      // revision; refusals speak their error enum. A 503 here was the
      // source of the "НИ ОДНА кнопка не работает" freeze (their runtime
      // stacked refused commands under its 8 s deadline while every
      // menu queued another).
      report(key, "mapped");
      const parsed = parseBody(rawBody);
      const answer = wmApplyCommand(wsId, parsed);
      // the applied word rides the app's own log — a wave's live proof
      // reads which verb their chrome dispatched and what it cost
      const t = tauri();
      if (t) {
        const word =
          parsed && typeof parsed.command_id === "string" ? parsed.command_id : "unknown";
        void t.core
          .invoke("front_report", { view: "wm", detail: `${word} -> ${answer.status}` })
          .catch(() => {});
      }
      return Promise.resolve(json(answer.status, answer.body));
    }
    if (suffix === "/migration" && method === "POST") {
      report(key, "mapped");
      return Promise.resolve(mapWindowManagerMigration());
    }
  }

  // The terminals: the fleet's pane cache. The aggregate door (the base
  // path, any workspace ids in the query) carries every pane — the fleet
  // is one pool; a workspace-scoped read filters by the pane's host.
  // Sub-paths that are NOT a terminal id (input-requests, journal,
  // recordings, stream) must not be eaten as a lying terminal 404 —
  // they fall through to the honest unmapped line.
  if (method === "GET" && path === "/api/terminals") {
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? mapTerminals(s, null) : terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet"),
    );
  }
  const tm = /^\/api\/workspaces\/([^/]+)\/terminals(?:\/([^/]+))?(?:\/(attach-ticket|read))?$/.exec(path);
  const TERMINAL_SUBPATHS = new Set(["input-requests", "journal", "recordings", "stream"]);
  if (tm && !(tm[2] !== undefined && TERMINAL_SUBPATHS.has(tm[2]))) {
    const wsId = decodeURIComponent(tm[1] ?? "");
    const tid = tm[2] ? decodeURIComponent(tm[2]) : null;
    const suffix = tm[3] ?? "";
    if (method === "GET" && tid === null && suffix === "") {
      report(key, "mapped");
      return snapshot().then((s) =>
        s ? mapTerminals(s, wsId) : terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet"),
      );
    }
    if (method === "POST" && tid === null && suffix === "") {
      // Their launcher's "Open a terminal" creates a daemon PTY here.
      // The fleet hosts panes in its agents' tmux — creation belongs to
      // ctrl+p / dispatch, not to this door. The refusal rides THEIR
      // envelope with THEIR code for "no interactive terminal here", so
      // their pill speaks the honest word instead of "invalid response"
      // (their create flow parseTerminalResponse's the body).
      report(key, "mapped");
      return Promise.resolve(
        terminalError(
          503,
          "terminal_interactive_unavailable",
          "the fleet hosts panes in its agents' tmux — ask the host's agent for a new pane",
        ),
      );
    }
    if (method === "GET" && tid !== null && suffix === "") {
      report(key, "mapped");
      return snapshot().then((s) => {
        if (!s)
          return terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet");
        const row = terminalRows(s).find((r) => r.id === tid);
        return row
          ? json(200, { terminal: row })
          : json(404, { error: { code: "terminal_not_found", message: `drover: no pane ${tid}` } });
      });
    }
    if (method === "POST" && tid !== null && suffix === "attach-ticket") {
      // The pass names no server — the socket is the app's own event bus.
      report(key, "mapped");
      return Promise.resolve(
        json(200, { ticket: `tok-${tid}`, expires_at: iso(Date.now() + 3_600_000) }),
      );
    }
    if (method === "GET" && tid !== null && suffix === "read") {
      // The retained-output read (terminal-window-body: an exited pane
      // that has not streamed re-reads its tail before painting). view=tail
      // is the one their UI sends; the answer is the console's scrolled
      // read — a capture replaces, so truncated is the honest word, and a
      // snapshot read is not busy. Their schema is a strictObject: these
      // five keys and no others.
      const view = query.get("view") ?? "";
      if (view !== "tail") {
        report(`${key} view=${view || "?"}`, "unmapped");
        return Promise.resolve(
          terminalError(503, "journal_unavailable", `drover: terminal read serves the tail view only (got ${view || "?"})`),
        );
      }
      report(key, "mapped");
      return snapshot().then(async (s) => {
        if (!s)
          return terminalError(503, "profile_unavailable", "drover: the fleet snapshot is not loaded yet");
        const known = terminalRows(s).some((r) => r.id === tid);
        if (!known) {
          return json(404, { error: { code: "terminal_not_found", message: `drover: no pane ${tid}` } });
        }
        try {
          const text = (await tauri()?.core.invoke("pane_scrollback", {
            target: tid,
            history: 500,
          })) as unknown;
          return json(200, {
            busy: false,
            content: typeof text === "string" ? text : "",
            seq: "0",
            truncated: true,
            untrusted: false,
          });
        } catch {
          // The pane's screen is unreachable right now — an honest empty
          // tail (the wire shape holds; their window paints nothing).
          return json(200, { busy: false, content: "", seq: "0", truncated: true, untrusted: false });
        }
      });
    }
  }

  // The fetch-SSE doors stay UNMAPPED on purpose: our bridge is
  // pull-based (every fetch re-invokes state()), and a live-but-silent
  // stream would make their front believe the read is push-covered and
  // SLOW its polling. The catalog streams are NOT these doors — they
  // ride WebSocketEventSource (transport "websocket"), and the WS shim
  // serves the terminal catalog (slice 7) and the session catalog (this
  // slice) off the app's own event bus, just as the EventSource shim
  // serves the computers/account doors and the dashboard's journal
  // stream (slice 11). The session's send/stop/queue verbs are fetch
  // doors and live above (slices 18–19); the SSE transcript stream
  // stays for a later chunk.

  // Everything else: the registry line + the wire's own error shape.
  // Their views render their own honest "unavailable" states — which is
  // exactly the evidence the next mapping chunk needs.
  report(key, "unmapped");
  return Promise.resolve(errorPayload(503, `drover: ${path} is not mapped yet`));
}

// ---- the desk focus (709): the palette's last mile. ----
// Their active-workspace store binds every tool invoke to the FOCUSED
// project: `workspaceId === null` refuses before the wire ("This project
// is still connecting…" — found live: ctrl+k → "scan" → Enter toasted the
// refusal while the bridge's invoke door stood ready and silent). Their
// default destination is All projects + User, and the fleet app has
// exactly ONE desk — so the honest default is the desk itself, focused.
// The seed writes THEIR persisted envelope (key compozy:active-workspace:v4,
// their v2 schema, the exact fields their PersistedActiveWorkspace picks)
// ONLY while no project was ever selected (selectedWorkspaceId null — the
// untouched default, read live off this machine): after any pick — theirs
// or ours — the envelope is the operator's and we never write again. Their
// store hydrates synchronously before any bridge code runs, so a fresh
// profile sees the focused desk from its SECOND boot.
export const ACTIVE_WORKSPACE_KEY = "compozy:active-workspace:v4";

/** Their persisted envelope, verbatim shape: `{ context, version: 2 }`. */
export function deskFocusEnvelope(deskId: string): string {
  return JSON.stringify({
    context: {
      breadthMode: "focused",
      focus: { kind: "project", workspaceId: deskId },
      selectedWorkspaceId: deskId,
      worktreeByScope: {},
      worktreePartitionByScope: {},
      legacySessionsScopeApplied: null,
    },
    version: 2,
  });
}

/**
 * Focuses the desk on first contact. Returns whether it wrote; a corrupt
 * envelope is left alone (their migration owns repair), a picked project
 * is never overridden.
 */
export function seedDeskFocus(
  storage: Pick<Storage, "getItem" | "setItem"> | null,
  deskId: string = SESSION_WORKSPACE_ID
): boolean {
  if (storage === null) return false;
  try {
    const raw = storage.getItem(ACTIVE_WORKSPACE_KEY);
    if (raw !== null) {
      const stored = JSON.parse(raw) as { context?: { selectedWorkspaceId?: unknown } };
      if (stored?.context?.selectedWorkspaceId != null) return false;
    }
    storage.setItem(ACTIVE_WORKSPACE_KEY, deskFocusEnvelope(deskId));
    return true;
  } catch {
    return false;
  }
}

// The error eye (wave 760, the #22 class): their shell swallows render
// crashes behind its error boundary ("The route stopped before CompozyOS
// could render this screen") — a dead surface with no words anywhere.
// The eye is the honest instrument: any uncaught error or rejection rides
// the app's own log, so a wave reads WHY a surface died. First stack line
// only — the message is the news, the noise is not.
export function installErrorEye(): void {
  if (typeof window === "undefined") return;
  const eye = (kind: string, detail: unknown): void => {
    const t = tauri();
    if (!t) return;
    let word = "";
    if (detail instanceof Error) {
      const lines = (detail.stack ?? "").split("\n").slice(1, 7).map((line) => line.trim());
      word = `${detail.message} ||| ${lines.join(" ||| ")}`;
    } else if (typeof detail === "string") {
      word = detail;
    } else {
      try {
        word = JSON.stringify(detail);
      } catch {
        word = String(detail);
      }
    }
    void t.core.invoke("front_report", { view: "eye", detail: `${kind} ${word.slice(0, 400)}` }).catch(() => {});
  };
  window.addEventListener("error", (event) => eye("error", event.error ?? event.message));
  window.addEventListener("unhandledrejection", (event) => eye("rejection", event.reason));
  // React's boundary catches render throws BEFORE they reach window error —
  // console.error is the channel they do travel by. Report each distinct
  // first-line once: a boundary retry loop must not flood the log.
  const seen = new Set<string>();
  const originalError = console.error.bind(console);
  console.error = (...parts: unknown[]): void => {
    const word = parts
      .map((part) =>
        part instanceof Error
          ? `${part.message} ||| ${(part.stack ?? "").split("\n").slice(1, 4).join(" ||| ")}`
          : typeof part === "string"
            ? part
            : ""
      )
      .filter(Boolean)
      .join(" ||| ")
      .slice(0, 900);
    if (word !== "" && !seen.has(word)) {
      seen.add(word);
      eye("console", word);
    }
    originalError(...parts);
  };
}

// External links (#28): their chrome leaves the app with plain
// `<a target="_blank">` anchors, and a webview is not a browser — the
// click landed and died in honest silence (wave 761: 0 eye, no window).
// The seam answers: the bridge intercepts the anchor's click (capture
// phase, before their layer sees a default it does not have) and hands
// the URL to the container's browser door (`open_external`), so the
// link opens in the SYSTEM browser — their components untouched, this
// file stays the whole footprint.
/** The absolute http(s) URL behind an anchor href, or null when the
 * click does not leave the app — routes, tauri://, junk: all theirs. */
export function externalHref(raw: string | null): string | null {
  if (raw === null) return null;
  const candidate = raw.trim();
  if (!/^https?:\/\//i.test(candidate)) return null;
  try {
    const url = new URL(candidate);
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    return url.toString();
  } catch {
    return null;
  }
}

export function installExternalLinks(): void {
  if (typeof document === "undefined") return;
  const leave = (target: EventTarget | null, ev: Event): void => {
    // Duck-typed on purpose: the closest <a href> around whatever was
    // hit (the ↗ svg inside their MenubarItem counts as the row).
    const el = target as { closest?: (sel: string) => { getAttribute: (n: string) => string | null } | null } | null;
    const anchor = el?.closest?.("a[href]") ?? null;
    if (anchor === null) return;
    const url = externalHref(anchor.getAttribute("href"));
    if (url === null) return; // their routes and relative hops stay theirs
    ev.preventDefault();
    const t = tauri();
    if (!t) return; // plain-browser dev: the browser owns target=_blank
    void t.core
      .invoke("open_external", { url })
      .then(() =>
        t.core
          .invoke("front_report", { view: "link", detail: `open ${url}` })
          .catch(() => {}),
      )
      .catch((err: unknown) =>
        t.core
          .invoke("front_report", { view: "link", detail: `refused ${url}: ${String(err)}` })
          .catch(() => {}),
      );
  };
  document.addEventListener("click", (ev) => leave(ev.target, ev), true);
  // Middle-click on a source row is still "leaves the app".
  document.addEventListener(
    "auxclick",
    (ev) => {
      if (ev.button === 1) leave(ev.target, ev);
    },
    true,
  );
}


export function installDroverBridge(): void {
  if (!tauri()) return; // plain-browser dev keeps the proxy target rule
  globalThis.fetch = droverFetch as typeof globalThis.fetch;
  installTerminalSocket();
  installEventSourceShim();
  installErrorEye();
  installExternalLinks();
  void tauri()!.core
    .invoke("front_report", { view: "bridge", detail: "installed — the transport is drover's (s22)" })
    .catch(() => {});
}
