// The model catalog's fleet half and the provider-usage family (0.9):
// the memory catalog door, the provider/item mappers, the usage
// envelope and its WS shim. Cut verbatim from bridge-fleet.ts (0.11
// re-tightening, 1096: the module drifted past the house <1000 as the
// doors grew). Zero behavior change — the entry's re-export chain
// carries every name exactly as before.
import type { Catalog, CatalogRow } from "./bridge-core";
import { BOOTED_AT, errorPayload, iso, json, snapshot, sseFrame, tauri } from "./bridge-core";
import { SESSION_PROFILE_ID } from "./bridge-sessions";
import { mergeStored, storedSection } from "./bridge-settings-store";

// ---- the model catalog's fleet half (0.9) ----

/** One row of the app's provider catalog (serde-CatalogProvider's shape). */
export type FleetCatalogRow = {
  name: string;
  provider: string;
  host: string;
  host_id: string;
  command_available: boolean;
  authenticated: boolean;
  default_model: string | null;
  models: string[];
};

/** The catalog's memory door (`provider_catalog`) — answered from MEMORY,
 * a poll never burns the wire (the 676 rule; the 60 s tick warms it). */
export async function fleetCatalogRows(): Promise<FleetCatalogRow[]> {
  const t = tauri();
  if (!t) return [];
  try {
    const cat = (await t.core.invoke("provider_catalog")) as {
      providers?: FleetCatalogRow[];
    };
    return cat.providers ?? [];
  } catch {
    return [];
  }
}

export function fleetModelEntries(rows: FleetCatalogRow[]): Array<Record<string, unknown>> {
  return rows.flatMap((row) =>
    row.models.map((m) => ({
      model_id: m,
      provider_id: row.name,
      display_name: m.includes("/") ? m.slice(m.indexOf("/") + 1) : m,
      availability_state: row.authenticated ? "available_live" : "unavailable_live",
      available: row.authenticated,
      curated: row.default_model === m,
      featured: false,
      hidden: false,
      deprecated: false,
      stale: false,
      sources: [
        { source_id: row.host_id, source_kind: "opencode", priority: 1, stale: false },
      ],
    })),
  );
}

// Their source-status row (ModelCatalogSourceStatusPayload). The stamps
// are the SCAN stamp (iso(updated_at)) — a word that moves only when a
// real scan happened (the 678 rule): their settings provider card
// renders "refreshed <relative>" from last_success/last_refresh, and a
// per-call now would churn it on every 30 s poll. refresh_state "ready"
// is honest: a row exists only because its host's scan succeeded — a
// failed host is dropped whole by the scan, never a half-word. A named
// provider narrows the rows to its own (their per-provider doors).
// The refresh verb's answer: invoke the app's scan-now command and speak
// the FRESH catalog's source rows (their refresh buttons render
// refreshMutation.data.sources — the memory's old rows would answer a
// refresh with a pre-refresh word). A named provider is checked against
// the memory first: an unknown name is refused with the settings detail
// door's own 404 word BEFORE any wire burn — no scan rides for a ghost.
export async function refreshProviderCatalog(provider: string | undefined): Promise<Response> {
  if (provider !== undefined) {
    const memory = await providerCatalog();
    if (!memory) return errorPayload(503, "drover: no catalog");
    const known = (memory.providers ?? []).some((row) => row.name === provider);
    if (!known) return json(404, { error: `Provider not found: ${provider}` });
  }
  const t = tauri();
  if (!t) return errorPayload(503, "drover: no catalog");
  let catalog: Catalog;
  try {
    catalog = (await t.core.invoke("provider_catalog_refresh")) as Catalog;
  } catch {
    return errorPayload(503, "drover: no catalog");
  }
  return json(200, { sources: fleetSourcesOf(catalog, provider) });
}

export function fleetSourcesOf(catalog: Catalog, provider?: string): Array<Record<string, unknown>> {
  const stamp = iso(catalog.updated_at);
  return (catalog.providers ?? [])
    .filter((row) => provider === undefined || row.name === provider)
    .map((row) => ({
      provider_id: row.name,
      source_id: row.host_id,
      source_kind: "opencode",
      refresh_state: "ready",
      priority: 1,
      row_count: row.models.length,
      stale: false,
      last_refresh: stamp,
      last_success: stamp,
    }));
}
export type CatalogRow = {
  name: string; // "provider@host-id" — the row's id, round-trips the detail URL
  provider: string;
  host: string; // the roster's display name
  host_id: string;
  command_available: boolean;
  authenticated: boolean; // the auth slot holds a key
  default_model: string | null; // the host's configured model, when it rides this provider
  models: string[]; // "provider/…" lines, as `opencode models` printed them
};

export type Catalog = {
  updated_at: number;
  providers: CatalogRow[];
};

// The app's catalog memory (invoke "provider_catalog"). Null = no shell —
// the caller answers their honest 503, like the snapshot doors.
export async function providerCatalog(): Promise<Catalog | null> {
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
// keychain_supported false: not macOS. The PATCH lands in the app's
// store (0.18 piece 6, the owner's design) and this read merges what
// was saved — the write survives the next read (the PATCH rule,
// satisfied honestly).
export function settingsProviderUsageBody(): Record<string, unknown> {
  return {
    section: "provider-usage",
    scope: "user",
    available_scopes: ["user"],
    keychain_supported: false,
    config: {
      enabled: false,
      refresh_interval: "5m0s",
      providers: {},
    },
  };
}

export async function settingsProviderUsageSection(): Promise<Response> {
  return json(200, mergeStored(settingsProviderUsageBody(), await storedSection("provider-usage")));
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

export function isUsageStreamUrl(url: string): boolean {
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
