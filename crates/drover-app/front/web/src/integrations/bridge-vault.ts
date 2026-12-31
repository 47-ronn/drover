// The vault's honest words (the vault hunt, 1074; the write family
// spoke by 1095): their OS chrome grew LIVE vault consumers since the
// settings sweep looked at it (1064 spoke "no navigational entries" —
// stale): the palette's Vault resource section (use-os-palette-
// resource-sections) reads the roster whenever a palette open enables
// the Vault domain, the vault window and the /vault route (their WM
// app registry) preload it on every navigation — the 1094 sweep drove
// the window live over the rail (window.open -> 200, the roster
// answering mapped on open and on the tab re-navigation) — and the MCP
// add-dialogs (agent detail, settings editor) plus the loop input
// catalogs read the same roster when their forms open. The fleet keeps
// NO secret vault: model keys live on the hosts (auth.json) and are
// masked on every surface the console speaks; a user-managed secret
// store the fleet would write to is nothing the fleet has. Their
// honest word for that roster is the empty list — every namespace
// empty, every prefix empty (the filters ride the URL, an empty roster
// answers them all the same way); the metadata door speaks the
// not-found word for ANY ref, because no secret exists to describe —
// their mock's own flat shape ({error: string}), the form their
// apiErrorMessage reads verbatim. The write family refuses, and its
// words land in their OWN slots: the sheet's Replace section renders
// the PUT failure verbatim (vaultErrorMessage -> error.message, the
// 1082 slot class — the tail's machine word would have been the lie
// on screen), so the store refuses 503 with the family's word (a
// stored secret would not survive the next roster read — the roster
// next door says {secrets: []}); the delete answers their not-found
// 404 for ANY ref — no secret exists to delete, their adapter takes
// its own words on that status (the 1083/1085/1087 class: the refusal
// is the input their honest state machine takes).
import type { RouteCtx } from "./bridge-core";
import { json, report } from "./bridge-core";

/** Their VaultSecretsResponse: the roster is honestly empty. */
export function vaultSecretsOf(): Record<string, unknown> {
  return { secrets: [] };
}

/** The vault domain: two GET doors and the write family's refusals. */
export async function routeVault(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, query } = ctx;
  if (method === "GET" && path === "/api/vault/secrets") {
    report(key, "mapped");
    return json(200, vaultSecretsOf());
  }
  if (method === "GET" && path === "/api/vault/secrets/metadata") {
    const ref = (query.get("ref") ?? "").trim();
    // No secret exists to describe — their own not-found word, the
    // empty roster's per-ref form, in their mock's flat shape.
    report(key, "mapped");
    return json(404, { error: `drover: no vault secret ${ref}` });
  }
  if (method === "PUT" && path === "/api/vault/secrets") {
    report(key, "mapped");
    return json(503, {
      error:
        "drover: the fleet keeps no vault — a stored secret would not survive the next list of secrets",
    });
  }
  if (method === "DELETE" && path === "/api/vault/secrets") {
    const ref = (query.get("ref") ?? "").trim();
    report(key, "mapped");
    // Nothing to delete: their 404 branch speaks its own words ("Vault
    // secret not found") — the body's word is the record.
    return json(404, { error: `drover: no vault secret ${ref}` });
  }
  return null;
}
