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

/** The dock domain: the marketplace and automations pages' honest empties.
 * The automations READ doors carry the optional /c/{computer}/ prefix (the
 * 1089 live sweep caught their chrome polling jobs per DISCOVERED HOST —
 * every fleet row becomes a computer scope through apiClientFor, the 1062
 * law): the fleet runs no scheduler on any machine, so the computer-scoped
 * read repeats the desk's own empty (one truth, N doors — the 1051 law;
 * the scoped and unscoped reads cannot disagree). The marketplace doors
 * keep their exact shapes — no scoped caller exists for them. */
export async function routeDock(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key } = ctx;
  const dockPath = path.replace(/^\/c\/[^/]+\/api\//, "/api/");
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
  // The Add plugin marketplace… dialog (Settings › Marketplace and the
  // window's Add ▾) fires this door twice per add: the dry_run preview,
  // then the register. Its failure banner renders the body's word
  // verbatim (describeMarketplaceFailure's default branch — the tail's
  // machine word was the banner's title). The fleet feeds no
  // marketplace: the sources roster next door answers {sources: []}
  // and the next list would still say none (the PATCH rule), and none
  // of their keyed codes may be borrowed — source_exists 409 claims a
  // registry to collide with (none exists), invalid_ref 400 claims an
  // inspection of the reference the fleet never did. 503 leaves the
  // word to the fleet. The dry_run flag rides the query past the match.
  if (method === "POST" && path === "/api/marketplace/sources") {
    report(key, "mapped");
    return Promise.resolve(
      json(503, {
        error:
          "drover: the fleet feeds no marketplace — a registered source would not survive the next list of sources",
      }),
    );
  }
  // The detail deep-link (/marketplace/$entryId). Their classifier keys
  // the status: 404 renders MarketplaceDetailNotFound — the truth for a
  // catalog that holds no entries at all — while the tail's 503
  // rendered "Unable to load this item" with the machine word in the
  // cause line (the 1082 slot). No such entry exists; their not-found
  // state IS the honest machine here (the 1085 law: the refusal is the
  // input their honest state machine takes, the 1083 class). The
  // adapter rides the plain desk client (no computer scope — the /c
  // prefix would be a door nobody knocks on), so the match is exact.
  if (method === "GET" && /^\/api\/marketplace\/entries\/[^/]+$/.test(path)) {
    report(key, "mapped");
    const id = decodeURIComponent(path.slice("/api/marketplace/entries/".length));
    return Promise.resolve(
      json(404, {
        error: `drover: no marketplace entry '${id}' — the fleet keeps no catalog at all`,
      }),
    );
  }
  if (method === "GET" && dockPath === "/api/automation/triggers") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationTriggersEmpty()));
  }
  if (method === "GET" && /^\/(?:c\/[^/]+\/)?api\/automation\/jobs$/.test(path)) {
    report(key, "mapped");
    // The 1089 live sweep caught this door under BOTH scopes: the
    // Automations window reads jobs per computer — every discovered
    // host in the roster gets its own scoped client (apiClientFor) and
    // the two hosts' scopes burned the tail ~1/s while the window was
    // open. The fleet runs no scheduler on ANY machine: the desk
    // door's own empty applies to every computer scope (one truth,
    // N doors — the 1051 law), and the scoped transport rides the
    // same answer (the 1062 law). The query (scope/workspace/...)
    // rides past the match; the per-job sub-shapes (create / patch /
    // delete / trigger / runs) stay on the tail — no job rows exist
    // on any scope to act from.
    return Promise.resolve(json(200, automationJobsEmpty()));
  }
  if (method === "GET" && dockPath === "/api/automation/runs") {
    report(key, "mapped");
    return Promise.resolve(json(200, automationRunsEmpty()));
  }
  if (method === "GET" && dockPath === "/api/automation/suggestions") {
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
