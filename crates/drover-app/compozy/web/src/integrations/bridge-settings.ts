// The Settings pages' honest words, part 2: the collections and the
// simple sections. Wave 1064 spoke part 1 (skills / hooks-extensions /
// observability) and drew this chunk's boundary with its own lesson:
// honesty divides where the mechanics end and the truth design begins.
// The MECHANICAL half speaks here, from their fixtures' vocabulary —
// the fleet has no default agent (persona), runs no background role
// (roles), registers no marketplace feed (settings/marketplace), no
// MCP server definitions, no hooks collection, and scans no runtime
// config files (runtime-mcp-servers). The GENERAL section is NOT here
// on purpose: its daemon runtime card (socket / http / uptime), the
// concurrency limit and the permissions word each need the fleet's own
// per-field decision, not a mechanical empty. The WRITE doors
// (PATCH/PUT/DELETE and the apply/restart family) stay unmapped: the
// fleet's settings live in config.toml, and a lying 200 would pretend
// a save that never happened (the PATCH rule).
import type { RouteCtx, Snapshot } from "./bridge-core";
import { BOOTED_AT, json, parseBody, report, snapshot } from "./bridge-core";
import {
  applyReceipt,
  mergeStored,
  scopeLabel,
  storedSection,
  writeRefusal,
  writeSection,
} from "./bridge-settings-store";

/**
 * The scope label echoed back (their normalizeSettingsLayerFilter sends
 * scope/user/profile/workspace with optional profile and workspace_id).
 * ONE fleet under every scope label: the echo is their address, the
 * body is the fleet's truth (the 1062 law from the loops hunt).
 */
function scopeWords(query: URLSearchParams): Record<string, unknown> {
  const asked = query.get("scope") ?? "user";
  const words: Record<string, unknown> = {
    scope: asked === "profile" || asked === "workspace" ? asked : "user",
  };
  const profile = query.get("profile");
  if (profile !== null && profile !== "") words.profile = profile;
  const workspace = query.get("workspace_id");
  if (workspace !== null && workspace !== "") words.workspace_id = workspace;
  return words;
}

/**
 * Their SettingsPersonaResponse: the session defaults have no fleet
 * word — no default agent exists (nothing here picks a starting agent;
 * the desk dispatches to the roster). Their schema's one required slot
 * speaks the unsaid word "" (the 1058 law); the optional runtime words
 * (model/provider/reasoning_effort) stay absent — nothing configured is
 * not-said, their own payload design.
 */
export function personaBody(query: URLSearchParams): Record<string, unknown> {
  return {
    section: "persona",
    available_scopes: ["user", "profile", "workspace"],
    config: { agent: "" },
    ...scopeWords(query),
  };
}

/** The persona door, the saved word merged over the defaults (0.18
 * piece 6: a write that survives the next read). */
export async function personaSection(query: URLSearchParams): Promise<Response> {
  return json(200, mergeStored(personaBody(query), await storedSection("persona")));
}

/**
 * Their SettingsRolesResponse — the editable [roles] section, in their
 * defaults fixture's own words ("defaults preserving current runtime
 * behavior"): empty agent/model/provider slots, no fallback entries,
 * the dormant coordinator numbers at their defaults. The one slot
 * where the fleet's truth diverges from their daemon's default is the
 * enabled flags: the fleet runs NO background role — no auto-titling,
 * no coordinator routing — so both speak off (their own fixture
 * vocabulary for a disabled role is coordinator's enabled: false).
 */
export function rolesBody(): Record<string, unknown> {
  return {
    section: "roles",
    scope: "user",
    available_scopes: ["user", "workspace"],
    config: {
      coordinator: {
        acp_options: [],
        agent: "",
        enabled: false,
        fallback_chain: [],
        max_active_sessions_per_workspace: 5,
        max_children: 5,
        model: "",
        provider: "",
        reasoning_effort: "",
        ttl: "2h",
      },
      auto_title: {
        acp_options: [],
        agent: "",
        enabled: false,
        fallback_chain: [],
        model: "",
        provider: "",
        reasoning_effort: "",
      },
    },
  };
}

/** The roles section, the saved word merged over the defaults. */
export async function rolesSection(): Promise<Response> {
  return json(200, mergeStored(rolesBody(), await storedSection("roles")));
}

/**
 * Their RolesResponse (GET /api/roles, the effective projection): both
 * roles present in their daemon's lexical order (their fixture's order —
 * the panel reorders to product order itself), nothing enabled, every
 * slot unconfigured. Provenance says "default" — the fleet's config.toml
 * has no [roles] section, so the off state IS the default state, not a
 * user edit. The two doors agree on the one truth (the 1051 law):
 * enabled false here, enabled false in the section above.
 */
export function rolesStatus(): Response {
  return json(200, {
    roles: [
      {
        role: "auto_title",
        enabled: false,
        resolution_mode: "inherit",
        agent: null,
        provider: null,
        model: null,
        reasoning_effort: null,
        speed: null,
        acp_options: [],
        fallback_chain: [],
        provenance: { enabled: "default", fallback_chain: "default" },
        diagnostics: [],
      },
      {
        role: "coordinator",
        enabled: false,
        resolution_mode: "builtin",
        agent: "coordinator",
        provider: null,
        model: null,
        reasoning_effort: null,
        speed: null,
        acp_options: [],
        fallback_chain: [],
        provenance: { enabled: "default", fallback_chain: "default", agent: "default" },
        diagnostics: [],
      },
    ],
  });
}

/**
 * Their SettingsMarketplaceResponse (the settings half of the
 * marketplace — the catalog doors speak next door in bridge-dock): no
 * feed is registered, so base_url is the unsaid word "" (nothing
 * configured — the 1058 law) and ttl/timeout speak their off word "0s"
 * (their general fixture's own disabled word).
 */
export function marketplaceBody(): Record<string, unknown> {
  return {
    section: "marketplace",
    scope: "user",
    available_scopes: ["user"],
    config: { base_url: "", timeout: "0s", ttl: "0s" },
  };
}

/** The marketplace section, the saved word merged over the defaults. */
export async function marketplaceSettingsSection(): Promise<Response> {
  return json(200, mergeStored(marketplaceBody(), await storedSection("marketplace")));
}

/**
 * Their SettingsCmdPaletteResponse (GET /api/settings/cmd-palette): the
 * door their ⌘K palette polls while open for ONE word —
 * fallback_agent_enabled (use-cmd-palette-fallback-settings) — and the
 * Settings → Palette page renders whole. The fleet runs no fallback
 * agent behind the palette (an unmatched command stays unmatched —
 * nothing calls an agent for it), keeps no usage store (the usage door
 * drops at 204, the rank-signals read says none) so no personalization
 * exists to enable, and keeps no alias store — the empty map is the
 * truth (the 1058 law). One fleet under every scope label: the echo is
 * their address (the 1062 law), as at the persona and mcp-servers
 * doors.
 */
export function cmdPaletteBody(query: URLSearchParams): Record<string, unknown> {
  return {
    section: "cmd-palette",
    available_scopes: ["user", "profile", "workspace"],
    fallback_agent_enabled: false,
    personalization: false,
    aliases: {},
    ...scopeWords(query),
  };
}

/** The cmd-palette section, the saved word merged over the defaults. */
export async function cmdPaletteSection(query: URLSearchParams): Promise<Response> {
  return json(200, mergeStored(cmdPaletteBody(query), await storedSection("cmd-palette")));
}

// ---- the resource rosters (1075, the sweep hunt): the OS chrome's
// ---- roster doors beside their settings-section truths. The palette's
// ---- Extension section reads /api/extensions on every palette open
// ---- with the domain enabled (the same mechanism the Vault section
// ---- rides), the marketplace pages read it for installed-state
// ---- projection, the loop input catalogs read /api/skills when the
// ---- input names a skill, and the skill windows read the roster. The
// ---- fleet installs no extensions and discovers no skill files — the
// ---- SAME words their settings sections speak next door above
// ---- (hooks-extensions installed [], skills discovered 0 with the
// ---- runtime away): the empty rosters ARE the truth, and the write
// ---- verbs (install, enable, expose...) ride the honest refusal tail.

/** Their ExtensionsResponse: no extensions installed. */
export function extensionsRoster(): Response {
  return json(200, { extensions: [] });
}

/** Their SkillsResponse: no skill files discovered. */
export function skillsRoster(): Response {
  return json(200, { skills: [] });
}

/** Their SettingsMCPServersResponse: no server definitions — the empty
 * collection under every scope label (their session surfaces read the
 * same door with workspace/profile labels; one fleet answers all). */
export function mcpServersCollection(query: URLSearchParams): Response {
  return json(200, {
    collection: "mcp-servers",
    available_scopes: ["user", "profile", "workspace"],
    mcp_servers: [],
    ...scopeWords(query),
  });
}

/** Their SettingsHooksResponse (the hooks COLLECTION door — the
 * hooks-extensions SECTION spoke in 1064): no hook definitions. */
export function hooksCollection(query: URLSearchParams): Response {
  return json(200, {
    collection: "hooks",
    available_scopes: ["user", "profile", "workspace"],
    hooks: [],
    ...scopeWords(query),
  });
}

/**
 * Their Inventory (the runtimes' own MCP config files — .claude.json &
 * co): the fleet inventories none of them, so no runtime snapshots.
 * generated_at is the boot stamp (the 678 law: one process, one word —
 * their file-watch freshness word never churns on a poll of an always-
 * empty inventory).
 */
export function runtimeMCPInventory(): Response {
  return json(200, { generated_at: BOOTED_AT, runtimes: [] });
}

// ---- the general section (chunk Б): the fleet's own words, slot by ----
// ---- slot — the design-truth chunk the 1064 boundary deferred.      ----

/** The boot in milliseconds, taken once beside BOOTED_AT. Uptime is a
 * measured word that GROWS (their card renders it); it never rewinds,
 * and two polls in the same second agree (the 678 law — a poll never
 * looks like a restart; the diffed words are the stamps, not this). */
const BOOT_MS = Date.parse(BOOTED_AT);

export function generalUptimeSeconds(): number {
  return Math.max(0, Math.floor((Date.now() - BOOT_MS) / 1000));
}

/**
 * Their SettingsDaemonRuntimePayload, measured off the live roster. The
 * card speaks the fleet's real words and repeats the words the doors
 * next door already say (the 1051 law): started_at/version/pid are the
 * identity door's words, the session unit is the sessions catalog's
 * (dialogs — the live ones are the active count), and "agents working"
 * counts hosts holding a working pane (the instance activity words).
 * The fleet listens on no socket and no HTTP port — those serving words
 * stay unsaid (their optional design omits unavailable words, the 1064
 * law). A dead snapshot speaks the unavailable card with honest zeros.
 */
export function generalRuntimeOf(snap: Snapshot | null): Record<string, unknown> {
  if (snap === null) {
    return {
      active_agents: 0,
      active_sessions: 0,
      available: false,
      total_sessions: 0,
      uptime_seconds: generalUptimeSeconds(),
    };
  }
  const dialogs = snap.agents.flatMap((a) => a.dialogs ?? []);
  const agentsWorking = snap.agents.filter((a) =>
    a.panes.some((p) => p.state === "working"),
  ).length;
  return {
    active_agents: agentsWorking,
    active_sessions: dialogs.filter((d) => d.live).length,
    available: true,
    pid: 0,
    started_at: BOOTED_AT,
    total_sessions: dialogs.length,
    uptime_seconds: generalUptimeSeconds(),
    version: "0.3.1",
  };
}

/**
 * Their SettingsGeneralResponse, slot by slot. The daemon machinery the
 * fleet does not run (socket, HTTP, memory reports, reload timeouts,
 * the deprecated session timeout) speaks the off word "0s" and the
 * unsaid "" — no borrowed defaults. The terminal payload frames THEIR
 * daemon's PTY registry, and the fleet keeps none: panes belong to the
 * hosts' tmux (the terminal doors already speak those — pane_scrollback,
 * wave 680), so every registry word is off/zero; the hosts' real
 * scrollback lives in tmux lines, and a byte number here would be an
 * invented translation. The two LIVE truths: redact ON (keys are masked
 * on every surface — the house law) and permissions "approve-reads"
 * (their plain word: reading is automatic, changes and commands still
 * ask — the NEEDS YOU gate is exactly this posture for the dispatch
 * verb). config_paths are the fleet's REAL files (config.rs). The
 * restart verb stays unmapped behind this API (the PATCH rule family) —
 * available false. The WRITE doors (PATCH) stay unmapped: the fleet's
 * settings live in config.toml.
 */
export function generalBody(snap: Snapshot | null): Record<string, unknown> {
  return {
    section: "general",
    scope: "user",
    available_scopes: ["user"],
    actions: { restart: { available: false, behavior: "action_trigger", name: "restart" } },
    config: {
      daemon: {
        memory_report_interval: "0s",
        reload_timeouts: { mcp: "0s", providers: "0s" },
        socket: "",
      },
      http: { host: "", port: 0 },
      limits: { max_concurrent_agents: 0 },
      permissions: { mode: "approve-reads" },
      redact: { enabled: true },
      session_timeout: "0s",
      terminal: {
        default_shell: "",
        detached_ttl: "0s",
        exit_retention: "0s",
        max_per_daemon: 0,
        max_per_workspace: 0,
        max_subscribers: 0,
        recording: false,
        recording_retention_days: 0,
        scrollback_bytes: 0,
        shell_integration: false,
      },
    },
    config_paths: {
      daemon_info: "",
      global_config: "~/.config/drover/config.toml",
      global_mcp_sidecar: "",
      home_dir: "~/.config/drover",
      log_file: "~/.local/share/drover/drover.log",
    },
    runtime: generalRuntimeOf(snap),
  };
}

/** The general section, the saved word merged over the defaults. */
export async function generalSection(snap: Snapshot | null): Promise<Response> {
  return json(200, mergeStored(generalBody(snap), await storedSection("general")));
}

/** The settings-write family (0.18 piece 6, the owner's design): the
 * write lands in the app's store (`settings_override_set`) — the next
 * read merges it, so the PATCH rule holds for real — and the answer is
 * THEIR receipt (SettingsApplyResponse) in the app store's own words.
 * The echo sections (their types name cmd-palette and window-manager:
 * "they echo the section they just wrote so the caller sees the
 * daemon's own resolution") answer the merged section instead. A write
 * that did not land refuses — never a lying receipt. */
async function settingsPatch(section: string, ctx: RouteCtx): Promise<Response> {
  const { key, rawBody, query } = ctx;
  const body: unknown = parseBody(rawBody);
  if (body === null || typeof body !== "object" || Array.isArray(body)) {
    report(key, "mapped");
    return json(400, { error: "drover: the section's body is missing — nothing to save" });
  }
  try {
    const generation = await writeSection(section, body as Record<string, unknown>);
    report(key, "mapped");
    if (section === "cmd-palette") {
      return json(200, mergeStored(cmdPaletteBody(query), body as Record<string, unknown>));
    }
    return json(200, applyReceipt(section, scopeLabel(query), generation));
  } catch {
    // The door is mapped — the fleet's own refusal word is the answer,
    // not the tail's machine text (the 1082 slot law).
    report(key, "mapped");
    return writeRefusal();
  }
}

/** The Settings pages' part-2 doors. Exact-path disjoint from the other
 * domains (the {name} sub-doors stay unmapped on purpose — unreachable
 * on an empty collection, where an honest 503 does not burn). */
export async function routeSettings(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  if (method === "GET" && path === "/api/settings/general") {
    report(key, "mapped");
    return snapshot().then(generalSection);
  }
  if (method === "GET" && path === "/api/settings/persona") {
    report(key, "mapped");
    return personaSection(query);
  }
  if (method === "GET" && path === "/api/settings/roles") {
    report(key, "mapped");
    return rolesSection();
  }
  if (method === "GET" && path === "/api/roles") {
    report(key, "mapped");
    return rolesStatus();
  }
  if (method === "GET" && path === "/api/settings/marketplace") {
    report(key, "mapped");
    return marketplaceSettingsSection();
  }
  // The settings shell's restart-readiness poll: the window burns this
  // door while any settings page is open (the 1089 live sweep caught
  // it at ~1-2/s). Their schema's own empty roster is the truth: the
  // fleet keeps no config generations and applies nothing, so
  // {entries: []} is "no pending applies" — exactly what the fleet's
  // settings mean (the 1086 reports-empty precedent; the restart
  // banner reads entries and stays silent — no lie about restarts
  // that never happen).
  if (method === "GET" && path === "/api/settings/apply") {
    report(key, "mapped");
    return Promise.resolve(json(200, { entries: [] }));
  }
  // The marketplace page's save bar (0.18 piece 6): the write lands in
  // the APP's store (`settings_override_set`) and the GET above merges
  // it — a toggle that survives the next read, the owner's design that
  // supersedes this door's old refusal (the store now IS the next
  // read's source, so the PATCH rule holds honestly). Their receipt
  // (SettingsApplyResponse) rides the app store's own words.
  if (method === "PATCH" && path === "/api/settings/marketplace") {
    return settingsPatch("marketplace", ctx);
  }
  // Their ⌘K palette's poll and the Settings → Palette page's section
  // read (#26б — the door burned 503 on every open before this).
  if (method === "GET" && path === "/api/settings/cmd-palette") {
    report(key, "mapped");
    return Promise.resolve(cmdPaletteSection(query));
  }
  // The palette page's save bar (0.18 piece 6): the write lands in the
  // app's store like every section's — and THEIR contract for this
  // door's 200 is the section echo, not the receipt (their own types:
  // cmd-palette and window-manager "echo the section they just wrote so
  // the caller sees the daemon's own resolution"). The echo is the GET's
  // merged body.
  if (method === "PATCH" && path === "/api/settings/cmd-palette") {
    return settingsPatch("cmd-palette", ctx);
  }
  // The rest of the section family (general, persona, roles, skills,
  // automation, attention, shell, observability, hooks-extensions,
  // marketplace already above, provider-usage): the same store write,
  // the same receipt. window-manager falls through — its GET lives in
  // the entry file and its PATCH echoes the section there (their types'
  // own rule); the named collection sub-doors (providers/mcp-servers/
  // hooks by name) keep their honest refusals — an empty collection has
  // no rows to edit (the pinned precedent).
  const sectionPatch = method === "PATCH" ? /^\/api\/settings\/([a-z-]+)$/.exec(path) : null;
  if (sectionPatch !== null && sectionPatch[1] !== "window-manager") {
    return settingsPatch(sectionPatch[1] ?? "", ctx);
  }
  if (method === "GET" && path === "/api/settings/mcp-servers") {
    report(key, "mapped");
    return mcpServersCollection(query);
  }
  if (method === "GET" && path === "/api/settings/hooks") {
    report(key, "mapped");
    return hooksCollection(query);
  }
  if (method === "GET" && path === "/api/settings/runtime-mcp-servers") {
    report(key, "mapped");
    return runtimeMCPInventory();
  }
  if (method === "GET" && path === "/api/extensions") {
    report(key, "mapped");
    return extensionsRoster();
  }
  // The Add ▾ install dialog (Browse/Installed): the form's preview and
  // the install fire these doors, and the dialog renders error.message
  // inline (previewError / the store's error slot). The roster next
  // door answers {extensions: []} and the next read would not return
  // the install (the PATCH rule) — the install family refuses with its
  // own word; the per-extension sub-doors behind the empty roster stay
  // on the tail (pinned in the grid with the reason).
  if (
    method === "POST" &&
    (path === "/api/extensions" || path === "/api/extensions/preview-install")
  ) {
    report(key, "mapped");
    return Promise.resolve(
      json(503, {
        error:
          path === "/api/extensions"
            ? "drover: the fleet installs no extensions — the roster stays empty and would not return this install"
            : "drover: the fleet keeps no extension catalog to preview an install from",
      }),
    );
  }
  if (method === "GET" && path === "/api/skills") {
    report(key, "mapped");
    return skillsRoster();
  }
  return null;
}
