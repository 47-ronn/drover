// The transcript's pure layer (0.4): a fired task's full truth, the
// console's `t` modal words. ANSI is stripped (runner garbage never
// paints), a \r left in a line never eats the line start, and a task
// with neither output nor error says "(no output)" — never a silently
// empty card. Nothing is truncated: that's the point vs the note.

// CSI sequences (colors, cursor moves) and OSC replies (title sets,
// clipboard junk) both ride in runner output. Built from char codes —
// escape literals in source have already been mangled once by tooling
// (a naked ESC byte inside the pattern made it demand two escapes and
// strip nothing; the harness caught it).
const ESC = String.fromCharCode(27);
const CSI = String.fromCharCode(155);
const BEL = String.fromCharCode(7);
const ANSI = new RegExp(
  "[" + ESC + CSI + "][[\\]()#;?]*(?:(?:(?:[a-zA-Z\\d]*(?:;[-a-zA-Z\\d/#&.:=?%@~_]*)*)?" +
    BEL +
    ")|(?:(?:\\d{1,4}(?:;\\d{0,4})*)?[\\dA-PRZcf-ntqry=><~]))",
  "g",
);


export function stripAnsi(s) {
  return (s ?? "").replace(ANSI, "");
}

// The console's clock words (engine::fmt_age): seconds under a minute,
// minutes under an hour, then h and d. Absent stays "—".
export function fmtAge(ts, now) {
  if (ts === null || ts === undefined) return "—";
  return fmtDuration(Math.max(0, now - ts));
}

// The clock's duration words (engine::fmt_age): seconds under a minute,
// minutes under an hour, then h and d. ONE vocabulary for every front
// line that speaks a duration (age, wake, transcripts).
export function fmtDuration(ms) {
  const safe = Math.max(0, ms);
  if (safe < 60_000) return `${Math.floor(safe / 1000)}s`;
  const mins = Math.floor(safe / 60_000);
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  if (h >= 24) return `${Math.floor(h / 24)}d ${h % 24}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

// { header: string[], body: string } — the header facts the console
// paints above the raw sections; the body carries the output/error
// sections verbatim (ANSI gone, CRs gone). verify — the core-built
// verify-journal lines (the WHY behind the verdict, the console's
// `── verify journal ──` words) — rides below the task's own sections;
// no journal → nothing appended.
export function formatTask(task, now, verify = []) {
  const cell = (ts) => (ts === null || ts === undefined ? "—" : `${fmtAge(ts, now)} ago`);
  const header = [
    `task     ${task.id}`,
    `status   ${task.status}`,
    task.exit_code !== null && task.exit_code !== undefined
      ? `exit     ${task.exit_code}`
      : "exit     —",
    `created  ${cell(task.created_at)}`,
    `started  ${cell(task.started_at)}`,
    `finished ${cell(task.finished_at)}`,
  ];
  const clean = (s) => stripAnsi(s ?? "").replace(/\r/g, "").replace(/\n+$/, "");
  const out = clean(task.result);
  const err = clean(task.error);
  const body = [];
  if (out) body.push("── output ──", out);
  if (err) {
    if (body.length > 0) body.push("");
    body.push("── error ──", err);
  }
  if (body.length === 0) body.push("(no output)");
  if (verify && verify.length > 0) body.push(...verify);
  return { header, body: body.join("\n") };
}
