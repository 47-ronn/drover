// The terminals domain: the fleet's panes ARE the terminals; their sockets and shims live here.
// Cut verbatim from drover-bridge.ts (0.11 slice 4). Zero behavior change.
import type { Listen, RouteCtx, Snapshot, Tauri } from "./bridge-core";
import { BOOTED_AT, iso, json, report, snapshot, sseFrame, tauri, terminalError } from "./bridge-core";
import { DroverUsageSocket, isUsageStreamUrl } from "./bridge-fleet";
import { DroverSessionCatalogSocket, SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID, isSessionCatalogStreamUrl } from "./bridge-sessions";
import { DroverWindowManagerSocket, isWindowManagerStreamUrl } from "./bridge-window-commands";


export type TerminalExit = {
  at: string;
  cause: "exited";
  code: null;
  signal: null;
};

export type TerminalRow = {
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
        // The profile word is the REGISTRY'S (the 1051 law — the doors
        // agree on what a profile IS; the instance row learned it in
        // 1057). Their terminal consumers profile-filter the rows —
        // reconcileTerminalProfileSnapshot replaces "one owner's rows"
        // by profile_name, the window's app state counts running
        // terminals of the profile, the scope cleanup prunes by it —
        // and their read scope's word is PERMANENT_PROFILE ("default").
        // The HOST's name rode here and every profile-scoped lookup
        // missed the fleet's panes; the host word rides the id (the
        // pane's own address "host:window.index" — their row carries no
        // host slot).
        profile_id: SESSION_PROFILE_ID,
        profile_name: SESSION_PROFILE_NAME,
        title: p.window,
        shell: p.command,
        cwd: "",
        mode: "pty",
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

export const TERMINAL_SERVER_OP = { output: 0x01, attached: 0x02, exit: 0x03, error: 0x04, title: 0x05 };
export const TERMINAL_CLIENT_OP = { input: 0x01, ack: 0x02, resize: 0x03, signal: 0x04, detach: 0x05 };
export const TERMINAL_COLS = 180;
export const TERMINAL_ROWS = 45;

export function terminalOutputFrame(seq: number, text: string): Uint8Array {
  const body = new TextEncoder().encode("\x1b[2J\x1b[H" + text);
  const frame = new Uint8Array(body.byteLength + 9);
  frame[0] = TERMINAL_SERVER_OP.output;
  new DataView(frame.buffer).setBigUint64(1, BigInt(seq), false);
  frame.set(body, 9);
  return frame;
}

export function terminalControlFrame(op: number, payload: unknown): Uint8Array {
  const body = new TextEncoder().encode(JSON.stringify(payload));
  const frame = new Uint8Array(body.byteLength + 1);
  frame[0] = op;
  frame.set(body, 1);
  return frame;
}

export type TerminalEventPayload = { op: string; target: string; data?: string };
type SocketHandler = ((event: Event) => void) | null;
type SocketKind = "open" | "message" | "close" | "error";

export class DroverTerminalSocket extends EventTarget {
  // The handlers are accessors on purpose: a handler set AFTER an event
  // arrived (their pty-mode client awaits between `new WebSocket` and its
  // first `onopen = …`) gets everything that waited for it, in order.
  private _open: SocketHandler = null;
  private _message: SocketHandler = null;
  private _close: SocketHandler = null;
  private _error: SocketHandler = null;
  private readonly waiting = new Map<SocketKind, Event[]>();
  // The socket rides the app's event bus: once constructed it is open.
  readyState = 1;

  private readonly target: string;
  private readonly t: Tauri;
  private seq = 0;
  private unlisten: (() => void) | null = null;
  private closed = false;

  constructor(path: string, t: Tauri) {
    super();
    this.t = t;
    const m = /\/terminals\/([^/]+)\/stream/.exec(path);
    this.target = m?.[1] ? decodeURIComponent(m[1]) : "";
    // Opening on a microtask keeps the early frames (attached, title,
    // snapshot) after a caller that wires its handlers right after `new`;
    // a caller that wires them later is covered by the waiting queue.
    queueMicrotask(() => void this.open());
  }

  get onopen(): SocketHandler {
    return this._open;
  }

  set onopen(handler: SocketHandler) {
    this._open = handler;
    this.release("open", handler);
  }

  get onmessage(): SocketHandler {
    return this._message;
  }

  set onmessage(handler: SocketHandler) {
    this._message = handler;
    this.release("message", handler);
  }

  get onclose(): SocketHandler {
    return this._close;
  }

  set onclose(handler: SocketHandler) {
    this._close = handler;
    this.release("close", handler);
  }

  get onerror(): SocketHandler {
    return this._error;
  }

  set onerror(handler: SocketHandler) {
    this._error = handler;
    this.release("error", handler);
  }

  override addEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject | null,
    options?: boolean | AddEventListenerOptions,
  ): void {
    super.addEventListener(type, listener, options);
    if (listener === null) return;
    const queued = this.waiting.get(type as SocketKind);
    if (!queued || queued.length === 0) return;
    this.waiting.delete(type as SocketKind);
    const call = typeof listener === "function" ? listener : (event: Event) => listener.handleEvent(event);
    for (const event of queued) {
      try {
        call(event);
      } catch {
        // a listener's throw is that listener's own news
      }
    }
  }

  /** A late handler hears everything that waited for it, in arrival order. */
  private release(kind: SocketKind, handler: SocketHandler): void {
    if (handler === null) return;
    const queued = this.waiting.get(kind);
    if (!queued || queued.length === 0) return;
    this.waiting.delete(kind);
    for (const event of queued) handler(event);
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
    this.fire("open", this._open, new Event("open"));
    // The attach frame — the from-zero branch: their client clears the
    // retained screen itself and enables input at once. (`truncated: true`
    // is the resync branch: the client asks the daemon to replay from a
    // byte offset and waits for an answer this bridge never sends.)
    this.deliver(
      terminalControlFrame(TERMINAL_SERVER_OP.attached, {
        seq: this.seq,
        truncated: false,
        cols: TERMINAL_COLS,
        rows: TERMINAL_ROWS,
        mode: "pty",
      }),
    );
    // The title speaks the CATALOG's word — the pane's window name, the
    // same word the REST rows and the catalog stream serve. The id was
    // the stand-in here, and their own rule refuses exactly that
    // (useKnownTerminalTitle: "never the id as a stand-in"); when the
    // snapshot cannot name the pane, the slot stays unsaid (""). One
    // state read per ATTACH — the attach sequence's own step, not a
    // poll (the 676 rule prices polls, not attaches; the scrollback
    // read below is the same class).
    let titleWord = "";
    try {
      const s = (await this.t.core.invoke("state").catch(() => null)) as Snapshot | null;
      if (this.closed) return;
      titleWord = s ? (terminalRows(s).find((r) => r.id === this.target)?.title ?? "") : "";
    } catch {
      if (this.closed) return;
    }
    this.deliver(terminalControlFrame(TERMINAL_SERVER_OP.title, { title: titleWord }));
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
    this.fire("message", this._message, new MessageEvent("message", { data: bytes }));
  }

  // Both listener dialects hear every event: the on* properties (the
  // pipe-mode readers) and addEventListener (the pty-mode client — its
  // first call is `socket.addEventListener`, and a shim without it died
  // in "Reconnecting… n.addEventListener is not a function"). An event
  // with no listener yet waits (bounded: the oldest give way) — a client
  // that wires late still gets its attach.
  private fire(kind: SocketKind, handler: SocketHandler, event: Event): void {
    if (handler !== null) handler(event);
    else {
      const queued = this.waiting.get(kind) ?? [];
      if (queued.length >= 500) queued.shift();
      queued.push(event);
      this.waiting.set(kind, queued);
    }
    this.dispatchEvent(event);
  }

  private refuse(message: string): void {
    const event =
      typeof ErrorEvent === "function"
        ? new ErrorEvent("error", { message })
        : Object.assign(new Event("error"), { message });
    this.fire("error", this._error, event);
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
      "close",
      this._close,
      typeof CloseEvent === "function"
        ? new CloseEvent("close")
        : (new Event("close") as CloseEvent),
    );
  }
}

export function isTerminalStreamUrl(url: string): boolean {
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

export class DroverCatalogSocket extends EventTarget {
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
    super();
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

  // Both listener dialects hear every event: the on* properties (the
  // pipe-mode readers) and addEventListener (the pty-mode client — its
  // first call is `socket.addEventListener`, and a shim without it died
  // in "Reconnecting… n.addEventListener is not a function").
  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
    this.dispatchEvent(event);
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
        : (Object.assign(new Event("close"), { code: 1000 }) as CloseEvent),
    );
  }
}


export function isTerminalCatalogStreamUrl(url: string): { workspaceId: string | null } | null {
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
export const unmappedWsPaths = new Set<string>();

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
      if (isWorktreeCatalogStreamUrl(u)) {
        const shell = tauri();
        if (shell !== null) {
          report(`WS ${new URL(u).pathname}`, "mapped");
          // The fleet adapts no worktrees (the roster door says so): the
          // desk's destination picker reads its catalog through the
          // mapped REST doors, and this stream's honest life is the
          // profiles-lifecycle one — open, nothing to say (a catalog
          // that never changes sends no frames). The desk-boot pass
          // (1375) found the door falling through to the native fail;
          // their facade backed off to polls — a live stream that IS
          // silence is the same truth with the transport their code
          // keeps open.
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

// The desk's destination picker keeps its worktree stream open next to
// the REST catalog doors (the worktree-catalog-stream hook): a quiet
// socket IS the fleet's word — nothing was ever adapted.
export function isWorktreeCatalogStreamUrl(url: string): boolean {
  try {
    return new URL(url, "http://drover.local").pathname === "/api/worktrees/catalog-stream";
  } catch {
    return false;
  }
}

// A socket that only opens: the bus carries no profile news, and their
// daemon's own stream would say nothing here either.
export class DroverQuietSocket extends EventTarget {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private closed = false;

  constructor() {
    super();
    queueMicrotask(() => this.open());
  }

  private open(): void {
    if (this.closed) return;
    this.fire(this.onopen, new Event("open"));
  }

  // Both listener dialects hear every event: the on* properties (the
  // pipe-mode readers) and addEventListener (the pty-mode client — its
  // first call is `socket.addEventListener`, and a shim without it died
  // in "Reconnecting… n.addEventListener is not a function").
  private fire(handler: ((event: Event) => void) | null, event: Event): void {
    if (handler !== null) handler(event);
    this.dispatchEvent(event);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (Object.assign(new Event("close"), { code: 1000 }) as CloseEvent),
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

/** The terminals: the fleet's panes, their sockets, and the transport shims. */
export async function routeTerminals(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  const wsInputRequests = /^\/api\/workspaces\/([^/]+)\/terminals\/input-requests$/.exec(path);
  if (wsInputRequests && method === "GET") {
    // The fleet has no structured input queue — a pane waiting on you is
    // instances.needs_attention and a loop-request gate, not this shape.
    report(key, "mapped");
    return Promise.resolve(json(200, { pending: [], resolved: [] }));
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
  return null;
}
