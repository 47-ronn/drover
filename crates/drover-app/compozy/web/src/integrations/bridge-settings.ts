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
import type { RouteCtx } from "./bridge-core";
import { BOOTED_AT, json, report } from "./bridge-core";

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
export function personaSection(query: URLSearchParams): Response {
  return json(200, {
    section: "persona",
    available_scopes: ["user", "profile", "workspace"],
    config: { agent: "" },
    ...scopeWords(query),
  });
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
export function rolesSection(): Response {
  return json(200, {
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
  });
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
export function marketplaceSettingsSection(): Response {
  return json(200, {
    section: "marketplace",
    scope: "user",
    available_scopes: ["user"],
    config: { base_url: "", timeout: "0s", ttl: "0s" },
  });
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

/** The Settings pages' part-2 doors. Exact-path disjoint from the other
 * domains (the {name} sub-doors stay unmapped on purpose — unreachable
 * on an empty collection, where an honest 503 does not burn). */
export async function routeSettings(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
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
  return null;
}
