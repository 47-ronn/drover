// drover's launch menu (the owner's ask, 2026-12-30: the first screen was
// an empty desktop — "show the menu at once, at scale, and work the UI").
//
// This is the ONE place drover draws a surface of its own. Everything it
// shows is fleet truth read off the bridge's own snapshot, everything it
// opens is THEIR app — a door presses the dock's own button, so their
// window manager, focus and persistence stay theirs. The visual language
// is theirs too: compozy's tokens and faces, no new palette.
import { snapshot, tauri } from "../bridge-core";
import type { Snapshot } from "../bridge-core";
import { fleetCounts } from "../bridge-sessions-stream";
import { createRoot } from "react-dom/client";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  dialogsOf,
  failedHostsOf,
  highlightParts,
  mergeHostHits,
  openDialog,
  searchFleet,
  titleMatchesOf,
  type DialogResult,
  type HistoryHit,
} from "./search";
import "./launch-menu.css";

export type FleetFigures = {
  connected: boolean;
  room: string;
  /** Hosts that run things (send-only peers are counted apart). */
  hosts: number;
  sendOnly: number;
  hostNames: string[];
  panes: number;
  needsYou: number;
  working: number;
  waiting: number;
  idle: number;
  running: number;
  finished: number;
  conversations: number;
};

const NOTHING: FleetFigures = {
  connected: false,
  room: "",
  hosts: 0,
  sendOnly: 0,
  hostNames: [],
  panes: 0,
  needsYou: 0,
  working: 0,
  waiting: 0,
  idle: 0,
  running: 0,
  finished: 0,
  conversations: 0,
};

/** The fleet in figures a person can read at a glance — pure, so it pins. */
export function launchFigures(snap: Snapshot | null): FleetFigures {
  if (!snap) return NOTHING;
  const counts = fleetCounts(snap);
  const runners = snap.agents.filter((a) => !a.send_only);
  const panes = snap.agents.flatMap((a) => a.panes);
  return {
    connected: snap.connected,
    room: snap.room,
    hosts: runners.length,
    sendOnly: snap.agents.length - runners.length,
    hostNames: runners.map((a) => a.name),
    panes: panes.length,
    needsYou: counts.needs_you,
    working: counts.working,
    waiting: counts.waiting,
    idle: panes.filter((p) => p.state === "idle").length,
    running: snap.workflows.filter((w) => w.lane === "active").length,
    finished: counts.done,
    conversations: counts.live_dialogs,
  };
}

export type Door = {
  /** The digit that opens it. */
  digit: string;
  title: string;
  describe: (f: FleetFigures) => string;
  /** Where the door leads: a dock app id, or a top-bar button's name. */
  open: { dock: string } | { button: string };
};

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

/** One line in the app log — the only honest proof a surface mounted
 *  and which door a person took (this box cannot screenshot a webview). */
function tell(detail: string): void {
  tauri()
    ?.core.invoke("front_report", { view: "launch", detail })
    .catch(() => {});
}

export const DOORS: Door[] = [
  {
    digit: "1",
    title: "Sessions",
    open: { dock: "session" },
    describe: (f) => {
      if (f.conversations === 0) return "No conversation yet";
      const waiting = f.needsYou > 0 ? `, ${f.needsYou} waiting for you` : "";
      return `${f.conversations} ${plural(f.conversations, "conversation", "conversations")}${waiting}`;
    },
  },
  {
    digit: "2",
    title: "Agents",
    open: { dock: "agents" },
    describe: (f) =>
      f.hosts === 0
        ? "No host is connected"
        : `${f.hosts} ${plural(f.hosts, "host", "hosts")}, ${f.working} working`,
  },
  {
    digit: "3",
    title: "Tasks",
    open: { dock: "tasks" },
    describe: (f) =>
      f.running === 0
        ? f.finished === 0
          ? "No workflow yet"
          : `None running, ${f.finished} finished`
        : `${f.running} running, ${f.finished} finished`,
  },
  {
    digit: "4",
    title: "Terminal",
    open: { dock: "terminal" },
    describe: (f) =>
      f.panes === 0 ? "No pane is open" : `${f.panes} ${plural(f.panes, "pane", "panes")} open`,
  },
  {
    digit: "5",
    title: "Loops",
    open: { dock: "loops" },
    describe: () => "Runs that repeat on a schedule",
  },
  {
    digit: "6",
    title: "Automations",
    open: { dock: "automations" },
    describe: () => "Rules that fire on their own",
  },
  {
    digit: "7",
    title: "Settings",
    open: { button: "Settings" },
    describe: () => "Room, notifications, appearance",
  },
  {
    digit: "8",
    title: "Command palette",
    open: { button: "Command palette" },
    describe: () => "Every verb in one place",
  },
];

/** The element a door presses — their own control, found by its own words. */
export function doorElement(door: Door): HTMLElement | null {
  if ("dock" in door.open) {
    return document.querySelector<HTMLElement>(
      `nav[aria-label="Dock"] button[data-app="${door.open.dock}"]`,
    );
  }
  const name = door.open.button.toLowerCase();
  return [...document.querySelectorAll<HTMLElement>("button")].find(
    (b) => (b.getAttribute("aria-label") ?? b.textContent ?? "").trim().toLowerCase() === name,
  );
}

/** True when their canvas shows the empty-desktop notice. */
export function deskIsEmpty(): boolean {
  const words = document.body.innerText ?? document.body.textContent ?? "";
  return words.includes("This desktop is empty");
}

export function LaunchMenu({ onGone }: { onGone: () => void }) {
  const [figures, setFigures] = useState<FleetFigures>(NOTHING);
  const [focused, setFocused] = useState(0);
  const [shellReady, setShellReady] = useState(false);
  const gone = useRef(false);
  // The history search (fleet-chat's shape): the dialogs by title answer
  // from the snapshot at once; the hosts' BM25 answers join after the
  // debounce, stale ones dropped by the sequence number.
  const [dialogs, setDialogs] = useState<DialogResult[]>([]);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<HistoryHit[]>([]);
  const [searching, setSearching] = useState(false);
  const [failed, setFailed] = useState<string[]>([]);
  const [hostFilter, setHostFilter] = useState<string | null>(null);
  const [searchCursor, setSearchCursor] = useState(0);
  const searchRef = useRef<HTMLInputElement | null>(null);
  const searchSeq = useRef(0);

  // The fleet's figures: read now, again on every push, and on a slow
  // beat (the menu lives seconds; the beat only covers a missed push).
  useEffect(() => {
    let live = true;
    let unlisten: (() => void) | null = null;
    const read = async () => {
      try {
        const snap = await snapshot();
        if (live) {
          setFigures(launchFigures(snap));
          setDialogs(dialogsOf(snap));
        }
      } catch {
        /* a dead wire keeps the last figures */
      }
    };
    void read();
    const beat = window.setInterval(() => void read(), 2500);
    const shell = tauri();
    shell?.event
      ?.listen("state", () => void read())
      .then((off) => {
        if (live) unlisten = off;
        else off();
      })
      .catch(() => {});
    return () => {
      live = false;
      window.clearInterval(beat);
      unlisten?.();
    };
  }, []);

  // Their shell renders after the bridge installs: the doors need its dock.
  useEffect(() => {
    if (shellReady) return;
    let live = true;
    const look = () => {
      if (!live) return;
      if (document.querySelector('nav[aria-label="Dock"]')) setShellReady(true);
      else window.setTimeout(look, 120);
    };
    look();
    return () => {
      live = false;
    };
  }, [shellReady]);

  const leave = (opened: string | null) => {
    if (gone.current) return;
    gone.current = true;
    // Closed without a destination: the desk must not be the empty one
    // the owner rejected — open their Dashboard if nothing is on it.
    if (opened === null) {
      if (deskIsEmpty()) {
        document.querySelector<HTMLElement>('nav[aria-label="Dock"] button[data-app="dashboard"]')?.click();
        tell("closed without a door — dashboard opened");
      } else {
        tell("closed — the desk kept its windows");
      }
    }
    onGone();
  };

  const openDoor = (index: number) => {
    const door = DOORS[index];
    if (!door) return;
    if (doorElement(door)) {
      tell(`door opened: ${door.title.toLowerCase()}`);
      doorElement(door)?.click();
    } else {
      tell(`door missing: ${door.title.toLowerCase()}`);
    }
    leave(door ? door.title : null);
  };

  // The debounce is fleet-chat's (240 ms); one ask per words+host; an
  // answer that lands after newer words were typed is dropped, not shown.
  useEffect(() => {
    const words = query.trim();
    setSearchCursor(0);
    if (words.length < 2) {
      setHits([]);
      setFailed([]);
      setSearching(false);
      return;
    }
    const my = ++searchSeq.current;
    setSearching(true);
    const timer = window.setTimeout(() => {
      void searchFleet(words, hostFilter).then((answer) => {
        if (my !== searchSeq.current) return;
        setHits(answer ? mergeHostHits(answer) : []);
        setFailed(answer ? failedHostsOf(answer) : []);
        setSearching(false);
      });
    }, 240);
    return () => window.clearTimeout(timer);
  }, [query, hostFilter]);

  const titles = useMemo(
    () => titleMatchesOf(dialogs, query, hostFilter),
    [dialogs, query, hostFilter],
  );
  // Hits first (the words inside the messages), then the title matches a
  // hit did not already name.
  const results = useMemo(() => {
    const hitIds = new Set(hits.map((h) => `${h.host}:${h.session_id}`));
    return [
      ...hits.map((hit) => ({ kind: "hit" as const, hit })),
      ...titles
        .filter((d) => !hitIds.has(`${d.agent}:${d.id}`))
        .map((dialog) => ({ kind: "title" as const, dialog })),
    ];
  }, [hits, titles]);

  const openResult = (index: number) => {
    const result = results[index];
    if (!result) return;
    const target =
      result.kind === "hit"
        ? { agent: result.hit.host, id: result.hit.session_id }
        : { agent: result.dialog.agent, id: result.dialog.id };
    tell(
      result.kind === "hit"
        ? `search hit opened: ${result.hit.title.toLowerCase().slice(0, 40)}`
        : `search title opened: ${result.dialog.title.toLowerCase().slice(0, 40)}`,
    );
    void openDialog(
      target.agent,
      target.id,
      result.kind === "hit" ? query.trim() : undefined,
    ).then((word) => tell(`search: ${word}`));
    leave("search");
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const inInput = event.target instanceof HTMLInputElement;
      const typing = query.trim().length > 0;
      if (event.key === "Escape") {
        event.preventDefault();
        // The first esc erases the words; the next one leaves the menu.
        if (query) {
          setQuery("");
          return;
        }
        leave(null);
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        if (typing) {
          setSearchCursor((at) => (results.length ? (at + step + results.length) % results.length : 0));
        } else {
          setFocused((at) => (at + step + DOORS.length) % DOORS.length);
        }
      } else if (event.key === "Enter") {
        event.preventDefault();
        if (typing) openResult(searchCursor);
        else openDoor(focused);
      } else if (event.key === "/" && !inInput) {
        // The search box is one key away; the digits keep their doors.
        event.preventDefault();
        searchRef.current?.focus();
      } else if (/^[1-8]$/.test(event.key) && !inInput && !typing) {
        const at = DOORS.findIndex((d) => d.digit === event.key);
        if (at >= 0) {
          event.preventDefault();
          openDoor(at);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focused, figures, query, results, searchCursor]);

  const heroLine = useMemo(() => {
    if (!figures.connected) return "The fleet is not reachable";
    if (figures.needsYou === 0) return "Nothing is waiting for you";
    return `${figures.needsYou} ${plural(figures.needsYou, "decision is", "decisions are")} waiting for you`;
  }, [figures]);

  const ledger: Array<[string, string | number]> = figures.connected
    ? [
        ["Hosts", figures.hosts],
        ["Working", figures.working],
        ["Idle", figures.idle],
        ["Conversations", figures.conversations],
      ]
    : [];

  return (
    <div className="dl-root" role="dialog" aria-modal="true" aria-label="Launch menu">
      <div className="dl-backdrop" onClick={() => leave(null)} />
      <div className="dl-panel">
        <section className="dl-fleet" aria-label="Fleet">
          <p className="dl-brandline">
            <span className="dl-brand">drover</span>
            <span className={figures.connected ? "dl-link is-on" : "dl-link"}>
              {figures.connected ? `connected to room ${figures.room}` : "offline"}
            </span>
          </p>
          <p className={figures.needsYou > 0 ? "dl-hero is-attention" : "dl-hero"} aria-live="polite">
            {figures.needsYou}
          </p>
          <p className="dl-hero-line">{heroLine}</p>
          <dl className="dl-ledger">
            {ledger.map(([name, value]) => (
              <div className="dl-ledger-row" key={name}>
                <dt>{name}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
          {figures.hostNames.length > 0 && (
            <ul className="dl-hosts" aria-label="Hosts">
              {figures.hostNames.map((name) => (
                <li key={name}>{name}</li>
              ))}
            </ul>
          )}
        </section>

        <nav className="dl-doors" aria-label="Where to go">
          <div className="dl-search-row">
            <svg
              className="dl-search-icon"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.75"
              strokeLinecap="round"
              aria-hidden="true"
            >
              <circle cx="11" cy="11" r="7" />
              <path d="m21 21-4.3-4.3" />
            </svg>
            <input
              ref={searchRef}
              className="dl-search"
              type="text"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Поиск по чатам и сообщениям  ·  /"
              aria-label="Поиск по истории"
              autoComplete="off"
              spellCheck={false}
            />
            {searching ? (
              <span className="dl-search-spin" aria-label="ищем" />
            ) : query ? (
              <button
                type="button"
                className="dl-search-clear"
                aria-label="Очистить запрос"
                onClick={() => setQuery("")}
              >
                ×
              </button>
            ) : null}
          </div>
          {query.trim() ? (
            <div className="dl-results" role="listbox" aria-label="Результаты поиска">
              <div className="dl-chips" aria-label="Хосты">
                <button
                  type="button"
                  className={hostFilter === null ? "dl-chip is-on" : "dl-chip"}
                  aria-pressed={hostFilter === null}
                  onClick={() => setHostFilter(null)}
                >
                  Все хосты ({figures.hostNames.length})
                </button>
                {figures.hostNames.map((name) => (
                  <button
                    key={name}
                    type="button"
                    className={hostFilter === name ? "dl-chip is-on" : "dl-chip"}
                    aria-pressed={hostFilter === name}
                    onClick={() => setHostFilter(hostFilter === name ? null : name)}
                  >
                    {name}
                  </button>
                ))}
              </div>
              {hits.length > 0 && (
                <p className="dl-sec-head">
                  💬 Упоминания в сообщениях · {hits.length}
                  {searching && <span className="dl-muted"> · обновляется…</span>}
                </p>
              )}
              {titles.length > 0 && hits.length === 0 && (
                <p className="dl-sec-head">Чаты по названию · {titles.length}</p>
              )}
              {results.map((result, index) => {
                const focusedRow = index === searchCursor;
                const isHit = result.kind === "hit";
                const title = isHit ? result.hit.title : result.dialog.title;
                const host = isHit ? result.hit.host : result.dialog.agent;
                const provider = isHit ? result.hit.provider : result.dialog.provider;
                return (
                  <button
                    type="button"
                    role="option"
                    aria-selected={focusedRow}
                    key={`${host}:${isHit ? result.hit.session_id : result.dialog.id}:${isHit ? result.hit.seq : "title"}`}
                    className="dl-hit"
                    data-focused={focusedRow || undefined}
                    onMouseEnter={() => setSearchCursor(index)}
                    onClick={() => openResult(index)}
                  >
                    <span className="dl-hit-top">
                      <span className="dl-hit-title">
                        {highlightParts(title, query).map((seg, i) =>
                          seg.mark ? (
                            <mark className="dl-hl" key={i}>
                              {seg.text}
                            </mark>
                          ) : (
                            <span key={i}>{seg.text}</span>
                          ),
                        )}
                      </span>
                      <span className="dl-badges">
                        {isHit && (
                          <span className="dl-badge-count">
                            {result.hit.match_count || 1} упом. · #{result.hit.seq}
                          </span>
                        )}
                        <span className="dl-badge-provider">{provider}</span>
                        <span className="dl-badge-host">{host}</span>
                      </span>
                    </span>
                    {isHit && (
                      <span className="dl-snippet">
                        <span className="dl-role" aria-hidden="true">
                          {result.hit.role === "user" ? "👤" : "🤖"}
                        </span>
                        <span>
                          {highlightParts(result.hit.snippet, query).map((seg, i) =>
                            seg.mark ? (
                              <mark className="dl-hl" key={i}>
                                {seg.text}
                              </mark>
                            ) : (
                              <span key={i}>{seg.text}</span>
                            ),
                          )}
                        </span>
                      </span>
                    )}
                  </button>
                );
              })}
              {!searching && results.length === 0 && (
                <p className="dl-search-note">
                  {failed.length > 0
                    ? `Ничего не найдено — ${failed.join(", ")} не ответил`
                    : "Точных упоминаний не найдено — попробуй другое слово"}
                </p>
              )}
              {hits.length > 0 && failed.length > 0 && (
                <p className="dl-search-note">{failed.join(", ")} не ответил</p>
              )}
            </div>
          ) : (
          <ul>
            {DOORS.map((door, index) => (
              <li key={door.digit}>
                <button
                  type="button"
                  className="dl-door"
                  data-focused={index === focused || undefined}
                  disabled={!shellReady}
                  onMouseEnter={() => setFocused(index)}
                  onClick={() => openDoor(index)}
                >
                  <span className="dl-door-key" aria-hidden="true">
                    {door.digit}
                  </span>
                  <span className="dl-door-words">
                    <span className="dl-door-title">{door.title}</span>
                    <span className="dl-door-desc">{door.describe(figures)}</span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
          )}
          <p className="dl-hint">
            {query.trim() ? (
              <>
                <kbd>↑</kbd>
                <kbd>↓</kbd> выбрать, <kbd>⏎</kbd> открыть, <kbd>esc</kbd> стереть
              </>
            ) : (
              <>
                <kbd>↑</kbd>
                <kbd>↓</kbd> choose, <kbd>⏎</kbd> open, <kbd>1</kbd>–<kbd>8</kbd> go straight there,{" "}
                <kbd>/</kbd> search, <kbd>esc</kbd> close
              </>
            )}
          </p>
        </nav>
      </div>
    </div>
  );
}

let unmountLaunchMenu: (() => void) | null = null;

/**
 * The launch menu, over their shell, for as long as the operator takes to
 * pick a door. Mounted once per boot by the entry's integration line; in
 * plain-browser dev (no shell, no fleet truth) there is nothing to launch
 * into, so it stays out.
 */
export function mountLaunchMenu(): () => void {
  if (!tauri() || unmountLaunchMenu) return unmountLaunchMenu ?? (() => {});
  const host = document.createElement("div");
  host.className = "dl-host";
  document.body.append(host);
  const root = createRoot(host);
  root.render(<LaunchMenu onGone={() => unmountLaunchMenu?.()} />);
  tell("menu mounted");
  unmountLaunchMenu = () => {
    root.unmount();
    host.remove();
    unmountLaunchMenu = null;
  };
  return unmountLaunchMenu;
}
