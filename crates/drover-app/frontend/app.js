// The desktop shell's state: one invoke("state") to prime, then the
// "state" event (pushed by the app's engine only when the snapshot
// changes — the /ws contract, now an app event). The JSON is
// drover-core's ApiState — the same words the console says.
//
// No build step: the webview loads these files as they are. The React
// front migrates into the webview in the 0.2 turn; this skeleton keeps
// its class vocabulary (rail/desk/card/hosts/panes/rows/lane chips) so
// that migration changes the wiring, not the look.

import { dotChar, dotClass, orderPanes } from "./panes.mjs";
import { applyFrame, screenOf, screenOrFrozen, SCROLLBACK_LINES } from "./terminal.mjs";
import { translate, Typer, isPaste, isCopy } from "./keys.mjs";
import { actionsFor, contractLines, decisionMessage, filterWorkflows, needsYouCount } from "./board.mjs";
import { capDialogs, dialogCounts, dialogLine, resumeError, resumedMessage } from "./dialogs.mjs";
import { formatTask } from "./transcript.mjs";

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

// The terminal (0.3, read-only): frames arrive, the view replaces —
// never a second poller here.
const termBuf = new Map();
let termTarget = null; // null = no pane watched
const typer = new Typer(); // coalesces text; a named key flushes first
// The scrolled view (0.3 slice 3): null = live; a string = the fetched
// history the view froze on (the buffer keeps truth underneath).
let frozen = null;
// The board's decisions (0.4): one selected row, y/x answer it — the
// console's keys. confirmingCancel = the id asked before x fires.
let selectedWf = null;
let confirmingCancel = null;
// The transcript card (0.4): the workflow id whose task truth is open,
// or null. One card at a time; Esc closes it before board keys run.
let taskOpen = null;
// The board's live filter (0.7, the console's `/`): the typed query
// narrows the rows; the board's order and the selection are untouched.
let wfQuery = "";
// The hosts' dialogs (0.7, the console's dialog index): which hosts are
// expanded, which show all rows past the cap, the one selected dialog
// (its resume row is open), and the prompt being typed for it — kept
// across re-renders, a 1 Hz push must not eat mid-typing.
const dialogOpen = new Set();
const dialogAll = new Set();
let dialogSel = null;
let dialogPrompt = "";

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
    return;
  }
  if (agent.panes.length > 0) {
    const panes = el("ul", "panes");
    for (const p of orderPanes(agent.panes)) {
      const pane = el("li", "pane" + (p.target === termTarget ? " selected" : ""));
      pane.dataset.target = p.target;
      pane.title = `${p.target} — click to watch its screen`;
      pane.addEventListener("click", () => {
        termTarget = termTarget === p.target ? null : p.target;
        frozen = null; // a new watch starts live (the console's rule)
        render();
      });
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
  appendDialogs(host, agent);
}

// The host's indexed dialogs (0.7, the console's dialog index): the
// collapsed count is the truth (a scan failure rides beside it — a
// broken host must not look like one still indexing); expanding shows
// the newest, capped, with the "more" row the console's tree taught.
// A resumable row selects; the selected row's resume form continues it
// on its own host (SessionResume — an autonomous task).
function appendDialogs(host, agent) {
  const dialogs = agent.dialogs ?? [];
  const err = agent.scan_error;
  const head = el(
    "div",
    "dlg-head" + (dialogOpen.has(agent.id) ? " open" : ""),
    ""
  );
  head.append(el("span", "muted", dialogCounts(dialogs)));
  if (err) head.append(el("span", "muted scan-error", ` — scan failed: ${err}`));
  head.addEventListener("click", () => {
    if (dialogOpen.has(agent.id)) {
      dialogOpen.delete(agent.id);
      dialogAll.delete(agent.id);
    } else {
      dialogOpen.add(agent.id);
    }
    render();
  });
  host.append(head);

  if (!dialogOpen.has(agent.id)) return;
  const { shown, more } = capDialogs(dialogs, dialogAll.has(agent.id) ? dialogs.length : undefined);
  const list = el("ul", "panes dialogs");
  for (const d of shown) {
    list.append(dialogRow(agent, d));
  }
  if (more > 0) {
    const moreRow = el("li", "pane dlg-more", "");
    moreRow.append(el("span", "muted", `… ${more} more — click to show all`));
    moreRow.addEventListener("click", () => {
      dialogAll.add(agent.id);
      render();
    });
    list.append(moreRow);
  }
  host.append(list);
}

function dialogRow(agent, d) {
  const selected =
    dialogSel && dialogSel.agent === agent.name && dialogSel.id === d.id && dialogSel.provider === d.provider;
  const line = dialogLine(d, Date.now());
  const row = el("li", "pane dlg" + (selected ? " selected" : ""));
  row.dataset.dialog = d.id;
  row.append(el("span", line.cls, line.dot));
  row.append(el("span", "chip small dlg-provider", d.provider));
  row.append(el("span", "dlg-title", d.title));
  row.append(el("span", "muted", line.age));
  if (d.view_only) row.append(el("span", "tag", "view-only"));

  row.addEventListener("click", () => {
    if (d.view_only) {
      boardStatus("view-only history — this provider can't continue a dialog", true);
      return;
    }
    dialogSel = selected ? null : { agent: agent.name, provider: d.provider, id: d.id, title: d.title };
    dialogPrompt = "";
    render();
  });

  if (selected) {
    const form = el("div", "dlg-resume");
    const input = el("input", "mono", "");
    input.type = "text";
    input.placeholder = "what should the host continue with? (Enter resumes)";
    input.value = dialogPrompt;
    input.addEventListener("input", () => {
      dialogPrompt = input.value; // a 1 Hz push must not eat mid-typing
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        submitResume(input.value);
      }
    });
    const go = el("button", "chip small", "resume ⏎");
    go.addEventListener("click", (ev) => {
      ev.stopPropagation();
      submitResume(input.value);
    });
    form.append(input, go);
    row.append(form);
  }
  return row;
}

// The resume door (0.7): the form refuses an empty prompt BEFORE the
// wire (the console's wave-68 contract — no silent no-ops); a queued
// resume says what it did, a refused one says why.
async function submitResume(prompt) {
  const empty = resumeError(prompt);
  if (empty) {
    boardStatus(empty, true);
    return;
  }
  const sel = dialogSel;
  if (!sel) return;
  try {
    const task = await tauri.core.invoke("dialog_resume", {
      agent: sel.agent,
      provider: sel.provider,
      id: sel.id,
      prompt,
    });
    boardStatus(resumedMessage(sel.title, sel.agent, task), false);
    dialogSel = null;
    dialogPrompt = "";
    render();
  } catch (err) {
    console.error("dialog_resume failed:", err);
    boardStatus(`resume refused — ${err}`, true);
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

  // The header's ONE loud counter (the console's `!! N needs you`):
  // silent at zero, loud only while a human is actually wanted.
  const n = needsYouCount(state.workflows);
  const needsChip = document.getElementById("needs-chip");
  if (needsChip) {
    needsChip.hidden = n === 0;
    needsChip.textContent = `!! ${n} needs you`;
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
  const all = state.workflows ?? [];
  const visible = filterWorkflows(all, wfQuery);
  const count = document.getElementById("wf-count");
  if (count) {
    // The console's "N of M" — said only while the filter actually
    // narrows, hidden when the whole board is on display.
    count.hidden = wfQuery === "";
    count.textContent = `${visible.length} of ${all.length}`;
  }
  if (all.length === 0) {
    const empty = el("p", "empty", "No workflows yet — arm one: ");
    const code = el("code", "mono", "drover --db … arm --name w --dst local --prompt '…'");
    empty.append(code);
    flows.append(empty);
  } else if (visible.length === 0) {
    flows.append(
      el("p", "empty", `Nothing matches "${wfQuery}" — no row carries it in name, agent or note. Esc in the filter clears.`)
    );
  } else {
    const rows = el("ul", "rows");
    for (const w of visible) {
      rows.append(workflowRow(w));
    }
    flows.append(rows);
  }

  renderTerminal();
  renderContract();
}

// The contract card (0.4 master/detail): the selected row's full
// contract — the console's right pane, the same words from the same
// snapshot facts. Esc clears the selection and the card follows it; a
// workflow row's note stays short on the list because the whole truth
// lives here.
function renderContract() {
  const card = document.getElementById("contract-card");
  if (!card) return;
  const w = state.workflows.find((x) => x.id === selectedWf);
  if (!w) {
    card.hidden = true;
    return;
  }
  document.getElementById("contract-title").textContent = `${w.name}  —  ${w.id}`;
  document.getElementById("contract-body").textContent = contractLines(w, state.updated_at);
  card.hidden = false;
}

// One workflow row: the truth (name, state, holder, note) + its decision
// doors (0.4). needs_you carries the loud approve — the product's one
// loud element is one click away; x asks before it fires (the console's
// Confirm, inline).
function workflowRow(w) {
  const row = el("li", "row workflow" + (w.id === selectedWf ? " selected" : ""));
  row.dataset.id = w.id;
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

  const acts = actionsFor(w.lane);
  const actions = el("span", "wf-actions");
  if (w.id === confirmingCancel) {
    actions.append(el("span", "confirm-question", "cancel?"));
    const yes = el("button", "chip small danger", "yes");
    yes.addEventListener("click", (ev) => {
      ev.stopPropagation();
      wfDecide("cancel", w);
    });
    const no = el("button", "chip small", "no");
    no.addEventListener("click", (ev) => {
      ev.stopPropagation();
      confirmingCancel = null;
      render();
    });
    actions.append(yes, no);
  } else {
    if (acts.approve) {
      const y = el("button", "chip small approve", "y approve");
      y.addEventListener("click", (ev) => {
        ev.stopPropagation();
        wfDecide("approve", w);
      });
      actions.append(y);
    }
    if (acts.cancel && w.id === selectedWf) {
      const x = el("button", "chip small", "x cancel");
      x.addEventListener("click", (ev) => {
        ev.stopPropagation();
        confirmingCancel = w.id;
        render();
      });
      actions.append(x);
    }
    if (w.fired_task) {
      const t = el("button", "chip small", "t transcript");
      t.addEventListener("click", (ev) => {
        ev.stopPropagation();
        openTranscript(w);
      });
      actions.append(t);
    }
  }
  if (actions.childNodes.length > 0) row.append(actions);

  row.addEventListener("click", () => {
    selectedWf = selectedWf === w.id ? null : w.id;
    confirmingCancel = null;
    render();
  });
  return row;
}

// The decision door (0.4): invoke the store verb, SAY the result, and
// refresh now — the engine may have already ticked; the 1 Hz push is
// the backup, not the wait.
async function wfDecide(kind, w) {
  confirmingCancel = null;
  try {
    const ok = await tauri.core.invoke(kind === "approve" ? "wf_approve" : "wf_cancel", {
      id: w.id,
    });
    boardStatus(decisionMessage(kind, w.name, ok), !ok);
    if (ok && kind === "approve") selectedWf = null;
    boot();
  } catch (err) {
    console.error(`${kind} failed:`, err);
    boardStatus("the board refused — the app log says why", true);
  }
}

function boardStatus(msg, warn) {
  const chip = document.getElementById("board-status");
  if (chip) {
    chip.textContent = msg;
    chip.className = warn ? "muted board-warn" : "muted";
  }
}

// The transcript door (0.4): the fired task's full truth rides TaskGet
// from the destination (the console's `t`, the same 30 s bound), and
// the verify journal rides beside it — the WHY behind the verdict, the
// console's words. The card opens at once with an honest loading word;
// a stalled host ends it with the wire's own words. Output is never
// logged anywhere.
function closeTranscript() {
  taskOpen = null;
  document.getElementById("task-card").hidden = true;
}

async function openTranscript(w) {
  taskOpen = w.id;
  const card = document.getElementById("task-card");
  const title = document.getElementById("task-title");
  const body = document.getElementById("task-body");
  title.textContent = w.name;
  body.textContent = "fetching the transcript…";
  card.hidden = false;
  try {
    const { task, verify } = await tauri.core.invoke("wf_transcript", { id: w.id });
    if (taskOpen !== w.id) return; // the card moved on mid-read
    const { header, body: text } = formatTask(task, Date.now(), verify);
    title.textContent = `${w.name} · ${task.status}`;
    body.textContent = `${header.join("\n")}\n\n${text}`;
  } catch (err) {
    console.error("wf_transcript failed:", err);
    if (taskOpen !== w.id) return;
    body.textContent = String(err);
  }
}

// The screen card: the watched pane's terminal. Live shows the buffer's
// frame; scrolled shows the fetched history and stands still (live
// frames keep filling the buffer underneath). undefined = never peeked,
// null = exited — different words, all honest; exit beats the freeze.
function renderTerminal() {
  const card = document.getElementById("screen-card");
  if (!card) return;
  if (!termTarget) {
    card.hidden = true;
    return;
  }
  const wasHidden = card.hidden;
  const { text, live } = screenOrFrozen(frozen, termBuf, termTarget);
  document.getElementById("screen-target").textContent = termTarget;
  const mode = document.getElementById("screen-mode");
  if (mode) {
    mode.textContent = live
      ? "live · PPage history"
      : "scrolled — ctrl+e live";
  }
  const screen = document.getElementById("screen");
  if (text === null) {
    screen.textContent = "pane closed — exit";
  } else if (text === undefined) {
    screen.textContent = "no screen yet — the round-robin peek has not come around";
  } else {
    screen.textContent = text;
  }
  card.hidden = false;
  // The terminal takes the keyboard when it OPENS (and keeps it while it
  // holds it) — a re-render never steals focus back: clicking the board
  // must leave the board answering (found by the board harness: y on a
  // selected workflow was swallowed by the re-focused screen forever).
  if (wasHidden || document.activeElement === screen) {
    screen.focus({ preventScroll: true });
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

// The terminal: frames only on change (the app is the only emitter).
tauri.event.listen("terminal", (ev) => {
  applyFrame(termBuf, ev.payload);
  if (ev.payload.target === termTarget) renderTerminal();
});

// The typing door (0.3 slice 2): keys on the watched screen go to the
// pane via pane_send (the engine's UiRequest channel inside the app).
// A dead key sends nothing; the buffer flushes on blur. The status chip
// tells the truth: a sent pane says nothing, a dropped one says why.
async function firePaneSend(target, send) {
  try {
    await tauri.core.invoke("pane_send", {
      target,
      text: send.text ?? "",
      keys: send.keys ?? null,
    });
    status("");
  } catch (err) {
    console.error("pane_send failed:", err);
    status("send failed — the peer dropped it");
  }
}

function status(msg) {
  const chip = document.getElementById("screen-status");
  if (chip) chip.textContent = msg;
}

// The copy gesture (0.7, the console's copy mode reason to exist): text
// leaves the window. The screen card copies WHAT YOU SEE — a selection
// if the mouse made one, the whole seen frame otherwise; anywhere else a
// selection from the transcript/contract cards rides as-is. The write
// goes through the clipboard plugin on the Rust side (the paste's twin
// door, now two-way). An empty copy sends nothing (the OSC52 lesson).
async function copyText(text, note) {
  if (!text) return;
  try {
    await tauri.core.invoke("plugin:clipboard-manager|write_text", { text });
    boardStatus(`${text.length} chars copied — ${note}`, false);
  } catch (err) {
    console.error("write_text failed:", err);
    boardStatus("copy failed — the clipboard stayed shut", true);
  }
}

function copyGesture() {
  const picked = window.getSelection().toString();
  if (picked) {
    copyText(picked, "the selection");
    return;
  }
  if (termTarget) {
    const { text } = screenOrFrozen(frozen, termBuf, termTarget);
    if (typeof text === "string") copyText(text, "the whole seen screen");
    return;
  }
  boardStatus("nothing selected — drag over the words first, then ctrl+shift+c", true);
}

// Paste (0.3 slice 3): the clipboard rides the Rust side
// (clipboard-manager, read-only permission). Order is truth: keys typed
// before the paste flush first, then the clipboard text leaves as ONE
// literal invoke — newlines ride raw (send-keys -l semantics, what
// tmux's own paste-buffer does without bracketed mode). An empty
// clipboard sends nothing (an empty send is noise, the OSC52 lesson).
async function paste() {
  const target = termTarget;
  if (!target) return;
  const pending = typer.flush();
  if (pending) await firePaneSend(target, pending);
  let clip;
  try {
    clip = await tauri.core.invoke("plugin:clipboard-manager|read_text");
  } catch (err) {
    console.error("read_text failed:", err);
    status("paste failed — the clipboard stayed shut");
    return;
  }
  if (!clip) return;
  if (termTarget !== target) return; // the watch moved on mid-paste
  firePaneSend(target, { text: clip });
}

// Scrollback (0.3 slice 3): PPage is the console's history key, not the
// pane's — one PaneRead with history, the view freezes on it (live
// frames keep filling the buffer underneath). ctrl+e snaps back to
// live, the console's own word. While frozen PPage is the browser's:
// the <pre> pages itself.
async function fetchScrollback() {
  const target = termTarget;
  if (!target) return;
  try {
    const text = await tauri.core.invoke("pane_scrollback", {
      target,
      history: SCROLLBACK_LINES,
    });
    if (termTarget !== target) return; // the watch moved on mid-read
    frozen = text;
    renderTerminal();
    // Land on the newest line — PPage is one page back in time, not a
    // dive into the oldest history.
    screenEl.scrollTop = screenEl.scrollHeight;
  } catch (err) {
    console.error("pane_scrollback failed:", err);
    status("history failed — the peer dropped it");
  }
}

const screenEl = document.getElementById("screen");
screenEl.addEventListener("keydown", (e) => {
  if (!termTarget) return;
  // Copy leaves BEFORE the pane sees keys: ctrl+shift+c is the window's
  // gesture; plain ctrl+c still rides the pane (the agent's interrupt).
  if (isCopy(e)) {
    e.preventDefault();
    copyGesture();
    return;
  }
  if (isPaste(e)) {
    e.preventDefault();
    paste();
    return;
  }
  const t = translate(e);
  if (t) e.preventDefault(); // the pane owns the key now
  if (t && t.keys === "PPage") {
    if (frozen === null) fetchScrollback();
    return; // frozen: the browser pages the pre itself
  }
  if (t && t.keys === "C-e" && frozen !== null) {
    frozen = null; // live again — the console's own key
    renderTerminal();
    return;
  }
  const send = typer.push(t);
  if (send) firePaneSend(termTarget, send);
});
screenEl.addEventListener("blur", () => {
  if (!termTarget) return;
  const send = typer.flush();
  if (send) firePaneSend(termTarget, send);
});

// The board's keys (0.4): y/x answer the SELECTED workflow row — the
// console's own keys — except when the terminal has the focus: the
// screen is the agent's keyboard, y and x belong to the pane there.
// Escape closes the transcript card first, then leaves the selection
// (and retracts a pending cancel question). The filter box (0.7) takes
// `/` like the console's board, and a copy away from the screen carries
// a selection from any card.
const filterEl = document.getElementById("wf-filter");
filterEl.addEventListener("input", () => {
  wfQuery = filterEl.value;
  render();
});
filterEl.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    // The console's Esc: the query clears AND typing exits — the board
    // is whole again, the keyboard goes back to the board's keys.
    wfQuery = "";
    filterEl.value = "";
    filterEl.blur();
    render();
  }
});

document.addEventListener("keydown", (e) => {
  if (document.activeElement === screenEl) return; // the pane owns its keys
  if (isCopy(e)) {
    e.preventDefault();
    copyGesture();
    return;
  }
  const typing = document.activeElement && document.activeElement.tagName === "INPUT";
  if (e.key === "/" && !typing) {
    // The console's `/` on the board: the filter takes the keyboard —
    // unless an input already holds it (the resume prompt types too).
    e.preventDefault();
    filterEl.focus();
    return;
  }
  if (taskOpen && e.key === "Escape") {
    closeTranscript();
    return;
  }
  if (dialogSel) {
    if (e.key === "Escape") {
      dialogSel = null; // the selected dialog lets go first (before the board's selection)
      dialogPrompt = "";
      render();
    }
    return; // a selected dialog answers through its row (Enter resumes) or Esc
  }
  if (confirmingCancel) {
    closeTranscript();
    return;
  }
  if (confirmingCancel) {
    if (e.key === "Escape") {
      confirmingCancel = null;
      render();
    }
    return; // a pending cancel answers through its buttons or Esc
  }
  if (!selectedWf) return;
  const w = state.workflows.find((x) => x.id === selectedWf);
  if (!w) {
    selectedWf = null;
    return;
  }
  const acts = actionsFor(w.lane);
  if (e.key === "y" && acts.approve) {
    e.preventDefault();
    wfDecide("approve", w);
  } else if (e.key === "x" && acts.cancel) {
    e.preventDefault();
    confirmingCancel = w.id;
    render();
  } else if (e.key === "Escape") {
    selectedWf = null;
    render();
  }
});

// The badge answers one question — where is the human wanted? Clicking
// it jumps to the first row that holds the next step (a narrowed filter
// would hide it — the jump clears the filter first).
document.getElementById("needs-chip").addEventListener("click", () => {
  const first = state.workflows.find((w) => w.lane === "needs_you");
  if (!first) return;
  wfQuery = "";
  filterEl.value = "";
  selectedWf = first.id;
  confirmingCancel = null;
  render();
  document.getElementById("workflows").scrollIntoView({ block: "nearest" });
});

boot();
// Self-heal if a frame was ever missed: the pusher is quiet on no change.
setInterval(boot, 5000);
