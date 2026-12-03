// The desktop shell's state: one invoke("state") to prime, then the
// "state" event (pushed by the app's engine only when the snapshot
// changes — the /ws contract, now an app event). The JSON is
// drover-core's ApiState — the same words the console says.
//
// No build step: the webview loads these files as they are. The React
// front migrates into the webview in the 0.2 turn; this skeleton keeps
// its class vocabulary (rail/desk/card/hosts/panes/rows/lane chips) so
// that migration changes the wiring, not the look.

const EMPTY = {
  room: "",
  connected: false,
  me: "",
  agents: [],
  workflows: [],
  updated_at: 0,
};

let state = EMPTY;
let link = false; // the app answered at least once

// --- the dots (ported from web/src/panes.ts — same semantics) ------------

function dotChar(s) {
  switch (s) {
    case "working": return "●";
    case "waiting": return "◐";
    case "idle":    return "✓";
    case "dead":    return "✝";
    default:        return "·"; // alive per tmux, screen unseen yet
  }
}

// One meaning per color: waiting is destructive (a human is wanted),
// working is brand (on the move), idle and dead stay quiet.
function dotClass(s) {
  return "dot " + (s ?? "unseen");
}

// The eye starts where it is needed: waiting panes first (compozy's
// subagent order), everything else keeps the host's own (tmux) order.
function orderPanes(panes) {
  return [
    ...panes.filter((p) => p.state === "waiting"),
    ...panes.filter((p) => p.state !== "waiting"),
  ];
}

// --- tiny DOM helpers (text nodes only — fleet names are external data) --

function el(tag, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}

function appendFleet(host, agent) {
  const row = el("div", "row host-row");
  row.append(el("span", "mono name", agent.name));
  row.append(el("span", "muted", `${agent.hostname} · ${agent.os}`));
  if (agent.send_only) row.append(el("span", "tag", "send-only"));
  if (agent.autonomous) row.append(el("span", "tag", "autonomous"));
  host.append(row);

  if (agent.send_only) {
    host.append(el("p", "empty panes-empty", "send-only: it runs nothing"));
  } else if (agent.panes.length > 0) {
    const panes = el("ul", "panes");
    for (const p of orderPanes(agent.panes)) {
      const pane = el("li", "pane");
      pane.append(el("span", dotClass(p.state), dotChar(p.state)));
      pane.append(el("span", "mono", p.window));
      pane.append(el("span", "muted", p.command));
      pane.append(el("span", "muted state-word", p.state ?? "unseen"));
      panes.append(pane);
    }
    host.append(panes);
  } else {
    host.append(el("p", "empty panes-empty", "no panes on this host"));
  }
}

function render() {
  const linkChip = document.getElementById("link");
  if (state.connected && link) {
    linkChip.className = "chip push live";
    linkChip.textContent = `room ${state.room} · live`;
  } else {
    linkChip.className = "chip push down";
    linkChip.textContent = "link down · retrying";
  }

  const fleet = document.getElementById("fleet");
  fleet.replaceChildren();
  if (!state.connected) {
    fleet.append(
      el(
        "p",
        "empty",
        "The fleet is out of reach — the relay link is down. Workflows below still tell the truth: they live in the store."
      )
    );
  } else if (state.agents.length === 0) {
    fleet.append(el("p", "empty", "The room is empty — no hosts have joined."));
  } else {
    const hosts = el("ul", "hosts");
    for (const a of state.agents) {
      const host = el("li", "host");
      appendFleet(host, a);
      hosts.append(host);
    }
    fleet.append(hosts);
  }

  const flows = document.getElementById("workflows");
  flows.replaceChildren();
  if (state.workflows.length === 0) {
    const empty = el("p", "empty", "No workflows yet — arm one: ");
    const code = el("code", "mono", "drover --db … arm --name w --dst local --prompt '…'");
    empty.append(code);
    flows.append(empty);
  } else {
    const rows = el("ul", "rows");
    for (const w of state.workflows) {
      const row = el("li", "row workflow");
      row.append(el("span", "mono name", w.name));
      const stateSpan = el(
        "span",
        "mono state",
        w.lane === "needs_you" ? "NEEDS YOU" : w.state
      );
      stateSpan.setAttribute("data-lane", w.lane);
      row.append(stateSpan);
      row.append(
        el(
          "span",
          "muted",
          `→ ${w.dst_agent}${w.max_iterations > 1 ? ` · ${w.iterations}/${w.max_iterations}` : ""}`
        )
      );
      if (w.note) row.append(el("span", "note", w.note));
      rows.append(row);
    }
    flows.append(rows);
  }
}

// --- the wiring -----------------------------------------------------------

const tauri = window.__TAURI__;

async function boot() {
  try {
    state = await tauri.core.invoke("state");
    link = true;
  } catch (err) {
    console.error("state failed:", err);
    link = false;
  }
  render();
}

tauri.event.listen("state", (ev) => {
  state = ev.payload;
  link = true;
  render();
});

boot();
// Self-heal if a frame was ever missed: the pusher is quiet on no change.
setInterval(boot, 5000);
