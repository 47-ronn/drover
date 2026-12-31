// The launch menu's history search — the pure layer (the owner's ask,
// 2026-12-31: "look at fleet-chat's search — preliminary results as you
// type"). Fleet-chat's shape, drover's truth: the fleet's dialogs by
// title answer at once, from the snapshot the menu already holds; the
// hosts' BM25 answers join after a short debounce, one ask per (words,
// host) — stale answers are dropped by a sequence number, never shown.
// Everything here is pure or DOM-sequenced; the React side stays thin.
import type { Snapshot } from "../bridge-core";
import { tauri } from "../bridge-core";

export type DialogResult = {
  agent: string;
  provider: string;
  id: string;
  title: string;
  updated: number;
  live: boolean;
};

/** One BM25 hit as the host's agent speaks it, with the host that answered. */
export type HistoryHit = {
  host: string;
  provider: string;
  session_id: string;
  title: string;
  role: string;
  snippet: string;
  seq: number;
  ts?: number;
  score: number;
  match_count: number;
  cwd?: string;
};

export type HostAnswer = {
  agent: string;
  hits: Array<Partial<HistoryHit> & { session_id: string }>;
  error?: string | null;
};

export type Marked = { text: string; mark: boolean };

/** Every dialog the fleet's index holds, with its host — the menu's own
 * title search runs over these; newest first, the catalog's order. */
export function dialogsOf(snap: Snapshot | null): DialogResult[] {
  if (!snap) return [];
  const out: DialogResult[] = [];
  for (const agent of snap.agents) {
    for (const d of agent.dialogs ?? []) {
      out.push({
        agent: agent.name,
        provider: d.provider,
        id: d.id,
        title: d.title,
        updated: d.updated,
        live: d.live,
      });
    }
  }
  out.sort((a, b) => b.updated - a.updated);
  return out;
}

export function termsOf(query: string): string[] {
  return query.trim().toLowerCase().split(/\s+/).filter(Boolean);
}

/** Instant title matches: every term must sit in the title, the provider
 * or the host's name; the host filter keeps one host's dialogs. */
export function titleMatchesOf(
  dialogs: DialogResult[],
  query: string,
  host: string | null,
  limit = 8
): DialogResult[] {
  const terms = termsOf(query);
  if (terms.length === 0) return [];
  return dialogs
    .filter((d) => {
      if (host && d.agent !== host) return false;
      const hay = `${d.title} ${d.provider} ${d.agent}`.toLowerCase();
      return terms.every((t) => hay.includes(t));
    })
    .slice(0, limit);
}

/** Split text into plain and marked segments for safe `<mark>` rendering
 * (fleet-chat's highlightParts, verbatim in spirit: the query's terms,
 * regex-escaped, case-insensitive, terms shorter than two characters
 * skipped). */
export function highlightParts(text: string, query: string): Marked[] {
  const src = String(text || "").replace(/<\/?b>/gi, "");
  const terms = termsOf(query)
    .map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .filter((t) => t.length >= 2);
  if (terms.length === 0 || !src) return [{ text: src, mark: false }];
  const re = new RegExp(`(${terms.join("|")})`, "gi");
  const parts: Marked[] = [];
  let last = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(src)) !== null) {
    if (m.index > last) parts.push({ text: src.slice(last, m.index), mark: false });
    parts.push({ text: m[0], mark: true });
    last = m.index + m[0].length;
    if (m[0].length === 0) re.lastIndex++;
  }
  if (last < src.length) parts.push({ text: src.slice(last), mark: false });
  return parts.length ? parts : [{ text: src, mark: false }];
}

/** The hosts' answers as one list, best first (fleet-chat merges by
 * score; a score belongs to one host's index, so the host rides on every
 * hit), duplicates across mirrored hosts dropped. */
export function mergeHostHits(hosts: HostAnswer[]): HistoryHit[] {
  const seen = new Set<string>();
  const out: HistoryHit[] = [];
  for (const host of hosts) {
    for (const h of host.hits ?? []) {
      const key = `${h.provider ?? ""}:${h.session_id}:${h.seq ?? 0}`;
      if (seen.has(key)) continue;
      seen.add(key);
      out.push({
        host: host.agent,
        provider: h.provider ?? "",
        session_id: h.session_id,
        title: String(h.title || h.session_id).replace(/<\/?b>/gi, ""),
        role: h.role || "assistant",
        snippet: String(h.snippet || "").replace(/<\/?b>/gi, ""),
        seq: h.seq ?? 0,
        ts: h.ts,
        score: h.score ?? 0,
        match_count: h.match_count ?? 1,
        cwd: h.cwd,
      });
    }
  }
  return out.sort((a, b) => b.score - a.score);
}

/** The hosts that failed to answer — said, never silently dropped. */
export function failedHostsOf(hosts: HostAnswer[]): string[] {
  return hosts.filter((h) => h.error).map((h) => h.agent);
}

/** One ask to the fleet's engine (the app's `session_search` door): every
 * drivable host, or the one named. null when the engine is silent — the
 * caller keeps its title matches. */
export async function searchFleet(
  query: string,
  host: string | null
): Promise<HostAnswer[] | null> {
  const t = tauri();
  if (!t) return null;
  try {
    const answer = (await t.core.invoke("session_search", {
      query,
      limit: 25,
      agent: host,
    })) as HostAnswer[] | null;
    return Array.isArray(answer) ? answer : [];
  } catch {
    return null;
  }
}

const waitFor = async <T>(probe: () => T | null, ms: number): Promise<T | null> => {
  const until = Date.now() + ms;
  for (;;) {
    const found = probe();
    if (found) return found;
    if (Date.now() > until) return null;
    await new Promise((r) => setTimeout(r, 60));
  }
};

const visible = (el: HTMLElement | null): HTMLElement | null =>
  el && el.offsetParent !== null ? el : null;

const setInput = (input: HTMLInputElement, value: string) => {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  input.focus();
  if (setter) setter.call(input, value);
  else input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
};

/**
 * Open a dialog through THEIR UI — the menu's one law (a door presses
 * their own button; their window manager, focus and history stay theirs):
 * the Sessions app opens, its search box narrows to the dialog's own id
 * (one row), the row is pressed, the box is cleared again. With `find`,
 * their "Find in conversation" opens on the words — the hit's context,
 * marked in their own bar. Returns the outcome's word for the log.
 */
export async function openDialog(
  agent: string,
  id: string,
  find?: string
): Promise<string> {
  const dock = document.querySelector<HTMLElement>(
    'nav[aria-label="Dock"] button[data-app="session"]',
  );
  if (!dock) return "the Sessions door is missing";
  dock.click();
  const input = await waitFor(
    () =>
      [...document.querySelectorAll<HTMLInputElement>("input")].find(
        (x) => visible(x) && /Filter sessions/i.test(x.placeholder || ""),
      ) ?? null,
    6000,
  );
  if (!input) return "the Sessions search box never showed";
  setInput(input, id);
  const selector = `button[data-session-id="${CSS.escape(id)}"]`;
  const row = await waitFor(() => visible(document.querySelector<HTMLElement>(selector)), 6000);
  if (!row) {
    setInput(input, "");
    return `no row for dialog ${id} on ${agent}`;
  }
  row.click();
  const onPage = await waitFor(
    () =>
      decodeURIComponent(location.pathname).endsWith(`/sessions/${id}`) ? true : null,
    6000,
  );
  setInput(input, "");
  if (!onPage) return `the page of ${id} did not open`;
  if (find) await openFind(find);
  return `opened ${agent}/${id}${find ? " — find opened" : ""}`;
}

/** Their find bar (Ctrl+F on a session page) on the hit's words: the
 * marks and the stepping are theirs. */
export async function openFind(words: string): Promise<boolean> {
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "f", ctrlKey: true, bubbles: true }));
  const input = await waitFor(
    () =>
      [...document.querySelectorAll<HTMLInputElement>("input")].find(
        (x) => visible(x) && /Find in conversation/i.test(x.placeholder || ""),
      ) ?? null,
    3000,
  );
  if (!input) return false;
  setInput(input, words);
  input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  return true;
}
