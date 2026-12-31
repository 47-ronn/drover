// The window-manager desk: its in-memory model, snapshot, and error words (commands ride the entry until slice 3).
// Cut verbatim from drover-bridge.ts (0.11 slice 2). Zero behavior change.
import { BOOTED_AT, json, nowIso, snapshot } from "./bridge-core";
import { SESSION_WORKSPACE_ID } from "./bridge-sessions";


export let wmRevision = 0;

export function windowManagerRevision(): number {
  return wmRevision;
}

// The desk's change stamp: it moves EXACTLY when the revision moves (the
// 678/1053 law — a stamp their schema carries must not move without
// news). A per-answer nowIso said "changed right now" on every poll,
// heartbeat frame and command result; the desk's honest word is WHEN IT
// LAST CHANGED — the boot at birth, the bump's moment at every applied
// command or save.
export let wmUpdatedAt = BOOTED_AT;

export const WM_DESKTOP_ID = "desk";

// ---- the in-memory desk (#27): windows live in tabs on the ONE desktop.
// A tab's root is a leaf (one window) or a split tree of leaves (the
// `insert_tiled` placement). Their chrome renders whatever this snapshot
// says — the fleet's honesty lives in what the executor accepts.

export interface WmRoute {
  pathname: string;
  search: Record<string, unknown>;
}

export interface WmWindow {
  id: string;
  app: string;
  instance_key: string | null;
  route: WmRoute;
  nav_stack: WmRoute[];
  tab_id: string;
}

export type WmNode =
  | { id: string; kind: "leaf"; window_id: string }
  | {
      id: string;
      kind: "split";
      axis: "horizontal" | "vertical";
      children: WmNode[];
      weights: number[];
    };

export interface WmTab {
  id: string;
  pinned: boolean;
  root: WmNode;
}

export let wmClosedEntries = 0;
export let wmActiveTabId = "";
export let wmFocusedWindowId = "";
export let wmSeq = 0;
export const wmWindows = new Map<string, WmWindow>();
export const wmTabs = new Map<string, WmTab>(); // insertion order IS the tab bar order

// The desk's registered client (their shell attaches once per boot): the
// one identity the command results speak for when they carry a view.
export let wmClientId = "";
export let wmClientKind = "shell";
export let wmClientConnectedAt = "";
export let wmClientViewRevision = 0;

/** A fresh desk: the boot state (tests reset to it between contracts). */
export function resetWindowManagerDesk(): void {
  wmRevision = 0;
  wmUpdatedAt = BOOTED_AT;
  wmClosedEntries = 0;
  wmActiveTabId = "";
  wmFocusedWindowId = "";
  wmSeq = 0;
  wmWindows.clear();
  wmTabs.clear();
  wmClientId = "";
  wmClientKind = "shell";
  wmClientConnectedAt = "";
  wmClientViewRevision = 0;
}

export function wmNextId(prefix: string): string {
  wmSeq += 1;
  return `${prefix}-${wmSeq}`;
}

/** The desk moved: the revision and its stamp advance TOGETHER — one
 * truth, two fields (their diff words agree; a stamp that moved without
 * a revision, or a revision without a stamp, is a lie about WHEN). */
function bumpWmRevision(): number {
  wmRevision += 1;
  wmUpdatedAt = nowIso();
  return wmRevision;
}

/** Their strict route shape: a "/"-rooted pathname and a plain search object. */
export function wmRouteOf(raw: unknown): WmRoute | null {
  if (raw === null || typeof raw !== "object") return null;
  const route = raw as Record<string, unknown>;
  if (typeof route.pathname !== "string" || !route.pathname.startsWith("/")) return null;
  if (route.search === undefined) return { pathname: route.pathname, search: {} };
  // An array is not their z.record — storing one would poison the next
  // read with a snapshot their chrome refuses to parse.
  if (route.search === null || typeof route.search !== "object" || Array.isArray(route.search)) {
    return null;
  }
  return { pathname: route.pathname, search: route.search as Record<string, unknown> };
}

export function wmTabOfWindow(windowId: string): WmTab | null {
  const win = wmWindows.get(windowId);
  return win ? (wmTabs.get(win.tab_id) ?? null) : null;
}

export function wmLeafIds(node: WmNode): string[] {
  return node.kind === "leaf" ? [node.window_id] : node.children.flatMap(wmLeafIds);
}

/** Removes the window's leaf; a split down to one child collapses into it. */
export function wmRemoveLeaf(node: WmNode, windowId: string): WmNode | null {
  if (node.kind === "leaf") return node.window_id === windowId ? null : node;
  const children = node.children
    .map((child) => wmRemoveLeaf(child, windowId))
    .filter((child): child is WmNode => child !== null);
  if (children.length === node.children.length) return node;
  if (children.length === 1) return children[0]!;
  return { ...node, children, weights: children.map(() => 1) };
}

/** The lead leaf of a tab — the window its bar slot speaks for. */
export function wmLeadOfTab(tab: WmTab | null): string {
  const leaves = tab === null ? [] : wmLeafIds(tab.root);
  return leaves[0] ?? "";
}

/** The desk's honest focus: what was focused, else the active tab's lead. */
export function wmLiveFocusedId(): string {
  if (wmFocusedWindowId !== "" && wmWindows.has(wmFocusedWindowId)) return wmFocusedWindowId;
  return wmLeadOfTab(wmTabs.get(wmActiveTabId) ?? null);
}

/**
 * The registered client's view — ONE builder so the registration and the
 * command results can never drift apart (their strict client-view schema
 * has no room for two truths).
 *
 * Focus lives HERE, not in the snapshot: their runtime reads
 * `focused_window_id` from this view (`client?.focusedWindowId`), and
 * every focus-dependent verb their menus dispatch (Close window,
 * Arrange, Swap) rides it. A desk that never says what it focuses makes
 * those items enabled-but-silent — found live in 761: eight windows
 * open, Close window clicked, zero commands crossed the wire.
 */
export function wmClientViewPayload(
  workspaceId: string,
  presentationRevision: number
): Record<string, unknown> {
  const focused = wmLiveFocusedId();
  const activeTab = wmTabs.get(wmActiveTabId) ?? null;
  const inSplit =
    activeTab !== null && activeTab.root.kind === "split" && wmLeafIds(activeTab.root).length > 1;
  return {
    workspace_id: workspaceId,
    client_id: wmClientId,
    kind: wmClientKind === "shell" ? "shell" : "browser",
    presentation_revision: presentationRevision,
    context_revision: 1,
    active_desktop_id: WM_DESKTOP_ID,
    ...(focused !== "" ? { focused_window_id: focused } : {}),
    focus_order: focused !== "" ? [focused] : [],
    active_tab: wmActiveTabId !== "" ? { [WM_DESKTOP_ID]: wmActiveTabId } : {},
    palette_context: {
      window_focused: focused !== "",
      window_in_split: inSplit,
      window_stacked: inSplit,
      desktop_window_count: wmWindows.size,
      scope_global: true,
      shell_desktop: wmClientKind === "shell",
      workspace_trusted: true,
    },
    // The registration's stamp, never a per-answer one: before any
    // registration the field speaks the process boot (the one-stamp law
    // — a stamp their client-view schema carries must not churn per
    // call), after it the one moment the client attached.
    connected_at: wmClientConnectedAt === "" ? BOOTED_AT : wmClientConnectedAt,
    attachment_token: `tok-${wmClientId}`,
    global_shortcuts: [],
  };
}

/** The empty desk's payload — ONE builder so the GET door, the command
 * results and the stream's snapshot frame can never drift apart (their
 * strict snapshot schema has no room for two truths). */
export function windowManagerSnapshotPayload(workspaceId: string): Record<string, unknown> {
  const wireNode = (node: WmNode): Record<string, unknown> =>
    node.kind === "leaf"
      ? { id: node.id, kind: "leaf", window_id: node.window_id }
      : {
          id: node.id,
          kind: "split",
          axis: node.axis,
          children: node.children.map(wireNode),
          weights: node.weights,
        };
  const windows: Record<string, unknown> = {};
  for (const win of wmWindows.values()) {
    windows[win.id] = {
      id: win.id,
      app: win.app,
      ...(win.instance_key !== null ? { instance_key: win.instance_key } : {}),
      route: win.route,
      nav_stack: win.nav_stack,
      desktop_id: WM_DESKTOP_ID,
      tab_id: win.tab_id,
    };
  }
  return {
    version: 6,
    workspace_id: workspaceId,
    revision: wmRevision,
    desktops: [
      {
        id: WM_DESKTOP_ID,
        name: "drover",
        order: 0,
        tabs: [...wmTabs.values()].map((tab) => ({
          id: tab.id,
          pinned: tab.pinned,
          root: wireNode(tab.root),
        })),
        active_tab_id: wmActiveTabId,
      },
    ],
    windows,
    closed_entry_count: wmClosedEntries,
    overrides: {},
    migration: null,
    updated_at: wmUpdatedAt,
  };
}

export function mapWindowManagerSnapshot(workspaceId: string): Response {
  return json(200, windowManagerSnapshotPayload(workspaceId));
}

export function wmErrorBody(
  status: number,
  code: string,
  workspaceId: string,
  extra: Record<string, unknown>
): Record<string, unknown> {
  return { error: code.replace(/_/g, " "), code, workspace_id: workspaceId, ...extra };
}

export function wmError(status: number, code: string, workspaceId: string, extra: Record<string, unknown>): Response {
  return json(status, wmErrorBody(status, code, workspaceId, extra));
}



export function mapWindowManagerLayoutApply(
  workspaceId: string,
  expectedRevision: number | null
): Response {
  if (expectedRevision !== null && expectedRevision < wmRevision) {
    // Their daemon's own refusal: the caller's cache is behind the store.
    return wmError(409, "window_manager_revision_conflict", workspaceId, {
      current_revision: wmRevision,
    });
  }
  bumpWmRevision();
  return json(200, { snapshot: { revision: wmRevision }, applied: true, diagnostics: [] });
}

// ---- the desk executor (#27). Their chrome dispatches window commands
// when its surfaces ask (Go menu, dock, session rows, tab bar); the
// answer is their ContractWindowManagerCommandResult — the whole
// post-command snapshot at a new revision, which their runtime applies
// itself. Refusals speak their error enum (their pill's own words).

interface WmAnswer {
  status: number;
  body: Record<string, unknown>;
}

function wmApplied(
  workspaceId: string,
  changes: Record<string, unknown>,
  withClientView = false
): WmAnswer {
  bumpWmRevision();
  let client: Record<string, unknown> | undefined;
  if (withClientView && wmClientId !== "") {
    // The view moves only when focus moved; a newer presentation
    // revision is what their runtime's adoptClient accepts.
    wmClientViewRevision += 1;
    client = wmClientViewPayload(workspaceId, wmClientViewRevision);
  }
  return {
    status: 200,
    body: {
      snapshot: windowManagerSnapshotPayload(workspaceId),
      applied: true,
      changes,
      diagnostics: [],
      ...(client !== undefined ? { client } : {}),
    },
  };
}

function wmRefused(
  status: number,
  code: string,
  workspaceId: string,
  extra: Record<string, unknown> = {}
): WmAnswer {
  return { status, body: wmErrorBody(status, code, workspaceId, extra) };
}

/** Focus-adjacent verbs: the window's tab becomes the desk's active tab. */
function wmFocusWindow(workspaceId: string, windowId: string): WmAnswer {
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  wmActiveTabId = win.tab_id;
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, { window_ids: [win.id], tab_ids: [win.tab_id] }, true);
}

/** Opens `win` in its own tab: after the active tab, or after the tab of
 * `stack_target_window_id` (their "as a tab right after afterWindowId's
 * tab" policy). */
function wmOpenInTab(workspaceId: string, win: WmWindow, stackTarget: string): WmAnswer {
  const afterTabId = stackTarget !== "" ? (wmWindows.get(stackTarget)?.tab_id ?? wmActiveTabId) : wmActiveTabId;
  const tab: WmTab = { id: wmNextId("t"), pinned: false, root: { id: wmNextId("n"), kind: "leaf", window_id: win.id } };
  const ordered = new Map<string, WmTab>();
  for (const [tabId, entry] of wmTabs) {
    ordered.set(tabId, entry);
    if (tabId === afterTabId) ordered.set(tab.id, tab);
  }
  if (!ordered.has(tab.id)) ordered.set(tab.id, tab);
  wmTabs.clear();
  for (const [tabId, entry] of ordered) wmTabs.set(tabId, entry);
  win.tab_id = tab.id;
  wmWindows.set(win.id, win);
  wmActiveTabId = tab.id;
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, { window_ids: [win.id], tab_ids: [tab.id] }, true);
}

/** `insert_tiled`: the window splits into the ACTIVE tab beside its
 * window — the edge words choose the axis and the side. No window to
 * split beside is their topology refusal, not a silent tab. */
function wmOpenTiled(workspaceId: string, win: WmWindow, edge: string): WmAnswer {
  const tab = wmActiveTabId !== "" ? (wmTabs.get(wmActiveTabId) ?? null) : null;
  if (tab === null || wmLeafIds(tab.root).length === 0) {
    return wmRefused(400, "window_manager_invalid_topology", workspaceId);
  }
  win.tab_id = tab.id;
  const horizontal = edge !== "top" && edge !== "bottom";
  const leaf: WmNode = { id: wmNextId("n"), kind: "leaf", window_id: win.id };
  const children = edge === "left" || edge === "top" ? [leaf, tab.root] : [tab.root, leaf];
  tab.root = {
    id: wmNextId("s"),
    kind: "split",
    axis: horizontal ? "horizontal" : "vertical",
    children,
    weights: children.map(() => 1),
  };
  wmWindows.set(win.id, win);
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, {
    window_ids: [win.id],
    tab_split: wmLeafIds(tab.root),
  }, true);
}

function wmOpenWindow(workspaceId: string, payload: Record<string, unknown>): WmAnswer {
  const raw = payload.window;
  if (raw === null || typeof raw !== "object") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const win = raw as Record<string, unknown>;
  const id = typeof win.id === "string" ? win.id.trim() : "";
  const app = typeof win.app === "string" ? win.app.trim() : "";
  if (id === "" || app === "") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  if (
    typeof win.desktop_id === "string" &&
    win.desktop_id !== "" &&
    win.desktop_id !== WM_DESKTOP_ID
  ) {
    return wmRefused(400, "window_manager_desktop_not_found", workspaceId);
  }
  const route = win.route === undefined ? { pathname: "/", search: {} } : wmRouteOf(win.route);
  if (route === null) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  if (wmWindows.has(id)) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const entry: WmWindow = {
    id,
    app,
    instance_key: typeof win.instance_key === "string" ? win.instance_key : null,
    route,
    nav_stack: [route],
    tab_id: "",
  };
  const tiled = win.insert_tiled === true;
  const edge = typeof win.insert_edge === "string" ? win.insert_edge : "right";
  return tiled
    ? wmOpenTiled(workspaceId, entry, edge)
    : wmOpenInTab(
        workspaceId,
        entry,
        typeof win.stack_target_window_id === "string" ? win.stack_target_window_id : ""
      );
}

function wmNavigateWindow(workspaceId: string, payload: Record<string, unknown>): WmAnswer {
  const windowId = typeof payload.window_id === "string" ? payload.window_id : "";
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  const mode = payload.mode;
  if (mode === "pop") {
    // Their contract: pop travels WITHOUT a route ("strict decode rejects
    // a non-empty route alongside it"), and the stack boundary refuses
    // with their history word.
    if (payload.route !== undefined) {
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    if (win.nav_stack.length <= 1) {
      return wmRefused(400, "window_manager_history_boundary", workspaceId);
    }
    win.nav_stack = win.nav_stack.slice(0, -1);
    win.route = win.nav_stack[win.nav_stack.length - 1]!;
    return wmApplied(workspaceId, { window_ids: [win.id] });
  }
  if (mode !== undefined && mode !== "push" && mode !== "replace") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const route = wmRouteOf(payload.route);
  if (route === null) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  win.nav_stack = mode === "push" ? [...win.nav_stack, route] : [route];
  win.route = route;
  if (typeof payload.instance_key === "string") win.instance_key = payload.instance_key;
  return wmApplied(workspaceId, { window_ids: [win.id] });
}

function wmCloseWindow(workspaceId: string, payload: Record<string, unknown>): WmAnswer {
  const windowId = typeof payload.window_id === "string" ? payload.window_id : "";
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  const scope = payload.scope ?? "tab";
  if (scope !== "tab") {
    // The gestures the desk serves close one tab; group/right/left/all
    // sweeps keep the fleet's honest 503 (their pill's own word).
    return wmRefused(503, "window_manager_unavailable", workspaceId);
  }
  // the closed tab's bar position, read BEFORE the map loses it — the
  // neighbour falls to the same slot (found live-adjacent in 761: closing
  // the ACTIVE tab emptied the active slot instead of its neighbour)
  const barPosition = [...wmTabs.keys()].indexOf(win.tab_id);
  const tab = wmTabs.get(win.tab_id);
  wmWindows.delete(windowId);
  wmClosedEntries += 1;
  let closedTab: string | null = null;
  if (tab !== undefined) {
    const root = wmRemoveLeaf(tab.root, windowId);
    if (root === null) {
      wmTabs.delete(tab.id);
      closedTab = tab.id;
    } else {
      tab.root = root;
    }
  }
  if (closedTab !== null && wmActiveTabId === closedTab) {
    const keys = [...wmTabs.keys()];
    wmActiveTabId = keys[Math.min(Math.max(barPosition, 0), keys.length - 1)] ?? "";
  }
  // A closed window takes its focus with it: the view re-seats to the
  // active tab's lead (or to no window) so their menus keep speaking the
  // desk's truth.
  if (wmFocusedWindowId === windowId) {
    wmFocusedWindowId = wmLiveFocusedId();
  }
  return wmApplied(workspaceId, {
    window_ids: [windowId],
    ...(closedTab !== null ? { tab_ids: [closedTab] } : {}),
  }, true);
}

/**
 * `layout.arrange` (their Window › Arrange): the participants, anchor
 * first, gather into ONE split tab — the anchor's tab keeps its bar
 * position, every other participant leaves its tab (emptied tabs leave
 * with them), and the split becomes the active, focused surface.
 */
function wmArrangeTree(windowIds: string[], arrangement: string): WmNode {
  const leaves = windowIds.map<WmNode>((windowId) => ({
    id: wmNextId("n"),
    kind: "leaf",
    window_id: windowId,
  }));
  const flat = (axis: "horizontal" | "vertical", children: WmNode[]): WmNode => ({
    id: wmNextId("s"),
    kind: "split",
    axis,
    children,
    weights: children.map(() => 1),
  });
  if (arrangement === "horizontal") return flat("horizontal", leaves);
  if (arrangement === "main_stack") {
    // the main window reads larger than the stack beneath it
    return {
      id: wmNextId("s"),
      kind: "split",
      axis: "vertical",
      children: leaves,
      weights: leaves.map((_, index) => (index === 0 ? 2 : 1)),
    };
  }
  // grid: consecutive pairs share a row; an odd tail keeps its own row.
  // One row IS the tab — wrapping it would birth a split with a single
  // child, and their contract refuses that tree on parse ("Couldn't
  // change the window layout", found live in 761 with two windows).
  const rows: WmNode[][] = [];
  for (let index = 0; index < leaves.length; index += 2) {
    rows.push(leaves.slice(index, index + 2));
  }
  if (rows.length === 1) {
    return rows[0]!.length === 1 ? rows[0]![0]! : flat("horizontal", rows[0]!);
  }
  return flat("vertical", rows.map((row) => (row.length === 1 ? row[0]! : flat("horizontal", row))));
}

function wmArrangeLayout(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const desktop = body.desktop_id;
  if (typeof desktop !== "string" || desktop === "") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  if (desktop !== WM_DESKTOP_ID) {
    return wmRefused(400, "window_manager_desktop_not_found", workspaceId);
  }
  const arrangement = body.arrangement;
  if (arrangement !== "horizontal" && arrangement !== "grid" && arrangement !== "main_stack") {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const ids = Array.isArray(body.window_ids)
    ? body.window_ids.filter((id): id is string => typeof id === "string")
    : [];
  if (ids.length < 2 || new Set(ids).size !== ids.length) {
    // their builder never sends fewer than two participants or a dupe
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  for (const id of ids) {
    if (!wmWindows.has(id)) {
      return wmRefused(400, "window_manager_window_not_found", workspaceId);
    }
  }
  const anchor = wmWindows.get(ids[0]!)!;
  const anchorTab = wmTabs.get(anchor.tab_id)!;
  for (const id of ids.slice(1)) {
    const win = wmWindows.get(id)!;
    const sourceTab = wmTabs.get(win.tab_id);
    win.tab_id = anchorTab.id;
    wmWindows.set(id, win);
    if (sourceTab !== undefined && sourceTab.id !== anchorTab.id) {
      const root = wmRemoveLeaf(sourceTab.root, id);
      if (root === null) wmTabs.delete(sourceTab.id);
      else sourceTab.root = root;
    }
  }
  anchorTab.root = wmArrangeTree(ids, arrangement);
  wmActiveTabId = anchorTab.id;
  wmFocusedWindowId = ids[0]!;
  return wmApplied(
    workspaceId,
    { window_ids: ids, tab_ids: [anchorTab.id], tab_split: ids },
    true,
  );
}

/** `window.swap` (their Window › Swap): the two leaves trade places in
 * their shared tab's tree; on-screen neighbours live in one tab. */
function wmSwapWindows(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const first = typeof body.first_window_id === "string" ? body.first_window_id : "";
  const second = typeof body.second_window_id === "string" ? body.second_window_id : "";
  const a = wmWindows.get(first);
  const b = wmWindows.get(second);
  if (a === undefined || b === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  if (first === second || a.tab_id !== b.tab_id) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const swap = (node: WmNode): void => {
    if (node.kind === "leaf") {
      if (node.window_id === first) node.window_id = second;
      else if (node.window_id === second) node.window_id = first;
      return;
    }
    node.children.forEach(swap);
  };
  const tab = wmTabs.get(a.tab_id)!;
  swap(tab.root);
  return wmApplied(workspaceId, { window_ids: [first, second] });
}

/** `layout.balance` (their Window › Arrange › Balance sizes): the named
 * split's weights even out; a whole-tab balance evens every split in it. */
function wmBalanceLayout(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const splitId = typeof body.split_id === "string" ? body.split_id : "";
  const tabId = typeof body.tab_id === "string" ? body.tab_id : "";
  const even = (node: WmNode): number => {
    if (node.kind === "leaf") return 0;
    let touched = 0;
    if (splitId === "" || node.id === splitId) {
      node.weights = node.children.map(() => 1);
      touched += 1;
    }
    node.children.forEach((child) => {
      touched += even(child);
    });
    return touched;
  };
  if (splitId !== "") {
    const tab = [...wmTabs.values()].find((candidate) => wmNodeIds(candidate.root).has(splitId));
    if (tab === undefined) {
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    const touched = even(tab.root);
    if (touched === 0) {
      // a leaf id is not a split their balance can even
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    return wmApplied(workspaceId, { node_ids: [splitId] });
  }
  if (tabId !== "") {
    const tab = wmTabs.get(tabId);
    if (tab === undefined) {
      return wmRefused(400, "window_manager_invalid_command", workspaceId);
    }
    const touched = even(tab.root);
    if (touched === 0) {
      return wmRefused(400, "window_manager_invalid_topology", workspaceId);
    }
    return wmApplied(workspaceId, { node_ids: [tabId] });
  }
  return wmRefused(400, "window_manager_invalid_command", workspaceId);
}

/** Node ids of a tab's tree — the balance guard's membership read. */
function wmNodeIds(node: WmNode, into: Set<string> = new Set()): Set<string> {
  into.add(node.id);
  if (node.kind === "split") node.children.forEach((child) => wmNodeIds(child, into));
  return into;
}

/**
 * `window.move` with placement "tab" (their Window › "Move to new tab"):
 * a split member becomes its own tab right after its source. The drag
 * placements (into a neighbour's side) are gestures the desk's menus
 * never dispatch — they keep the honest 503.
 */
function wmMoveWindow(workspaceId: string, body: Record<string, unknown>): WmAnswer {
  const windowId = typeof body.window_id === "string" ? body.window_id : "";
  const win = wmWindows.get(windowId);
  if (win === undefined) {
    return wmRefused(400, "window_manager_window_not_found", workspaceId);
  }
  const desktop = body.destination_desktop_id;
  if (desktop !== WM_DESKTOP_ID) {
    return wmRefused(400, typeof desktop === "string" && desktop !== "" && desktop !== WM_DESKTOP_ID
      ? "window_manager_desktop_not_found"
      : "window_manager_invalid_command", workspaceId);
  }
  if (body.placement !== "tab" || body.move_group === true) {
    return wmRefused(503, "window_manager_unavailable", workspaceId);
  }
  const sourceTab = wmTabs.get(win.tab_id);
  if (sourceTab === undefined || wmLeafIds(sourceTab.root).length <= 1) {
    // their client never sends it: a single-window tab has nothing to unsplit
    return wmRefused(400, "window_manager_invalid_topology", workspaceId);
  }
  const sourceTabId = sourceTab.id;
  const root = wmRemoveLeaf(sourceTab.root, windowId);
  if (root === null) wmTabs.delete(sourceTabId);
  else sourceTab.root = root;
  const tab: WmTab = { id: wmNextId("t"), pinned: false, root: { id: wmNextId("n"), kind: "leaf", window_id: win.id } };
  const ordered = new Map<string, WmTab>();
  for (const [tabId, entry] of wmTabs) {
    ordered.set(tabId, entry);
    if (tabId === sourceTabId) ordered.set(tab.id, tab);
  }
  if (!ordered.has(tab.id)) ordered.set(tab.id, tab);
  wmTabs.clear();
  for (const [tabId, entry] of ordered) wmTabs.set(tabId, entry);
  win.tab_id = tab.id;
  wmWindows.set(win.id, win);
  wmActiveTabId = tab.id;
  wmFocusedWindowId = win.id;
  return wmApplied(workspaceId, {
    window_ids: [win.id],
    tab_ids: [tab.id],
    tab_unsplit: [win.id],
  }, true);
}

/**
 * The commands door's half: parse has already handed us the body (or
 * null). The revision fence matches their daemon's own rule (a caller
 * behind the store meets the conflict word and its recovery re-reads).
 */
export function wmApplyCommand(
  workspaceId: string,
  raw: Record<string, unknown> | null
): WmAnswer {
  const expected = raw?.expected_revision;
  if (typeof expected === "number" && expected !== wmRevision) {
    // Behind OR ahead: the caller's cache and the store disagree — their
    // conflict recovery re-reads (authoritatively when ahead) and retries.
    return wmRefused(409, "window_manager_revision_conflict", workspaceId, {
      current_revision: wmRevision,
    });
  }
  const commandId = raw?.command_id;
  const payload = raw?.payload;
  if (
    typeof commandId !== "string" ||
    commandId === "" ||
    payload === null ||
    typeof payload !== "object"
  ) {
    return wmRefused(400, "window_manager_invalid_command", workspaceId);
  }
  const body = payload as Record<string, unknown>;
  switch (commandId) {
    case "window.open":
      return wmOpenWindow(workspaceId, body);
    case "window.navigate":
      return wmNavigateWindow(workspaceId, body);
    case "window.close":
      return wmCloseWindow(workspaceId, body);
    case "window.focus":
    case "window.tab.activate": {
      const windowId = typeof body.window_id === "string" ? body.window_id : "";
      return wmFocusWindow(workspaceId, windowId);
    }
    case "window.swap":
      return wmSwapWindows(workspaceId, body);
    case "window.move":
      return wmMoveWindow(workspaceId, body);
    case "layout.arrange":
      return wmArrangeLayout(workspaceId, body);
    case "layout.balance":
      return wmBalanceLayout(workspaceId, body);
    case "desktop.switch": {
      const target = typeof body.desktop_id === "string" ? body.desktop_id : "";
      if (target !== WM_DESKTOP_ID) {
        return wmRefused(400, "window_manager_desktop_not_found", workspaceId);
      }
      // The one desk is already active: applied, nothing moved, no
      // revision bump (an unchanged desk is not news to their cache).
      return {
        status: 200,
        body: {
          snapshot: windowManagerSnapshotPayload(workspaceId),
          applied: true,
          changes: {},
          diagnostics: [],
        },
      };
    }
    default:
      // resize/pin/drag placements/group sweeps: the gestures their menus
      // never dispatch — the honest 503 their pill already knows.
      return wmRefused(503, "window_manager_unavailable", workspaceId);
  }
}

export function mapWindowManagerRegister(
  workspaceId: string,
  clientId: string,
  kind: string
): Response {
  wmClientId = clientId;
  wmClientKind = kind === "shell" ? "shell" : "browser";
  wmClientConnectedAt = nowIso();
  wmClientViewRevision = 1;
  return json(200, wmClientViewPayload(workspaceId, 1));
}

export function mapWindowManagerMigration(): Response {
  // Nothing to migrate: the fleet's layout has no pre-tab history.
  return json(200, { state: "completed", acknowledged: true, summary: null, error: null });
}

// ---- the terminals (0.6 chunk 5): the fleet's panes ARE the terminals. ----
// Their terminal view lists sessions a project owns; drover's truth is the
// pane cache (host → CLI → panes) — the same panes the console's [1] screen
// drives. One pane = one terminal row; attach rides the app's own event bus
// (terminal frames, v3 server ops) and typing rides pane_send. A tmux pane is
// not a PTY we spawned, so the honest mode is "pipe"; the pane's size is
// tmux's, so resize is a vote we don't take.

export function settingsWindowManagerBody(): Record<string, unknown> {
  // The fleet's window manager is the one empty desk (slice 677): their
  // daemon's own default config, zero commands, zero diagnostics.
  return {
    section: "window-manager",
    scope: "workspace",
    workspace_id: SESSION_WORKSPACE_ID,
    available_scopes: ["user", "workspace"],
    commands: [],
    aliases: {},
    extension_defaults: [],
    diagnostics: [],
    global_shortcuts: [],
    defaults: {},
    effective_shortcuts: {},
    config: {
      new_window_policy: "beside_focus",
      small_viewport_policy: "stack",
      focus_policy: "click_directional",
      focus_wrap: true,
      focus_follows_pointer: false,
      raise_on_focus: false,
      drag_away_policy: "window",
      group_move_modifier: "none",
      swap_modifier: "shift",
      history_limit: 100,
      nav_stack_limit: 50,
      closed_entry_limit: 20,
      desktop_transition: "slide",
      gaps: { inner: 0, top: 0, right: 0, bottom: 0, left: 0 },
      snap: { edge_band: 0, corner_reach: 0, exit_slack: 0, repeat_ratios: [] },
      bindings: { top_center: "none", bottom_center: "none" },
      shortcuts: {},
      global_shortcuts: {},
    },
  };
}

export function settingsWindowManagerSection(): Response {
  return json(200, settingsWindowManagerBody());
}

// ---- provider usage (0.6 slice 16): the last unmapped door of the real
// ---- window speaks the fleet's truth — the fleet meters no tokens. ----
// Their shell keeps one usage surface alive from boot: the tray hook polls
// GET /api/provider-usage (staleTime 0) and opens the WS stream beside it
// (provider-usage ×3 in the wave-688 measurement — after slice 15 the ONLY
// unmapped door a real window still asks). The fleet HAS the honest
// answer: no collector runs and no model serves through the app yet (the
// empty provider catalog is slice 15's word), so the envelope says
// enabled:false with zero targets — and their own math hides the tray
// (hasProviderUsageTargets = enabled && rows). generated_at is the boot
// stamp (the 678 rule): a stamp their refresh watcher compares must not
// move without news, and nothing regenerates under this shell — one
// process, one envelope, revision 0 forever.

// One profile under this shell; every scope word names the same fleet
// (the slice-12 rule). An empty ask means their caller-session default.
export function windowManagerStreamScope(pathname: string): string | null {
  const m = /^\/api\/workspaces\/([^/]+)\/window-manager\/stream$/.exec(pathname);
  return m ? decodeURIComponent(m[1] ?? "") : null;
}

export function isWindowManagerStreamUrl(url: string): { workspaceId: string } | null {
  try {
    const workspaceId = windowManagerStreamScope(new URL(url).pathname);
    return workspaceId ? { workspaceId } : null;
  } catch {
    return null;
  }
}

// Their heartbeat after every protocol ping: 30 s; the stall watchdog
// fires at 75 s. 25 s sits safely inside both.
const WM_HEARTBEAT_MS = 25_000;

export function wmSnapshotFrame(workspaceId: string): string {
  const snapshot = windowManagerSnapshotPayload(workspaceId);
  return JSON.stringify({
    type: "snapshot",
    workspace_id: workspaceId,
    revision: snapshot.revision,
    snapshot,
  });
}

export function wmHeartbeatFrame(workspaceId: string): string {
  return JSON.stringify({ type: "heartbeat", workspace_id: workspaceId, revision: wmRevision });
}

export class DroverWindowManagerSocket {
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent<string>) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  // Once constructed it is open — the caller wires handlers right after.
  readyState = 1;

  private closed = false;
  private timer: ReturnType<typeof setInterval> | null = null;
  private readonly workspaceId: string;

  constructor(workspaceId: string) {
    this.workspaceId = workspaceId;
    queueMicrotask(() => this.open());
  }

  private open(): void {
    if (this.closed) return;
    this.fire(this.onopen, new Event("open"));
    // The fence: their hook applies this snapshot authoritatively and
    // turns its chip "connected" — the desk IS the whole truth.
    this.deliver(wmSnapshotFrame(this.workspaceId));
    this.timer = setInterval(() => {
      if (!this.closed) this.deliver(wmHeartbeatFrame(this.workspaceId));
    }, WM_HEARTBEAT_MS);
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

  send(_data: string): void {
    // The client-context refresh and command frames meet the empty desk:
    // nothing to change, and no throw — a failed write is their dead-socket
    // signal and would restart the stream for nothing.
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
    this.readyState = 3;
    this.fire(
      this.onclose,
      typeof CloseEvent === "function"
        ? new CloseEvent("close", { code: 1000 })
        : (Object.assign(new Event("close"), { code: 1000 }) as CloseEvent),
    );
  }
}

// Their adapters open several streams with a NATIVE EventSource — and a
// native EventSource BYPASSES the page's fetch entirely (a browser
// primitive with its own network layer), so a fetch-Response door is
// unreachable: the same lesson the WebSocket shim taught in slice 7,
// one transport up. The shim mirrors it: mapped stream paths ride the
// app's own event bus and speak the SSE event grammar through
// MessageEvents; every unmapped path constructs the REAL EventSource,
// whose honest network failure keeps their poll beat (the wave-676
// rule — a fake connection would slow their polling).

// The computer diff: signatures exclude the per-answer stamps
// (added_at/last_connected_at) — a snapshot push that only moved time
// is not news (the 676 rule); name/status/enabled/platform are.
