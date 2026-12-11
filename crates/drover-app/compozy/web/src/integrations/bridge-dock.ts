// The dock pages' honest words (their Go menu surfaces with no fleet
// subject): Marketplace and Automations. The fleet registers no
// marketplace feed and runs no automation scheduler — their own
// settings section says so (0.6 slice 15) — so every catalog answer is
// the honest empty in THEIR shape. Unmapped, each page answered a
// lying 503 on open: a lie that something broke, where their own
// words say "nothing here yet". The fleet's own motion speaks next
// door: the asks in loop-requests, the board in the tasks dashboard
// (0.6 slice 12) — running fleet workflows as their automations would
// be dangling rows their chrome cannot open (a NEW dead click).
import type { RouteCtx } from "./bridge-core";
import { json, report } from "./bridge-core";

/** Their MarketplaceListResponse with nothing registered: no sources
 * (the fleet feeds no marketplace), so no items, no categories, zero
 * total; revision is the catalog's own fingerprint — a stable empty
 * (their pages only compare revisions across pages, and this one never
 * changes — their 409 restart rule never fires); stale false (their
 * stale line stays hidden — the honest word, not a suppressed one). */
export function marketplaceEmpty(): Record<string, unknown> {
  return { total: 0, revision: "", stale: false, sources: [], categories: [], items: [] };
}

/** Their MarketplaceSectionsResponse: sections are the categories'
 * non-zero rows — none. Their builder mirrors the catalog's own words
 * (revision/stale/sources), so the empty section page repeats them. */
export function marketplaceSectionsEmpty(): Record<string, unknown> {
  return { revision: "", stale: false, sources: [], sections: [] };
}

/** Their MarketplaceRefreshResponse: nothing registered — nothing to
 * refresh. A truthful 200 that refreshed nothing beats a lying 503
 * (the refresh button reports honestly and stays usable). */
export function marketplaceRefreshEmpty(): Record<string, unknown> {
  return { sources: [] };
}

/** Their counted page word (their fixture + the daemon's own default:
 * "defaults to 50 and is capped at 200"). */
function countedPageEmpty(): Record<string, unknown> {
  return { has_more: false, limit: 50, total: 0 };
}

/** Their TriggersResponse with nothing scheduled. */
export function automationTriggersEmpty(): Record<string, unknown> {
  return { page: countedPageEmpty(), triggers: [] };
}

/** Their JobsResponse with nothing scheduled. */
export function automationJobsEmpty(): Record<string, unknown> {
  return { jobs: [], page: countedPageEmpty() };
}

/** Their RunsResponse: their own handler's word omits the page field
 * entirely — the fixture speaks, not the type (the 1058 lesson). */
export function automationRunsEmpty(): Record<string, unknown> {
  return { runs: [] };
}

/** Their AutomationSuggestionsResponse: the fleet's asks speak in
 * loop-requests — none of them are automation suggestions. */
export function automationSuggestionsEmpty(): Record<string, unknown> {
  return { suggestions: [] };
}

/** The dock domain: the marketplace and automations pages' honest empties. */
export async function routeDock(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key } = ctx;
  if (method === "GET" && path === "/api/marketplace") {
    report(key, "mapped");
    return Promise.resolve(json(200, marketplaceEmpty()));
  }
  if (method === "GET" && path === "/api/marketplace/sections") {
    report(key, "mapped");
    return Promise.resolve(json(200, marketplaceSectionsEmpty()));
  }
  if (method === "GET" && path === "/api/marketplace/sources") {
    report(key, "mapped");
    return Promise.resolve(json(200, { sources: [] }));
  }
  if (method === "POST" && path === "/api/marketplace/refresh") {
    report(key, "mapped");
    return Promise.resolve(json(200, marketplaceRefreshEmpty()));
  }
  if (method === "GET" && path === "/api/automation/triggers") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationTriggersEmpty()));
  }
  if (method === "GET" && path === "/api/automation/jobs") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationJobsEmpty()));
  }
  if (method === "GET" && path === "/api/automation/runs") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationRunsEmpty()));
  }
  if (method === "GET" && path === "/api/automation/suggestions") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationSuggestionsEmpty()));
  }
  const wsSuggestions = /^\/api\/workspaces\/([^/]+)\/automation\/suggestions$/.exec(path);
  if (wsSuggestions && method === "GET") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationSuggestionsEmpty()));
  }
  return null;
}
