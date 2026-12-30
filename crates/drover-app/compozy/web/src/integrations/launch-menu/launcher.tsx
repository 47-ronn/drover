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

  // The fleet's figures: read now, again on every push, and on a slow
  // beat (the menu lives seconds; the beat only covers a missed push).
  useEffect(() => {
    let live = true;
    let unlisten: (() => void) | null = null;
    const read = async () => {
      try {
        const snap = await snapshot();
        if (live) setFigures(launchFigures(snap));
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

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        leave(null);
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : -1;
        setFocused((at) => (at + step + DOORS.length) % DOORS.length);
      } else if (event.key === "Enter") {
        event.preventDefault();
        openDoor(focused);
      } else if (/^[1-8]$/.test(event.key) && !(event.target instanceof HTMLInputElement)) {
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
  }, [focused, figures]);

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
          <p className="dl-hint">
            <kbd>↑</kbd>
            <kbd>↓</kbd> choose, <kbd>⏎</kbd> open, <kbd>1</kbd>–<kbd>8</kbd> go straight there,{" "}
            <kbd>esc</kbd> close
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
