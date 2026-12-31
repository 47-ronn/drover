// The 0.16 Chrome harness (wave 1369): the bridge's proof channel for the
// session page — a REAL browser against the REAL dist, where the vitest
// grid cannot see. dist is copied, `window.__TAURI__` is injected (the
// shell seam: `state` answers the fleet snapshot, everything else null —
// nothing invented on the bridge side), a static server with SPA-fallback
// serves the copy, and headless Chrome drives it over CDP: the catalog
// page loads, the harness CLICKS the row's own button, and the landed
// session page's text is scanned for the 503-notice words. Verdict lines
// are machine-readable (HARNESS PASS/FAIL ...); the screenshot and the
// landed text land in tmpdir for a wave's quotes.
//
// The cleanup is NOT skippable (wave 1372): a throw mid-drive used to
// leave the chrome head alive and orphaned — the 1369 find, two more
// orphans in 1371's FAIL runs, SIGTERM not always landing before
// process.exit. The whole drive runs under try/catch, and the exit is
// WAITED for (SIGKILL if it lingers) before the tmpdir goes.
//
// The verdict carries a composer probe (the 0.17 piece-2 instrument):
// their gate is `inert={!meta.canPrompt}` on the thread composer — one
// inert source in their tree, so the input's inert attribute IS the
// gate's word; every composer input and rendered placeholder speaks,
// with its nearest data-testid ancestor to tell surfaces apart.
//
// Run (node >= 24, from crates/drover-app):
//   node tests/chrome-session-page.mjs [path/to/web/dist]
// Exit 0 = pass, 1 = fail. google-chrome must be on PATH (or
// DROVER_CHROME_BIN).
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";

const DIST = process.argv[2] ?? path.join(import.meta.dirname, "..", "compozy", "web", "dist");
const CHROME = process.env.DROVER_CHROME_BIN ?? "google-chrome";
const SETTLE_MS = 4_000;
const NOTICES = [
  "Couldn't load the goal",
  "Couldn't load pending questions",
  "Failed to load providers",
  "Something went wrong",
  "Couldn't load this conversation",
  "Couldn't refresh the goal",
  // "Session is not active" — the composer's dead word — joined the scan
  // when its root landed (0.17 piece 2, wave 1373): the payload now
  // carries the kind word their gate demands (type: "user"), so the
  // composer opens on a live dialog and the word must NOT render. While
  // it is on the page the composer is inert — this line is the acceptance.
  "Session is not active",
];

// The fleet snapshot — the same rows the contract grid speaks (bridge-
// domains.test.ts fleetSnapshot): kkk with a live and an old dialog,
// local with a dead one, drover send-only, and the grid's own three
// workflows (gated needs-you, looping fired, done one) verbatim — the
// tasks surface reads them. The session page under proof is kkk's live
// chat.
const SNAPSHOT = {
  room: "drover",
  connected: true,
  me: "kkk",
  updated_at: 1_700_000_000_000,
  agents: [
    {
      id: "kkk-id",
      name: "kkk",
      hostname: "kkk-host",
      os: "linux",
      send_only: false,
      autonomous: true,
      panes: [
        { target: "kkk:shell.0", window: "shell", command: "bash", state: "working" },
        { target: "kkk:ask.1", window: "ask", command: "opencode", state: "waiting" },
      ],
      dialogs: [
        { provider: "opencode", id: "d-live", title: "live chat", updated: 5_000, live: true },
        { provider: "opencode", id: "d-old", title: "old chat", updated: 1_000 },
      ],
    },
    {
      id: "local-id",
      name: "local",
      hostname: "local-host",
      os: "linux",
      send_only: false,
      autonomous: false,
      panes: [],
      dialogs: [{ provider: "claude", id: "d-dead", title: "old local", updated: 2_000 }],
    },
    { id: "drover-id", name: "drover", hostname: "drover-host", os: "linux", send_only: true, autonomous: false, panes: [] },
  ],
  workflows: [
    {
      id: "w-gate",
      name: "gated",
      lane: "needs_you",
      state: "needs_human:no sources — the join is vacuously met: approve to dispatch",
      dst_agent: "kkk",
      note: "no sources — the join is vacuously met: approve to dispatch",
      iterations: 0,
      max_iterations: 1,
      require_gate: true,
      created_at: 1_699_999_000_000,
      state_changed_at: 1_699_999_500_000,
      join: "all",
      sources: [],
      prompt: "reply ok",
    },
    {
      id: "w-loop",
      name: "looping",
      lane: "active",
      state: "fired",
      dst_agent: "kkk",
      note: null,
      iterations: 1,
      max_iterations: 3,
      require_gate: false,
      fired_task: "task-live",
      created_at: 1_699_999_100_000,
      state_changed_at: 1_699_999_600_000,
      join: "all",
      sources: [{ agent: "kkk", task: "t1" }],
      prompt: "loop it",
    },
    {
      id: "w-done",
      name: "done one",
      lane: "done",
      state: "ended:done",
      dst_agent: "local",
      note: null,
      iterations: 1,
      max_iterations: 1,
      require_gate: false,
      fired_task: "task-9",
      created_at: 1_699_998_000_000,
      state_changed_at: 1_699_998_500_000,
      join: "all",
      sources: [{ agent: "kkk", task: "t1" }],
      prompt: "finish it",
    },
  ],
};

const MIME = {
  ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml",
  ".ico": "image/x-icon", ".json": "application/json", ".png": "image/png", ".map": "application/json",
  ".txt": "text/plain", ".wasm": "application/wasm", ".woff2": "font/woff2", ".woff": "font/woff",
};

const work = fs.mkdtempSync(path.join(os.tmpdir(), "drover-chrome-harness-"));
const root = path.join(work, "dist");
fs.cpSync(DIST, root, { recursive: true });

// Inject the shell seam BEFORE the module graph boots: state answers the
// snapshot, every other command resolves null (their chrome treats a
// null word as the honest "not ours") EXCEPT the resume door —
// dialog_resume answers its happy word (a task id string, the shape the
// Rust backend returns; its semantics are pinned by the app's cargo
// tests). The seam word exists so the composer's send chain can be
// driven to its accepted end in a browser; a null answer would stop the
// chain at the honest 503 refusal. event.listen hands an unlisten,
// front_report is RECORDED — the bridge's own route verdicts, the
// readout a wave quotes.
const index = path.join(root, "index.html");
const html = fs.readFileSync(index, "utf8");
const mock = `<script>window.__TAURI_REPORTS=[];window.__TAURI_PINS=[];window.__TAURI_TERMINATED=[];window.__TAURI_SETTINGS={};window.__TAURI_REV=0;window.__TAURI_CANCELLED=[];window.__TAURI_SEARCHES=[];window.__TAURI__={core:{invoke:(cmd,args)=>{if(cmd==="front_report")window.__TAURI_REPORTS.push(String(args&&args.detail));if(cmd==="dialog_resume")return Promise.resolve("w-harness-task");if(cmd==="wf_cancel"){window.__TAURI_CANCELLED.push(String(args&&args.id));return Promise.resolve(true);}if(cmd==="session_search"){const q=String(args&&args.query||"");window.__TAURI_SEARCHES.push(q+"|"+String(args&&args.agent||"any"));if(!q.includes("needle"))return Promise.resolve([]);return Promise.resolve([{agent:"kkk",hits:[{host:"kkk",provider:"opencode",session_id:"d-live",title:"live chat",role:"user",snippet:"the needle sits in the transcript of the live chat",seq:3,score:12.5,match_count:2}]}]);}if(cmd==="session_pins")return Promise.resolve([...window.__TAURI_PINS]);if(cmd==="session_pin_set"){const id=String(args&&args.id);const p=(args&&args.pinned)===true;if(p&&!window.__TAURI_PINS.includes(id))window.__TAURI_PINS.push(id);if(!p)window.__TAURI_PINS=window.__TAURI_PINS.filter(x=>x!==id);return Promise.resolve([...window.__TAURI_PINS]);}if(cmd==="session_terminate"){window.__TAURI_TERMINATED.push(String(args&&args.agent)+":"+String(args&&args.id));return Promise.resolve(null);}if(cmd==="settings_overrides")return Promise.resolve({...window.__TAURI_SETTINGS});if(cmd==="settings_override_set"){window.__TAURI_SETTINGS[String(args&&args.section)]=(args&&args.body)||{};window.__TAURI_REV=(window.__TAURI_REV||0)+1;return Promise.resolve({...window.__TAURI_SETTINGS,"#rev":window.__TAURI_REV});}return cmd==="state"?Promise.resolve(${JSON.stringify(SNAPSHOT)}):Promise.resolve(null)}},event:{listen:()=>Promise.resolve(()=>{})}};</script>`;
const moduleAt = html.indexOf("<script");
if (moduleAt < 0) throw new Error("no <script> in dist/index.html — is this the built SPA?");
fs.writeFileSync(index, html.slice(0, moduleAt) + mock + html.slice(moduleAt));

const server = http.createServer((req, res) => {
  const rel = decodeURIComponent((req.url ?? "/").split("?")[0]);
  let file = path.join(root, rel);
  if (!path.resolve(file).startsWith(root) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
    file = path.join(root, "index.html"); // SPA fallback: deep links boot the app
  }
  fs.readFile(file, (e, body) => {
    if (e) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { "content-type": MIME[path.extname(file)] ?? "application/octet-stream" });
    res.end(body);
  });
});

const serverReady = new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server.address().port)));
const port = await serverReady;
const base = `http://127.0.0.1:${port}`;

const chromeArgs = [
  "--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
  `--remote-debugging-port=0`, `--user-data-dir=${path.join(work, "profile")}`, "about:blank",
];
const chrome = spawn(CHROME, chromeArgs, { stdio: "ignore" });

const wsUrl = await (async () => {
  const portFile = path.join(work, "profile", "DevToolsActivePort");
  for (let i = 0; i < 50; i++) {
    await new Promise((r) => setTimeout(r, 200));
    try {
      const [p] = fs.readFileSync(portFile, "utf8").split("\n");
      const list = await (await fetch(`http://127.0.0.1:${p}/json/list`)).json();
      const page = list.find((t) => t.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch { /* chrome still booting */ }
  }
  return null;
})();
if (!wsUrl) throw new Error("chrome never exposed a DevTools socket");

const ws = new WebSocket(wsUrl);
await new Promise((ok, err) => { ws.onopen = ok; ws.onerror = err; });
let seq = 0;
const pending = new Map();
const cdp = (method, params = {}) =>
  new Promise((ok, err) => {
    const id = ++seq;
    pending.set(id, { ok, err });
    ws.send(JSON.stringify({ id, method, params }));
  });
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id).ok(msg); pending.delete(msg.id); }
};
const evaluate = async (expression) => {
  const r = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.text);
  return r.result?.result?.value;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let ok = false;
let clickWord = "NO-DRIVE";
let landed = { url: "(never landed)", text: "", reports: [], composer: false, composerProbe: null };
let send = { leg: "not-run" };
let list = { leg: "not-run" };
let desk = { leg: "not-run" };
let dead = { leg: "not-run" };
let tasks = { leg: "not-run" };
let taskDetail = { leg: "not-run" };
let settings = { leg: "not-run" };
let attention = { leg: "not-run" };
let actions = { leg: "not-run" };
let reject = { leg: "not-run" };
let menuSearch = { leg: "not-run" };
try {
  await drive();
} catch (e) {
  console.log(`HARNESS FAIL drive died: ${e instanceof Error ? e.message : String(e)}`);
}

// The verdict, then the unskippable cleanup.
const hits = NOTICES.filter((n) => landed.text.includes(n));
console.log(`HARNESS ${ok ? "PASS" : "FAIL"} click=${clickWord} url=${landed.url}`);
console.log(`HARNESS notices=${hits.length === 0 ? "none" : hits.join(" | ")}`);
console.log(`HARNESS composerProbe=${JSON.stringify(landed.composerProbe)}`);
console.log(`HARNESS send=${JSON.stringify(send)}`);
console.log(`HARNESS list=${JSON.stringify(list)}`);
console.log(`HARNESS desk=${JSON.stringify(desk)}`);
console.log(`HARNESS dead=${JSON.stringify(dead)}`);
console.log(`HARNESS tasks=${JSON.stringify(tasks)}`);
console.log(`HARNESS taskDetail=${JSON.stringify(taskDetail)}`);
console.log(`HARNESS settings=${JSON.stringify(settings)}`);
console.log(`HARNESS attention=${JSON.stringify(attention)}`);
console.log(`HARNESS reports: ${(landed.reports ?? []).join(" · ")}`);
console.log(`HARNESS composer=${landed.composer} artifacts=${work} (session-page.png, landed.txt)`);
if (!ok && landed.text) console.log(`HARNESS landed text head: ${landed.text.slice(0, 600)}`);

ws.close();
await killChrome();
server.close();
fs.rmSync(work, { recursive: true, force: true });
process.exit(ok ? 0 : 1);

async function drive() {
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Page.navigate", { url: `${base}/sessions` });
  await sleep(SETTLE_MS);

  // The list leg (the 1375 queue's head): the catalog surface itself —
  // the page the owner lands on when opening agents — is VERIFIED, not
  // just used as a stepping stone into a session. The inventory law is
  // re-checked ON this surface (the 1375 lesson: "0 unmapped" is the
  // inventory of the moment; every new surface re-breaks it) — plus the
  // fleet's rows must be visible and no 503 notice may render.
  list = await evaluate(`JSON.stringify((() => {
    const reports = window.__TAURI_REPORTS || [];
    const text = document.body.innerText;
    return {
      url: location.href,
      text: text.slice(0, 200),
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: reports.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
      liveChatRow: text.includes("live chat"),
      deadRow: text.includes("old local"),
      // The pinned fabrication probe (wave 1376): their Pinned section
      // renders ONLY when its own read (pinned=only) returns rows — an
      // honest empty read renders no section at all. The word on the
      // page while nothing was ever pinned IS the fabrication: the
      // ignored filter answered every row, and the section claimed them
      // all. After the fix the section (and its badge) must be gone.
      pinnedSection: text.includes("Pinned"),
    };
  })())`).then((s) => JSON.parse(s));

  // The row's own door: the catalog row for the live chat (their rows
  // are BUTTONs — the title is a leaf `<span>live chat</span>`; the
  // router navigates on the ancestor's click). A real bubbling
  // MouseEvent, retried while the SPA settles.
  clickWord = await (async () => {
    for (let round = 0; round < 4; round++) {
      await sleep(2_000);
      const word = await evaluate(`(() => {
        const spans = [...document.querySelectorAll("span")].filter(e =>
          e.childElementCount === 0 && e.textContent.trim() === "live chat");
        if (spans.length === 0) return "NO-ROW-LINK:" + document.readyState + ":" + document.body.innerText.length;
        let el = spans[0].closest("button") ?? spans[0]; // the row IS a button
        if (el === spans[0]) for (let up = 0; up < 4 && el.parentElement; up++) el = el.parentElement;
        el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
        return "clicked:'live chat'";
      })()`);
      if (word !== undefined && !String(word).startsWith("NO-ROW-LINK")) return String(word);
      if (round === 3) return String(word);
    }
    return "NO-ROW-LINK";
  })();
  await sleep(SETTLE_MS);

  landed = await evaluate(`JSON.stringify({
    url: location.href,
    text: document.body.innerText,
    composer: !!document.querySelector("textarea, [contenteditable='true']"),
    reports: (window.__TAURI_REPORTS || []).slice(-40),
    composerProbe: (() => {
      const inputs = [...document.querySelectorAll("[data-testid='composer-input'], textarea, [contenteditable='true']")].map(e => ({
        tid: e.getAttribute("data-testid"),
        inert: e.hasAttribute("inert"),
        nearest: (() => { let a = e; for (let i = 0; i < 10 && a; i++) { a = a.parentElement; const t = a?.getAttribute("data-testid"); if (t) return t; } return "none"; })(),
      }));
      const placeholders = [...document.querySelectorAll(".aui-lexical-placeholder")].map(e => ({
        text: e.textContent.trim().slice(0, 40),
        nearest: (() => { let a = e; for (let i = 0; i < 10 && a; i++) { a = a.parentElement; const t = a?.getAttribute("data-testid"); if (t) return t; } return "none"; })(),
      }));
      return { inputs, placeholders };
    })(),
  })`).then((s) => JSON.parse(s));

  const shot = await cdp("Page.captureScreenshot", { format: "png" });
  if (shot.result?.data) fs.writeFileSync(path.join(work, "session-page.png"), Buffer.from(shot.result.data, "base64"));
  fs.writeFileSync(path.join(work, "landed.txt"), landed.text);

  const noticeHits = NOTICES.filter((n) => landed.text.includes(n));
  const onSessionPage = /sessions/.test(landed.url) && /d-live/.test(landed.url);
  // The acceptance is the composer itself: an input present and NONE of
  // them inert (the only inert source is the gate `inert={!meta.canPrompt}`).
  const composerSpeaking =
    Array.isArray(landed.composerProbe?.inputs) &&
    landed.composerProbe.inputs.length > 0 &&
    landed.composerProbe.inputs.every((i) => !i.inert);

  // The send leg: the composer's word must reach the fleet. A real
  // CDP click focuses the Lexical editor, Input.insertText types (the
  // input a real hand makes), Enter submits. The seam's resume word
  // lets the chain run to its accepted end: their mutation POSTs the
  // prompt door, the bridge maps it and answers 202, and their queued
  // strip renders the entry. The readout a wave quotes:
  // reports carry `mapped POST …/prompt`, the strip carries the text,
  // the composer's draft is consumed.
  const SEND_TEXT = "hello from the harness";
  // The testid sits on the composer's wrapper DIV; the Lexical editable
  // is the [contenteditable='true'] inside it (the probe's second input).
  const spot = await evaluate(`JSON.stringify((() => {
    const wrap = document.querySelector("[data-testid='composer-input']");
    const input = wrap && (wrap.querySelector("[contenteditable='true']") || wrap);
    if (!input) return { no: "no composer editable" };
    const r = input.getBoundingClientRect();
    return { x: Math.round(r.x + r.width / 2), y: Math.round(r.y + Math.min(r.height / 2, 14)) };
  })())`).then((s) => JSON.parse(s));
  if (!spot || spot.x === undefined) {
    send = { leg: "no-composer", spot };
  } else {
    await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: spot.x, y: spot.y, button: "left", clickCount: 1 });
    await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: spot.x, y: spot.y, button: "left", clickCount: 1 });
    await sleep(400);
    // The editable must hold focus before a hand can type into it; a
    // click on the field is the human path, a direct focus() is the
    // fallback. The placeholder lives INSIDE the editable, so "empty"
    // = the placeholder is gone — textContent never reads "".
    const focusInfo = await evaluate(`JSON.stringify((() => {
      const wrap = document.querySelector("[data-testid='composer-input']");
      const input = wrap && (wrap.querySelector("[contenteditable='true']") || wrap);
      if (!input) return { no: "no input" };
      const clicked = document.activeElement === input;
      if (!clicked) input.focus();
      return {
        tag: input.tagName,
        ce: input.getAttribute("contenteditable"),
        clicked,
        tookFocus: document.activeElement === input,
      };
    })())`).then((s) => JSON.parse(s));
    // A physical hand: keyDown per char WITH the text payload — the
    // beforeinput chain Lexical edits through.
    for (const ch of SEND_TEXT) {
      await cdp("Input.dispatchKeyEvent", { type: "keyDown", key: ch, text: ch, unmodifiedText: ch });
      await cdp("Input.dispatchKeyEvent", { type: "keyUp", key: ch });
    }
    await sleep(500);
    const typed = await evaluate(`JSON.stringify((() => {
      const input = document.querySelector("[data-testid='composer-input']");
      return {
        placeholderVisible: !!document.querySelector(".aui-lexical-placeholder"),
        editorText: input ? input.textContent.trim().slice(0, 50) : "(no input)",
      };
    })())`).then((s) => JSON.parse(s));
    const enter = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    // A real hand's Enter: CDP keyDown WITH the \r text payload, then
    // the synthetic bubbling KeyboardEvent as fallback — the readout
    // names which one their submit chain answered.
    await cdp("Input.dispatchKeyEvent", { type: "keyDown", ...enter, text: "\r" });
    await cdp("Input.dispatchKeyEvent", { type: "keyUp", ...enter });
    await sleep(1_500);
    let read = await evaluate(`JSON.stringify((() => {
      const reports = window.__TAURI_REPORTS || [];
      return {
        via: "cdp",
        mapped: reports.some((r) => r.includes("mapped POST /api/workspaces/drover/sessions/d-live/prompt")),
      };
    })())`).then((s) => JSON.parse(s));
    if (!read.mapped) {
      await evaluate(`(() => {
        const wrap = document.querySelector("[data-testid='composer-input']");
        const input = wrap && (wrap.querySelector("[contenteditable='true']") || wrap);
        if (!input) return;
        input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true }));
      })()`);
      await sleep(SETTLE_MS);
      read = await evaluate(`JSON.stringify((() => {
        const reports = window.__TAURI_REPORTS || [];
        return {
          via: "synthetic",
          mapped: reports.some((r) => r.includes("mapped POST /api/workspaces/drover/sessions/d-live/prompt")),
        };
      })())`).then((s) => JSON.parse(s));
    }
    send = await evaluate(`JSON.stringify((() => {
      const reports = window.__TAURI_REPORTS || [];
      return {
        leg: "driven",
        focus: ${JSON.stringify(focusInfo)},
        typed: ${JSON.stringify(typed)},
        submitVia: ${JSON.stringify(read.via)},
        mapped: ${JSON.stringify(read.mapped)},
        queuedStrip: !!document.querySelector("[data-testid='composer-queued-preview']"),
        queuedText: (document.querySelector("[data-testid='composer-queued-preview']") || {}).textContent || "",
        draftConsumed: !!document.querySelector(".aui-lexical-placeholder"),
        tail: reports.slice(-6),
      };
    })())`).then((s) => JSON.parse(s));
  }
  const sendLanded =
    send.leg === "driven" &&
    send.mapped === true &&
    send.draftConsumed === true &&
    send.queuedStrip === true &&
    String(send.queuedText).includes(SEND_TEXT);
  const liveOk =
    onSessionPage && noticeHits.length === 0 && clickWord !== "NO-ROW-LINK" && composerSpeaking && sendLanded;

  // The row-actions leg (0.18 piece 4): the doors their row verbs drive,
  // verified FROM the page (their origin, their session ids): pin rides
  // the app's own store (the mock keeps it like the config dir does),
  // the pinned=only read feeds their Pinned section, exclude drops the
  // row from the groups, the row's Stop rides SessionTerminate to the
  // host, and the rename says the host's ownership word. A fetch from
  // the page is the operator's exact round trip.
  actions = await evaluate(`(async () => JSON.stringify(await (async () => {
    const pin = await fetch('/api/workspaces/drover/sessions/d-live/pin', { method: 'PUT' });
    const pinAck = pin.ok ? (await pin.json()).session : null;
    const only = await (await fetch('/api/sessions?pinned=only')).json();
    const excludeHasLive = (await (await fetch('/api/sessions?pinned=exclude')).json()).sessions.some((s) => s.id === 'd-live');
    const unpin = await fetch('/api/workspaces/drover/sessions/d-live/pin', { method: 'DELETE' });
    const onlyAfter = (await (await fetch('/api/sessions?pinned=only')).json()).page.total;
    const stop = await fetch('/api/workspaces/drover/sessions/d-live/stop', { method: 'POST' });
    const stopBody = await stop.json();
    const ghost = await fetch('/api/workspaces/drover/sessions/d-ghost/stop', { method: 'POST' });
    const rename = await fetch('/api/workspaces/drover/sessions/d-live', { method: 'PATCH', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: 'renamed' }) });
    const renameBody = await rename.json();
    return {
      pin: pin.status,
      pinAckId: pinAck ? pinAck.id : null,
      onlyIds: only.sessions.map((s) => s.id),
      excludeHasLive,
      unpin: unpin.status,
      onlyAfter,
      stop: stop.status,
      stopState: stopBody.state,
      stopVerified: stopBody.verified,
      ghostStop: ghost.status,
      rename: rename.status,
      renameCode: renameBody.error ? renameBody.error.code : null,
      terminated: window.__TAURI_TERMINATED || [],
    };
  })()))()`).then((s) => JSON.parse(s));

  const actionsOk =
    actions.pin === 200 &&
    actions.pinAckId === "d-live" &&
    JSON.stringify(actions.onlyIds) === JSON.stringify(["d-live"]) &&
    actions.excludeHasLive === false &&
    actions.unpin === 200 &&
    actions.onlyAfter === 0 &&
    actions.stop === 200 &&
    actions.stopState === "stopped" &&
    actions.stopVerified === true &&
    actions.ghostStop === 404 &&
    actions.rename === 409 &&
    actions.renameCode === "rename_not_ours" &&
    JSON.stringify(actions.terminated) === JSON.stringify(["kkk:d-live"]);
  console.log(`HARNESS actionsProbe=${JSON.stringify(actions)}`);

  // The desk leg: their chrome's front door — the surface the owner
  // sees first every day. The shell boots on the fleet snapshot; the
  // acceptance is the inventory law ("0 unmapped" is the inventory of
  // the moment — this pass re-inventories it on today's graph, after
  // the 0.16 nine doors grew it) plus no notices and a rendered desk.
  await cdp("Page.navigate", { url: `${base}/` });
  await sleep(SETTLE_MS);
  desk = await evaluate(`JSON.stringify((() => {
    const reports = window.__TAURI_REPORTS || [];
    const text = document.body.innerText;
    return {
      text: text.slice(0, 160),
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: reports.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
    };
  })())`).then((s) => JSON.parse(s));

  // The stopped leg: the page of a DEAD dialog — the edge 1373 created
  // (their gate reads a stopped session as resumable: no failure word,
  // not unrecoverable). The page must load honest: no crash, no
  // notices, no unmapped door, and the composer's word recorded — per
  // the 1373 pin the gate reads true, so the dead word must NOT render.
  await cdp("Page.navigate", { url: `${base}/agents/local/sessions/d-dead` });
  await sleep(SETTLE_MS);
  dead = await evaluate(`JSON.stringify((() => {
    const reports = window.__TAURI_REPORTS || [];
    const text = document.body.innerText;
    const inputs = [...document.querySelectorAll("[data-testid='composer-input'], textarea, [contenteditable='true']")].map((e) => ({
      tid: e.getAttribute("data-testid"),
      inert: e.hasAttribute("inert"),
    }));
    return {
      url: location.href,
      text: text.slice(0, 200),
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: reports.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
      deadWord: text.includes("Session is not active"),
      composerInputs: inputs,
      runtimeWords: /Runtime not selected/.test(text) ? "runtime not selected" : (text.includes("opencode") || text.includes("claude") ? "provider named" : "no runtime word"),
    };
  })())`).then((s) => JSON.parse(s));

  const deskOk = desk.rendered === true && Array.isArray(desk.notices) && desk.notices.length === 0 && Array.isArray(desk.unmapped) && desk.unmapped.length === 0;

  // The reject leg (0.18 piece 8): their dashboard's destructive Reject
  // asks before it cancels. The Dashboard is one of their dock's windows
  // (the attention zone lives there, not at /) — the leg opens it with
  // the dock's own button (the launch menu's door grammar), then drives
  // the gate: click the row's Reject — the question opens in their
  // design system's words ("Cancel the workflow?" / "<name> will not
  // run."), Cancel focused; Esc closes it with the wire unmoved; a
  // fresh Reject + the destructive answer lets exactly one click
  // through to their onClick, the door maps the POST, wf_cancel rides
  // the seam. Every step is read from the page — their origin, their
  // words.
  await cdp("Page.navigate", { url: `${base}/` });
  await sleep(SETTLE_MS);
  reject = await evaluate(`(async () => {
    const bootCount = (window.__TAURI_REPORTS || []).length;
    const rowSel = '[data-slot="home-attention-row"]';
    const step = (ms) => new Promise((r) => setTimeout(r, ms));
    const out = { ask: "NO-GATE", esc: "NO-GATE", confirmed: "NO-GATE" };
    // Their dock's own button opens the Dashboard window (their shell,
    // their placement); the attention row needs the window's first
    // overview poll — wait in rounds, honestly.
    const dockBtn = document.querySelector('nav[aria-label="Dock"] button[data-app="dashboard"]');
    if (!dockBtn) return JSON.stringify({ ...out, ask: "NO-DOCK", text: document.body.innerText.slice(0, 120) });
    dockBtn.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
    let rejectBtn = null;
    for (let round = 0; round < 6; round++) {
      await step(2000);
      rejectBtn = [...document.querySelectorAll(rowSel + " button")].find((b) => (b.textContent || "").trim() === "Reject") || null;
      if (rejectBtn) break;
    }
    const gate = () => document.querySelector('[data-testid="drover-reject-gate"]');
    if (!rejectBtn) return JSON.stringify({ ...out, ask: "NO-REJECT-ROW", text: document.body.innerText.slice(0, 200) });
    rejectBtn.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
    await step(1000);
    const q = gate();
    const rejectsWhileOpen = (window.__TAURI_REPORTS || []).slice(bootCount).filter((r) => r.includes("POST /api/tasks/w-gate/reject"));
    out.ask = q
      ? (q.textContent || "").includes("Cancel the workflow?") &&
        (q.textContent || "").includes("gated will not run.") &&
        document.activeElement === document.querySelector('[data-testid="drover-reject-gate-cancel"]') &&
        rejectsWhileOpen.length === 0
        ? "asked"
        : "wrong-words:" + (q.textContent || "").slice(0, 80) + "|focus:" + String(document.activeElement?.getAttribute?.("data-testid")) + "|fired:" + rejectsWhileOpen.length
      : "NO-GATE";
    // Esc always closes the question, and silence stays silence.
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await step(1000);
    const firedAfterEsc = (window.__TAURI_REPORTS || []).slice(bootCount).filter((r) => r.includes("POST /api/tasks/w-gate/reject"));
    out.esc = gate() === null && firedAfterEsc.length === 0 ? "closed" : "leaked:" + String(gate() !== null) + ":" + firedAfterEsc.length;
    // The destructive answer: one armed pass, their onClick, the door, the seam.
    const again = [...document.querySelectorAll(rowSel + " button")].find((b) => (b.textContent || "").trim() === "Reject") || null;
    if (!again) return JSON.stringify({ ...out, confirmed: "NO-REJECT-SECOND" });
    again.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
    await step(1000);
    const confirm = document.querySelector('[data-testid="drover-reject-gate-confirm"]');
    if (!confirm) return JSON.stringify({ ...out, confirmed: "NO-CONFIRM" });
    confirm.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
    await step(2500);
    const fresh = (window.__TAURI_REPORTS || []).slice(bootCount);
    const cancelled = window.__TAURI_CANCELLED || [];
    out.confirmed =
      gate() === null &&
      fresh.some((r) => r.includes("mapped POST /api/tasks/w-gate/reject")) &&
      cancelled.includes("w-gate")
        ? "landed"
        : "missed:gate:" + String(gate() !== null) + ":reports:" + fresh.filter((r) => r.includes("reject")).join("|") + ":seam:" + cancelled.join(",");
    return JSON.stringify({
      ...out,
      askedReports: fresh.filter((r) => r.startsWith("asked ") || r.startsWith("dismissed ") || r.startsWith("confirmed ")),
      reports: fresh.slice(-8),
    });
  })()`).then((s) => JSON.parse(s));
  console.log(`HARNESS rejectProbe=${JSON.stringify(reject)}`);

  const rejectOk =
    reject.ask === "asked" &&
    reject.esc === "closed" &&
    reject.confirmed === "landed";

  // The menu-search leg (the owner's fresh surface, 54276e6): the launch
  // menu's history search joins the standing acceptance — the first
  // screen's figures and doors, the "/" focus, the instant title
  // matches (the engine asked and answered empty — titles survive its
  // silence), Esc erasing the words before it leaves, and the BM25
  // round trip: the seam's hit renders with the query marked in title
  // and snippet and its badge word, Enter rides THEIR catalog (the row
  // pressed, the box cleared) onto the dialog page with their find bar
  // on the words. The menu is drover's own surface; the doors it opens
  // are theirs — every word read from the page.
  await cdp("Page.navigate", { url: `${base}/` });
  await sleep(SETTLE_MS);
  menuSearch = await evaluate(`(async () => {
    const step = (ms) => new Promise((r) => setTimeout(r, ms));
    const input = document.querySelector("input.dl-search");
    const setWords = (value) => {
      const el = document.querySelector("input.dl-search");
      if (!el) return false;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      el.focus();
      if (setter) setter.call(el, value); else el.value = value;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    };
    const out = { booted: "NO-MENU", focus: "NO-GATE", titles: "NO-GATE", escClears: "NO-GATE", hit: "NO-GATE", enter: "NO-GATE" };
    const text = document.body.innerText;
    out.booted =
      input !== null &&
      text.includes("Sessions") &&
      text.includes("Command palette")
        ? "menu"
        : "menu:" + String(input !== null) + ";words:" + ["Sessions", "Command palette"].filter((w) => text.includes(w)).join(",");
    // "/" focuses the box (one key away; the digits keep their doors).
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "/", bubbles: true, cancelable: true }));
    await step(300);
    out.focus = document.activeElement === input ? "focused" : "focus:" + String(document.activeElement && document.activeElement.className);
    // The instant path: titles answer at once; the engine is asked and
    // its silence (an honest empty) must not empty the titles.
    setWords("chat");
    await step(1400);
    const asks = window.__TAURI_SEARCHES || [];
    const titleRows = [...document.querySelectorAll(".dl-hit")];
    const titleHead = [...document.querySelectorAll(".dl-sec-head")].map((h) => h.textContent || "").join(" | ");
    out.titles =
      titleRows.length >= 2 && (titleHead || "").includes("по названию") &&
      asks.length >= 1 && asks.every((a) => a.startsWith("chat|"))
        ? "titles:" + titleRows.length + ";asks:" + asks.length
        : "titles:" + titleRows.length + ";head:" + (titleHead || "none") + ";asks:" + asks.join(",");
    // The first Esc erases the words (the menu stays), "/" focuses again.
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await step(400);
    const cleared = document.querySelector("input.dl-search");
    out.escClears = cleared && cleared.value === "" && document.querySelector(".dl-results") === null ? "cleared" : "value:" + String(cleared && cleared.value);
    // The hit path: the fleet's engine answers, the query is marked in
    // title and snippet, the badge speaks count and message.
    setWords("needle");
    await step(1600);
    const hitRow = document.querySelector(".dl-hit");
    const marks = hitRow ? hitRow.querySelectorAll("mark.dl-hl") : [];
    const markedWords = [...marks].map((m) => (m.textContent || "").toLowerCase());
    const badge = document.querySelector(".dl-badge-count");
    const searches = (window.__TAURI_SEARCHES || []).filter((a) => a.startsWith("needle"));
    out.hit =
      hitRow !== null && markedWords.some((w) => w.includes("needle")) &&
      (hitRow.textContent || "").includes("the needle sits in the transcript") &&
      badge !== null && (badge.textContent || "").includes("2 упом.") &&
      searches.length === 1
        ? "marked:" + markedWords.length + ";badge:" + (badge.textContent || "")
        : "row:" + String(hitRow !== null) + ";marks:" + markedWords.join("|") + ";badge:" + String(badge && badge.textContent) + ";asks:" + searches.join(",");
    // Enter rides THEIR catalog onto the dialog page, find bar on the words.
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    for (let round = 0; round < 10; round++) {
      await step(1000);
      if (/\\/agents\\/kkk\\/sessions\\/d-live/.test(location.href)) break;
    }
    const fresh = (window.__TAURI_REPORTS || []).filter((r) => r.startsWith("search:"));
    const page = document.body.innerText;
    out.enter =
      /\\/agents\\/kkk\\/sessions\\/d-live/.test(location.href) &&
      fresh.some((r) => r.includes("d-live")) &&
      (page.includes("1 of 1") || (fresh.join(" ").includes("find")))
        ? "landed:" + fresh.join("|").slice(0, 90)
        : "url:" + location.href + ";reports:" + fresh.join("|").slice(0, 120);
    return JSON.stringify({ ...out, searches: window.__TAURI_SEARCHES || [] });
  })()`).then((s) => JSON.parse(s));
  console.log(`HARNESS menuSearchProbe=${JSON.stringify(menuSearch)}`);

  const menuSearchOk =
    menuSearch.booted === "menu" &&
    menuSearch.focus === "focused" &&
    /^titles:[2-9]\d*;/.test(String(menuSearch.titles)) &&
    menuSearch.escClears === "cleared" &&
    String(menuSearch.hit).startsWith("marked:") &&
    String(menuSearch.enter).startsWith("landed:");

  // The tasks leg (the 1376 queue's next surface): the board mirrored —
  // their /tasks reading the fleet's workflows through the catalog door.
  // The inventory law is re-checked ON this surface, and the grid's own
  // rows must be visible (the snapshot now carries them verbatim).
  await cdp("Page.navigate", { url: `${base}/tasks` });
  await sleep(SETTLE_MS);
  tasks = await evaluate(`JSON.stringify((() => {
    const reports = window.__TAURI_REPORTS || [];
    const text = document.body.innerText;
    return {
      url: location.href,
      text: text.slice(0, 200),
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: reports.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
      gateRow: text.includes("gated"),
      loopRow: text.includes("looping"),
      doneRow: text.includes("done one"),
      reportsAt: reports.length,
    };
  })())`).then((s) => JSON.parse(s));

  // The detail beat: the gated row's own door — the run-less task's
  // page (detail, runs, timeline, inspect live behind it; a never-fired
  // task shows their honest empty). Only reports AFTER the list read
  // count: this stage's inventory is its own.
  const clickTask = await (async () => {
    for (let round = 0; round < 3; round++) {
      const word = await evaluate(`(() => {
        const spans = [...document.querySelectorAll("span")].filter(e =>
          e.childElementCount === 0 && e.textContent.trim() === "gated");
        if (spans.length === 0) return "NO-TASK-LINK";
        let el = spans[0].closest("button") ?? spans[0].closest("a") ?? spans[0];
        el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
        return "clicked:'gated'";
      })()`);
      await sleep(2_000);
      const url = await evaluate("location.href");
      if (/tasks\/w-gate/.test(String(url))) return String(word);
      if (round === 2) return String(word) + " (no nav: " + String(url) + ")";
    }
    return "NO-TASK-LINK";
  })();
  await sleep(SETTLE_MS);
  taskDetail = await evaluate(`JSON.stringify((() => {
    const reports = window.__TAURI_REPORTS || [];
    const fresh = reports.slice(${tasks.reportsAt ?? 0});
    const text = document.body.innerText;
    return {
      url: location.href,
      text: text.slice(0, 200),
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: fresh.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
      reports: fresh.slice(-12),
    };
  })())`).then((s) => JSON.parse(s));

  const tasksOk =
    /tasks/.test(String(tasks.url)) &&
    tasks.rendered === true &&
    tasks.gateRow === true &&
    Array.isArray(tasks.notices) && tasks.notices.length === 0 &&
    Array.isArray(tasks.unmapped) && tasks.unmapped.length === 0 &&
    /tasks\/w-gate/.test(String(taskDetail.url)) &&
    taskDetail.rendered === true &&
    Array.isArray(taskDetail.notices) && taskDetail.notices.length === 0 &&
    Array.isArray(taskDetail.unmapped) && taskDetail.unmapped.length === 0;
  // The settings leg (the queue's last surface): /settings redirects to
  // the default section — the shell the operator lands in when opening
  // settings. The inventory law is re-checked ON this surface: the
  // settings graph breathes on every desk boot already (providers,
  // shell, cmd-palette), but its own page was never booted by the
  // harness.
  await cdp("Page.navigate", { url: `${base}/settings` });
  await sleep(SETTLE_MS);
  settings = await evaluate(`JSON.stringify((() => {
    const reports = window.__TAURI_REPORTS || [];
    const fresh = reports.slice(${taskDetail.reportsAt ?? 0});
    const text = document.body.innerText;
    return {
      url: location.href,
      text: text.slice(0, 200),
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: fresh.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
      navWords: ["General", "Providers", "Appearance"].filter((w) => text.includes(w)),
      reportsAt: reports.length,
      reports: fresh.slice(-10),
    };
  })())`).then((s) => JSON.parse(s));

  const settingsOk =
    /settings/.test(String(settings.url)) &&
    settings.rendered === true &&
    Array.isArray(settings.notices) && settings.notices.length === 0 &&
    Array.isArray(settings.unmapped) && settings.unmapped.length === 0;
  // The attention leg (0.18 piece 6, the owner's functional pass found
  // this toggle snapping back): the real toggle driven in the real
  // browser — click "Pop-up alerts", the PATCH lands in the app store
  // seam, and the switch STAYS checked (their page's own state, read
  // back from the merged GET). The inventory law is re-checked ON this
  // surface.
  await cdp("Page.navigate", { url: `${base}/settings/attention` });
  await sleep(SETTLE_MS);
  attention = await evaluate(`(async () => {
    // The reports array is PER-DOCUMENT: the navigation above booted a
    // fresh one, so this leg's boundary is its own boot count — never
    // the previous document's index (the 1382 lesson's sibling: read
    // the boundary INSIDE the document that owns the array).
    const bootCount = (window.__TAURI_REPORTS || []).length;
    const text = document.body.innerText;
    const sw = document.querySelector('[data-testid="settings-attention-toasts"]');
    const before = sw ? sw.getAttribute("aria-checked") : "NO-SWITCH";
    let after = "NO-SWITCH";
    if (sw) {
      sw.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
      await new Promise((r) => setTimeout(r, 4000));
      const sw2 = document.querySelector('[data-testid="settings-attention-toasts"]');
      after = sw2 ? sw2.getAttribute("aria-checked") : "NO-SWITCH";
    }
    const reports2 = window.__TAURI_REPORTS || [];
    return JSON.stringify({
      url: location.href,
      notices: ${JSON.stringify(NOTICES)}.filter((n) => text.includes(n)),
      unmapped: reports2.filter((r) => r.startsWith("unmapped")),
      rendered: text.trim().length > 40,
      toastsBefore: before,
      toastsAfter: after,
      patchMapped: reports2.slice(bootCount).some((r) => r.includes("mapped PATCH /api/settings/attention")),
      store: window.__TAURI_SETTINGS || null,
      reports: reports2.slice(bootCount).slice(-10),
    });
  })()`).then((s) => JSON.parse(s));

  const attentionOk =
    /settings\/attention/.test(String(attention.url)) &&
    attention.rendered === true &&
    attention.toastsBefore === "false" &&
    attention.toastsAfter === "true" &&
    attention.patchMapped === true &&
    Array.isArray(attention.notices) && attention.notices.length === 0 &&
    Array.isArray(attention.unmapped) && attention.unmapped.length === 0;
  const listOk =
    list.rendered === true &&
    list.liveChatRow === true &&
    list.pinnedSection === false &&
    Array.isArray(list.notices) && list.notices.length === 0 &&
    Array.isArray(list.unmapped) && list.unmapped.length === 0;
  const deadOk =
    /d-dead/.test(String(dead.url)) &&
    dead.rendered === true &&
    Array.isArray(dead.notices) && dead.notices.length === 0 &&
    Array.isArray(dead.unmapped) && dead.unmapped.length === 0;
  ok = liveOk && deskOk && deadOk && listOk && tasksOk && settingsOk && attentionOk && actionsOk && rejectOk && menuSearchOk;
}

// SIGTERM, then WAIT for the exit event; SIGKILL if it lingers. An
// orphaned head was the 1369/1371 find — never again a background
// chrome this harness cannot see.
function killChrome() {
  if (chrome.exitCode !== null || chrome.signalCode !== null) return Promise.resolve();
  const done = new Promise((resolveExit) => chrome.once("exit", resolveExit));
  chrome.kill("SIGTERM");
  const timer = setTimeout(() => chrome.kill("SIGKILL"), 2_000);
  return done.finally(() => clearTimeout(timer));
}
