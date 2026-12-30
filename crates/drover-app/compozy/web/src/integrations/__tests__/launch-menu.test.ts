// The launch menu's pure layer: the fleet in figures, and the doors finding
// THEIR controls by their own words. The menu itself is a person's surface
// (the owner's ask, 2026-12-30) — what can lie is pinned here.
import { describe, expect, it } from "vitest";

import type { Snapshot } from "../bridge-core";
import { DOORS, deskIsEmpty, doorElement, launchFigures } from "../launch-menu/launcher";

const now = 1_700_000_000_000;

function fleet(): Snapshot {
  return {
    room: "drover",
    connected: true,
    me: "drover-kkk",
    updated_at: now,
    agents: [
      {
        id: "a1",
        name: "kkk",
        hostname: "kkk-host",
        os: "linux",
        send_only: false,
        autonomous: true,
        panes: [
          { target: "kkk:shell.0", window: "shell", command: "bash", state: "working" },
          { target: "kkk:ask.1", window: "ask", command: "opencode", state: "waiting" },
          { target: "kkk:ra.0", window: "ra", command: "opencode", state: "idle" },
        ],
        dialogs: [
          { provider: "opencode", id: "d1", title: "live one", updated: now, live: true },
          { provider: "opencode", id: "d2", title: "gone one", updated: now - 9_000_000 },
        ],
      },
      {
        id: "a2",
        name: "host-b",
        hostname: "b-host",
        os: "linux",
        send_only: false,
        autonomous: true,
        panes: [],
        dialogs: [{ provider: "opencode", id: "d3", title: "live two", updated: now, live: true }],
      },
      {
        id: "a3",
        name: "drover",
        hostname: "kkk-host",
        os: "linux",
        send_only: true,
        autonomous: false,
        panes: [],
      },
    ],
    workflows: [
      {
        id: "w1",
        name: "nightly",
        lane: "needs_you",
        state: "needs_human:join met",
        dst_agent: "kkk",
        note: null,
        iterations: 0,
        max_iterations: 1,
        require_gate: true,
        created_at: now,
        state_changed_at: now,
        join: "all",
        sources: [],
        prompt: "p",
      },
      {
        id: "w2",
        name: "check",
        lane: "active",
        state: "fired",
        dst_agent: "host-b",
        note: null,
        iterations: 1,
        max_iterations: 3,
        require_gate: false,
        created_at: now,
        state_changed_at: now,
        join: "all",
        sources: [],
        prompt: "p",
      },
    ],
  };
}

describe("the launch menu's figures", () => {
  it("reads the fleet the way a person counts it", () => {
    const f = launchFigures(fleet());
    expect(f.connected).toBe(true);
    expect(f.room).toBe("drover");
    // Send-only peers run nothing: they are not hosts.
    expect(f.hosts).toBe(2);
    expect(f.sendOnly).toBe(1);
    expect(f.hostNames).toEqual(["kkk", "host-b"]);
    expect(f.needsYou).toBe(1);
    expect(f.working).toBe(1);
    expect(f.waiting).toBe(1);
    expect(f.idle).toBe(1);
    expect(f.panes).toBe(3);
    expect(f.conversations).toBe(2);
    expect(f.running).toBe(1);
  });

  it("no snapshot is an unreachable fleet, never invented numbers", () => {
    expect(launchFigures(null)).toEqual({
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
    });
  });
});

describe("the doors speak the figures in plain words", () => {
  const byTitle = (title: string) => {
    const door = DOORS.find((d) => d.title === title);
    if (!door) throw new Error(`no door ${title}`);
    return door;
  };

  it("sessions count conversations and name what waits", () => {
    const f = launchFigures(fleet());
    expect(byTitle("Sessions").describe(f)).toBe("2 conversations, 1 waiting for you");
    expect(byTitle("Sessions").describe({ ...f, needsYou: 0, conversations: 1 })).toBe(
      "1 conversation",
    );
    expect(byTitle("Sessions").describe({ ...f, conversations: 0 })).toBe("No conversation yet");
  });

  it("the other doors agree with the ledger", () => {
    const f = launchFigures(fleet());
    expect(byTitle("Agents").describe(f)).toBe("2 hosts, 1 working");
    expect(byTitle("Tasks").describe(f)).toBe("1 running, 0 finished");
    expect(byTitle("Tasks").describe({ ...f, running: 0, finished: 5 })).toBe(
      "None running, 5 finished",
    );
    expect(byTitle("Terminal").describe(f)).toBe("3 panes open");
    expect(byTitle("Terminal").describe({ ...f, panes: 1 })).toBe("1 pane open");
    expect(byTitle("Terminal").describe({ ...f, panes: 0 })).toBe("No pane is open");
  });

  it("every door has its own digit and leads somewhere real", () => {
    expect(DOORS.map((d) => d.digit)).toEqual(["1", "2", "3", "4", "5", "6", "7", "8"]);
    expect(new Set(DOORS.map((d) => JSON.stringify(d.open))).size).toBe(DOORS.length);
  });
});

describe("a door presses THEIR control", () => {
  it("finds the dock button by its app id", () => {
    document.body.innerHTML = `
      <nav aria-label="Dock">
        <button data-app="dashboard">Dashboard</button>
        <button data-app="session">Sessions</button>
      </nav>`;
    const door = DOORS.find((d) => d.title === "Sessions");
    expect(door && doorElement(door)?.getAttribute("data-app")).toBe("session");
  });

  it("finds a top-bar button by its name, whatever its markup", () => {
    document.body.innerHTML = `
      <nav aria-label="Dock"><button data-app="dashboard">Dashboard</button></nav>
      <header><button aria-label="Settings"></button><button><span>Command palette</span></button></header>`;
    const settings = DOORS.find((d) => d.title === "Settings");
    const palette = DOORS.find((d) => d.title === "Command palette");
    expect(settings && doorElement(settings)?.getAttribute("aria-label")).toBe("Settings");
    expect(palette && doorElement(palette)?.textContent).toContain("Command palette");
  });

  it("the empty desk is recognised by their own words", () => {
    document.body.innerHTML = "<main>This desktop is empty</main>";
    expect(deskIsEmpty()).toBe(true);
    document.body.innerHTML = "<main>Dashboard</main>";
    expect(deskIsEmpty()).toBe(false);
  });
});
