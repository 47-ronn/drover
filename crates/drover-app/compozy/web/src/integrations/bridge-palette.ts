// The palette domain: discovery and the invoke door — every view verb findable by its word.
// Cut verbatim from drover-bridge.ts (0.11 slice 3). Zero behavior change.
import type { RouteCtx, Snapshot } from "./bridge-core";
import { BOOTED_AT, json, parseBody, report, snapshot, tauri } from "./bridge-core";
import { SESSION_PROFILE_ID, SESSION_PROFILE_NAME } from "./bridge-sessions";


// ---- the command palette (0.8 «палитра», compozy era): their ⌘K is the
// ---- shell's discovery surface, and it answered an empty catalog. The
// ---- fleet HAS verbs — the palette carries them as THEIR commands
// ---- (action kind "tool" → their dispatch seam POSTs /invoke → the
// ---- bridge executes through the app's own guarded doors). Nothing is
// ---- written over their chrome: rows, arg bar, confirmation and toasts
// ---- are their components; ours is only the data.
//
// Honesty notes (the two traps this surface sets):
// - their registry re-derives availability client-side and overrides the
//   daemon's available:false for availability_exempt tool commands — so
//   "nothing parked" is NOT a hidden row; it is an empty dropdown plus a
//   structured refusal at invoke, in their own error words.
// - an empty-options dropdown degrades to FREE TEXT in their arg bar
//   (validateArgValue returns "" when options are empty), so the invoke
//   door must re-validate every argument against the live snapshot.
//   The boundary refuses before the shell is ever called (the §5 rule).

export const PALETTE_SOURCE = "drover";

/** "name · id8" — readable at the row, unambiguous at the wire (id is the truth). */
export function paletteWorkflowLabel(w: { id: string; name: string; state: string }): string {
  return `${w.name} · ${w.id.slice(0, 8)}`;
}

/** A parked gate: the palette's approve targets (the console's NEEDS YOU rows). */
export function parkedWorkflows(snap: Snapshot): Snapshot["workflows"] {
  return snap.workflows.filter((w) => w.state.startsWith("needs_human"));
}

/** A live run: the palette's cancel targets (the console's x candidates). */
export function liveWorkflows(snap: Snapshot): Snapshot["workflows"] {
  const LIVE = new Set(["armed", "approved", "fired", "verifying"]);
  return snap.workflows.filter((w) => LIVE.has(w.state));
}

/** Resolves a dropdown label (or a bare uuid, or a bare name) to its row. */
export function paletteWorkflowRef(
  snap: Snapshot,
  arg: unknown
): { row: Snapshot["workflows"][number] } | { error: string; message: string } {
  const raw = typeof arg === "string" ? arg.trim() : "";
  if (raw === "") return { error: "invalid_arguments", message: "drover: no workflow named" };
  const byId = snap.workflows.find((w) => w.id === raw);
  if (byId) return { row: byId };
  const mark = raw.lastIndexOf(" · ");
  if (mark > 0) {
    const id8 = raw.slice(mark + 3);
    const row = snap.workflows.find((w) => w.id.startsWith(id8));
    if (row) return { row };
  }
  const byName = snap.workflows.filter((w) => w.name === raw);
  if (byName.length === 1) return { row: byName[0]! };
  if (byName.length > 1) {
    return {
      error: "invalid_arguments",
      message: `drover: ${raw} matches ${byName.length} workflows — pick the row from the list (it names the id)`,
    };
  }
  return { error: "task_not_found", message: `drover: no workflow ${raw}` };
}

export function paletteCommand(
  id: string,
  title: string,
  icon: string,
  args: Array<{ name: string; type: string; required: boolean; options?: string[]; placeholder?: string }>,
  opts: {
    keywords: string[];
    destructive?: boolean;
    confirmation?: { title: string; confirm: string; body?: string };
    retry_safe: boolean;
    /** Their chrome's own rows (client_op): the toggle that makes the surface reachable. */
    action?: { kind: string; op: string };
    bindings?: string[];
  }
): Record<string, unknown> {
  // The exact key-set their OpenAPI CmdPaletteCommand carries — required
  // keys present, optional keys only where the fleet means them.
  return {
    id,
    title,
    section: PALETTE_SOURCE,
    source: PALETTE_SOURCE,
    icon,
    alias: null,
    keywords: opts.keywords,
    arguments: args,
    action: opts.action ?? { kind: "tool", tool: id },
    availability_exempt: true,
    available: true,
    reason: "",
    destructive: opts.destructive ?? false,
    ...(opts.confirmation ? { confirmation: opts.confirmation } : { confirmation: null }),
    execution: { retry_safe: opts.retry_safe, single_flight: false },
    bindings: opts.bindings ?? [],
  };
}

/** The catalog's fingerprint: the CATALOG'S OWN WORDS (the labels their
 * dropdowns serve and the host names the arm form offers), not just
 * their counts — a rename is a content change with no count change, and
 * a count-only revision would reconcile to nothing, serving the old
 * label until another count moved (the 678 law: a stamp their cache
 * reads must not lie). No per-answer clocks ride in it (the 676 rule):
 * labels and names are stable per snapshot, so a push that moves no
 * catalog word is still silence. */
export function paletteRevisionOf(snap: Snapshot | null): string {
  const parked = snap ? parkedWorkflows(snap) : [];
  const live = snap ? liveWorkflows(snap) : [];
  const hosts = snap ? snap.agents.filter((a) => !a.send_only).map((a) => a.name) : [];
  const content = [
    ...parked.map(paletteWorkflowLabel),
    ...live.map(paletteWorkflowLabel),
    ...hosts,
  ].join("|");
  return `drover-${BOOTED_AT}-${parked.length}.${live.length}.${hosts.length}-${content}`;
}

/** The fleet's verbs as their palette commands. */
export function paletteCommandsOf(snap: Snapshot | null): Array<Record<string, unknown>> {
  const parked = snap ? parkedWorkflows(snap) : [];
  const live = snap ? liveWorkflows(snap) : [];
  const hosts = snap ? snap.agents.filter((a) => !a.send_only).map((a) => a.name) : [];
  return [
    // Their chrome's own toggle — the row their menubar, go-menu and
    // chord engine read (`palette.open`); without it the palette has no
    // opener in our app (their daemon served it; ours must). The chord
    // is a binding DECLARATION their keydown engine matches on event.code.
    paletteCommand(
      "palette.open",
      "Command palette",
      "command",
      [],
      {
        keywords: ["palette", "commands", "k"],
        retry_safe: true,
        action: { kind: "client_op", op: "palette.open" },
        // Their chord grammar spells modifiers out (parseShortcutChord's
        // MODIFIER_ORDER is meta|control|alt|shift — "ctrl" parses to null
        // and the binding silently vanishes, found live in 708: the palette
        // never opened on ctrl+k because the chord never existed).
        bindings: ["control+KeyK", "control+shift+KeyP"],
      },
    ),
    paletteCommand(
      "drover.workflow.approve",
      "Approve a parked workflow",
      "list-checks",
      [
        {
          name: "workflow",
          type: "dropdown",
          required: true,
          options: parked.map(paletteWorkflowLabel),
          placeholder: "the workflow waiting on you (NEEDS YOU)",
        },
      ],
      { keywords: ["drover", "approve", "gate", "needs you", "y"], retry_safe: false },
    ),
    paletteCommand(
      "drover.workflow.cancel",
      "Cancel a workflow",
      "x-square",
      [
        {
          name: "workflow",
          type: "dropdown",
          required: true,
          options: live.map(paletteWorkflowLabel),
          placeholder: "the workflow to end (cancelled)",
        },
      ],
      {
        keywords: ["drover", "cancel", "stop", "x"],
        destructive: true,
        confirmation: { title: "Cancel the workflow?", confirm: "Cancel" },
        retry_safe: false,
      },
    ),
    paletteCommand(
      "drover.workflow.arm",
      "Arm a workflow",
      "plus",
      [
        { name: "name", type: "text", required: true, placeholder: "workflow name" },
        {
          name: "dst",
          type: "dropdown",
          required: true,
          options: hosts,
          placeholder: "the host that runs it",
        },
        { name: "prompt", type: "text", required: true, placeholder: "dispatch prompt (one line)" },
        { name: "gate", type: "checkbox", required: false, placeholder: "park at NEEDS YOU first" },
      ],
      { keywords: ["drover", "arm", "run", "new", "workflow"], retry_safe: false },
    ),
    paletteCommand(
      "drover.fleet.rescan",
      "Re-scan the fleet",
      "rotate-ccw",
      [],
      { keywords: ["drover", "rescan", "refresh", "scan", "d"], retry_safe: true },
    ),
    // ---- their chrome's own commands (the daemon's shell sections) ----
    // The menubar gates EVERY item on the registry (`registry.byId.has`):
    // without these rows the Window menu renders an EMPTY box and
    // Session/Go/Help/workspace-picker lose their gated rows — the
    // owner's «меню молчат» (BACKLOG 0.9, found live: an empty Window
    // dropdown fired zero fetches). Declarations mirror their
    // daemon-shaped fixture (os/mocks/cmd-palette-fixtures.ts) and their
    // client-op dispatch table (cmd-palette-window-ops.ts): the fleet
    // only DECLARES, execution is their chrome's own JS. Chords spell
    // modifiers out in THEIR grammar (meta|control|alt|shift — the 708
    // lesson) and speak Linux (control+), not the fixture's macOS meta+.
    ...chromeCommands(),
  ];
}

/** The availability predicates over their closed context-key set (ADR-006). */
export const STACKED_PREDICATE = [
  { key: "window.stacked", value: true, reason: "needs a window in a split" },
];
export const TWO_WINDOWS_PREDICATE = [
  {
    key: "desktop.windowCount",
    operator: "greater_than_or_equal",
    value: 2,
    reason: "needs two windows on this desktop",
  },
];
export const FOCUSED_PREDICATE = [
  { key: "window.focused", value: true, reason: "needs a focused window" },
];

/**
 * One of their chrome's own rows: `client_op` executed by their dispatch
 * table (op = the command id), or `navigate` into their settings/apps.
 * The exact key-set their OpenAPI CmdPaletteCommand carries; `when`
 * predicates ride only where their fixture declares them — the client's
 * own evaluator judges them against its live window-manager state.
 */
export function chromeCommand(
  id: string,
  title: string,
  icon: string,
  section: string,
  opts: {
    keywords?: string[];
    exempt?: boolean;
    bindings?: string[];
    when?: Array<{ key: string; value: unknown; operator?: string; reason?: string }>;
    action?: { kind: string; op?: string; app?: string; pathname?: string };
    execution?: { retry_safe: boolean; single_flight: boolean };
  } = {}
): Record<string, unknown> {
  return {
    id,
    title,
    section,
    source: PALETTE_SOURCE,
    icon,
    alias: null,
    keywords: opts.keywords ?? [],
    arguments: [],
    action:
      opts.action ??
      ({ kind: "client_op", op: id } as Record<string, unknown>),
    availability_exempt: opts.exempt ?? false,
    available: true,
    reason: "",
    destructive: false,
    confirmation: null,
    execution: opts.execution ?? { retry_safe: true, single_flight: false },
    bindings: opts.bindings ?? [],
    ...(opts.when ? { when: opts.when } : {}),
  };
}

/** The dock apps their Go menu and dock strip serve (`app.open.<id>`). */
export const DOCK_APPS: Array<[string, string, string]> = [
  ["dashboard", "Open Dashboard", "layout-dashboard"],
  ["terminal", "Open Terminal", "square-terminal"],
  ["agents", "Open Agents", "bot"],
  ["files", "Open Files", "folder"],
  ["tasks", "Open Tasks", "list-checks"],
  ["loops", "Open Loops", "repeat"],
  ["automations", "Open Automations", "zap"],
  ["marketplace", "Open Marketplace", "store"],
  // Their app-catalog puts Vault on dock group 4 (a dock item the 1094
  // sweep drove live: the rail click opened the vault window and the
  // roster answered mapped) — the Go menu mirrors the dock strip exactly
  // (their own law in go-menu.tsx: "the two ways to reach a surface
  // teach the same map"), so the catalog carries the row the dock
  // already proves the dispatcher handles.
  ["vault", "Open Vault", "key-round"],
  ["usage", "Open Usage", "gauge"],
];

/** The settings surfaces their compozy-menu and help-menu gate on. */
export const SETTINGS_PAGES: Array<[string, string, string]> = [
  ["settings.general", "Settings → General", "settings"],
  ["settings.appearance", "Settings → Appearance", "palette"],
  ["settings.layouts", "Settings → Layouts", "panels-top-left"],
  ["settings.shortcuts", "Settings → Shortcuts", "keyboard"],
  ["settings.observability", "Settings → Observability", "activity"],
];

export function chromeCommands(): Array<Record<string, unknown>> {
  return [
    chromeCommand("session.new", "New session", "square-terminal", "Shell", {
      exempt: true,
      bindings: ["control+KeyN"],
    }),
    chromeCommand("shell.sessions.toggle", "Toggle sessions", "list", "Shell"),
    chromeCommand("workspace.picker", "Workspace picker", "folders", "Shell", { exempt: true }),
    chromeCommand("shortcuts.cheatsheet", "Keyboard shortcuts", "keyboard", "Shell", {
      exempt: true,
      bindings: ["control+Slash"],
    }),
    ...DOCK_APPS.map(([id, title, icon]) =>
      chromeCommand(`app.open.${id}`, title, icon, "Apps", {
        action: { kind: "navigate", app: id },
      }),
    ),
    ...SETTINGS_PAGES.map(([id, title, icon]) =>
      chromeCommand(id, title, icon, "Settings", {
        action: {
          kind: "navigate",
          app: "settings",
          pathname: `/${id.replace("settings.", "settings/")}`,
        },
      }),
    ),
    chromeCommand("window.close", "Close window", "x-square", "Window", {
      bindings: ["control+KeyW"],
      execution: { retry_safe: false, single_flight: true },
    }),
    chromeCommand("window.unsplit", "Move to new tab", "panel-top", "Window", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.left", "Swap left", "arrow-left", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.right", "Swap right", "arrow-right", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.up", "Swap up", "arrow-up", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("window.swap.down", "Swap down", "arrow-down", "Tiling", {
      when: STACKED_PREDICATE,
    }),
    chromeCommand("layout.arrange.main-stack", "Main and stack", "columns-2", "Layout", {
      when: TWO_WINDOWS_PREDICATE,
    }),
    chromeCommand("layout.arrange.columns", "Columns", "columns-2", "Layout", {
      when: TWO_WINDOWS_PREDICATE,
    }),
    chromeCommand("layout.arrange.grid", "Grid", "layout-grid", "Layout", {
      when: TWO_WINDOWS_PREDICATE,
    }),
    chromeCommand("layout.balance", "Balance sizes", "columns-2", "Layout", {
      when: STACKED_PREDICATE,
    }),
    ...Array.from({ length: 9 }, (_, i) =>
      chromeCommand(`window.move_to_desktop.${i + 1}`, `Move to desktop ${i + 1}`, "panel-top", "Window", {
        when: FOCUSED_PREDICATE,
      }),
    ),
    chromeCommand("desktop.overview", "Desktops overview", "layout-grid", "Window"),
  ];
}

export function paletteCatalogOf(snap: Snapshot | null): Response {
  const offline = snap === null;
  return json(200, {
    catalog_revision: paletteRevisionOf(snap),
    commands: paletteCommandsOf(snap),
    sources: [
      {
        source: PALETTE_SOURCE,
        status: offline ? "unavailable" : "ready",
        ...(offline ? { reason: "the fleet engine is not reachable" } : {}),
      },
    ],
    profile_lens: { profile_lens_id: SESSION_PROFILE_ID, profile_name: SESSION_PROFILE_NAME },
  });
}

/** Their CmdPaletteError: `error` is the stable code, `message` the sentence. */
export function paletteError(status: number, code: string, message: string, fields?: Record<string, string>): Response {
  return json(status, { error: code, message, ...(fields ? { fields } : {}) });
}

/**
 * Their CmdPaletteRankSignalsResponse — the scorer snapshot for a fleet
 * that records nothing: empty usage, pins and query hits (nothing was
 * ever learned), the default profile's lens, and THEIR daemon's own v1
 * weights (internal/cmdpalette/testdata/ranking_weights_v1.json — the
 * fixture the vendored tree's stories import; the numbers a fresh
 * profile gets). Weights are carried verbatim, no key invented: a
 * zeroed object would collapse every match score and scramble the
 * palette's order — the defaults ARE the empty store's honest word.
 * `revision` names the store: one stable word, the envelope never
 * churns on a poll of an always-empty store (the 678 law).
 */
export function paletteRankSignals(): Record<string, unknown> {
  return {
    profile_lens: { profile_lens_id: SESSION_PROFILE_ID, profile_name: SESSION_PROFILE_NAME },
    weights: PALETTE_RANK_WEIGHTS_V1,
    usage: [],
    query_hits: [],
    pins: [],
    revision: "drover:empty-signals",
  };
}

/** Their daemon's ranking_weights_v1, verbatim (version key dropped —
 * not in their Weights schema; the import the vendored fixtures make). */
const PALETTE_RANK_WEIGHTS_V1: Record<string, unknown> = {
  frecency_half_life_days: 30,
  query_half_life_days: 14,
  deadband: 12,
  fallback_weak_match_threshold: 120,
  match_alias_exact: 1040,
  match_exact: 1000,
  match_prefix: 900,
  match_token_prefix: 780,
  match_compact_prefix: 740,
  match_word_boundary_min: 620,
  match_word_boundary_max: 730,
  match_contains: 560,
  match_subsequence_min: 380,
  match_subsequence_max: 520,
  secondary_field_multiplier: 0.72,
  secondary_field_cap: 720,
  frecency_scale: 70,
  frecency_cap: 180,
  query_learning_cap: 260,
  context_boost: 80,
  promotion_command_floor: 500,
  promotion_path_floor: 600,
  promotion_default_floor: 700,
  promotion_tab_floor: 820,
  ghost_min_score: 900,
  min_entity_query_length: 2,
  max_query_length: 256,
  prune_after_days: 120,
  prune_threshold: 0.05,
  entity_section_visible_cap: 6,
  domain_view_mount_cap: 150,
  group_order: [
    "Pinned",
    "Recents",
    "Curated",
    "Views",
    "Shell",
    "Window",
    "Tabs",
    "Tiling",
    "Layout",
    "Sessions",
    "Desktops",
    "Workspaces",
    "Agents",
    "Tasks",
    "Loops",
    "Jobs",
    "Triggers",
    "Vault",
    "Marketplace",
    "Extensions",
    "Apps",
    "Settings",
    "Commands",
  ],
};

export function paletteDone(result: unknown): Response {
  return json(200, {
    invocation_id: `drover-${Date.now()}`,
    status: "done",
    result,
    profile_lens: { profile_lens_id: SESSION_PROFILE_ID, profile_name: SESSION_PROFILE_NAME },
  });
}

export function paletteInvokeRefusal(refusal: { error: string; message: string }): Response {
  const status = refusal.error === "task_not_found" ? 404 : refusal.error === "invalid_arguments" ? 422 : 409;
  return paletteError(status, refusal.error, refusal.message);
}

/**
 * The invoke door: one command id + their arg payload → the fleet's
 * execution through the app's own doors (wf_approve / wf_cancel are the
 * console's y/x; wf_arm is the CLI's arm; fleet_rescan is the console's
 * d, fleet-wide). Returns their invoke result or their structured error.
 */
export async function paletteInvokeOf(
  id: string,
  args: Record<string, unknown>,
  snap: Snapshot | null
): Promise<Response> {
  const t = tauri();
  if (!t) return paletteError(503, "command_failed", "drover: no shell");
  if (snap === null) return paletteError(503, "command_failed", "drover: the fleet engine is not reachable");
  if (id === "drover.workflow.approve" || id === "drover.workflow.cancel") {
    const ref = paletteWorkflowRef(snap, args["workflow"]);
    if ("error" in ref) return paletteInvokeRefusal(ref);
    const approving = id === "drover.workflow.approve";
    const parked = approving ? parkedWorkflows(snap) : liveWorkflows(snap);
    if (!parked.some((w) => w.id === ref.row.id)) {
      const word = approving ? "is not waiting at a gate" : "is not live (armed/approved/fired/verifying)";
      return paletteError(409, "task_not_actionable", `drover: workflow ${ref.row.id} ${word}`);
    }
    const ok = (await t.core.invoke(approving ? "wf_approve" : "wf_cancel", { id: ref.row.id })) === true;
    if (!ok) {
      // The snapshot said actionable, the store disagreed — a re-park race.
      return paletteError(409, "task_not_actionable", `drover: workflow ${ref.row.id} moved on — try again`);
    }
    return paletteDone({ workflow: ref.row.id, name: ref.row.name, decision: approving ? "approved" : "cancelled" });
  }
  if (id === "drover.workflow.arm") {
    // The boundary refuses before the shell (the form-refuses-earlier rule):
    // the store's validate_spine is the last line, not the first.
    const fields: Record<string, string> = {};
    const name = typeof args["name"] === "string" ? (args["name"] as string).trim() : "";
    const dst = typeof args["dst"] === "string" ? (args["dst"] as string).trim() : "";
    const prompt = typeof args["prompt"] === "string" ? (args["prompt"] as string).trim() : "";
    const gate = args["gate"] === true;
    if (name === "") fields["name"] = "required";
    if (dst === "") fields["dst"] = "required";
    if (prompt === "") fields["prompt"] = "required";
    if (dst !== "" && !snap.agents.some((a) => !a.send_only && a.name === dst)) {
      fields["dst"] = `no command-capable host '${dst}' in the roster`;
    }
    if (Object.keys(fields).length > 0) {
      return paletteError(422, "invalid_arguments", "drover: the contract needs name, dst and prompt", fields);
    }
    try {
      const wfId = await t.core.invoke("wf_arm", { name, dst, prompt, gate });
      return paletteDone({ workflow: wfId, name, decision: "armed" });
    } catch (e) {
      return paletteError(422, "invalid_arguments", `drover: the fleet refused the arm — ${String(e)}`, {
        name: String(e),
      });
    }
  }
  if (id === "drover.fleet.rescan") {
    try {
      const summary = await t.core.invoke("fleet_rescan");
      return paletteDone({ summary: String(summary) });
    } catch (e) {
      return paletteError(503, "command_failed", `drover: the re-scan did not start — ${String(e)}`);
    }
  }
  return paletteError(404, "command_not_found", `drover: no such command ${id}`);
}

/** The palette domain: the fleet's verbs as their palette commands, chrome catalog, invoke. */
export async function routePalette(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, rawBody } = ctx;
  if (method === "GET" && path === "/api/cmd-palette/commands") {
    report(key, "mapped");
    return snapshot().then((s) => paletteCatalogOf(s));
  }
  // The scorer's snapshot (0.18 piece 6): their palette polls this door
  // on every open, and their client has TWO assembly paths — the
  // weights-based ranking (signals non-null) and the grouped fallback
  // (null). The fleet records no usage (the door next door drops at
  // 204), keeps no pins and no query history — so the honest word is
  // the EMPTY signals over their daemon's own v1 weights (the fixture
  // the vendored tree references; the same numbers the stories use).
  // A zeroed weights object would collapse every match score to 0 and
  // scramble the palette — the borrowed-off defaults are the truthful
  // "fresh profile" word, and their own fixture carries them for
  // exactly this state.
  if (method === "GET" && path === "/api/cmd-palette/rank-signals") {
    report(key, "mapped");
    return Promise.resolve(json(200, paletteRankSignals()));
  }

  // The invoke door: their palette's ⏎ on a fleet command — the bridge
  // executes through the app's own guarded tauri doors (never its own
  // wire). The id arrives percent-encoded.
  const palInvoke = /^\/api\/cmd-palette\/commands\/([^/]+)\/invoke$/.exec(path);
  if (palInvoke && method === "POST") {
    report(key, "mapped");
    const id = decodeURIComponent(palInvoke[1] ?? "");
    const body = parseBody(rawBody) ?? {};
    const args = (body["args"] ?? {}) as Record<string, unknown>;
    return snapshot().then((s) => paletteInvokeOf(id, args, s));
  }

  // The dispatch telemetry: EVERY dispatched command (a menu item, a
  // palette ⏎) fires this door fire-and-forget (reportUsage → catch
  // console.warn — the 1088 live sweep caught the Go menu's "Open
  // Marketplace" dispatch burning it). Their declared success is 204
  // "Recorded", no content, and NO slot reads a body word — a refusal
  // word would be read by nobody (the 1083 law) while the dispatch's
  // own console.warn would nag per click. 204 = received and dropped:
  // the fleet keeps no usage store, and the rank-signals read next
  // door says the same nothing over their own weights. Their declared
  // shape speaks.
  if (method === "POST" && path === "/api/cmd-palette/usage") {
    report(key, "mapped");
    return Promise.resolve(new Response(null, { status: 204 }));
  }

  // The Settings → Palette page's reset verb (their palette adapter's
  // responseError reads the daemon's `message` word first). The fleet
  // records no personalization — the usage door above drops at 204 and
  // the rank-signals read stays consciously on the tail — so nothing
  // was ever learned and the reset refuses with its own word.
  if (method === "DELETE" && path === "/api/cmd-palette/personalization") {
    report(key, "mapped");
    return Promise.resolve(
      paletteError(
        503,
        "personalization_unavailable",
        "drover: the fleet records no palette personalization — nothing learned to reset",
      ),
    );
  }

  return null;
}
