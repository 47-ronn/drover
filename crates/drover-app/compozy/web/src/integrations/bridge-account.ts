// The account/onboarding domain: its mapper (accountStatus) and route family.
// Cut verbatim from drover-bridge.ts (0.11 slice 2). Zero behavior change.
import type { RouteCtx } from "./bridge-core";
import { BOOTED_AT, json, nowIso, report, sse } from "./bridge-core";


export function accountStatus(): Response {
  // Their own rule (use-sign-in-page.ts): `gate === "off"` hands over
  // immediately. The desktop app is the peer — there is no cloud gate.
  return json(200, {
    signed_in: true,
    state: "signed_in",
    gate: "off",
    installation_linked: true,
    plan: "local",
    cloud_routes_limit: 0,
    cloud_routes_used: 0,
    device: null,
    grace: null,
    payment_issue: false,
    pre_account_install: false,
    marketing_opt_in: false,
  });
}

// computers ← the fleet: a computer per host; send_only peers are
// offline and disabled — the roster's own words (accepts_commands
// false). computerRows is the one mapping behind both doors: the REST
// list and the stream's changed frames.

/** The worktrees roster — the ONE derivation behind both doors: the
 * per-workspace list and the All projects aggregate say the same words
 * byte-for-byte (the 1051 law: their chrome cannot see two worlds
 * through one open palette). No repository is indexed — their launcher
 * reads the honest diagnostic, not a fake repo. */
export function worktreesRoster(): Record<string, unknown> {
  return {
    discovered: [],
    repo: {
      git_available: false,
      git_backed: false,
      diagnostic: "drover: the desk is the fleet — no repository is indexed",
    },
    worktrees: [],
  };
}

/** The account/onboarding doors: the app's own truth, no wire involved. */
export async function routeAccount(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key } = ctx;

  if (method === "GET" && path === "/api/account") {
    report(key, "mapped");
    return Promise.resolve(accountStatus());
  }
  if (path === "/api/account/stream" || path === "/api/account/sign-in/events") {
    report(`${method} ${path}`, "mapped");
    return Promise.resolve(sse("signed_in", { state: "signed_in" }));
  }
  if (method === "POST" && path === "/api/account/logout") {
    report(key, "mapped");
    return Promise.resolve(json(200, { signed_in: false }));
  }
  if (method === "GET" && path === "/api/onboarding") {
    // The desktop app ships onboarded: no first-run wizard in the way.
    report(key, "mapped");
    return Promise.resolve(json(200, { onboarding: { completed: true, completed_at: nowIso() } }));
  }
  if (method === "GET" && path === "/api/workspaces") {
    // One workspace: the room. Sessions/agents organize under it. The
    // desk never changes — created_at/updated_at are THE process boot,
    // the detail door's own law ("the boot stamp — not a per-answer
    // churn"): a per-call stamp said "created 0m ago" on every poll and
    // disagreed with the detail door (the 677/678 class; the grid
    // caught it, wave 1053).
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        workspaces: [
          {
            id: "drover",
            name: "drover",
            root_dir: "/",
            add_dirs: [],
            created_at: BOOTED_AT,
            updated_at: BOOTED_AT,
          },
        ],
      }),
    );
  }

  // The focused-desk doors (slice 23): their chrome polls these on every
  // boot now that the desk is focused — the registry said so before the
  // mapping did. The {ws} label is theirs; the answers are the fleet's.
  const wsFolders = /^\/api\/workspaces\/([^/]+)\/session-folders$/.exec(path);
  if (wsFolders && method === "GET") {
    // The fleet's dialog index is flat — no folders exist to order.
    report(key, "mapped");
    return Promise.resolve(json(200, { folders: [] }));
  }
  // The worktrees roster (1076): ONE truth, TWO doors (the 1075 law).
  // The aggregate door is the hot one — the OS palette burns it on every
  // open (workspace-catalogs + entities) and the terminal launcher /
  // window controller read it for their "where it opens" groups — and
  // it must say exactly what its per-workspace twin says: the desk is
  // the fleet, no repository is indexed, no worktree is adopted or
  // discovered. The empty roster answers every filter (all_workspaces,
  // workspace_ids, include_removed) the same way.
  if (method === "GET" && path === "/api/worktrees") {
    report(key, "mapped");
    return Promise.resolve(json(200, worktreesRoster()));
  }
  const wsWorktrees = /^\/api\/workspaces\/([^/]+)\/worktrees$/.exec(path);
  if (wsWorktrees && method === "GET") {
    // The desk is the fleet — no repository is indexed. Their launcher
    // reads repo truth for its "where it opens" groups; the honest word
    // rides their own diagnostic field, not a fake repo.
    report(key, "mapped");
    return Promise.resolve(json(200, worktreesRoster()));
  }
  if (method === "GET" && path === "/api/settings/update") {
    // The app updates are drover's business (the owner releases) — the
    // shell's update sheet stays quiet.
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        aggregate: "up-to-date",
        app: null,
        operation: null,
        runtime: {
          checked_at: BOOTED_AT,
          current_version: "0.3.1",
          daemon_restarted: false,
          install_method: "direct-binary",
        },
      }),
    );
  }
  if (method === "GET" && path === "/api/status/identity") {
    // The daemon identity poll: the app process is the peer.
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        daemon: {
          http_host: "drover",
          http_port: 0,
          pid: 0,
          readiness: null,
          started_at: BOOTED_AT,
          user_home_dir: "/",
          version: "0.3.1",
        },
        schema_version: "v1",
      }),
    );
  }
  if (method === "GET" && path === "/api/settings/shell") {
    // The shell settings section: compozy's defaults, nothing drover
    // overrides yet (their appearance/sessions payloads stay unset).
    report(key, "mapped");
    return Promise.resolve(
      json(200, {
        config: { appearance: null, sessions: {} },
        legacy_scope: { explicit: false, revision: 0, value: "all-workspaces" },
        scope: "user",
        available_scopes: ["user"],
        section: "general",
      }),
    );
  }
  return null;
}
