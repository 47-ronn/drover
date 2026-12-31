// The Settings pages' persistence (0.18 piece 6, the owner's design):
// their toggles' writes live in the APP — `<config-dir>/settings-overrides.json`
// through the shell's `settings_overrides` / `settings_override_set`
// doors — and every GET of a settings section merges what was saved over
// the fleet's defaults. A write that survives the next read is exactly
// what was missing when the toggles snapped back (the PATCH rule,
// satisfied for real: the store IS the next read's source). The fleet's
// own config (config.toml) is untouched — the engine never reads this
// store; it is the app's word about the operator's preferences. The
// store carries one reserved word, `#rev`: the generation counter their
// save bar renders ("Saved · active generation N") — it moves on every
// write, so a saved toggle never looks like a forgotten one.
import { json, tauri } from "./bridge-core";

/** The whole saved map (section → body, plus `#rev`). No shell (the
 * vitest-less seam, a dead invoke) degrades to the empty store — a
 * preference is a comfort, never a read failure. */
export type SettingsStore = Record<string, unknown>;

export async function settingsStore(): Promise<SettingsStore> {
  const t = tauri();
  if (!t) return {};
  const raw: unknown = await t.core.invoke("settings_overrides").catch(() => null);
  return raw !== null && typeof raw === "object" && !Array.isArray(raw)
    ? (raw as SettingsStore)
    : {};
}

/** One section's saved body — `null` is "nothing was ever saved here",
 * the merge's no-op. */
export async function storedSection(section: string): Promise<Record<string, unknown> | null> {
  const store = await settingsStore();
  const body = store[section];
  return body !== null && typeof body === "object" && !Array.isArray(body)
    ? (body as Record<string, unknown>)
    : null;
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

/** The merge law: the saved word WINS per key; objects deep-merge (their
 * PATCH bodies carry `{config: {...}}` slots), arrays and scalars
 * replace. `stored === null` is the defaults verbatim. */
export function mergeStored<T extends Record<string, unknown>>(
  payload: T,
  stored: Record<string, unknown> | null,
): T {
  if (stored === null) return payload;
  const out: Record<string, unknown> = { ...payload };
  for (const [k, v] of Object.entries(stored)) {
    const cur = out[k];
    out[k] = isPlainObject(cur) && isPlainObject(v) ? mergeStored(cur, v) : v;
  }
  return out as T;
}

/** Save one section's body through the shell (replace, not merge — the
 * body their PATCH sent IS the section's new word), answering the new
 * generation word. A dead shell refuses: the door's caller turns that
 * into the section's own 503 (a write that did not land must not say
 * `applied: true`). */
export async function writeSection(
  section: string,
  body: Record<string, unknown>,
): Promise<number> {
  const t = tauri();
  if (!t) throw new Error("no shell");
  const store: unknown = await t.core
    .invoke("settings_override_set", { section, body })
    .catch(() => null);
  if (store === null || typeof store !== "object" || Array.isArray(store)) {
    throw new Error("no store");
  }
  const rev = (store as SettingsStore)["#rev"];
  return typeof rev === "number" ? rev : 0;
}

/**
 * Their SettingsApplyResponse — the receipt the settings pages' save
 * bars render ("Saved · active generation N"). The app store's own
 * honest words: the hash names ITS function (the app store's content
 * word, not the daemon's config hash), the generation is the store's
 * revision, nothing restarts (nothing runs the daemon's config), the
 * write target is the app's global config. `scope` echoes their label —
 * one store under every scope label (the 1062 law).
 */
export function applyReceipt(
  section: string,
  scope: string,
  generation: number,
): Record<string, unknown> {
  return {
    active_config_hash: `app-store:${section}`,
    active_generation: generation,
    applied: true,
    apply_record_id: `app-store-${section}-${generation}`,
    lifecycle: "live",
    next_action: "none",
    restart_required: false,
    restart_scope: "none",
    scope,
    section,
    warnings: [],
    write_target: "global-config",
  };
}

/** The scope label echoed back (their normalizeSettingsLayerFilter):
 * user / profile / workspace, profile and workspace ids riding when
 * asked. ONE store under every label. */
export function scopeLabel(query: URLSearchParams): string {
  const asked = query.get("scope") ?? "user";
  return asked === "profile" || asked === "workspace" ? asked : "user";
}

/** A PATCH that did not land (dead shell): the section's own refusal,
 * their save bar renders the message verbatim (saveError →
 * SettingsSaveBar). Never a lying receipt. */
export function writeRefusal(): Response {
  return json(503, {
    error: "drover: the app store is unreachable — the toggle would not survive the next read",
  });
}
