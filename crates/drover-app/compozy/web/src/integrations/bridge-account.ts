// The account/onboarding domain: its mapper (accountStatus) and route family.
// Cut verbatim from drover-bridge.ts (0.11 slice 2). Zero behavior change.
import type { RouteCtx, Snapshot } from "./bridge-core";
import { BOOTED_AT, errorPayload, instanceRows, json, nowIso, parseBody, report, snapshot, sse } from "./bridge-core";
import { sessionRows, SESSION_WORKSPACE_ID } from "./bridge-sessions";
import { applyReceipt, mergeStored, storedSection, writeRefusal, writeSection } from "./bridge-settings-store";

/** Their SettingsShellResponse: compozy's defaults, nothing drover
 * overrides yet (their appearance/sessions payloads stay unset). */
function shellBody(): Record<string, unknown> {
  return {
    config: { appearance: null, sessions: {} },
    legacy_scope: { explicit: false, revision: 0, value: "all-workspaces" },
    scope: "user",
    available_scopes: ["user"],
    section: "general",
  };
}

/** The shell section, the app store's saved word merged over it. */
async function shellSection(): Promise<Record<string, unknown>> {
  return mergeStored(shellBody(), await storedSection("shell"));
}


export function accountStatus(): Response {
  // Their own rule (use-sign-in-page.ts): `gate === "off"` hands over
  // immediately. The desktop app is the peer — there is no cloud gate.
  // The plan meters read the same body (the Account page's Plan rows):
  // their meter's own vocabulary renders `limit === 0` as the locked
  // word ("Part of Pro") — the desk pairs no remote computers and
  // hosts no cloud routes, and both rows say exactly that (one truth,
  // the 1051 law). Wave 1091 caught the absent `remote_computers_*`
  // slots rendering their meter "undefined of undefined" — the body
  // now carries every slot their page reads. `provider` stays absent:
  // their label's fallback for a null provider is a their-side defect
  // (it says "Signed in with Google" for any non-github word), and no
  // body value can make that binary honest.
  return json(200, {
    signed_in: true,
    state: "signed_in",
    gate: "off",
    installation_linked: true,
    plan: "local",
    remote_computers_used: 0,
    remote_computers_limit: 0,
    cloud_routes_limit: 0,
    cloud_routes_used: 0,
    device: null,
    grace: null,
    payment_issue: false,
    pre_account_install: false,
    marketing_opt_in: false,
    recent_sign_ins: [],
    signed_out_reason: null,
    source: null,
    subscription: null,
    token_name: null,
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

/** The boot in milliseconds — the one clock the bridge owns. */
const BOOTED_AT_MS = Date.parse(BOOTED_AT);

// ---- the runtime status door (1079): the About dialog's one read
// ---- (os-about-dialog reads daemon.* and config.config_file; enabled
// ---- while the dialog is open). The app IS the runtime — every slot
// ---- says what a mapped door next door already says (one truth, N
// ---- doors): the daemon block repeats the identity door's words, the
// ---- counts derive from the snapshot the board serves (sessions are
// ---- the dialogs, their live word "active"; active agents are the
// ---- instances door's own count), the automation and skills slots
// ---- repeat their settings sections, and the health counters speak
// ---- the honest zeros of stores the fleet keeps none of.

export function statusPayloadOf(snap: Snapshot): Record<string, unknown> {
  const rows = sessionRows(snap);
  const live = rows.filter((r) => r.state === "active").length;
  const now = Date.now();
  return {
    schema_version: "v1", // the identity door's word — one truth, two doors
    generated_at: BOOTED_AT, // the 1053 law: no per-answer churn
    daemon: {
      status: "running", // their word — true: the app runs
      version: "0.3.1", // the shell's own word (identity + the update door agree)
      min_app_version: "0.3.1", // the desk's own floor is itself
      pid: 0, // the identity door's words: the app process is the peer
      http_host: "drover",
      http_port: 0,
      socket: "", // no socket exists to name
      started_at: BOOTED_AT,
      user_home_dir: "/",
      active_sessions: live, // the dialogs' own counts
      total_sessions: rows.length,
      schema_streams: [], // the fleet keeps no schema streams
    },
    sessions: { active: live, total: rows.length }, // the catalog rows' own split
    health: {
      status: "ok",
      version: "0.3.1",
      // The one meter that ages with time (their uptime moves too);
      // it matches started_at by construction.
      uptime_seconds: Math.max(0, Math.floor((now - BOOTED_AT_MS) / 1000)),
      active_agents: instanceRows(snap).length, // the instances door's own count
      active_sessions: live,
      global_db_size_bytes: 0, // the fleet keeps no observe store — 0 bytes stored is true
      session_db_size_bytes: 0,
      persistence: { status: "ok", global_db_size_bytes: 0, session_db_size_bytes: 0 },
      retention: {
        enabled: false, // nothing is retained, nothing swept, nothing failed
        retention_days: 0,
        sweep_interval_seconds: 0,
        last_sweep_status: "ok",
        deleted_event_summaries: 0,
        deleted_token_stats: 0,
        deleted_token_usage_daily: 0,
        deleted_permission_log_rows: 0,
      },
      failures: { status: "ok", total: 0 }, // no failure ledger to count
    },
    automation: {
      // The settings automation section's words next door (agreement
      // by construction): no scheduler, no jobs, no triggers.
      enabled: false,
      scheduler_running: false,
      jobs: { enabled: 0, total: 0 },
      triggers: { enabled: 0, total: 0 },
    },
    config: {
      // The config loaded at boot and the app runs on it; the path is
      // the console's word — unsaid, their "—" fallback renders.
      status: "ok",
      validated: true,
      restart_required: false,
      apply_state: "current",
    },
    log_tail: { available: true, status: "available" }, // the journal bus exists (the streams seam)
    skills: {
      // The skills section's words next door (1075): discovered 0,
      // the runtime away.
      runtime_available: false,
      discovered_count: 0,
      disabled_count: 0,
    },
    subprocess_health: { status: "ok", monitored: 0, healthy: 0, unhealthy: 0 },
    tasks: {
      // Their scheduler's queue — the fleet dispatches from the board,
      // not their scheduler: the honest zeros of an absent queue.
      status: "ok",
      queue_depth_total: 0,
      oldest_queue_age_ms: 0,
      active_orphan_runs: 0,
      forced_stops_since_start: 0,
      recovery_since_start: { requeued: 0, marked_running: 0, failed: 0 },
    },
  };
}

/** The account/onboarding doors: the app's own truth, no wire involved. */
export async function routeAccount(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key, rawBody } = ctx;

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
  const wsList = /^\/(?:c\/[^/]+\/)?api\/workspaces$/.exec(path);
  if (wsList && method === "GET") {
    // One workspace: the room. Sessions/agents organize under it. The
    // desk never changes — created_at/updated_at are THE process boot,
    // the detail door's own law ("the boot stamp — not a per-answer
    // churn"): a per-call stamp said "created 0m ago" on every poll and
    // disagreed with the detail door (the 677/678 class; the grid
    // caught it, wave 1053).
    //
    // The sessions catalog asks the question per computer too
    // (`GET /c/{id}/api/workspaces` — apiClientFor on every roster row,
    // the 1089 transport). Scope is the transport label, not a
    // different world: the rows we serve on every computer already
    // carry workspace_id "drover", so a host answering an empty roster
    // would contradict its own rows — the same desk bytes answer under
    // every label (the 1051 doors-agree law; burned live, wave 1097).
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
  // The registry's write verbs (remove, archive, unarchive) on the ONE
  // row the list door returns: the desk is the room itself, so no verb
  // can act on it — every answer the registry gives next (the list, the
  // detail) still holds the desk active and present, and a state the
  // next GET would not return is the lie chain (the PATCH rule). Their
  // confirm dialog renders the failure's message slot (their adapter
  // reads the body's `error` field) and keys exactly one code,
  // `workspace_busy`, whose own render — "Stop active work before
  // archiving this project." — promises a world where stopping the work
  // unlocks the verb; for the desk no such world exists, so the honest
  // refusal borrows neither that code nor their not-found status (the
  // desk IS found — the list says so). A foreign id speaks their
  // not-found truth: the registry truly holds nothing else. The other
  // write verbs stay on the refusal tail CONSCIOUSLY: create and
  // resolve are gated behind the folder field's validation (the browse
  // door's honest refusal — wave 1081 — never lets the Add-project
  // submit fire) and update has no callers (the machine sweep found
  // none). Both transports (the 1062 law).
  const wsRemove =
    method === "DELETE" ? /^\/(?:c\/[^/]+\/)?api\/workspaces\/([^/]+)$/.exec(path) : null;
  const wsArchive =
    method === "POST"
      ? /^\/(?:c\/[^/]+\/)?api\/workspaces\/([^/]+)\/(archive|unarchive)$/.exec(path)
      : null;
  if (wsRemove !== null || wsArchive !== null) {
    report(key, "mapped");
    const id = decodeURIComponent((wsRemove !== null ? wsRemove[1] : wsArchive?.[1]) ?? "");
    if (id !== SESSION_WORKSPACE_ID) {
      return Promise.resolve(
        json(404, { error: `drover: no workspace '${id}' in the registry — the fleet keeps one desk` }),
      );
    }
    const deskWord = wsRemove
      ? "drover: the desk is the room itself — it cannot be removed; the next list would still return it"
      : wsArchive?.[2] === "unarchive"
        ? "drover: the desk is never archived — there is nothing to unarchive"
        : "drover: the desk is the room itself — it cannot be archived; the next list would still return it";
    return Promise.resolve(json(503, { error: deskWord }));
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
  if (method === "GET" && path === "/api/status") {
    // The About dialog's read: the runtime's own truth off the board's
    // snapshot (the counts) and the doors next door (the words).
    report(key, "mapped");
    return snapshot().then((s) =>
      s ? json(200, statusPayloadOf(s)) : errorPayload(503, "drover: no snapshot"),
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
    // overrides yet (their appearance/sessions payloads stay unset) —
    // and the app store's saved word merged over it (0.18 piece 6: the
    // Appearance page's save survives the next read).
    report(key, "mapped");
    return Promise.resolve(json(200, await shellSection()));
  }
  // The shell section's save (0.18 piece 6): the write lands in the
  // app's store; THEIR 200 for this door is the receipt CARRYING the
  // section (SettingsShellMutationResponse — receipt slots plus config
  // and legacy_scope), not the bare receipt their types note for the
  // echo doors.
  if (method === "PATCH" && path === "/api/settings/shell") {
    const body: unknown = parseBody(rawBody);
    if (body === null || typeof body !== "object" || Array.isArray(body)) {
      report(key, "mapped");
      return json(400, { error: "drover: the section's body is missing — nothing to save" });
    }
    const saved = body as Record<string, unknown>;
    try {
      const generation = await writeSection("shell", saved);
      report(key, "mapped");
      const merged = mergeStored(shellBody(), saved) as Record<string, unknown>;
      return json(200, {
        ...applyReceipt("shell", "user", generation),
        config: merged.config,
        legacy_scope: merged.legacy_scope,
        section: "general",
      });
    } catch {
      report(key, "mapped");
      return writeRefusal();
    }
  }
  return null;
}
