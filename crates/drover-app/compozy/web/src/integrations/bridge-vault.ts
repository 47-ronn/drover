// The vault's honest words (the vault hunt, 1074): their OS chrome grew
// LIVE vault consumers since the settings sweep looked at it (1064
// spoke "no navigational entries" — stale): the palette's Vault
// resource section (use-os-palette-resource-sections) reads the roster
// whenever a palette open enables the Vault domain, the vault window
// and the /vault route (their WM app registry) preload it on every
// navigation, and the MCP add-dialogs (agent detail, settings editor)
// plus the loop input catalogs read the same roster when their forms
// open. The fleet keeps NO secret vault: model keys live on the hosts
// (auth.json) and are masked on every surface the console speaks; a
// user-managed secret store the fleet would write to is nothing the
// fleet has. Their honest word for that roster is the empty list —
// every namespace empty, every prefix empty (the filters ride the URL,
// an empty roster answers them all the same way); the metadata door
// speaks the not-found word for ANY ref, because no secret exists to
// describe. The write family (PUT store, DELETE remove) stays unmapped:
// a stored secret the next GET wouldn't return is the lie chain (the
// PATCH rule) — the operator's keys live on the hosts, not in a vault
// file the fleet keeps.
import type { RouteCtx } from "./bridge-core";
import { json, report } from "./bridge-core";

/** Their VaultSecretsResponse: the roster is honestly empty. */
export function vaultSecretsOf(): Record<string, unknown> {
  return { secrets: [] };
}

/** The vault domain: two GET doors; the write family falls through to
 * the honest refusal tail. */
export async function routeVault(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  if (method === "GET" && path === "/api/vault/secrets") {
    report(key, "mapped");
    return json(200, vaultSecretsOf());
  }
  if (method === "GET" && path === "/api/vault/secrets/metadata") {
    const ref = (query.get("ref") ?? "").trim();
    // No secret exists to describe — their own not-found word, the
    // empty roster's per-ref form.
    report(key, "mapped");
    return json(404, {
      error: { code: "vault_secret_not_found", message: `drover: no vault secret ${ref}` },
    });
  }
  return null;
}
