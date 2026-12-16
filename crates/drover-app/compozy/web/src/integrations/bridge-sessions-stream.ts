// The session-catalog stream and the desk it serves: the row model the
// catalog answers from (sessionRows/fleetCounts — the hosts' dialog
// index and the fleet's own count words), the WM-layer constants and
// scopes, the revision/desk change detector, and the WS shim
// (DroverSessionCatalogSocket — one snapshot fence, then diffs off the
// "state" bus; the 682/695 era). Cut verbatim from bridge-sessions.ts
// (0.11 re-tightening, 1096: the module drifted past the house <1000
// as the doors grew). Zero behavior change — the entry's re-export
// chain carries every name exactly as before.
import type { Listen, Snapshot, Tauri } from "./bridge-core";
import { instanceRows, iso, snapshot, sseFrame } from "./bridge-core";

export type SessionRow = {
  created_at: string;
  id: string;
  name?: string;
  profile_id: string;
  profile_name: string;
  state: "active" | "stopped";
  updated_at: string;
};

export function sessionRows(snap: Snapshot): SessionRow[] {
  const rows: SessionRow[] = [];
  for (const agent of snap.agents) {
    for (const d of agent.dialogs ?? []) {
      const at = iso(d.updated || 0);
      rows.push({
        // The autoscan index has no birth time — the required field
        // carries the same last-activity word, not an invented date.
        created_at: at,
        id: d.id,
        name: d.title,
        // The profile word is the registry's: one permanent profile
        // ("default" — the word the catalog frames and /api/profiles
        // speak). Their SessionPayload requires the fields; their
        // launcher groups by them.
        profile_id: SESSION_PROFILE_ID,
        profile_name: SESSION_PROFILE_NAME,
        // The row's agent is the host whose autoscan index holds the
        // dialog, the workspace is the one desk — their dialog renders
        // the agent identity from these words (a missing agent_name
        // crashed their shell's render, wave 760's live find).
        agent_name: agent.name,
        workspace_id: SESSION_WORKSPACE_ID,
        state: d.live ? "active" : "stopped",
        updated_at: at,
      });
    }
  }
  // Newest activity first — their list is a "what moved last" board.
  rows.sort((a, b) => (a.updated_at < b.updated_at ? 1 : -1));
  return rows;
}

export function fleetCounts(snap: Snapshot): {
  needs_you: number;
  working: number;
  waiting: number;
  done: number;
  live_dialogs: number;
  instances_needing_attention: number;
} {
  const paneStates = snap.agents.flatMap((a) => a.panes.map((p) => p.state ?? ""));
  const needs_you = snap.workflows.filter((w) => w.lane === "needs_you").length;
  const done = snap.workflows.filter((w) => w.lane === "done").length;
  const waiting = paneStates.filter((s) => s === "waiting").length;
  const working = paneStates.filter((s) => s === "working").length;
  const instances_needing_attention = snap.agents.filter((a) => {
    const paneWaiting = a.panes.some((p) => p.state === "waiting");
    const gated = snap.workflows.some(
      (w) => w.lane === "needs_you" && w.dst_agent === a.name,
    );
    return !a.send_only && (paneWaiting || gated);
  }).length;
  const live_dialogs = snap.agents.reduce(
    (n, a) => n + (a.dialogs ?? []).filter((d) => d.live).length,
    0,
  );
  return { needs_you, working, waiting, done, live_dialogs, instances_needing_attention };
}

// The catalog page. One page carries the whole index: has_more stays
// false, so their infinite query settles after the first read. q (their
// search covers id/name/agent/provider — ours also matches the host's
// name) and state filter exactly; filters that talk about concepts the

// ---- the window-manager layer (0.6 chunk 3): the OS shell's desks. ----
// Their shell asks five questions on boot and on every change: "what does
// the workspace look like" (GET snapshot), "save this layout" (PUT
// layout), "who am I here" (POST clients), "is there an upgrade pending"
// (POST migration) and, since #27, "do this" (POST commands). The fleet
// has no web windows of its own — but their chrome applies the COMMAND
// RESULT itself (reconcileWindowManagerSnapshot, runtime-core:401), so
// the bridge can BE the daemon: it executes the window-opening verbs on
// one in-memory desk and answers with the whole post-command snapshot at
// a new revision. A save against a stale revision is refused the way
// their daemon refuses it (window_manager_revision_conflict), because
// the bridge IS the daemon as far as the wire is concerned.

// The desk store: one revision integer + the desk itself. The revision
// advances only when an applied command or save changes the desk.
export const SESSION_WORKSPACE_ID = "drover";
export const SESSION_PROFILE_ID = "drover";
export const SESSION_PROFILE_NAME = "default";

export function sessionCatalogScope(pathname: string): boolean {
  // The query (all_workspaces, all_profiles, profile, last_event_id)
  // names scopes of one fleet — the same rows under every label. The
  // resume cursor exists on their side only: our stream keeps no
  // cursor, every open re-reads the whole truth via their open wake.
  return pathname === "/api/sessions/catalog-stream";
}

export function isSessionCatalogStreamUrl(url: string): boolean {
  try {
    return sessionCatalogScope(new URL(url).pathname);
  } catch {
    return false;
  }
}

export function sessionChanged(
  row: SessionRow,
  kind: "upserted" | "deleted"
): Record<string, unknown> {
  const payload: Record<string, unknown> = {
    kind,
    session_id: row.id,
    workspace_id: SESSION_WORKSPACE_ID,
    profile_id: SESSION_PROFILE_ID,
    profile_name: SESSION_PROFILE_NAME,
  };
  if (row.name !== undefined) payload.name = row.name;
  return payload;
}

// The instance diff reads what an instance IS, not the stamps:
// created_at speaks the boot, updated_at the snapshot's publish stamp —
// neither churns per answer, and a stamp-only move is not instance
// news. The now-phrase IS news and stays signed: a gate landing on an
// ALREADY-waiting pane moves the phrase ("Waiting for your input" →
// "Waiting for your answer") while activity and needs_attention stand
// still — only the signature catches it (the pin holds this).
export const INSTANCE_STAMP_KEYS = new Set(["created_at", "updated_at"]);

export function instanceSignatures(snap: Snapshot | null): Map<string, string> {
  const signatures = new Map<string, string>();
  if (snap === null) return signatures;
  for (const row of instanceRows(snap)) {
    signatures.set(
      row.id,
      JSON.stringify(row, (key, value) => (INSTANCE_STAMP_KEYS.has(key) ? undefined : value)),
    );
  }
  return signatures;
}

export class DroverSessionCatalogSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private readonly t: Tauri;
  private closed = false;
  private unlisten: (() => void) | null = null;
  private lastSessions: SessionRow[] | null = null;
  private lastInstances: Map<string, string> | null = null;

  constructor(t: Tauri) {
    this.t = t;
    queueMicrotask(() => void this.open());
  }

  private async open(): Promise<void> {
    const listen: Listen | null = this.t.event?.listen ?? null;
    if (listen === null) {
      this.refuse("drover: the shell exposes no event bus — a silent catalog stream serves nobody");
      return;
    }
    this.fire(this.onopen, new Event("open"));
    // The baseline is the fleet's truth at subscribe; the frames are the
    // changes after. Their daemon's frames mean the same thing: what
    // moved since you listened, not what exists.
    try {
      const s = (await this.t.core.invoke("state").catch(() => null)) as Snapshot | null;
      if (this.closed) return;
      this.lastSessions = s ? sessionRows(s) : [];
      this.lastInstances = instanceSignatures(s);
    } catch {
      if (this.closed) return;
      this.lastSessions = [];
      this.lastInstances = new Map();
    }
    this.unlisten = await listen("state", (e) => this.onState(e.payload));
  }

  private onState(payload: unknown): void {
    if (this.closed || this.lastSessions === null || this.lastInstances === null) return;
    if (payload === null || typeof payload !== "object") return;
    const snap = payload as Snapshot;
    const rows = sessionRows(snap);
    // Session changes: appeared, renamed, live/stopped flipped — their
    // daemon upserts on every change ("interaction reads whose every
    // change upserts a session"); gone — deleted. A pane flip that
    // leaves the dialog index untouched is not this stream's news.
    const prevById = new Map(this.lastSessions.map((r) => [r.id, r]));
    const nextIds = new Set(rows.map((r) => r.id));
    for (const row of rows) {
      const prev = prevById.get(row.id);
      if (
        prev === undefined ||
        prev.name !== row.name ||
        prev.state !== row.state ||
        prev.updated_at !== row.updated_at
      ) {
        this.deliver(sseFrame("session_catalog_changed", sessionChanged(row, "upserted")));
      }
    }
    for (const row of this.lastSessions) {
      if (!nextIds.has(row.id)) {
        this.deliver(sseFrame("session_catalog_changed", sessionChanged(row, "deleted")));
      }
    }
    this.lastSessions = rows;
    // Instance changes: the badge words (activity, needs_attention, the
    // pause state) moved for that host — one frame, the full row.
    const signatures = instanceSignatures(snap);
    for (const row of instanceRows(snap)) {
      if (signatures.get(row.id) !== this.lastInstances.get(row.id)) {
        this.deliver(sseFrame("agent_instance.updated", row));
      }
    }
    this.lastInstances = signatures;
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
        : (Object.assign(new Event("close"), { code: 1000 }) as CloseEvent),
    );
  }
}

