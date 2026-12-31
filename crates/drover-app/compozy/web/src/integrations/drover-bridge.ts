// drover's data bridge — THE integration point (BACKLOG 0.6): the web
// app talks to its daemon over same-origin /api/*. In drover's Tauri
// shell there is no daemon server; this module replaces the transport.
// Their client delegates through globalThis.fetch at call time BY
// DESIGN ("so tests can stub it after module import" — api-client.ts),
// so the bridge wraps fetch before the app boots and:
//   - mocks the account gate off (the desktop app IS the peer; their
//     own rule: `gate === "off"` hands straight to the app),
//   - maps the fleet endpoints to drover-core's snapshot (invoke
//     "state"): computers ← hosts, agent-instances ← hosts+workflows,
//   - answers every other /api/* with the wire's own error shape and a
//     registry line in drover's app log — the evidence the next chunks
//     map (their views' real calls, not guesses),
//   - passes non-API traffic through untouched.
// IRON RULE: no components, no styles — transport, config, mapping.
// This file and one import line in main.tsx are the entire footprint.
import { routeAccount } from "./bridge-account";
import type { Listen, RouteCtx, Snapshot, Tauri } from "./bridge-core";
import { BOOTED_AT, errorPayload, instanceRows, iso, json, nowIso, parseBody, report, snapshot, sse, sseFrame, tauri, terminalError } from "./bridge-core";
import { computerRows, fleetCatalogRows, fleetModelEntries, mapAgentCatalog, mapComputers, mapInstances, mapProfiles, routeFleet, workspaceDetailOf } from "./bridge-fleet";
import { routeDock } from "./bridge-dock";
import { routeFiles } from "./bridge-files";
import { routeSettings } from "./bridge-settings";
import { routeDaemon } from "./bridge-daemon";
import { routeTasks } from "./bridge-tasks";
import { routeVault } from "./bridge-vault";
import type { JournalLine } from "./bridge-observe";
import { activityRow, routeObserve } from "./bridge-observe";
import { paletteRevisionOf, routePalette } from "./bridge-palette";
import { DroverSessionCatalogSocket, SESSION_PROFILE_ID, SESSION_PROFILE_NAME, SESSION_WORKSPACE_ID, dialogTaskOf, dialogTasks, findDialog, isSessionCatalogStreamUrl, mapAttentionSummary, mapSessionById, mapSessionDetail, mapSessionFacets, mapSessionOwner, mapSessions, paletteStreamScope, promptTextOf, queuedPromptEnvelopeOf, rememberDialogTask, routeSessions, sessionDetailOf, sessionInputRowOf, sessionRows, sessionStreamScope, sessionStreamSnapshotFrame, mapSessionTranscript, readTranscript, transcriptEntriesOf, transcriptPageOf } from "./bridge-sessions";
import { installTerminalSocket, routeTerminals } from "./bridge-terminals";
import type { WmNode, WmTab, WmWindow } from "./bridge-window-commands";
import { DroverWindowManagerSocket, WM_DESKTOP_ID, mapWindowManagerLayoutApply, mapWindowManagerMigration, mapWindowManagerRegister, mapWindowManagerSnapshot, settingsWindowManagerBody, windowManagerSnapshotPayload, wmActiveTabId, wmApplyCommand, wmClientConnectedAt, wmClientId, wmClientKind, wmClientViewPayload, wmClientViewRevision, wmClosedEntries, wmError, wmErrorBody, wmFocusedWindowId, wmLeafIds, wmLiveFocusedId, wmNextId, wmRemoveLeaf, wmRevision, wmRouteOf, wmTabs, wmWindows } from "./bridge-window-commands";
import { mergeStored, storedSection, writeRefusal, writeSection } from "./bridge-settings-store";
import { installEventSourceShim } from "./bridge-ws-seam";

export * from "./bridge-core";
export * from "./bridge-account";
export * from "./bridge-dock";
export * from "./bridge-files";
export * from "./bridge-fleet";
export * from "./bridge-settings";
export * from "./bridge-window-commands";
export * from "./bridge-daemon";
export * from "./bridge-tasks";

export * from "./bridge-sessions";
async function requestBodyText(
  input: RequestInfo | URL,
  init: RequestInit | undefined
): Promise<string | undefined> {
  if (typeof init?.body === "string" && init.body !== "") return init.body;
  if (typeof init?.body === "object" && init.body !== null) {
    try {
      return await new Response(init.body).text();
    } catch {
      return undefined;
    }
  }
  if (input instanceof Request) {
    try {
      return await input.clone().text();
    } catch {
      return undefined;
    }
  }
  return undefined;
}
const nativeFetch = globalThis.fetch.bind(globalThis);

export async function droverFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = input instanceof Request ? input.url : String(input);
  let pathname = url;
  let query = new URLSearchParams();
  try {
    const parsed = new URL(url, "http://local");
    pathname = parsed.pathname;
    query = parsed.searchParams;
  } catch {
    // not a parseable URL — hand it through
  }
  // Computer-scoped reads — their per-computer transport proxies the
  // daemon API through a computer (`/api/computers/<c>/sessions/<id>` is
  // `/api/sessions/<id>` read on that computer). The fleet has ONE truth,
  // the snapshot, so the proxy prefix is stripped and the plain route
  // answers (the live find, 2026-12-30: the agent-scoped session page's
  // deep link died on the unmapped proxy form). The computer's OWN routes
  // keep their path: the two-segment literals (available, local,
  // placement, ssh-hosts — never matched by a three-segment pattern),
  // {id}/routes/{route_id}, {id}/update and the setups flow.
  const computerProxy = /^\/api\/computers\/([^/]+)\/(.+)$/.exec(pathname);
  const proxied =
    computerProxy &&
    computerProxy[1] !== "setups" &&
    !/^(routes\/|update$)/.test(computerProxy[2] ?? "")
      ? `/api/${computerProxy[2]}`
      : null;
  const path = proxied ?? pathname;
  if (!tauri()) {
    // Plain-browser dev (vite dev server): no shell, no bridge — the
    // dev proxy target rule applies (their own env var).
    return nativeFetch(input, init);
  }

  const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
  // Computer-scoped calls (their per-computer daemon transport,
  // `/c/{id}/api/...`) enter the same dispatch: the domains that speak a
  // computer label answer under it, the rest leave those paths to the
  // honest refusal tail — a word their chrome recognizes beats the dead
  // native fetch a webview would hand them.
  const cScoped = /^\/c\/[^/]+\/api\//.test(path);
  if (!path.startsWith("/api/") && !cScoped) {
    return nativeFetch(input, init);
  }
  const key = `${method} ${path}`;
  const rawBody = await requestBodyText(input, init);

  // The dispatch table (0.11 slice 2): the moved domains answer first. The
  // doors are exact-path disjoint across domains, so handler order is free;
  // the contract grid pins the answers either way.
  const ctx: RouteCtx = { method, path, key, query, rawBody, computer: computerProxy?.[1] ?? null };
  for (const route of [routeAccount, routeSessions, routeObserve, routePalette, routeFleet, routeTerminals, routeDock, routeSettings, routeFiles, routeDaemon, routeTasks, routeVault]) {
    const answered = await route(ctx);
    if (answered) return answered;
  }
  if (method === "GET" && path === "/api/settings/window-manager") {
    report(key, "mapped");
    const stored = await storedSection("window-manager");
    // The section body + the app store's saved word (0.18 piece 6).
    const body = settingsWindowManagerBody();
    return Promise.resolve(json(200, stored === null ? body : mergeStored(body, stored)));
  }
  // The window-manager section's save (0.18 piece 6): the write lands
  // in the app's store; THEIR 200 for this door is the section echo
  // (their own types: "they echo the section they just wrote so the
  // caller sees the daemon's own resolution — conflicts included").
  if (method === "PATCH" && path === "/api/settings/window-manager") {
    const body: unknown = parseBody(rawBody);
    if (body === null || typeof body !== "object" || Array.isArray(body)) {
      report(key, "mapped");
      return json(400, { error: "drover: the section's body is missing — nothing to save" });
    }
    try {
      await writeSection("window-manager", body as Record<string, unknown>);
      report(key, "mapped");
      return json(200, mergeStored(settingsWindowManagerBody(), body as Record<string, unknown>));
    } catch {
      report(key, "mapped");
      return writeRefusal();
    }
  }
  const wm = /^\/api\/workspaces\/([^/]+)\/window-manager(\/[a-z-]+)?$/.exec(path);
  if (wm) {
    const wsId = decodeURIComponent(wm[1] ?? "");
    const suffix = wm[2] ?? "";
    if (suffix === "" && method === "GET") {
      report(key, "mapped");
      return Promise.resolve(mapWindowManagerSnapshot(wsId));
    }
    if (suffix === "/layout" && method === "PUT") {
      report(key, "mapped");
      const body = parseBody(rawBody);
      const expected = typeof body?.expected_revision === "number" ? body.expected_revision : null;
      return Promise.resolve(mapWindowManagerLayoutApply(wsId, expected));
    }
    if (suffix === "/clients" && method === "POST") {
      report(key, "mapped");
      const body = parseBody(rawBody);
      const clientId = typeof body?.client_id === "string" ? body.client_id : "";
      const kind = typeof body?.kind === "string" ? body.kind : "browser";
      if (clientId.trim() === "") {
        // Their enum word (400 "Invalid window workspace binding"): a
        // refusal their chrome cannot recognize is noise, not a word.
        return Promise.resolve(wmError(400, "window_binding_invalid", wsId, {}));
      }
      return Promise.resolve(mapWindowManagerRegister(wsId, clientId.trim(), kind));
    }
    if (suffix === "/commands" && method === "POST") {
      // #27: the desk executes the window verbs their chrome dispatches
      // (Go menu, dock, session surfaces, tab bar). Their runtime applies
      // the RESULT itself (reconcileWindowManagerSnapshot, runtime-core),
      // so the answer carries the whole post-command snapshot at a new
      // revision; refusals speak their error enum. A 503 here was the
      // source of the "НИ ОДНА кнопка не работает" freeze (their runtime
      // stacked refused commands under its 8 s deadline while every
      // menu queued another).
      report(key, "mapped");
      const parsed = parseBody(rawBody);
      const answer = wmApplyCommand(wsId, parsed);
      // the applied word rides the app's own log — a wave's live proof
      // reads which verb their chrome dispatched and what it cost
      const t = tauri();
      if (t) {
        const word =
          parsed && typeof parsed.command_id === "string" ? parsed.command_id : "unknown";
        void t.core
          .invoke("front_report", { view: "wm", detail: `${word} -> ${answer.status}` })
          .catch(() => {});
      }
      return Promise.resolve(json(answer.status, answer.body));
    }
    if (suffix === "/migration" && method === "POST") {
      report(key, "mapped");
      return Promise.resolve(mapWindowManagerMigration());
    }
    if (suffix === "/layout-profiles" && method === "GET") {
      // The Layouts page's roster of SAVED desk layouts (their strict
      // {records} envelope — extra fields fail their parse). The fleet's
      // desk is one desk and registers no saved profiles: the empty
      // roster is their own honest empty (their grid renders its
      // "Save the current layout" action alone).
      report(key, "mapped");
      return Promise.resolve(json(200, { records: [] }));
    }
  }
  const layoutProfileWrite =
    /^\/api\/workspaces\/([^/]+)\/window-manager\/layout-profiles\/([^/]+)$/.exec(path);
  if (layoutProfileWrite && method === "PUT") {
    // Their editor's save ("Save the current layout"). The PATCH rule:
    // a written profile would not survive the next list ({records: []}
    // next door), so the save refuses with the family's word in their
    // message slot (their adapter reads body.error). Their keyed codes
    // are borrowed nowhere: a 409 conflict would claim a stored profile
    // to conflict with; 404 profile_not_found, a stored one.
    report(key, "mapped");
    return Promise.resolve(
      json(503, {
        error:
          "drover: the desk keeps no saved layouts — a written profile would not survive the next list of profiles",
      }),
    );
  }
  // Everything else: the registry line + the wire's own error shape.
  // Their views render their own honest "unavailable" states — which is
  // exactly the evidence the next mapping chunk needs.
  report(key, "unmapped");
  return Promise.resolve(errorPayload(503, `drover: ${path} is not mapped yet`));
}

// ---- the desk focus (709): the palette's last mile. ----
// Their active-workspace store binds every tool invoke to the FOCUSED
// project: `workspaceId === null` refuses before the wire ("This project
// is still connecting…" — found live: ctrl+k → "scan" → Enter toasted the
// refusal while the bridge's invoke door stood ready and silent). Their
// default destination is All projects + User, and the fleet app has
// exactly ONE desk — so the honest default is the desk itself, focused.
// The seed writes THEIR persisted envelope (key compozy:active-workspace:v4,
// their v2 schema, the exact fields their PersistedActiveWorkspace picks)
// ONLY while no project was ever selected (selectedWorkspaceId null — the
// untouched default, read live off this machine): after any pick — theirs
// or ours — the envelope is the operator's and we never write again. Their
// store hydrates synchronously before any bridge code runs, so a fresh
// profile sees the focused desk from its SECOND boot.
export const ACTIVE_WORKSPACE_KEY = "compozy:active-workspace:v4";

/** Their persisted envelope, verbatim shape: `{ context, version: 2 }`. */
export function deskFocusEnvelope(deskId: string): string {
  return JSON.stringify({
    context: {
      breadthMode: "focused",
      focus: { kind: "project", workspaceId: deskId },
      selectedWorkspaceId: deskId,
      worktreeByScope: {},
      worktreePartitionByScope: {},
      legacySessionsScopeApplied: null,
    },
    version: 2,
  });
}

/**
 * Focuses the desk on first contact. Returns whether it wrote; a corrupt
 * envelope is left alone (their migration owns repair), a picked project
 * is never overridden.
 */
export function seedDeskFocus(
  storage: Pick<Storage, "getItem" | "setItem"> | null,
  deskId: string = SESSION_WORKSPACE_ID
): boolean {
  if (storage === null) return false;
  try {
    const raw = storage.getItem(ACTIVE_WORKSPACE_KEY);
    if (raw !== null) {
      const stored = JSON.parse(raw) as { context?: { selectedWorkspaceId?: unknown } };
      if (stored?.context?.selectedWorkspaceId != null) return false;
    }
    storage.setItem(ACTIVE_WORKSPACE_KEY, deskFocusEnvelope(deskId));
    return true;
  } catch {
    return false;
  }
}

// The error eye (wave 760, the #22 class): their shell swallows render
// crashes behind its error boundary ("The route stopped before CompozyOS
// could render this screen") — a dead surface with no words anywhere.
// The eye is the honest instrument: any uncaught error or rejection rides
// the app's own log, so a wave reads WHY a surface died. First stack line
// only — the message is the news, the noise is not.
export function installErrorEye(): void {
  if (typeof window === "undefined") return;
  const eye = (kind: string, detail: unknown): void => {
    const t = tauri();
    if (!t) return;
    let word = "";
    if (detail instanceof Error) {
      const lines = (detail.stack ?? "").split("\n").slice(1, 7).map((line) => line.trim());
      word = `${detail.message} ||| ${lines.join(" ||| ")}`;
    } else if (typeof detail === "string") {
      word = detail;
    } else {
      try {
        word = JSON.stringify(detail);
      } catch {
        word = String(detail);
      }
    }
    void t.core.invoke("front_report", { view: "eye", detail: `${kind} ${word.slice(0, 400)}` }).catch(() => {});
  };
  window.addEventListener("error", (event) => eye("error", event.error ?? event.message));
  window.addEventListener("unhandledrejection", (event) => eye("rejection", event.reason));
  // React's boundary catches render throws BEFORE they reach window error —
  // console.error is the channel they do travel by. Report each distinct
  // first-line once: a boundary retry loop must not flood the log.
  const seen = new Set<string>();
  const originalError = console.error.bind(console);
  console.error = (...parts: unknown[]): void => {
    const word = parts
      .map((part) =>
        part instanceof Error
          ? `${part.message} ||| ${(part.stack ?? "").split("\n").slice(1, 4).join(" ||| ")}`
          : typeof part === "string"
            ? part
            : ""
      )
      .filter(Boolean)
      .join(" ||| ")
      .slice(0, 900);
    if (word !== "" && !seen.has(word)) {
      seen.add(word);
      eye("console", word);
    }
    originalError(...parts);
  };
}

// External links (#28): their chrome leaves the app with plain
// `<a target="_blank">` anchors, and a webview is not a browser — the
// click landed and died in honest silence (wave 761: 0 eye, no window).
// The seam answers: the bridge intercepts the anchor's click (capture
// phase, before their layer sees a default it does not have) and hands
// the URL to the container's browser door (`open_external`), so the
// link opens in the SYSTEM browser — their components untouched, this
// file stays the whole footprint.
/** The absolute http(s) URL behind an anchor href, or null when the
 * click does not leave the app — routes, tauri://, junk: all theirs. */
export function externalHref(raw: string | null): string | null {
  if (raw === null) return null;
  const candidate = raw.trim();
  if (!/^https?:\/\//i.test(candidate)) return null;
  try {
    const url = new URL(candidate);
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    return url.toString();
  } catch {
    return null;
  }
}

export function installExternalLinks(): void {
  if (typeof document === "undefined") return;
  const leave = (target: EventTarget | null, ev: Event): void => {
    // Duck-typed on purpose: the closest <a href> around whatever was
    // hit (the ↗ svg inside their MenubarItem counts as the row).
    const el = target as { closest?: (sel: string) => { getAttribute: (n: string) => string | null } | null } | null;
    const anchor = el?.closest?.("a[href]") ?? null;
    if (anchor === null) return;
    const url = externalHref(anchor.getAttribute("href"));
    if (url === null) return; // their routes and relative hops stay theirs
    ev.preventDefault();
    const t = tauri();
    if (!t) return; // plain-browser dev: the browser owns target=_blank
    void t.core
      .invoke("open_external", { url })
      .then(() =>
        t.core
          .invoke("front_report", { view: "link", detail: `open ${url}` })
          .catch(() => {}),
      )
      .catch((err: unknown) =>
        t.core
          .invoke("front_report", { view: "link", detail: `refused ${url}: ${String(err)}` })
          .catch(() => {}),
      );
  };
  document.addEventListener("click", (ev) => leave(ev.target, ev), true);
  // Middle-click on a source row is still "leaves the app".
  document.addEventListener(
    "auxclick",
    (ev) => {
      if (ev.button === 1) leave(ev.target, ev);
    },
    true,
  );
}


export function installDroverBridge(): void {
  if (!tauri()) return; // plain-browser dev keeps the proxy target rule
  globalThis.fetch = droverFetch as typeof globalThis.fetch;
  installTerminalSocket();
  installEventSourceShim();
  installErrorEye();
  installExternalLinks();
  void tauri()!.core
    .invoke("front_report", { view: "bridge", detail: "installed — the transport is drover's (s22)" })
    .catch(() => {});
}
