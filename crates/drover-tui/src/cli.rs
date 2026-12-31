//! The store-only CLI subcommands (`arm`/`send`/`list`/`approve`/`cancel`/
//! `log`/`inbox`/`dump`) — the scripting surface. No relay, no terminal:
//! everything here reads and writes the shared `SQLite` store and prints
//! plain text. The P5 first slice: the binary's two personalities
//! (console bootstrap vs store verbs) live apart now.

use crate::Cmd;
use anyhow::{bail, Context as _, Result};
use std::io::Read as _;

/// The stamp of one `drover log` line — `[dNNNNN HH:MM:SS]`, the local
/// day count + time of day (the OPERATOR's wall clock — `drover
/// core::local_offset_secs`; wave 1421: evidence correlates against the
/// wall clock, journalctl and the operator's memory, and a fixed-UTC
/// stamp trailed that wall by the whole timezone offset — the EET
/// operator read 20:52 where their watch said 22:52). The day count
/// tells runs apart; the absolute time is evidence's currency (the F3
/// journal's relative age belongs to the live pipe, which is read
/// minutes after the fact).
fn age_stamp(at: u64) -> String {
    age_stamp_in(at, drover_core::local_offset_secs())
}

/// [`age_stamp`] with the offset injected — the pure form the pins use:
/// offset 0 is the UTC clock (the old contract, kept as a special case).
fn age_stamp_in(at: u64, offset_secs: i64) -> String {
    let secs = (i64::try_from(at / 1000).unwrap_or(0) + offset_secs).max(0) as u64;
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    let date = secs / 86_400; // days since epoch — enough to tell runs apart
    format!("[d{date:05} {h:02}:{m:02}:{s:02}]")
}

/// One `drover list` row — the quick state check stays tabular for EVERY
/// real state. A parked workflow's state is the whole park reason
/// (`needs_human:no sources — the join is vacuously met: approve to
/// dispatch`), and a long name both blew past their column widths and pushed
/// every later column off its layout (the 715 note fix cured one column;
/// this cures the row). Clips: name 14, state 24, note 60 (collapsed — 715).
/// The id cells speak the machine's handle currency (811/814/815 — the same
/// words the journal lines, the board cards and the inbox rows speak; the
/// inbox family buried its own 36-char-uuid survivor there): the workflow's
/// id8 leads the row, the fired task rides its id8, and the full uuids stay
/// where the contracts live — `dump` (the scripts' JSON) and `drover log`,
/// which resolves the handle too. The full reason lives in the UI detail
/// and `drover log <id>`.
fn list_row(w: &Workflow) -> String {
    let note = w
        .note
        .as_deref()
        .map(|n| crate::ui::shorten(&crate::workflows::note_oneline(n), 60))
        .unwrap_or_default();
    let fired = w
        .fired_task
        .as_deref()
        .map(drover_core::engine::short_id)
        .unwrap_or_else(|| "-".into());
    // The step cell (the 1127 parity): the board's core question — who
    // holds the next step — rode every read surface but this one; a
    // scripting scan saw `armed` and could not tell a parked gate from a
    // pending timer from a waiting join. The SAME `holder` derivation the
    // board paints, with an empty roster (store-only surface: the dst
    // name rides as typed, the relay names the miss live).
    let step = crate::ui::shorten(&crate::workflows::holder(w, &[]), 11);
    // The time cell (the same derivation the board row paints — the 1127
    // law, one fn, no drift): how long the CURRENT state has held. The
    // store-only surface reads the process clock directly (a one-shot
    // print, the detail's wake countdown reads the same way). A row with
    // no timestamp fact keeps the fired cell's honest `-` — the grid
    // holds its columns either way (the 812 lesson).
    let age = crate::workflows::state_age_words(w.state_changed_at, drover_core::now_ms())
        .unwrap_or_else(|| "-".into());
    format!(
        "{:<10} {:<14} {:<24} → {:<12} age {:<7} iters {}/{} dst {} fired {} note {}",
        drover_core::engine::short_id(&w.id),
        crate::ui::shorten(&w.name, 14),
        crate::ui::shorten(&w.state, 24),
        step,
        age,
        w.iterations,
        w.max_iterations,
        w.dst_agent,
        fired,
        note,
    )
}

/// One `drover tasks` row — the third family's machine face (the scripting
/// scan of the fleet could see workflows and letters, but a resumed
/// dialog's task — the thing the 1022 hang diagnosis chased — had NO
/// listing: the F3 journal speaks it ephemerally and the store held the
/// row). The store's own status word leads (`live/done/failed/vanished/
/// stalled` — no clamps, no invented words), the host and the dialog name
/// the work, the stamp says when: `since` the birth while live (the
/// host's OWN word rides beside — `queued/running` — the 1022 hang was a
/// `live` task whose host word never moved; the diagnosis wanted exactly
/// that cell), `ended` when the poll saw the end — the word goes quiet
/// then, a stale `running` beside a `done` would contradict the verdict.
/// The id8 leads, the
/// machine's handle currency every surface speaks.
fn tasks_row(t: &ResumeTask) -> String {
    let when = match t.ended_at {
        Some(at) => format!("ended {}", age_stamp(at)),
        None => format!("since {}", age_stamp(t.created_at)),
    };
    let word = match (t.ended_at.is_none(), t.status_word.as_deref()) {
        (true, Some(w)) => format!(" · {w}"),
        _ => String::new(),
    };
    format!(
        "{:<10} {:<8} {:<10} {}  {}{}",
        drover_core::engine::short_id(&t.task_id),
        t.status,
        crate::ui::shorten(&t.agent, 10),
        crate::ui::shorten(&t.dialog, 36),
        when,
        word
    )
}

/// A resumed task's header words in `drover log`: the human context (the
/// dialog, the host) AND the state. The 1128 law kept this reference's
/// header bare because the state "spoke on its own face" — but the face
/// it named was the transcript, the LLM's face, unreachable to a script;
/// a live task's trail is empty BY DESIGN (the only task event is
/// `resume-ended`), so the status rides where the machine reads.
fn task_reference_name(rt: &ResumeTask) -> String {
    format!("resumed \"{}\" on {} — {}", rt.dialog, rt.agent, rt.status)
}

/// The arm receipt's wake line — the deadline's REAL hand per shape
/// (wave 1026, the 884-family: the single word "fires anyway" ran on
/// gated arms too, promising the fire where the invariant holds the
/// gate PAST the deadline and the workflow parks for approval — the
/// engine's own journal word is "the gate holds", and the README says
/// the deadline escapes the join, never the human). Ungated arms keep
/// "fires anyway": a pure timer or a woken fire is exactly what
/// happens there. Pure (unit-tested).
/// The machine's JSON mouth for one workflow (wave 1130): the store's raw
/// row VERBATIM — every field the scripts already parse rides untouched —
/// plus `holder`, the board's own answer (who holds the next step) through
/// the SAME derivation every face speaks. The derivation used to live in
/// the TUI crate, so the dump carried the fields but not the answer: a
/// script had to re-implement the wake/gate/vacuous subtleties and drift.
fn dump_row(w: &Workflow) -> Result<serde_json::Value> {
    let mut v = serde_json::to_value(w)?;
    if let Some(obj) = v.as_object_mut() {
        obj.insert(
            "holder".into(),
            serde_json::json!(crate::workflows::holder(w, &[])),
        );
    }
    Ok(v)
}

#[must_use]
fn wake_receipt_line(gate: bool, no_sources: bool, wake_at: u64) -> String {
    if gate {
        if no_sources {
            // A gated vacuous join parks on the first tick ("no sources —
            // the join is vacuously met"); the deadline never gets a say.
            "  wake: parks now (no sources) — the deadline won't fire it".into()
        } else {
            format!(
                "  wake: parks for approval {} — the gate holds, never fires",
                drover_core::engine::fmt_age_until(wake_at)
            )
        }
    } else {
        format!(
            "  wake: fires anyway {}",
            drover_core::engine::fmt_age_until(wake_at)
        )
    }
}

use drover_core::config::Config;
use drover_core::store::{HandleHit, ResumeTask, Store};
use drover_core::workflow::Workflow;

/// What a short handle (the id8 the journal's `task <id8>` lines and the
/// board/host cards speak) resolved to in the store.
pub(crate) enum HandleResolution {
    /// Nothing (or the token is too short to be a key) — the caller's
    /// existing exact-word honesty applies.
    None,
    /// One row — its full id is the key.
    One(HandleHit),
    /// Several rows share the prefix — the verb refuses, naming them.
    Many(Vec<HandleHit>),
}

/// Resolve a short handle against everything in the store. Fewer than 4
/// chars is not a key: a machine handle cut that short is noise, and the
/// verbs' "no workflow / no events" words are the honest answer for it.
pub(crate) fn resolve_short_handle(store: &Store, tok: &str) -> Result<HandleResolution> {
    if tok.chars().count() < 4 {
        return Ok(HandleResolution::None);
    }
    let hits = store.by_handle_prefix(tok)?;
    Ok(match hits.len() {
        0 => HandleResolution::None,
        1 => HandleResolution::One(hits.into_iter().next().expect("len 1")),
        _ => HandleResolution::Many(hits),
    })
}

/// The honest refusal LINES when a short handle names more than one row:
/// the header names the count and the remedy; each candidate row carries
/// its kind, full id, label and — where the row has one — its STATE (the
/// operator picks the parked workflow / the failed letter without a
/// second command; the verbs answer the next question, wave 1123). The
/// list caps at eight and the cap is honest (`… +N more` says what was
/// withheld). Pure — the pins hold the exact words; `print_handle_refusal`
/// only speaks them.
fn handle_refusal_lines(tok: &str, hits: &[HandleHit]) -> Vec<String> {
    let mut lines = vec![format!(
        "  '{tok}' names {} records — type a longer prefix or pass the full id:",
        hits.len()
    )];
    for h in hits.iter().take(8) {
        let cell = match h.state.as_deref() {
            Some(state) => format!(
                "{} · {}",
                crate::ui::shorten(&h.label, 40),
                crate::ui::shorten(state, 40)
            ),
            None => crate::ui::shorten(&h.label, 40),
        };
        lines.push(format!("    {:<9} {} ({cell})", h.kind, h.id));
    }
    let rest = hits.len().saturating_sub(8);
    if rest > 0 {
        lines.push(format!("    … +{rest} more"));
    }
    lines
}

/// The refusal, spoken: every caller prints the same pinned words.
fn print_handle_refusal(tok: &str, hits: &[HandleHit]) {
    for line in handle_refusal_lines(tok, hits) {
        println!("{line}");
    }
}

/// The send payload: an explicit string is taken as-is EXCEPT `-`, which
/// reads stdin (the README's `git diff | drover send … -`); a MISSING
/// payload reads stdin too. An EMPTY payload is an honest error — an
/// empty envelope would waste the destination agent's run (the wave-68
/// contract, on the CLI side). The stdin legs live only on the process —
/// pinned on the REAL binary (tests/cli_stdin_tests.rs: `-` whole, the
/// absent flag, the empty-stdin refusal, the flag beating the pipe).
fn resolve_send_payload(payload: &Option<String>) -> Result<String> {
    let text = match payload {
        Some(p) if p != "-" => p.clone(),
        // `-` and a MISSING payload both read stdin; the arm binds nothing.
        _ => {
            let mut buf = String::new();
            std::io::stdin()
                .read_to_string(&mut buf)
                .context("read payload from stdin")?;
            buf
        }
    };
    if text.trim().is_empty() {
        bail!("payload is empty — nothing to send (an empty prompt would waste the agent's run)");
    }
    Ok(text)
}

/// Resolve a workflow by id first, then by NAME (the newest match — the
/// same contract `drover log` has). The operator's natural key is the name
/// they typed at arm time; the wave-82 live find: `approve gate82` failed
/// on the name while `log gate82` resolved it — the verbs must agree.
/// Resolve by id first, then by name, then by the SHORT HANDLE (the id8
/// the board cards and the journal speak — wave 814's currency; a task's
/// or a message's id must never open or end a workflow, so only workflow
/// hits count here). The second element is HOW MANY workflows carry that
/// name (0 when resolved by id or handle — those are unique). The newest
/// wins, but a silent choice between same-named runs is the operator's
/// blind spot: the count lets the verbs SAY so. The third element carries
/// an ambiguous handle's candidates — the verb refuses naming them (never
/// silently picking).
/// The `wait --until` state matcher (pure — the pins hold the truth
/// table): the vocabulary is the row's own words, READ BY THE MACHINE
/// ([`drover_core::workflow::WfState::parse`]) — the wave-1359 law's
/// reader half. The parse trims and lowercases, so every machine-legal
/// spelling of an ending matches (`ended:Done` is done): the old
/// exact-byte compare hung `--until done` forever on a machine-done row.
/// The state rides annotated — `needs_human:<reason>` — and the machine
/// keeps the reason, so the EXACT-state words still match it; `done`/
/// `failed`/`cancelled` match their ending; `ended` matches ANY ending.
/// A string the machine cannot parse matches NOTHING: the engine refuses
/// that row (state_of → None → the tick skips it) and the store refuses
/// the write — a script must not read a verdict the machine doesn't speak.
/// The matcher judges the row's PRESENT state only: `--until approved`
/// on a row already fired is a timeout with the honest word (the
/// approval's trail lives in `drover log`), not a retroactive match.
pub(crate) fn wait_matches(state: &str, until: &str) -> bool {
    use drover_core::workflow::{Ending, WfState};
    match WfState::parse(state) {
        Some(WfState::Ended { ending }) => match until {
            "ended" => true,
            "done" => ending == Ending::Done,
            "failed" => ending == Ending::Failed,
            "cancelled" => ending == Ending::Cancelled,
            _ => false,
        },
        Some(WfState::Armed) => until == "armed",
        Some(WfState::NeedsHuman { .. }) => until == "needs_human",
        Some(WfState::Approved) => until == "approved",
        Some(WfState::Fired) => until == "fired",
        Some(WfState::Verifying) => until == "verifying",
        _ => false,
    }
}

/// Is `until` a word the verb speaks? A typo'd `--until needs-human`
/// refuses EARLY with the vocabulary in the words — a machine mouth never
/// silently never-matches (the 1116 class). The vocabulary is the row's
/// OWN words — EVERY state the machine can hold and that lasts long
/// enough to be caught: the live heads (`armed`, `needs_human`,
/// `approved`, `fired`, `verifying`) plus the ending words (`done`,
/// `failed`, `cancelled`) and the any-ending `ended`. (Wave 1361: the
/// vocabulary was missing `approved` and `verifying` — states the
/// machine SPEAKS and HOLDS observably; an approval survives an outage
/// until the wire returns, a verify runs for the whole command. A script
/// waiting for the gate to release had no word for the thing it watched
/// for.)
pub(crate) fn wait_vocabulary_ok(until: &str) -> bool {
    matches!(
        until,
        "armed"
            | "needs_human"
            | "approved"
            | "fired"
            | "verifying"
            | "done"
            | "failed"
            | "cancelled"
            | "ended"
    )
}

pub(crate) fn resolve_wf(
    store: &Store,
    id_or_name: &str,
) -> Result<(
    Option<drover_core::workflow::Workflow>,
    usize,
    Option<Vec<HandleHit>>,
)> {
    if let Some(w) = store.get(id_or_name)? {
        return Ok((Some(w), 0, None));
    }
    let named = store.count_by_name(id_or_name)?;
    if let Some(w) = store.find_by_name(id_or_name)? {
        return Ok((Some(w), named, None));
    }
    let hits = match resolve_short_handle(store, id_or_name)? {
        HandleResolution::None => return Ok((None, 0, None)),
        HandleResolution::One(h) => vec![h],
        HandleResolution::Many(hs) => hs,
    };
    let (id, ambiguous) = resolve_kind(hits, "workflow");
    match (id, ambiguous) {
        (Some(id), _) => Ok((store.get(&id)?, 0, None)),
        (None, Some(hits)) => Ok((None, 0, Some(hits))),
        (None, None) => Ok((None, 0, None)),
    }
}

/// The verb-domain filter over raw handle hits: exactly ONE hit of the/// verb's kind resolves (its full id is the key); several refuse with the
/// whole candidate list (never a silent pick); foreign kinds never leak
/// through — a workflow's or a task's handle must not approve (815), and
/// neither may open or read a letter (817). Pure, so the pin crafts hits.
fn resolve_kind(
    hits: Vec<HandleHit>,
    kind: &'static str,
) -> (Option<String>, Option<Vec<HandleHit>>) {
    let mut own: Vec<HandleHit> = hits.into_iter().filter(|h| h.kind == kind).collect();
    match own.len() {
        0 => (None, None),
        1 => (Some(own.pop().expect("len 1").id), None),
        _ => (None, Some(own)),
    }
}

/// Resolve a MESSAGE by full id first, then by the SHORT HANDLE (the same
/// currency every human surface speaks). Only message-kind hits count.
/// The second element carries an ambiguous handle's candidates — the verb
/// refuses naming them (never a silent pick). Found live (wave 817): the
/// id8 the `drover log` verb accepted was a dead key one verb over.
pub(crate) fn resolve_envelope(
    store: &Store,
    tok: &str,
) -> Result<(Option<String>, Option<Vec<HandleHit>>)> {
    if store.envelopes()?.iter().any(|e| e.id == tok) {
        return Ok((Some(tok.to_string()), None));
    }
    let hits = match resolve_short_handle(store, tok)? {
        HandleResolution::None => return Ok((None, None)),
        HandleResolution::One(h) => vec![h],
        HandleResolution::Many(hs) => hs,
    };
    Ok(resolve_kind(hits, "message"))
}

/// What the `drover inbox` row's tail says: the reply when it exists (the
/// agent's answer), else — for a QUEUED letter — its delivery note (the
/// engine's newest why: "delivery retry: …"), or — for a DELIVERED letter
/// — its answer note (the wave-968 silence: "the answer did not come from
/// … — still waiting"), else the bare state word.
/// The tail is the quick-scan truth; a stuck `queued` with no why reads
/// the same as a fresh one, and that is exactly what must not happen —
/// and since 968, a silently-waiting `delivered` must not either.
fn inbox_tail(e: &drover_core::envelope::Envelope) -> String {
    e.reply
        .clone()
        .or_else(|| e.delivery_note.clone())
        .unwrap_or_else(|| {
            // A FRESH letter has no why yet — the quick-scan tail previews
            // the payload's head (the UI row's contract). The bare state
            // word used to ride here; the verdict owns its own cell now,
            // so the fallback only said the state twice while hiding what
            // the letter even says.
            e.payload.lines().next().unwrap_or_default().to_string()
        })
}

/// One `drover inbox` list row — a GRID: every cell holds its columns on
/// any input (the 812 family contract; the 817 row carried pad-only
/// topic/host cells and an unbounded age — a long topic or a letter
/// aged 100 days pushed every later column off its layout). The id cell
/// speaks the id8 HANDLE (the 811/814/815 currency: journal, cards,
/// verbs — a 36-char uuid here was the envelope family's survivor, found
/// live), the VERDICT cell speaks the state class (the UI row leads with
/// its mark ◐/→/✓/✗ — the scripting surface had no verdict at all: a
/// replied letter read like a failure why unless you divined the tail),
/// the topic and the destination ride `shorten` (9+`…` = 10, 13+`…`
/// = 14 — multibyte-safe, the 738 lesson), the age word saturates
/// (`99d+`, `fmt_age`), and the tail's one-line truth. The tail is a
/// quick-scan surface: the reply's ANSI styling is garbage here (the
/// wave-720 live find: raw `[91m[1m` rode the print), newlines would tear
/// the one-row table, and the truncation marker rides the line — `…`, not
/// `truncate`'s newline-marked suffix. The verbatim reply is
/// `drover inbox --full <id>`'s job.
fn inbox_row(e: &drover_core::envelope::Envelope, now: u64) -> String {
    let age = drover_core::engine::fmt_age(now.saturating_sub(e.created_at));
    let raw = inbox_tail(e);
    let tail = crate::ui::shorten(
        &crate::workflows::note_oneline(&drover_core::workflow::strip_ansi(&raw)),
        60,
    );
    format!(
        "{:<9} {:<10} {:<10} → {:<14} {:>7}  {}",
        drover_core::engine::short_id(&e.id),
        crate::ui::shorten(&e.state, 9),
        crate::ui::shorten(&e.topic, 9),
        crate::ui::shorten(&e.to_agent, 13),
        age,
        tail
    )
}

/// The `--full` dump's lines — the UI detail's contract on the scripting
/// surface: the state line speaks the CAUSE in words beside the machine
/// class (the bare `failed` rendered a withdrawal as a plain failure —
/// the 1105 form, its last surface), the engine's newest why rides its
/// own line (the 742 word — a stuck letter's "delivery retry: …" — was
/// invisible here), and a withdrawal gets NO reply section (a stop is
/// not an answer). The payload and the reply stay VERBATIM: this is the
/// machine's mouth, what a pipe consumes — stripping here would lie to
/// the consumer about the bytes.
fn inbox_full_lines(e: &drover_core::envelope::Envelope) -> Vec<String> {
    let mut out = vec![
        format!("message {}  topic {}  → {}", e.id, e.topic, e.to_agent),
        format!(
            "from {}  state {} — {}  queued {}",
            e.from,
            e.state,
            crate::inbox::state_words(e),
            drover_core::engine::fmt_age(drover_core::now_ms().saturating_sub(e.created_at))
        ),
    ];
    if let Some(note) = e.delivery_note.as_deref() {
        if !note.is_empty() {
            out.push(format!("note {note}"));
        }
    }
    out.push("--- payload ---".into());
    out.push(e.payload.clone());
    out.push("--- end ---".into());
    if !e.is_withdrawn() {
        if let Some(r) = &e.reply {
            out.push("--- reply ---".into());
            out.push(r.clone());
            out.push("--- end ---".into());
        }
    }
    out
}

/// The human slot of `drover log`'s header for a message — the word the
/// operator knows. The topic (the queue line says it); an EMPTY topic is
/// legal since wave 723 (the routing tag) and falls to the destination.
/// The full uuid already sits in the machine slot (`== {reference} ==`);
/// repeating it as the "name" said nothing twice.
fn message_owner_name(e: &drover_core::envelope::Envelope) -> String {
    match e.topic.is_empty() {
        true => format!("message → {}", e.to_agent),
        false => format!("message '{}'", e.topic),
    }
}

/// The ambiguity note (the 909-names contract's saying leg): when a name
/// matched more than one run the verb SAYS so — the count, the honest
/// "the newest chosen", the way out. None (silence) when there is no
/// choice: an unambiguous name or an id match makes no noise. Pure — the
/// pins hold the exact words; approve/cancel/log all ride this one fn
/// (log's inline copy was a second mouth, merged in the 1003 sweep).
fn ambiguity_note(id_or_name: &str, named: usize) -> Option<String> {
    (named > 1).then(|| {
        format!("  ({named} workflows named '{id_or_name}' — the newest chosen; pass the id to disambiguate)")
    })
}

/// The shared shape of the verbs' hand-leading sibling lines: the name
/// the operator typed matched several runs, the newest cannot serve (or
/// has served and left kin behind), and the SAME-NAME siblings that
/// matter get one line each (cap 3, the withheld count honest). The
/// store knows; the words say so — who holds the next step is the
/// board's own question, answered on the scripting surface too (the
/// 1116 family's words half, wave 1123). Pure — the pins hold the
/// exact words; the verbs only speak them.
fn sibling_lines(
    all: &[Workflow],
    chosen: &Workflow,
    pick: impl Fn(&Workflow) -> bool,
    line: impl Fn(&Workflow) -> String,
    more_word: &str,
) -> Vec<String> {
    let picked: Vec<&Workflow> = all
        .iter()
        .filter(|w| w.id != chosen.id && w.name == chosen.name && pick(w))
        .collect();
    let mut lines: Vec<String> = picked.iter().take(3).map(|w| line(w)).collect();
    let rest = picked.len().saturating_sub(3);
    if rest > 0 {
        lines.push(format!("  … +{rest} more {more_word}"));
    }
    lines
}

/// approve's hand-leading lines: the sibling that still holds a gate —
/// its id8, its park words, the release remedy on the same line. Spoken
/// after the refusal ("is not parked at a gate") AND after the success
/// receipt (the name's OTHER gate still waits — an approve loop must
/// see it).
fn parked_sibling_lines(all: &[Workflow], chosen: &Workflow) -> Vec<String> {
    sibling_lines(
        all,
        chosen,
        Workflow::is_needs_human,
        |w| {
            let handle = drover_core::engine::short_id(&w.id);
            format!(
                "  its sibling {handle} holds one: {} — release it: drover approve {handle}",
                crate::ui::shorten(&w.state, 48)
            )
        },
        "parked siblings",
    )
}

/// cancel's hand-leading lines: the sibling the name still holds OPEN —
/// the idempotent no-op ("was already ended", rc 0 like `mkdir -p`)
/// would let a cleanup script believe the whole name is dead while a
/// same-name run keeps going; the fresh end speaks it too. "Open" is
/// the MACHINE's word ([`Workflow::is_active`], the 1359 law's reader
/// half): every machine-legal spelling of an ending counts as closed
/// (the head trim included), and a row the machine cannot parse is
/// neither open nor closed — no verdict is advised for it.
fn open_sibling_lines(all: &[Workflow], chosen: &Workflow) -> Vec<String> {
    sibling_lines(
        all,
        chosen,
        Workflow::is_active,
        |w| {
            let handle = drover_core::engine::short_id(&w.id);
            format!(
                "  its sibling {handle} is still open: {} — end it: drover cancel {handle}",
                crate::ui::shorten(&w.state, 48)
            )
        },
        "open siblings",
    )
}

/// The machine half of a CLI verb's honesty: the words speak to the
/// operator, the verdict speaks to the script. `Done` = the asked state
/// holds (including honest empties — "no workflows" — and the idempotent
/// cancel on an already-ended row: like `mkdir -p`, the goal is already
/// met and a cleanup script must not die on the race). `Refused` = the
/// verb's words said no and NOTHING happened — a missing workflow, an
/// ambiguous name, an approve with no gate to release, a reference with
/// no recorded evidence. Hard input/IO errors stay `Err` (exit 1, the
/// anyhow path); clap's usage errors exit 2; a refusal exits
/// [`EXIT_REFUSED`] so a script can tell the three apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CliOutcome {
    Done,
    Refused,
}

/// The exit code a [`CliOutcome::Refused`] verb rides.
pub(crate) const EXIT_REFUSED: i32 = 3;

/// The `drover log` header — the run's identity AND where it stands now.
/// The evidence face is where every arm/send receipt sends the operator
/// ("evidence: drover log {handle}"), and after reading the trail the
/// board's own question — who holds the next step — used to need a second
/// verb: the header said the uuid and the name, the state had to be
/// re-derived from the events. It rides the SAME `holder` derivation the
/// board and `drover list` speak (the 1127 law: one derivation, the faces
/// cannot drift; the empty roster is the store-only surface's truth — the
/// dst name rides as typed, the relay names the miss live). A reference
/// that is not a workflow (a letter, a resumed task) keeps the bare
/// header — their states speak on their own faces (`inbox --full`, the
/// transcript). Pure — the pins hold the exact words; the verb speaks
/// them through this one mouth.
fn log_header(reference: &str, wf: Option<&Workflow>, fallback_name: &str) -> String {
    match wf {
        Some(wf) => format!(
            "== {reference} ({}) — {} → {} ==",
            wf.name,
            wf.state,
            crate::workflows::holder(wf, &[])
        ),
        None => format!("== {reference} ({fallback_name}) =="),
    }
}

/// The header's workflow row for a `drover log` reference: the direct
/// workflow hit first (the id/name currency), then the fired-task bridge —
/// the OWNER's row, so the header answers where the run stands on EVERY
/// currency the journal and the board cards sell (the 1127 law: the trail
/// and its header cannot disagree about whose story it is). Letters and
/// resumed dialog's tasks return None — the bare header stands; their
/// states speak on their own faces (`inbox --full`, the live header).
fn header_wf_row(store: &Store, reference: &str, direct: Option<Workflow>) -> Option<Workflow> {
    direct.or_else(|| store.workflow_by_any_fired_task(reference).ok().flatten())
}

/// Store-only subcommands: no relay connection needed. (`config_dir` is used
/// only by the console path — kept in the signature for symmetry.)
pub(crate) async fn manage(
    cfg: &Config,
    store: &Store,
    cmd: &Cmd,
    _config_dir: Option<&std::path::Path>,
) -> Result<CliOutcome> {
    // The store border (the wave-1306 law): a CLI verb on a MEMORY store
    // is a placebo — the process dies at the end of the verb and takes the
    // "armed" row with it (`arm` used to answer "armed workflow …" rc 0
    // while the next process's `list` had never heard of it). Every verb
    // refuses with the word; the console keeps the memory fallback (its
    // session lives on) and speaks it in F4.
    if let Some(reason) = store.memory_reason() {
        eprintln!(
            "store unusable — the verb refuses: {reason}\n  (nothing persists in a memory store; \
             fix the path --db names, then retry)"
        );
        return Ok(CliOutcome::Refused);
    }
    match cmd {
        Cmd::Arm {
            name,
            sources,
            join,
            dst,
            prompt,
            verify_on,
            verify,
            max_iter,
            gate,
            wake_in,
            from_file,
        } => {
            let mut wf = if let Some(path) = from_file {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("read {}", path.display()))?;
                drover_core::declare::Declared::from_toml(&text)
                    .with_context(|| format!("parse {}", path.display()))?
                    .into_workflow()?
            } else {
                Workflow {
                    id: String::new(), // filled below
                    name: String::new(),
                    sources: Vec::new(),
                    join: drover_core::Join::All,
                    dst_agent: String::new(),
                    prompt: String::new(),
                    verify: None,
                    max_iterations: 1,
                    require_gate: false,
                    state: "armed".into(),
                    iterations: 0,
                    fired_task: None,
                    note: None,
                    created_at: 0,
                    state_changed_at: 0,
                    wake_at: None,
                    fired_task_status: None,
                }
            };
            // Only the flags the operator PASSED override the file; absent
            // flags keep its values (a bare `--from-file f.toml` arms
            // exactly what the file declares — the AGENTS.md verb). The
            // spine still refuses at the border: a file without
            // name/dst/prompt is refused like a bare arm.
            wf.id = uuid::Uuid::new_v4().to_string();
            if let Some(v) = name.clone() {
                wf.name = v;
            }
            if !sources.is_empty() {
                wf.sources = drover_core::store::parse_sources(sources)?;
            }
            if let Some(j) = join.clone() {
                wf.join = drover_core::Join::parse(&j)
                    .ok_or_else(|| anyhow::anyhow!("--join expects all|any"))?;
            }
            if let Some(v) = dst.clone() {
                wf.dst_agent = v;
            }
            if let Some(v) = prompt.clone() {
                wf.prompt = v;
            }
            if let Some(v) = verify {
                wf.verify = Some(drover_core::VerifyStep {
                    agent: verify_on.clone().unwrap_or_else(|| wf.dst_agent.clone()),
                    command: v.clone(),
                });
            } else if verify_on.is_some() {
                anyhow::bail!("--verify-on without --verify — drop it or add --verify");
            }
            if let Some(m) = max_iter {
                // The budget is ≥ 1 everywhere (the form refuses 0 with
                // words, and now so does the CLI): the old silent
                // `.max(1)` armed a different workflow than the one the
                // operator asked for — the 1116 class, a lie to scripts.
                if *m == 0 {
                    anyhow::bail!("--max-iter expects a number ≥ 1 (omit it for a single pass)");
                }
                wf.max_iterations = *m;
            }
            if let Some(g) = gate {
                wf.require_gate = *g;
            }
            let now = drover_core::now_ms();
            wf.created_at = now;
            wf.state_changed_at = now;
            wf.state = "armed".into();
            if let Some(s) = wake_in {
                wf.wake_at = Some(drover_core::workflow::wake_deadline(now, *s));
            }

            let id = wf.id.clone();
            store.insert(&wf).context("arm workflow")?;
            println!("armed workflow {id}");
            // The name-ambiguity snapshot (wave 1418, the 1416 class): the
            // natural RE-ARM carries the same name — the receipt says so
            // when older rows ride it, or the first verb-by-name greets
            // the operator with "2 workflows named" as news. The 909
            // contract's saying leg (approve/cancel/log) reaches the arm
            // door; twins stay legal, the newest serves.
            let named = store
                .list()
                .map(|rows| rows.iter().filter(|w| w.name == wf.name).count())
                .unwrap_or(1);
            if let Some(note) = ambiguity_note(&wf.name, named) {
                println!("{note}");
            }
            println!(
                "  join {} over {} {} → {}",
                wf.join.as_str(),
                wf.sources.len(),
                drover_core::workflow::plural(wf.sources.len(), "source", "sources"),
                wf.dst_agent
            );
            if let Some(t) = wf.wake_at {
                println!(
                    "{}",
                    wake_receipt_line(wf.require_gate, wf.sources.is_empty(), t)
                );
            }
            // The hints speak the SHORT HANDLE (the id8 currency the board
            // cards and the journal use — wave 814): the verbs resolve it,
            // and 8 chars beat 36 for a gate release typed from a phone.
            // The full id stays on the machine line above and `drover
            // list` — the disambiguator of last resort.
            let handle = drover_core::engine::short_id(&id);
            if wf.require_gate {
                println!("  gated: run `drover approve {handle}` when the board shows NEEDS YOU");
            }
            println!("  watch: drover list  ·  evidence: drover log {handle}");
            Ok(CliOutcome::Done)
        }
        Cmd::Send {
            to,
            topic,
            payload,
            from,
        } => {
            let payload = resolve_send_payload(payload)?;
            let from = from.clone().unwrap_or_else(|| cfg.id.clone());
            let env = store.queue_envelope(to, topic, &payload, &from)?;
            // The hint speaks the handle and names the exact keys (the arm
            // hints' chain): the full uuid printed here used to be the only
            // word, and `inbox --full` took full ids only — the operator had
            // to copy 36 chars to read their own letter back.
            let handle = drover_core::engine::short_id(&env.id);
            println!("queued message {handle} → {to} (topic '{topic}')");
            println!("  a running drover delivers it on its next tick");
            println!("  watch: drover inbox --full {handle}  ·  evidence: drover log {handle}");
            Ok(CliOutcome::Done)
        }
        Cmd::Inbox { full } => {
            if let Some(id) = full {
                let (reference, ambiguous) = resolve_envelope(store, id)?;
                if let Some(hits) = ambiguous {
                    print_handle_refusal(id, &hits);
                    return Ok(CliOutcome::Refused);
                }
                let all = store.envelopes()?;
                let Some(env) = all.iter().find(|e| Some(&e.id) == reference.as_ref()) else {
                    // The family words (approve/cancel's shape) on stdout —
                    // the machine half rides the Refused verdict, the bail
                    // used to move the words to stderr and exit 1 while its
                    // siblings refused with 0: one contract now.
                    println!("no envelope '{id}' (drover inbox to see what exists)");
                    return Ok(CliOutcome::Refused);
                };
                println!("{}", inbox_full_lines(env).join("\n"));
                return Ok(CliOutcome::Done);
            }
            let all = store.envelopes()?;
            if all.is_empty() {
                println!("no messages (drover send --to <agent> --topic <t> --payload '…')");
                return Ok(CliOutcome::Done);
            }
            for e in all {
                println!("{}", inbox_row(&e, drover_core::now_ms()));
            }
            Ok(CliOutcome::Done)
        }
        Cmd::Log { id } => {
            // Workflow id, workflow name, envelope id — plus the SHORT
            // HANDLE (id8) the journal's `task <id8>` lines and the board
            // cards speak: one unique match resolves, several refuse
            // naming the rows, none falls through to the raw reference
            // (the full task/envelope id path, unchanged).
            let mut named_count = 0usize;
            let mut ambiguous: Option<Vec<HandleHit>> = None;
            let reference = if store.get(id)?.is_some() {
                id.clone()
            } else {
                named_count = store.count_by_name(id)?;
                match store.find_by_name(id)? {
                    Some(wf) => wf.id,
                    None => match resolve_short_handle(store, id)? {
                        HandleResolution::One(hit) => hit.id,
                        HandleResolution::Many(hits) => {
                            ambiguous = Some(hits);
                            id.clone()
                        }
                        HandleResolution::None => id.clone(), // envelope ids live in the same journal
                    },
                }
            };
            if let Some(note) = ambiguity_note(id, named_count) {
                println!("{note}");
            }
            if let Some(hits) = ambiguous {
                print_handle_refusal(id, &hits);
                return Ok(CliOutcome::Refused);
            }
            let events = store.events_for(&reference)?;
            let wf_row = header_wf_row(store, &reference, store.get(&reference)?);
            // The task row ONCE — the header's human words and the
            // live-task leg below both speak from it.
            let task = store.resume_task_by_task_id(&reference).ok().flatten();
            let wf_name = wf_row
                .clone()
                .map(|w| w.name)
                .or_else(|| task.as_ref().map(task_reference_name))
                .or_else(|| {
                    store
                        .envelopes()
                        .ok()
                        .and_then(|e| e.into_iter().find(|e| e.id == reference))
                        .map(|e| message_owner_name(&e))
                })
                .or_else(|| {
                    // The reference is a LETTER's dispatched task: its
                    // story is the envelope's (events_for bridges the
                    // same way — the handle the delivery line prints
                    // opens its evidence).
                    store
                        .envelope_by_task_id(&reference)
                        .ok()
                        .flatten()
                        .map(|e| message_owner_name(&e))
                })
                .or_else(|| {
                    // A fired task reads its owner's name (the handle and
                    // the full id resolve to the task; the story is the
                    // workflow's).
                    store
                        .workflow_by_fired_task(&reference)
                        .ok()
                        .flatten()
                        .map(|w| w.name)
                })
                .or_else(|| {
                    // A SUPERSEDED fired task (the book, wave 826): the
                    // column moved to the re-fired id — the name still
                    // comes, or the header printed empty parentheses.
                    store.fired_task_owner_name(&reference).ok().flatten()
                })
                .unwrap_or_default();
            if events.is_empty() {
                // A real run always carries at least its `armed` event — no
                // events means the reference matched nothing. ONE row is
                // the exception: a LIVE resume task records nothing until
                // its end (the only task event is `resume-ended`), and the
                // old refusal told a script the reference matched nothing
                // while the task was alive — the 1022 hang was diagnosed
                // against exactly this lie. The header (state-bearing)
                // answers where the run stands; the refusal stays for a
                // reference that truly matched nothing.
                if task.is_some() {
                    println!("{}", log_header(&reference, None, &wf_name));
                    return Ok(CliOutcome::Done);
                }
                // The words say it; the verdict makes a script see it too.
                println!("no events recorded for {id}");
                return Ok(CliOutcome::Refused);
            }
            println!("{}", log_header(&reference, wf_row.as_ref(), &wf_name));
            for e in events {
                println!(
                    "{}  {:<10} {}",
                    age_stamp(e.at),
                    e.kind,
                    drover_core::workflow::truncate(&e.detail, 400)
                );
            }
            Ok(CliOutcome::Done)
        }
        Cmd::List => {
            let all = store.list()?;
            if all.is_empty() {
                println!("no workflows (arm one: drover arm --name … --dst … --prompt …)");
                return Ok(CliOutcome::Done);
            }
            for w in all {
                println!("{}", list_row(&w));
            }
            Ok(CliOutcome::Done)
        }
        Cmd::Tasks => {
            let all = store.all_resume_tasks()?;
            if all.is_empty() {
                println!(
                    "no resumed tasks (a dialog resume lands here; the F3 journal speaks them)"
                );
                return Ok(CliOutcome::Done);
            }
            for t in all {
                println!("{}", tasks_row(&t));
            }
            Ok(CliOutcome::Done)
        }
        Cmd::Approve { id } => {
            let (wf, named, ambiguous) = resolve_wf(store, id)?;
            let Some(wf) = wf else {
                match ambiguous {
                    Some(hits) => print_handle_refusal(id, &hits),
                    None => println!("no workflow '{id}' (drover list to see what exists)"),
                }
                return Ok(CliOutcome::Refused);
            };
            if let Some(note) = ambiguity_note(id, named) {
                println!("{note}");
            }
            let released = store.approve(&wf.id)?;
            if released {
                println!(
                    "approved {} ({}): the engine dispatches on its next tick",
                    wf.id, wf.name
                );
            } else {
                println!("{} ({}) is not parked at a gate", wf.id, wf.name);
                // The gate was NOT released — nothing happened. A script
                // waiting for the dispatch must see the refusal, not
                // mistake it for success.
            }
            // The name family's remaining gates: the operator asked for a
            // NAME and the name may hold more than one run — whether this
            // release worked or refused, the sibling that still holds a
            // gate gets its line (who holds the next step, on the
            // scripting surface; the ambiguity note already announced the
            // family).
            if named > 1 {
                let all = store.by_name_all(&wf.name)?;
                for line in parked_sibling_lines(&all, &wf) {
                    println!("{line}");
                }
            }
            if released {
                Ok(CliOutcome::Done)
            } else {
                Ok(CliOutcome::Refused)
            }
        }
        Cmd::Cancel { id } => {
            let (wf, named, ambiguous) = resolve_wf(store, id)?;
            let Some(wf) = wf else {
                match ambiguous {
                    Some(hits) => print_handle_refusal(id, &hits),
                    None => println!("no workflow '{id}' (drover list to see what exists)"),
                }
                return Ok(CliOutcome::Refused);
            };
            if let Some(note) = ambiguity_note(id, named) {
                println!("{note}");
            }
            let ended_now = store.cancel(&wf.id)?;
            if ended_now {
                println!("cancelled {} ({})", wf.id, wf.name);
            } else {
                // Already ended: the asked state already holds (the words
                // still say it) — idempotent success, like `mkdir -p`. A
                // cleanup script racing a second canceler must not die on
                // `set -e`; an ending is never rewritten (wave 884).
                println!("{} ({}) was already ended", wf.id, wf.name);
            }
            // The name family's still-open runs: a cancel by NAME ends one
            // row — the receipt (fresh end OR idempotent no-op) names what
            // the name still holds open, so neither the operator nor the
            // cleanup script believes the whole name is dead while a
            // same-name run keeps going.
            if named > 1 {
                let all = store.by_name_all(&wf.name)?;
                for line in open_sibling_lines(&all, &wf) {
                    println!("{line}");
                }
            }
            Ok(CliOutcome::Done)
        }
        Cmd::Wait { id, until, timeout } => {
            // The state vocabulary is the row's own words; an unknown word
            // refuses EARLY (the verb speaks the vocabulary — the 1116
            // class: a machine mouth never guesses).
            if !wait_vocabulary_ok(until) {
                println!(
                    "unknown --until '{until}' — the words are: armed, needs_human, approved, fired, verifying, done, failed, cancelled, ended"
                );
                return Ok(CliOutcome::Refused);
            }
            let (wf, named, ambiguous) = resolve_wf(store, id)?;
            let Some(wf) = wf else {
                match ambiguous {
                    Some(hits) => print_handle_refusal(id, &hits),
                    None => println!("no workflow '{id}' (drover list to see what exists)"),
                }
                return Ok(CliOutcome::Refused);
            };
            if let Some(note) = ambiguity_note(id, named) {
                println!("{note}");
            }
            // Immediate match on the first read: a script racing an
            // already-there state must not hang on it (mkdir -p style —
            // the asking state already holds, the same family decision as
            // the already-ended cancel's 0).
            if wait_matches(&wf.state, until) {
                println!("{} ({}) is {} — no wait needed", wf.id, wf.name, wf.state);
                return Ok(CliOutcome::Done);
            }
            let started = std::time::Instant::now();
            let deadline = if *timeout == 0 {
                None
            } else {
                Some(started + std::time::Duration::from_secs(*timeout))
            };
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                let fresh = store.get(&wf.id)?.unwrap_or(wf.clone());
                if let Some(d) = deadline {
                    if std::time::Instant::now() >= d {
                        println!(
                            "timed out after {}s — {} ({}) still {}",
                            started.elapsed().as_secs(),
                            fresh.id,
                            fresh.name,
                            fresh.state
                        );
                        return Ok(CliOutcome::Refused);
                    }
                }
                if wait_matches(&fresh.state, until) {
                    println!(
                        "waited {}s — {} ({}) is {}",
                        started.elapsed().as_secs(),
                        fresh.id,
                        fresh.name,
                        fresh.state
                    );
                    return Ok(CliOutcome::Done);
                }
            }
        }
        Cmd::Dump => {
            let all = store.list()?;
            let rows: Result<Vec<serde_json::Value>> = all.iter().map(dump_row).collect();
            println!("{}", serde_json::to_string_pretty(&rows?)?);
            Ok(CliOutcome::Done)
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::age_stamp;
    use super::age_stamp_in;
    use super::ambiguity_note;
    use super::dump_row;
    use super::handle_refusal_lines;
    use super::header_wf_row;
    use super::inbox_full_lines;
    use super::inbox_row;
    use super::inbox_tail;
    use super::list_row;
    use super::log_header;
    use super::manage;
    use super::message_owner_name;
    use super::open_sibling_lines;
    use super::parked_sibling_lines;
    use super::resolve_envelope;
    use super::resolve_kind;
    use super::resolve_wf;
    use super::task_reference_name;
    use super::tasks_row;
    use super::wait_matches;
    use super::wait_vocabulary_ok;
    use super::wake_receipt_line;
    use super::CliOutcome;
    use crate::{Cmd, Config};
    use drover_core::store::{HandleHit, ResumeTask, Store};
    use drover_core::workflow::Workflow;

    #[test]
    fn the_wake_receipt_speaks_the_deadlines_real_hand_per_shape() {
        // Wave 1026, the 884-family: one word ("fires anyway") ran on
        // every armed-with-wake receipt, while the engine's hand differs
        // by shape — a gated arm PARKS at the deadline (the invariant:
        // it escapes the join, never the human; the journal says "the
        // gate holds", proven live in wave 1025), and a gated vacuous
        // join parks on the first tick with the deadline inert.
        let t = drover_core::now_ms() + 11_000;
        // Gated + sources: parks for approval, never fires.
        let line = wake_receipt_line(true, false, t);
        assert!(line.contains("parks for approval"), "{line}");
        assert!(line.contains("the gate holds"), "{line}");
        assert!(!line.contains("fires anyway"), "{line}");
        assert!(line.contains("in "), "{line}");
        // Gated + no sources: parks now; the deadline is inert.
        let line = wake_receipt_line(true, true, t);
        assert!(line.contains("parks now"), "{line}");
        assert!(line.contains("the deadline won't fire it"), "{line}");
        // Ungated: the fire word stays — a pure timer or a woken fire
        // is exactly what happens (830's live leg, 1025's timeout rows).
        let line = wake_receipt_line(false, false, t);
        assert!(line.contains("fires anyway"), "{line}");
        assert!(line.contains("in "), "{line}");
    }

    #[test]
    fn list_row_stays_tabular_on_a_parked_state_and_a_long_name() {
        // The wave-716 live shape: a PARKED workflow's state is the whole
        // park reason — one raw print pushed every later column off its
        // layout. The row keeps one line, the layout lands ` iters ` after
        // the clipped state, the long name clips, short names stay verbatim.
        let mut w = Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e399".into(),
            name: "a-very-long-operator-workflow-name".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "reply ok".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met: approve to dispatch".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let row = list_row(&w);
        assert!(!row.contains('\n'), "one line: {row}");
        let state_pos = row
            .find("needs_human:no sources …")
            .expect("clipped state head");
        let iters_pos = row.find(" iters 0/1 dst ").expect("layout intact");
        assert!(
            state_pos < iters_pos,
            "the clipped state sits in its column: {row}"
        );
        assert!(row.contains("a-very-long-o…"), "the long name clips: {row}");
        assert_eq!(
            row.split(" iters ").count(),
            2,
            "exactly one iters column — the state did not spill: {row}"
        );
        // A short name and a short state ride verbatim.
        w.name = "w716".into();
        w.state = "ended:failed".into();
        let row = list_row(&w);
        assert!(row.contains(" w716 "), "short name verbatim: {row}");
        assert!(
            row.contains(" ended:failed "),
            "short state verbatim: {row}"
        );
    }

    #[test]
    fn list_row_keeps_the_715_note_collapse() {
        let w = Workflow {
            id: "d-2".into(),
            name: "w715".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "reply ok".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "ended:failed".into(),
            iterations: 1,
            fired_task: Some("t-1".into()),
            note: Some("follow-up failed: \nError: quota".into()),
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let row = list_row(&w);
        assert!(!row.contains('\n'), "the note rides one line: {row}");
        assert!(
            row.contains("note follow-up failed: Error: quota"),
            "collapsed note inline: {row}"
        );
    }

    /// The time cell (compozy row-meta parity, the 1127 law — the SAME
    /// derivation the board row paints): `drover list` is the no-UI
    /// diagnostic surface (the §7 debug protocol), and it answers the
    /// same question the row does — how long has THIS state held. A
    /// factless row (state_changed_at == 0) keeps the fired cell's
    /// honest `-`; the grid holds its columns either way (the 812 lesson).
    #[test]
    fn the_list_row_speaks_how_long_the_state_has_held() {
        let mut w = Workflow {
            id: "d-age".into(),
            name: "w-age".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "reply ok".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "needs_human".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: drover_core::now_ms() - 180_000,
            wake_at: None,
            fired_task_status: None,
        };
        let row = list_row(&w);
        assert!(!row.contains('\n'), "one line: {row}");
        assert!(row.contains("age 3m "), "the age cell rides: {row}");

        w.state_changed_at = 0; // a store row older than the field
        let row = list_row(&w);
        assert!(row.contains("age - "), "no fake age, the grid holds: {row}");
    }

    #[test]
    fn the_list_row_speaks_the_handle_currency_not_uuids() {
        // Wave 1028, the 811/814/815 currency: the inbox row buried its
        // 36-char-uuid survivor ("found live") — the workflow list row was
        // the same survivor class. Its id cell carried the workflow's full
        // uuid and its fired cell the fired task's, while the machine's
        // quick-scan currency everywhere else (journal lines, board cards,
        // inbox rows) is the 8-char handle. `drover list` is a quick-scan
        // surface; the full uuids stay where the contracts live — `dump`
        // (the scripts' JSON) and `drover log`, which resolves the handle.
        let w = Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e399".into(),
            name: "w1028".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "reply ok".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 1,
            fired_task: Some("6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7".into()),
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let row = list_row(&w);
        assert!(
            row.contains("6c85dafb ") || row.contains(" 6c85dafb"),
            "the workflow's own handle leads the row: {row}"
        );
        assert!(
            row.contains("fired 6ed42fbf "),
            "the fired task speaks its handle: {row}"
        );
        assert!(
            !row.contains("6c85dafb-f2f1"),
            "no full workflow uuid in the quick scan: {row}"
        );
        assert!(
            !row.contains("6ed42fbf-b4d6"),
            "no full task uuid in the quick scan: {row}"
        );
        // A taskless workflow keeps the honest `-` in the fired cell.
        let mut idle = w.clone();
        idle.fired_task = None;
        let row = list_row(&idle);
        assert!(row.contains("fired - "), "no task, no invention: {row}");
    }

    /// The step cell (the 1127 parity): the board's core question — who
    /// holds the next step — rides `drover list` too, through the SAME
    /// `holder` derivation the board paints (one fn, no drift). Every
    /// lane answers in the board's own words; the store-only surface
    /// carries no roster, so the dst name rides as typed.
    #[test]
    fn the_list_row_answers_whom_the_step_holds() {
        let mk = |state: &str| Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e399".into(),
            name: "w1127".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "reply ok".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        // The parked gate: the human holds the step.
        let row = list_row(&mk(
            "needs_human:no sources — the join is vacuously met: approve to dispatch",
        ));
        assert!(row.contains("→ you"), "a parked gate answers you: {row}");
        // The waiting join: the sources hold it.
        let mut waiting = mk("armed");
        waiting.sources = vec![drover_core::workflow::SourceRef {
            agent: "local".into(),
            task: "t-1".into(),
        }];
        let row = list_row(&waiting);
        assert!(
            row.contains("→ sources"),
            "a pending join answers sources: {row}"
        );
        // The pure timer: an ungated arm with a future deadline.
        let mut timed = mk("armed");
        timed.wake_at = Some(drover_core::now_ms() + 3_600_000);
        let row = list_row(&timed);
        assert!(
            row.contains("→ wake"),
            "a pending deadline answers wake: {row}"
        );
        // The lanes after the fire: dst, verify, the ending.
        let row = list_row(&mk("fired"));
        assert!(row.contains("→ local"), "fired answers its dst: {row}");
        let row = list_row(&mk("verifying"));
        assert!(row.contains("→ verify"), "verifying answers verify: {row}");
        let row = list_row(&mk("ended:done"));
        assert!(row.contains("→ done"), "an ending answers itself: {row}");
    }

    /// The CLI send's payload honesty (the wave-68 contract on the CLI
    /// side): an empty explicit payload errors and queues NOTHING — the
    /// console form's refusal, mirrored for scripts.
    #[test]
    fn cli_send_refuses_an_empty_payload() {
        let dir = std::env::temp_dir().join(format!("drover-sendempty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("send.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("send.db"),
        };
        let cmd = Cmd::Send {
            to: "ghost".into(),
            topic: "t".into(),
            payload: Some("   ".into()),
            from: None,
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let res = rt.block_on(manage(&cfg, &store, &cmd, None));
        assert!(res.is_err(), "the blank payload must error, not queue");
        assert!(
            store.envelopes().unwrap().is_empty(),
            "nothing queued on an empty payload"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A declare file for the from-file arm pins. `gate = true` + one
    /// source + a wake: every overridable row is set, so both halves of
    /// the contract (file survives, passed flags win) are assertable.
    fn from_file_toml() -> String {
        [
            "name = \"w1029f\"",
            "dst = \"local\"",
            "prompt = \"from-file contract — the flags you pass override it\"",
            "gate = true",
            "join = \"any\"",
            "max_iter = 3",
            "wake_in = 120",
            "",
            "[[sources]]",
            "agent = \"local\"",
            "task = \"src-task-1029\"",
        ]
        .join("\n")
    }

    /// The AGENTS.md verb, arm-from-a-file, driven on a real store: a bare
    /// `--from-file f.toml` arms EXACTLY what the file declares. The born
    /// wiring clobbered the file with the flags' empty defaults (name/dst/
    /// prompt became "" — the spine refused; join/gate/max_iter/wake fell
    /// back to their flag defaults), so the advertised verb never ran.
    #[test]
    fn arm_from_a_file_alone_keeps_the_files_contract() {
        let dir = std::env::temp_dir().join(format!("drover-fromfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("w1029f.toml");
        std::fs::write(&file, from_file_toml()).unwrap();
        let store = Store::load(dir.join("ff.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("ff.db"),
        };
        let cmd = Cmd::Arm {
            name: None,
            sources: Vec::new(),
            join: None,
            dst: None,
            prompt: None,
            verify_on: None,
            verify: None,
            max_iter: None,
            gate: None,
            wake_in: None,
            from_file: Some(file.clone()),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(manage(&cfg, &store, &cmd, None))
            .expect("the advertised verb arms from the file alone");
        let rows = store.list().unwrap();
        assert_eq!(rows.len(), 1, "one row armed from the file");
        let w = &rows[0];
        assert_eq!(w.name, "w1029f", "the file's name survives: {:?}", w.name);
        assert_eq!(w.dst_agent, "local", "the file's dst survives");
        assert!(
            w.prompt.contains("from-file contract"),
            "the file's prompt survives: {:?}",
            w.prompt
        );
        assert!(
            matches!(w.join, drover_core::Join::Any),
            "the file's join survives (a flag default must not clobber it)"
        );
        assert!(w.require_gate, "the file's gate survives");
        assert_eq!(w.max_iterations, 3, "the file's max_iter survives");
        assert_eq!(w.sources.len(), 1, "the file's source survives");
        assert_eq!(
            w.sources[0].task, "src-task-1029",
            "the source rides the agent:task shape"
        );
        let span = w.wake_at.unwrap() - w.created_at;
        assert!(
            (115_000..=125_000).contains(&span),
            "the file's wake_in survives, stamped from now: {span}ms"
        );
        assert_eq!(w.state, "armed", "armed, like any CLI arm");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other half of the documented contract: a flag the operator
    /// PASSES overrides the file; the rows they didn't pass keep the
    /// file's values (the "flags override the file" words, now true).
    #[test]
    fn the_flags_you_pass_override_the_file_the_rest_survives() {
        let dir = std::env::temp_dir().join(format!("drover-ffover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("w1029f.toml");
        std::fs::write(&file, from_file_toml()).unwrap();
        let store = Store::load(dir.join("ffo.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("ffo.db"),
        };
        let cmd = Cmd::Arm {
            name: Some("w1029g".into()),
            sources: Vec::new(),
            join: Some("all".into()),
            dst: None,
            prompt: None,
            verify_on: None,
            verify: None,
            max_iter: Some(2),
            gate: Some(false),
            wake_in: None,
            from_file: Some(file.clone()),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(manage(&cfg, &store, &cmd, None))
            .expect("the override arm stores");
        let w = &store.list().unwrap()[0];
        assert_eq!(
            w.name, "w1029g",
            "the passed name wins (a re-run of the file)"
        );
        assert!(
            matches!(w.join, drover_core::Join::All),
            "the passed join wins over the file's any"
        );
        assert!(!w.require_gate, "the passed --gate false wins");
        assert_eq!(w.max_iterations, 2, "the passed max_iter wins");
        assert_eq!(
            w.dst_agent, "local",
            "the unpassed dst keeps the file's value"
        );
        assert!(
            w.prompt.contains("from-file contract"),
            "the unpassed prompt keeps the file's value"
        );
        let span = w.wake_at.unwrap() - w.created_at;
        assert!(
            (115_000..=125_000).contains(&span),
            "the unpassed wake_in keeps the file's value: {span}ms"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The 904 border lives through the flag-type change: a bare arm (no
    /// file, no flags) and an explicit empty flag on a file arm both
    /// refuse at the spine with the same words as ever.
    #[test]
    fn the_arm_border_refusals_survive_the_from_file_fix() {
        let dir = std::env::temp_dir().join(format!("drover-ffborder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("w1029f.toml");
        std::fs::write(&file, from_file_toml()).unwrap();
        let store = Store::load(dir.join("ffb.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("ffb.db"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // Bare arm: nothing passed, nothing declared.
        let bare = Cmd::Arm {
            name: None,
            sources: Vec::new(),
            join: None,
            dst: None,
            prompt: None,
            verify_on: None,
            verify: None,
            max_iter: None,
            gate: None,
            wake_in: None,
            from_file: None,
        };
        let err = rt
            .block_on(manage(&cfg, &store, &bare, None))
            .expect_err("a bare arm refuses");
        assert!(
            format!("{err:#}").contains("name is empty"),
            "the spine's word, not a clap error: {err:#}"
        );
        // An EXPLICIT empty prompt on a file arm overrides the file with
        // nothing — the border refuses, exactly like the flag-only arm.
        let empty_prompt = Cmd::Arm {
            name: None,
            sources: Vec::new(),
            join: None,
            dst: None,
            prompt: Some(String::new()),
            verify_on: None,
            verify: None,
            max_iter: None,
            gate: None,
            wake_in: None,
            from_file: Some(file),
        };
        let err = rt
            .block_on(manage(&cfg, &store, &empty_prompt, None))
            .expect_err("an explicit empty prompt refuses");
        assert!(
            format!("{err:#}").contains("prompt is empty"),
            "the spine's word for the explicit empty: {err:#}"
        );
        assert!(
            store.list().unwrap().is_empty(),
            "neither refusal reached the store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The arm grammar's zero-value leg refuses in words (the 1122
    /// parity find): `--max-iter 0` used to clamp silently to 1 — the
    /// operator asked for one workflow, got another, no words (the 1116
    /// class). The form refuses 0 and so does the file loader now; the
    /// CLI speaks the same contract. The orphan verify-on leg (its
    /// sibling) is pinned beside it — same family, same voice.
    /// The store border (wave 1306): a CLI verb on a MEMORY store
    /// refuses. The old fallback let `arm` answer "armed workflow …"
    /// rc 0 into a memory that dies with the process — the next
    /// process's `list` had never heard of it (found live). Every verb
    /// gets the word; `Refused` rides rc 3 so a script's `||` sees it.
    /// Red on the old form by construction: there was no gate.
    #[test]
    fn a_memory_store_refuses_the_verb_with_its_word() {
        let cmd = Cmd::Arm {
            name: Some("w1306-placebo".into()),
            sources: Vec::new(),
            join: None,
            dst: Some("local".into()),
            prompt: Some("p".into()),
            verify_on: None,
            verify: None,
            max_iter: None,
            gate: None,
            wake_in: None,
            from_file: None,
        };
        let broken = Store::load("/nonexistent-drover-cli-test/x.db".into());
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: "/nonexistent-drover-cli-test/x.db".into(),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let res = rt
            .block_on(manage(&cfg, &broken, &cmd, None))
            .expect("the refusal is not an anyhow error — it is a spoken verdict");
        assert!(
            matches!(res, CliOutcome::Refused),
            "a verb on a memory store rides Refused (rc 3), got {res:?}"
        );
        assert!(
            broken.list().unwrap().is_empty(),
            "the placebo cannot even reach the memory: nothing armed"
        );
        // The same gate for a read verb: `list` on a memory store would
        // say "no workflows" — the honest empty of a store that SHOULD
        // have rows; it refuses instead.
        let res = rt
            .block_on(manage(&cfg, &broken, &Cmd::List, None))
            .unwrap();
        assert!(
            matches!(res, CliOutcome::Refused),
            "even a read verb refuses: a fresh memory would lie by omission"
        );
    }

    #[test]
    fn the_arm_grammar_refuses_a_zero_budget_and_an_orphan_verify_on() {
        let dir = std::env::temp_dir().join(format!("drover-arm0-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("arm0.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("arm0.db"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mk =
            |max_iter: Option<u32>, verify_on: Option<String>, verify: Option<String>| Cmd::Arm {
                name: Some("w1122-zero".into()),
                sources: Vec::new(),
                join: None,
                dst: Some("local".into()),
                prompt: Some("p".into()),
                verify_on,
                verify,
                max_iter,
                gate: None,
                wake_in: None,
                from_file: None,
            };
        let err = rt
            .block_on(manage(&cfg, &store, &mk(Some(0), None, None), None))
            .expect_err("a zero budget refuses");
        assert!(
            format!("{err:#}").contains("max-iter expects a number ≥ 1"),
            "the zero-budget refusal speaks: {err:#}"
        );
        let err = rt
            .block_on(manage(
                &cfg,
                &store,
                &mk(None, Some("web-2".into()), None),
                None,
            ))
            .expect_err("an orphan verify-on refuses");
        assert!(
            format!("{err:#}").contains("verify-on without --verify"),
            "the orphan refusal speaks: {err:#}"
        );
        assert!(
            store.list().unwrap().is_empty(),
            "neither refusal armed anything"
        );
        // The honest 3 arms with its budget (the refusal never scared
        // the real values away).
        let ok = rt
            .block_on(manage(&cfg, &store, &mk(Some(3), None, None), None))
            .expect("a real budget arms");
        assert!(matches!(ok, CliOutcome::Done), "arms to Done");
        assert_eq!(
            store
                .find_by_name("w1122-zero")
                .unwrap()
                .expect("the row")
                .max_iterations,
            3
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that is unreadable or malformed refuses with the honest
    /// chain (read → parse), naming the path — never a bare "arm failed".
    #[test]
    fn a_broken_from_file_refuses_naming_the_path() {
        let dir = std::env::temp_dir().join(format!("drover-ffbad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("nope.toml");
        let broken = dir.join("broken.toml");
        std::fs::write(&broken, "name = \"x\"\nno_such_row = 1").unwrap();
        let store = Store::load(dir.join("ffb.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("ffb.db"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mk = |p: std::path::PathBuf| Cmd::Arm {
            name: None,
            sources: Vec::new(),
            join: None,
            dst: None,
            prompt: None,
            verify_on: None,
            verify: None,
            max_iter: None,
            gate: None,
            wake_in: None,
            from_file: Some(p),
        };
        let err = rt
            .block_on(manage(&cfg, &store, &mk(missing), None))
            .expect_err("a missing file refuses");
        assert!(
            format!("{err:#}").contains("read") && format!("{err:#}").contains("nope.toml"),
            "the read leg names the path: {err:#}"
        );
        let err = rt
            .block_on(manage(&cfg, &store, &mk(broken), None))
            .expect_err("a malformed file refuses");
        assert!(
            format!("{err:#}").contains("workflow file"),
            "the parse leg speaks the TOML error: {err:#}"
        );
        assert!(
            store.list().unwrap().is_empty(),
            "a broken file arms nothing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The CLI verbs speak the operator's key: approve/cancel resolve a
    /// workflow NAME (the newest match) the same way `log` does — the
    /// wave-82 live find: `approve gate82` failed on the name while
    /// `log gate82` resolved it.
    #[test]
    fn approve_and_cancel_resolve_the_operators_name() {
        let dir = std::env::temp_dir().join(format!("drover-verbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("verbs.db"));
        let wf = drover_core::workflow::Workflow {
            id: "w-verbs".into(),
            name: "gate82".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:join met (1 source): approve to dispatch".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        assert!(store.insert(&wf).unwrap());
        // By NAME: resolved to the id, approved.
        let (found, named, _) = resolve_wf(&store, "gate82").unwrap();
        assert_eq!(named, 1, "one gate82 exists — no ambiguity note");
        let found = found.expect("name resolves");
        assert_eq!(found.id, "w-verbs");
        assert!(store.approve(&found.id).unwrap(), "the gate releases");
        // By ID: the same workflow.
        let (by_id, named, _) = resolve_wf(&store, "w-verbs").unwrap();
        assert_eq!(
            by_id.map(|w| w.id).as_deref(),
            Some("w-verbs"),
            "the id still resolves first"
        );
        assert_eq!(named, 0, "an id match has no name ambiguity");
        // Missing: None (the verb prints an honest 'no workflow').
        assert!(resolve_wf(&store, "nope").unwrap().0.is_none());
        // TWO same-name workflows: the count surfaces the ambiguity.
        let mut dup = wf.clone();
        dup.id = "w-verbs-2".into();
        dup.created_at = 2; // the newest
        assert!(store.insert(&dup).unwrap());
        let (found2, named2, _) = resolve_wf(&store, "gate82").unwrap();
        assert_eq!(named2, 2, "the ambiguity is counted");
        assert_eq!(
            found2.map(|w| w.id).as_deref(),
            Some("w-verbs-2"),
            "the newest still wins"
        );

        // Cancel by name after the run ends: the row has a verdict — the
        // CLI's cancel refuses it (wave 884: the operator's hand never
        // rewrites an ending), the verdict stands.
        store
            .set_ended("w-verbs-2", drover_core::workflow::Ending::Done, None)
            .unwrap();
        let (found, _, _) = resolve_wf(&store, "gate82").unwrap();
        let found = found.expect("name still resolves");
        assert_eq!(found.id, "w-verbs-2", "the newest still resolves");
        assert!(
            !store.cancel(&found.id).unwrap(),
            "cancel on an ended row is an honest no-op — refused, not re-labelled"
        );
        assert_eq!(
            store.get(&found.id).unwrap().unwrap().state,
            "ended:done",
            "the verdict stands"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The wait verb's truth table (herdr's `agent wait`, the coordination
    /// verb): the matcher reads the row's own words — annotated states
    /// (`needs_human:<reason>`) match their HEAD, the ending words match
    /// the full `ended:<ending>`, `ended` matches any ending — and the
    /// verb's plumbing refuses early: an unknown `--until` word, a missing
    /// workflow, an ambiguous name. A state that already holds returns
    /// `Done` AT ONCE (a script racing an already-parked run must not hang
    /// on it — the mkdir -p decision); a transition is observed across the
    /// poll (the store is the truth); a stuck state times out with the
    /// state named and the family's refusal exit.
    #[test]
    fn the_wait_verb_matches_states_refuses_early_and_watches_transitions() {
        let dir = std::env::temp_dir().join(format!("drover-wait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = std::sync::Arc::new(Store::load(dir.join("wait.db")));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("wait.db"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |cmd: &Cmd| rt.block_on(manage(&cfg, &store, cmd, None)).unwrap();
        // --- the pure matcher: annotated heads, endings, any-ended ---
        assert!(wait_matches("armed", "armed"));
        assert!(wait_matches(
            "needs_human:wake passed with 1/1",
            "needs_human"
        ));
        assert!(wait_matches("fired", "fired"));
        assert!(wait_matches("ended:done", "done"));
        assert!(wait_matches("ended:failed", "failed"));
        assert!(wait_matches("ended:cancelled", "cancelled"));
        assert!(wait_matches("ended:done", "ended"));
        assert!(wait_matches("ended:failed", "ended"));
        assert!(
            !wait_matches("ended:cancelled", "done"),
            "cancelled is not done"
        );
        assert!(!wait_matches("armed", "needs_human"));
        assert!(!wait_matches("needs_human:x", "fired"));
        // The wave-1361 vocabulary: the two states the machine SPEAKS and
        // HOLDS observably join the verb — an approval survives an outage
        // (the wire-returns pin family), a verify runs for the whole
        // command; a script waiting for the gate release had no word.
        assert!(wait_vocabulary_ok("approved"));
        assert!(wait_vocabulary_ok("verifying"));
        assert!(wait_matches("approved", "approved"));
        assert!(wait_matches("verifying", "verifying"));
        assert!(
            !wait_matches("approved", "fired"),
            "the matcher judges the PRESENT state: an approval passed is fired's news, not approved's"
        );
        assert!(
            !wait_matches("verifying", "approved"),
            "and the reverse leg"
        );
        // The 1359 law's reader half (the script face): the words are
        // the MACHINE's — every machine-legal spelling of an ending
        // matches, where the old exact-byte compare hung `--until done`
        // on a machine-done row.
        assert!(
            wait_matches("ended:Done", "done"),
            "the parse lowercases: machine-done is done"
        );
        assert!(
            wait_matches("ended: done ", "ended"),
            "the parse trims: any machine-legal spelling is an ending"
        );
        assert!(
            wait_matches("fired ", "fired"),
            "a trailing space is still the machine's fired"
        );
        // A string the machine cannot parse matches NOTHING: the engine
        // refuses that row, so a verdict for it would be a lie.
        assert!(
            !wait_matches("ended:bogus", "ended"),
            "corrupt is not an ending — the store and the engine refuse it"
        );
        assert!(!wait_matches("garbage", "ended"));
        assert!(!wait_vocabulary_ok("needs-human"), "a dash is not the word");
        assert!(!wait_vocabulary_ok("ok"));

        let mut wf = drover_core::workflow::Workflow {
            id: "w-wait".into(),
            name: "waita".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "drover".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        assert!(store.insert(&wf).unwrap());
        // --- early refusals ---
        assert_eq!(
            run(&Cmd::Wait {
                id: "waita".into(),
                until: "needs-human".into(),
                timeout: 1
            }),
            CliOutcome::Refused,
            "a typo'd word refuses before any polling"
        );
        assert_eq!(
            run(&Cmd::Wait {
                id: "nope".into(),
                until: "ended".into(),
                timeout: 1
            }),
            CliOutcome::Refused
        );
        // --- the state already holds: Done at once ---
        assert_eq!(
            run(&Cmd::Wait {
                id: "waita".into(),
                until: "armed".into(),
                timeout: 1
            }),
            CliOutcome::Done,
            "armed already — no wait, no hang"
        );
        // --- the transition is observed across the poll ---
        let bg = store.clone();
        let id = wf.id.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            assert!(
                bg.transition(&id, "armed", "needs_human:wake passed with 1/1")
                    .unwrap(),
                "the park lands while the verb waits"
            );
        });
        let started = std::time::Instant::now();
        assert_eq!(
            run(&Cmd::Wait {
                id: "waita".into(),
                until: "needs_human".into(),
                timeout: 5
            }),
            CliOutcome::Done,
            "the park is seen across the poll"
        );
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(400),
            "the verb genuinely waited for the state, not the first read"
        );
        // --- the timeout speaks the stuck state and refuses ---
        wf.state = "needs_human:wake passed with 1/1".into();
        assert_eq!(
            run(&Cmd::Wait {
                id: "waita".into(),
                until: "fired".into(),
                timeout: 1
            }),
            CliOutcome::Refused,
            "a state that never comes is the family's refusal, not a hang"
        );
    }

    /// The machine half of the verbs' honesty (the words always spoke to
    /// the operator; the exit code told scripts `Ok` on every refusal —
    /// `drover approve w || alert` never fired its alert). The truth
    /// table, driven through the real `manage` on a real store: a refusal
    /// is `Refused` (the caller maps it to exit 3, distinct from anyhow's
    /// 1 and clap's 2), the happy paths and honest empties are `Done`,
    /// and the already-ended cancel stays `Done` (idempotent — the asked
    /// state already holds; a cleanup script racing a second canceler
    /// must not die on `set -e`).
    #[test]
    fn the_verbs_machine_verdicts_refuse_in_words_and_exit_codes() {
        let dir = std::env::temp_dir().join(format!("drover-verdict-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("verdict.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("verdict.db"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |cmd: &Cmd| rt.block_on(manage(&cfg, &store, cmd, None)).unwrap();

        // On an empty store every lookup verb refuses: the words named it
        // before, now the verdict does too.
        assert_eq!(
            run(&Cmd::Approve { id: "nope".into() }),
            CliOutcome::Refused
        );
        assert_eq!(run(&Cmd::Cancel { id: "nope".into() }), CliOutcome::Refused);
        assert_eq!(
            run(&Cmd::Log { id: "nope".into() }),
            CliOutcome::Refused,
            "no events means nothing matched — a real run always carries armed"
        );
        assert_eq!(
            run(&Cmd::Inbox {
                full: Some("nope".into())
            }),
            CliOutcome::Refused,
            "a missing envelope refuses in the family's words on stdout, not a stderr bail"
        );
        // Honest empties are not refusals.
        assert_eq!(run(&Cmd::List), CliOutcome::Done);
        assert_eq!(run(&Cmd::Inbox { full: None }), CliOutcome::Done);

        // Arm an ungated workflow: Done — and since it is NOT parked,
        // approve refuses WITHOUT touching the row.
        let arm = Cmd::Arm {
            name: Some("verb116".into()),
            sources: Vec::new(),
            join: None,
            dst: Some("local".into()),
            prompt: Some("the verdict pin".into()),
            verify_on: None,
            verify: None,
            max_iter: None,
            gate: None,
            wake_in: None,
            from_file: None,
        };
        assert_eq!(run(&arm), CliOutcome::Done);
        assert_eq!(
            run(&Cmd::Approve {
                id: "verb116".into()
            }),
            CliOutcome::Refused,
            "not parked at a gate — the gate was never released"
        );
        assert_eq!(
            store.find_by_name("verb116").unwrap().expect("armed").state,
            "armed",
            "the refused approve left the row alone"
        );
        // The arm wrote its event: the evidence verb is Done.
        let (wf, _, _) = resolve_wf(&store, "verb116").unwrap();
        let wf = wf.expect("the name resolves");
        assert_eq!(run(&Cmd::Log { id: wf.id.clone() }), CliOutcome::Done);

        // Cancel lands: Done. Again: already ended — the words say it and
        // the verdict stays Done (idempotent). Approve after the ending
        // refuses again.
        assert_eq!(run(&Cmd::Cancel { id: wf.id.clone() }), CliOutcome::Done);
        assert_eq!(
            run(&Cmd::Cancel { id: wf.id.clone() }),
            CliOutcome::Done,
            "already ended — the asked state holds"
        );
        assert_eq!(
            run(&Cmd::Approve { id: wf.id.clone() }),
            CliOutcome::Refused
        );

        // A letter queues and reads back by its id8: Done.
        store.queue_envelope("ghost", "t", "body", "me").unwrap();
        let env = store.envelopes().unwrap().pop().expect("queued");
        assert_eq!(
            run(&Cmd::Inbox {
                full: Some(drover_core::engine::short_id(&env.id)),
            }),
            CliOutcome::Done
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The saying leg of the 909-names contract (the 1003 sweep's gap —
    /// the resolve legs were pinned, the WORDS were not): the note names
    /// the count, the honest "newest chosen" and the way out; silence
    /// when there is no choice is part of the contract.
    #[test]
    fn the_ambiguity_note_names_the_count_the_choice_and_the_way_out() {
        let two = ambiguity_note("dup", 2).expect("two runs named dup — the note rides");
        assert!(
            two.contains("2 workflows named 'dup'"),
            "the count and the name ride: {two}"
        );
        assert!(
            two.contains("the newest chosen; pass the id to disambiguate"),
            "the honest choice and the remedy ride: {two}"
        );
        assert!(
            ambiguity_note("dup", 5).is_some(),
            "five is still ambiguous"
        );
        assert!(ambiguity_note("dup", 1).is_none(), "one run — no noise");
        assert!(ambiguity_note("dup", 0).is_none(), "an id match — no noise");
    }

    /// The handle refusal's exact words (the second gap of the same
    /// class): the header names the count and the remedy; each row
    /// carries kind, full id and label; the eight-row cap is honest —
    /// `… +N more` says exactly what was withheld.
    #[test]
    fn the_handle_refusal_names_the_candidates_and_the_withheld_count() {
        let hit = |kind: &'static str, id: &str, label: &str| HandleHit {
            kind,
            id: id.into(),
            label: label.into(),
            state: None,
        };
        let lines = handle_refusal_lines(
            "aedd",
            &[
                hit("workflow", "aedd2bf8-0001", "w-a"),
                hit("task", "aedd9f00-0002", "Fleet-chat"),
            ],
        );
        assert_eq!(lines.len(), 3, "a header + one row per candidate");
        assert!(
            lines[0].contains("'aedd' names 2 records")
                && lines[0].contains("type a longer prefix or pass the full id"),
            "the header names the count and the remedy: {}",
            lines[0]
        );
        assert!(
            lines[1].contains("workflow")
                && lines[1].contains("aedd2bf8-0001")
                && lines[1].contains("w-a"),
            "each row carries kind, id and label: {}",
            lines[1]
        );
        assert!(
            lines[2].contains("task") && lines[2].contains("aedd9f00-0002"),
            "a foreign kind still shows — the operator reads: {}",
            lines[2]
        );
        // Eleven candidates: header + eight rows + the honest withheld count.
        let many: Vec<HandleHit> = (0..11)
            .map(|i| hit("task", &format!("aaaaaaaa-00{i:02}"), "w-x"))
            .collect();
        let capped = handle_refusal_lines("aaaaaaaa", &many);
        assert_eq!(capped.len(), 10, "header + eight rows + one … +N more line");
        assert!(
            capped[8].contains("aaaaaaaa-0007"),
            "the last printed row is the eighth candidate: {}",
            capped[8]
        );
        assert!(
            capped[9].contains("… +3 more"),
            "the tail names exactly what was withheld: {}",
            capped[9]
        );
        assert!(
            !capped.iter().any(|l| l.contains("aaaaaaaa-0008")),
            "past the cap nothing prints"
        );
    }

    /// The refusal's candidate rows carry the row's STATE (wave 1123):
    /// the operator picks the parked workflow — or the dead letter —
    /// from the refusal alone, no second command. Every kind carries
    /// what it has: a task's status rides too now (the third family
    /// joined — the live one is visible at a glance, and a live task's
    /// own trail is empty by design, so the refusal is where its state
    /// was reachable at all).
    #[test]
    fn handle_refusal_lines_carry_each_candidates_state() {
        let lines = handle_refusal_lines(
            "aedd",
            &[
                HandleHit {
                    kind: "workflow",
                    id: "aedd2bf8-0001".into(),
                    label: "w-a".into(),
                    state: Some("needs_human:no sources — the join is vacuously met".into()),
                },
                HandleHit {
                    kind: "task",
                    id: "aedd9f00-0002".into(),
                    label: "Fleet-chat".into(),
                    state: Some("live".into()),
                },
                HandleHit {
                    kind: "message",
                    id: "aedd9f00-0003".into(),
                    label: "review".into(),
                    state: Some("failed".into()),
                },
            ],
        );
        assert!(
            lines[1].contains("(w-a · needs_human:no sources"),
            "the workflow's park words ride the row: {}",
            lines[1]
        );
        assert_eq!(
            lines[2], "    task      aedd9f00-0002 (Fleet-chat · live)",
            "the task's status rides — the live one visible at a glance: {}",
            lines[2]
        );
        assert!(
            lines[3].contains("(review · failed)"),
            "the letter's state rides too: {}",
            lines[3]
        );
    }

    /// The third family answers (the 1116/1127 law reached it): the
    /// tasks verb is the machine's face of what the fleet is running —
    /// `Done` on the honest empty and with rows. And the log verb stops
    /// lying about a LIVE resume task: its trail is empty BY DESIGN (the
    /// only task event is `resume-ended`), and the old "no events
    /// recorded" refusal told the script the reference matched nothing
    /// while the task was alive — the 1022 hang was diagnosed against
    /// exactly this lie. The state-bearing header answers; a reference
    /// that truly matches nothing still refuses (restoring the
    /// unconditional refusal turns this pin red).
    #[test]
    fn the_third_family_answers_tasks_and_a_live_task_s_log_does_not_lie() {
        let dir = std::env::temp_dir().join(format!("drover-tasks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("tasks.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("tasks.db"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |cmd: &Cmd| rt.block_on(manage(&cfg, &store, cmd, None)).unwrap();

        // The honest empty: Done (the 1116 rule — an empty roster is not
        // a refusal).
        assert_eq!(run(&Cmd::Tasks), CliOutcome::Done);

        // A live task, born the real way (the resume door's own write):
        // zero events, the tasks row exists, and the LOG — by the id8 the
        // F3 journal line prints — ANSWERS where the old code refused.
        let full = "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7";
        store
            .track_resume_task("local", "Echo w1132", full)
            .unwrap();
        assert_eq!(run(&Cmd::Tasks), CliOutcome::Done);
        let id8 = drover_core::engine::short_id(full);
        assert_eq!(
            run(&Cmd::Log { id: id8.clone() }),
            CliOutcome::Done,
            "a live task's log answers — the old refusal was the lie"
        );
        // The full task id is the same door.
        assert_eq!(run(&Cmd::Log { id: full.into() }), CliOutcome::Done);

        // The end: the recorded trail keeps the arc (and Done).
        let rows = store.all_resume_tasks().unwrap();
        store
            .record(
                "resume-ended",
                full,
                "resumed \"Echo w1132\" on local — done\nok",
            )
            .unwrap();
        store.end_resume_task(rows[0].id, "done").unwrap();
        assert_eq!(run(&Cmd::Log { id: id8 }), CliOutcome::Done);

        // A reference that matches NOTHING still refuses — the honest
        // leg the fix must not weaken.
        assert_eq!(run(&Cmd::Log { id: "nope".into() }), CliOutcome::Refused);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The verbs answer the operator's next question (wave 1123, the
    /// 1116 family's words half): a name holding several runs serves ONE
    /// of them — the sibling that still matters gets its line, on the
    /// refusal AND on the receipt. approve names the sibling that holds
    /// a gate (with the release remedy); cancel names the sibling the
    /// name still holds open (with the end remedy). A unique name prints
    /// nothing; the cap stays honest. The machine half rides the real
    /// `manage` on a real store: the twins' verdicts are unchanged (the
    /// refusal stays Refused, the idempotent cancel stays Done).
    #[test]
    fn the_verbs_sibling_words_say_who_still_holds_the_step() {
        let mk = |id: &str, created: u64, state: &str| Workflow {
            id: id.into(),
            name: "twin1123".into(),
            sources: vec![],
            join: drover_core::workflow::Join::All,
            dst_agent: "drover".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: created,
            state_changed_at: created,
            wake_at: None,
            fired_task_status: None,
        };
        let newest_ended = mk("11111111-0000-0000-0000-000000000001", 2, "ended:done");
        let sibling_parked = mk(
            "22222222-0000-0000-0000-000000000002",
            1,
            "needs_human:no sources — the join is vacuously met: approve to dispatch",
        );
        let all = vec![newest_ended.clone(), sibling_parked.clone()];

        // approve's words: the gate the name still holds names itself.
        let lines = parked_sibling_lines(&all, &newest_ended);
        assert_eq!(lines.len(), 1, "one parked sibling: {lines:?}");
        assert!(
            lines[0].contains("its sibling 22222222 holds one:")
                && lines[0].contains("needs_human:no sources"),
            "the sibling's handle and its park words ride: {}",
            lines[0]
        );
        assert!(
            lines[0].contains("release it: drover approve 22222222"),
            "the remedy rides the line: {}",
            lines[0]
        );
        // The parked row chosen itself: no self-line, the sibling field
        // is about the OTHERS.
        assert!(parked_sibling_lines(&all, &sibling_parked).is_empty());
        // cancel's words: the open sibling the name still holds.
        let open = open_sibling_lines(&all, &newest_ended);
        assert_eq!(open.len(), 1, "{open:?}");
        assert!(
            open[0].contains("its sibling 22222222 is still open: needs_human")
                && open[0].contains("end it: drover cancel 22222222"),
            "the open sibling speaks with its remedy: {}",
            open[0]
        );
        // An ended sibling is not "open": after both end, silence.
        let both_ended = vec![
            newest_ended.clone(),
            mk("22222222-0000-0000-0000-000000000002", 1, "ended:cancelled"),
        ];
        assert!(open_sibling_lines(&both_ended, &newest_ended).is_empty());
        // The machine's word, not the head grammar (the 1359 law's last
        // face): a machine-legal spelling the head misses — a padded
        // head, which `WfState::parse` trims — counts CLOSED; a row the
        // machine cannot parse gets no verdict at all (the engine skips
        // it, the store refuses writes — the verb must not advise
        // ending what nobody can read).
        let spellings = vec![
            mk("44444444-0000-0000-0000-000000000001", 3, " ended:done"),
            mk("44444444-0000-0000-0000-000000000002", 4, "bogus"),
        ];
        assert!(
            open_sibling_lines(&spellings, &newest_ended).is_empty(),
            "padded legal ending and corrupt rows are not 'still open': {:?}",
            open_sibling_lines(&spellings, &newest_ended)
        );
        // Four parked siblings: three lines + the honest withheld count.
        let four: Vec<Workflow> = (0..4u64)
            .map(|i| {
                mk(
                    &format!("3333333{i}-0000-0000-0000-00000000000{i}"),
                    10 + i,
                    "needs_human:x",
                )
            })
            .collect();
        let capped = parked_sibling_lines(&four, &newest_ended);
        assert_eq!(capped.len(), 4, "three lines + one … +N more: {capped:?}");
        assert!(
            capped[3].contains("… +1 more parked siblings"),
            "{}",
            capped[3]
        );

        // The machine half on a REAL store through the REAL manage: the
        // words are printed beside these verdicts, the verdicts do not
        // move.
        let dir = std::env::temp_dir().join(format!("drover-sib1123-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("sib1123.db"));
        let cfg = Config {
            relay_url: "wss://x".into(),
            room: "r".into(),
            token: "t".into(),
            id: "me".into(),
            name: "me".into(),
            tags: Vec::new(),
            encryption_key: None,
            db_path: dir.join("sib1123.db"),
        };
        assert!(store.insert(&newest_ended).unwrap());
        assert!(store.insert(&sibling_parked).unwrap());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |cmd: &Cmd| rt.block_on(manage(&cfg, &store, cmd, None)).unwrap();
        // The newest is ended: approve by NAME refuses (the sibling's
        // gate is NOT released), cancel by NAME stays idempotently Done.
        assert_eq!(
            run(&Cmd::Approve {
                id: "twin1123".into()
            }),
            CliOutcome::Refused,
            "the ended newest cannot serve — the verdict speaks to scripts"
        );
        assert_eq!(
            store.get(&sibling_parked.id).unwrap().unwrap().state,
            "needs_human:no sources — the join is vacuously met: approve to dispatch",
            "the sibling's gate held through the refused approve"
        );
        assert_eq!(
            run(&Cmd::Cancel {
                id: "twin1123".into()
            }),
            CliOutcome::Done,
            "the idempotent no-op stays Done — the sibling words ride it"
        );
        assert_eq!(
            store.get(&sibling_parked.id).unwrap().unwrap().state,
            "needs_human:no sources — the join is vacuously met: approve to dispatch",
            "cancel by name ends the NEWEST only — the sibling stands"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The log's timestamp stamp (the last unpinned print helper in the
    /// module — pinned, so the class closes): UTC wall time HH:MM:SS
    /// inside a day-counter that tells runs apart.
    #[test]
    fn age_stamp_in_speaks_the_offset_clock_inside_a_day_counter() {
        // Offset 0 is the UTC clock — the old pinned contract, kept as a
        // special case.
        assert_eq!(
            age_stamp_in(0, 0),
            "[d00000 00:00:00]",
            "the epoch is day zero"
        );
        // 2026-12-10 12:02:05 UTC = 1_796_904_125 s = d20797 + 43_325 s.
        assert_eq!(
            age_stamp_in(1_796_904_125_000, 0),
            "[d20797 12:02:05]",
            "wall time rides modulo the day"
        );
        // The operator's hour (wave 1421, live): +7200 s (EET) — the same
        // event reads 14:02:05 on an EET wall clock.
        assert_eq!(
            age_stamp_in(1_796_904_125_000, 7_200),
            "[d20797 14:02:05]",
            "the machine's offset speaks the operator's hour"
        );
        // A negative offset borrows the day honestly: 00:30 of day one
        // read 22:30 the PREVIOUS local day at −2 h.
        assert_eq!(
            age_stamp_in(88_200_000, -7_200),
            "[d00000 22:30:00]",
            "the day count borrows across midnight with the offset"
        );
        // The clamp keeps a pre-epoch answer honest (no wrap lies).
        assert_eq!(
            age_stamp_in(0, -7_200),
            "[d00000 00:00:00]",
            "before the epoch, the clock stops at zero"
        );
        // The wrapper passes the machine's offset through.
        assert_eq!(
            age_stamp(1_796_904_125_000),
            age_stamp_in(1_796_904_125_000, drover_core::local_offset_secs()),
            "the CLI speaks the machine's own offset"
        );
        assert!(
            (-86_400..=86_400).contains(&drover_core::local_offset_secs()),
            "the local offset is a timezone answer, not garbage"
        );
    }

    /// The card's handle opens the gate: the id8 the board card speaks
    /// (`w815 — aedd2bf8`, wave 814's currency) resolves on the CLI verbs.
    /// A task's id8 must never resolve here — a transcript handle must not
    /// be able to release a human gate.
    #[test]
    fn approve_resolves_the_card_s_id8_handle_and_never_a_task_s() {
        let dir = std::env::temp_dir().join(format!("drover-id8-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("id8.db"));
        let wf = drover_core::workflow::Workflow {
            id: "aedd2bf8-027c-4f1c-8604-cb2363cea5e5".into(),
            name: "w815".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met: approve to dispatch".into(),
            iterations: 0,
            fired_task: Some("6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7".into()),
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        assert!(store.insert(&wf).unwrap());
        store
            .track_resume_task(
                "local",
                "Fleet-chat",
                "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7",
            )
            .unwrap();
        // The card's id8 resolves to the workflow — and only to it.
        let tok = drover_core::engine::short_id(&wf.id);
        let (found, named, ambiguous) = resolve_wf(&store, &tok).unwrap();
        assert_eq!(
            found.map(|w| w.id).as_deref(),
            Some(wf.id.as_str()),
            "the card's id8 handle opens the verb"
        );
        assert_eq!(named, 0, "a handle match has no name ambiguity");
        assert!(ambiguous.is_none());
        assert!(store.approve(wf.id.as_str()).unwrap(), "the gate releases");
        // The journal task's id8 is NOT a workflow key: no gate opens with it.
        let task8 = drover_core::engine::short_id("6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7");
        let (none, _, amb) = resolve_wf(&store, &task8).unwrap();
        assert!(none.is_none(), "a task id never approves");
        assert!(amb.is_none(), "and it is not called ambiguous either");
        // Too short to be a key: falls through to the exact-word honesty.
        assert!(resolve_wf(&store, "aed").unwrap().0.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An ambiguous handle refuses instead of guessing: the candidates
    /// come back so the verb can name the rows (never a silent pick —
    /// the ambiguity_note rule, for handles).
    #[test]
    fn an_ambiguous_handle_comes_back_whole_for_the_refusal() {
        let dir = std::env::temp_dir().join(format!("drover-id8x-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("id8x.db"));
        for (id, name, created) in [
            ("aaaaaaaa-1111-0000-0000-000000000001", "w-a", 1),
            ("aaaaaaaa-2222-0000-0000-000000000002", "w-b", 2),
        ] {
            let wf = drover_core::workflow::Workflow {
                id: id.into(),
                name: name.into(),
                sources: Vec::new(),
                join: drover_core::workflow::Join::All,
                dst_agent: "local".into(),
                prompt: "p".into(),
                verify: None,
                max_iterations: 1,
                require_gate: true,
                state: "armed".into(),
                iterations: 0,
                fired_task: None,
                note: None,
                created_at: created,
                state_changed_at: created,
                wake_at: None,
                fired_task_status: None,
            };
            assert!(store.insert(&wf).unwrap());
        }
        let (none, named, ambiguous) = resolve_wf(&store, "aaaaaaaa").unwrap();
        assert!(none.is_none(), "no silent pick between two rows");
        assert_eq!(named, 0);
        let hits = ambiguous.expect("the candidates ride back");
        assert_eq!(hits.len(), 2, "both candidates, newest first");
        assert_eq!(hits[0].label, "w-b");
        assert_eq!(hits[1].label, "w-a");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The verb-domain filter over raw handle hits (wave 817): exactly one
    /// hit of the verb's kind resolves; several refuse with the whole
    /// candidate list; foreign kinds never leak through — a workflow's or
    /// a task's handle must not approve (815) and neither may open a
    /// letter.
    #[test]
    fn handle_kind_filter_resolves_its_own_and_refuses_ambiguity() {
        let mk = |kind: &'static str, id: &str, label: &str| HandleHit {
            kind,
            id: id.into(),
            label: label.into(),
            state: None,
        };
        // One message among foreign kinds: it resolves, no fake ambiguity.
        let hits = vec![
            mk("workflow", "aaaaaaaa-0000-0000-0000-000000000001", "w-a"),
            mk("task", "aaaaaaaa-1111-0000-0000-000000000002", "dialog"),
            mk("message", "aaaaaaaa-2222-0000-0000-000000000003", "review"),
        ];
        let (id, ambiguous) = resolve_kind(hits, "message");
        assert_eq!(
            id.as_deref(),
            Some("aaaaaaaa-2222-0000-0000-000000000003"),
            "the letter's handle opens the letter"
        );
        assert!(ambiguous.is_none(), "one own-kind hit is not ambiguity");
        // Two letters sharing the prefix: refuse, naming both.
        let hits = vec![
            mk("message", "aaaaaaaa-2222-0000-0000-000000000003", "review"),
            mk("message", "aaaaaaaa-3333-0000-0000-000000000004", "notes"),
        ];
        let (id, ambiguous) = resolve_kind(hits, "message");
        assert!(id.is_none(), "no silent pick between two letters");
        assert_eq!(
            ambiguous.expect("the candidates ride back").len(),
            2,
            "both letters named, never one guessed"
        );
        // A workflow's handle alone: no letter opens, no fake ambiguity.
        let hits = vec![mk(
            "workflow",
            "aaaaaaaa-0000-0000-0000-000000000001",
            "w-a",
        )];
        let (id, ambiguous) = resolve_kind(hits, "message");
        assert!(
            id.is_none() && ambiguous.is_none(),
            "a workflow's handle never opens a letter"
        );
    }

    /// `inbox --full` takes the id8 the list speaks (the wave-817 live
    /// find: the same id8 `drover log` accepted was a dead key one verb
    /// over). A workflow's or a task's handle never opens a letter; the
    /// full-id path is unchanged; a too-short token falls to the
    /// exact-word honesty.
    #[test]
    fn inbox_full_resolves_the_row_s_handle_and_never_a_workflow_s() {
        let dir = std::env::temp_dir().join(format!("drover-env817-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("env817.db"));
        let w = drover_core::workflow::Workflow {
            id: "aedd2bf8-027c-4f1c-8604-cb2363cea5e5".into(),
            name: "w817".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        assert!(store.insert(&w).unwrap());
        store
            .track_resume_task(
                "local",
                "Fleet-chat",
                "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7",
            )
            .unwrap();
        let env = store
            .queue_envelope("local", "review", "look", "me")
            .unwrap();
        // The row's id8 opens the letter.
        let (found, ambiguous) =
            resolve_envelope(&store, &drover_core::engine::short_id(&env.id)).unwrap();
        assert_eq!(
            found.as_deref(),
            Some(env.id.as_str()),
            "the handle the list prints opens the verb"
        );
        assert!(ambiguous.is_none());
        // The full id path is unchanged.
        let (full, _) = resolve_envelope(&store, &env.id).unwrap();
        assert_eq!(full.as_deref(), Some(env.id.as_str()));
        // A workflow's handle and a task's handle never open a letter.
        assert!(
            resolve_envelope(&store, &drover_core::engine::short_id(&w.id))
                .unwrap()
                .0
                .is_none(),
            "a workflow's handle is not a letter key"
        );
        assert!(
            resolve_envelope(
                &store,
                &drover_core::engine::short_id("6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7")
            )
            .unwrap()
            .0
            .is_none(),
            "a task's handle is not a letter key"
        );
        // Too short to be a key: the exact-word honesty answers.
        assert!(resolve_envelope(&store, "fd5").unwrap().0.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The `drover inbox` row speaks the id8 handle — the 811/814/815
    /// currency the whole product reads — and no full uuid rides the
    /// quick-scan surface. The grid holds: the handle keeps its 9 columns.
    #[test]
    fn inbox_row_speaks_the_id8_handle() {
        use drover_core::envelope::Envelope;
        let e = Envelope {
            id: "fd56291c-e794-4161-aa3d-c6490dfc86ba".into(),
            to_agent: "local".into(),
            topic: "w817probe".into(),
            payload: "p".into(),
            from: "drover-kkk".into(),
            state: "delivered".into(),
            task_id: Some("10809ef7-ad81-413e-b011-03536a7191a6".into()),
            reply: None,
            created_at: 0,
            delivered_at: Some(1),
            delivery_note: None,
        };
        let row = inbox_row(&e, 90_000);
        assert!(row.contains("fd56291c"), "the row speaks the handle: {row}");
        assert!(
            !row.contains("fd56291c-e794"),
            "no full uuid on the human surface: {row}"
        );
        let id_cell = row.split(' ').next().expect("id cell first").len();
        assert!(id_cell <= 9, "the handle keeps its cell: {row}");
    }

    /// The row is a GRID: a 39-char topic, a 39-char destination and a
    /// 100-day age each keep their cell — no pad-only column pushes the
    /// later ones off the layout (the 812 class; the 817 row carried
    /// pad-only topic/host cells and an unbounded age word). Multibyte
    /// input rides the same columns (the 738 lesson).
    #[test]
    fn inbox_row_holds_its_grid_on_long_cells_and_old_letters() {
        use drover_core::envelope::Envelope;
        let mk = |topic: &str, to: &str, created: u64| Envelope {
            id: "fd56291c-e794-4161-aa3d-c6490dfc86ba".into(),
            to_agent: to.into(),
            topic: topic.into(),
            payload: "p".into(),
            from: "drover-kkk".into(),
            state: "queued".into(),
            task_id: None,
            reply: None,
            created_at: created,
            delivered_at: None,
            delivery_note: None,
        };
        let long_topic = "w819-really-long-topic-name-for-the-grid-check-39";
        let long_to = "w819-really-long-agent-name-for-grid-check";
        // A fixed "created" instant so the ages read as intentions.
        let created = 1_000_000_000u64;
        // now 100 days after creation: the days word saturates.
        let row = inbox_row(
            &mk(long_topic, long_to, created),
            created + 100 * 86_400_000,
        );
        // The `→` separator sits at its column: 9 (id) + 1 (sep) + 10 (verdict)
        // + 1 (sep) + 10 (topic) + 1 (sep) = index 32.
        assert_eq!(
            row.chars().nth(32),
            Some('→'),
            "the verdict and topic cells hold their columns: {row}"
        );
        assert!(
            row.contains("queued"),
            "the verdict cell speaks the class: {row}"
        );
        assert!(
            !row.contains(long_topic),
            "the topic rides its cell, not the row: {row}"
        );
        assert!(row.contains("w819-rea…"), "trimmed to 8+…: {row}");
        assert!(
            !row.contains(long_to),
            "the destination rides its cell: {row}"
        );
        // Age cell: 7 columns right-aligned, days saturate at the cap.
        assert!(row.contains("99d+"), "the age saturates honestly: {row}");
        assert!(
            !row.contains("100d") && !row.contains("2400h"),
            "no unbounded age word: {row}"
        );
        // Multibyte: the same columns, no panic (the 738 lesson).
        let row = inbox_row(
            &mk(
                "привет-кириллица-очень-длинная-тема-для-сет",
                "local",
                created,
            ),
            created + 90_000,
        );
        assert_eq!(
            row.chars().nth(32),
            Some('→'),
            "cyrillic keeps the grid: {row}"
        );
        // A numeric age keeps its own ≤7 contract (23h 59m = 86_340_000 ms).
        let row = inbox_row(&mk("t", "local", created), created + 86_340_000);
        assert!(
            row.contains("23h 59m"),
            "the numeric branch reads as before: {row}"
        );
    }

    /// The `drover log` header's human slot for a message speaks the
    /// TOPIC (the word the queue line says) — the full uuid already sits
    /// in the machine slot and repeating it as the "name" said nothing
    /// twice. An empty topic (legal since 723) falls to the destination.
    #[test]
    fn message_owner_name_speaks_the_topic() {
        use drover_core::envelope::Envelope;
        let mk = |topic: &str, to: &str| Envelope {
            id: "fd56291c-e794-4161-aa3d-c6490dfc86ba".into(),
            to_agent: to.into(),
            topic: topic.into(),
            payload: "p".into(),
            from: "drover-kkk".into(),
            state: "queued".into(),
            task_id: None,
            reply: None,
            created_at: 1,
            delivered_at: None,
            delivery_note: None,
        };
        assert_eq!(
            message_owner_name(&mk("w817probe", "local")),
            "message 'w817probe'",
            "the topic is the human slot"
        );
        assert_eq!(
            message_owner_name(&mk("", "kkk")),
            "message → kkk",
            "an empty topic falls to the destination"
        );
    }

    /// The evidence face answers the board's own question (the 1127 law,
    /// the log edition): the header carries the run's state and the
    /// holder arrow through the SAME `holder` derivation the board and
    /// `drover list` speak — after reading the trail, "where does the run
    /// stand NOW" no longer needs a second verb. Every holder lane exact,
    /// and a reference that is NOT a workflow keeps the bare header (a
    /// letter's and a resumed task's states speak on their own faces).
    #[test]
    fn the_log_header_answers_where_the_run_stands_now() {
        let now = drover_core::now_ms();
        let base = Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e398".into(),
            name: "w1128".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "reply ok".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: None,
            fired_task_status: None,
        };
        // Parked at the gate → you.
        let mut wf = base.clone();
        wf.state = "needs_human:no sources — the join is vacuously met: approve to dispatch".into();
        assert_eq!(
            log_header(&wf.id, Some(&wf), ""),
            "== 6c85dafb-f2f1-4a34-ae20-4e900039e398 (w1128) — needs_human:no sources — the join is vacuously met: approve to dispatch → you =="
        );
        // Armed with a future wake deadline → the deadline holds the step.
        let mut wf = base.clone();
        wf.require_gate = false;
        wf.wake_at = Some(now + 60_000);
        assert_eq!(
            log_header(&wf.id, Some(&wf), ""),
            "== 6c85dafb-f2f1-4a34-ae20-4e900039e398 (w1128) — armed → wake =="
        );
        // Armed ungated, no pending timer → the dst host holds the fire.
        let mut wf = base.clone();
        wf.require_gate = false;
        assert_eq!(
            log_header(&wf.id, Some(&wf), ""),
            "== 6c85dafb-f2f1-4a34-ae20-4e900039e398 (w1128) — armed → local =="
        );
        // Fired: the dst still holds the iteration.
        let mut wf = base.clone();
        wf.require_gate = false;
        wf.state = "fired".into();
        wf.iterations = 1;
        wf.fired_task = Some("aaaaaaaa-1111-0000-0000-000000000001".into());
        assert_eq!(
            log_header(&wf.id, Some(&wf), ""),
            "== 6c85dafb-f2f1-4a34-ae20-4e900039e398 (w1128) — fired → local =="
        );
        // Ended: the ending speaks itself, twice, as the board's row does.
        let mut wf = base.clone();
        wf.require_gate = false;
        wf.state = "ended:done".into();
        assert_eq!(
            log_header(&wf.id, Some(&wf), ""),
            "== 6c85dafb-f2f1-4a34-ae20-4e900039e398 (w1128) — ended:done → done =="
        );
        // NOT a workflow — a letter or a resumed task keeps the bare
        // header (the fallback name rides; no state leg to speak).
        assert_eq!(
            log_header("task-9", None, "resumed \"d\" on local"),
            "== task-9 (resumed \"d\" on local) =="
        );
        assert_eq!(
            log_header("env-1", None, "message 'w817probe'"),
            "== env-1 (message 'w817probe') =="
        );
    }

    #[test]
    fn the_task_handle_header_rides_the_owner_row_every_currency() {
        // The 1161 live find: `drover log <fired-task-id8>` printed the
        // workflow's whole trail under a BARE header — the 1127 law
        // (the header answers where the run stands) stopped at the
        // workflow currency, and the journal/card handle — the README's
        // own example — still needed the state re-derived from the
        // events it just showed. The header's row now rides the same
        // bridge the trail rides; the letter and the resumed task keep
        // their own faces.
        let dir = std::env::temp_dir().join(format!("drover-loghdr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("loghdr.db"));
        let mut wf = Workflow {
            id: "dddddddd-0000-4000-8000-00000000e116".into(),
            name: "aud1".into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "audit probe".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        assert!(store.insert(&wf).unwrap());
        let current = "eeeeeeee-0000-4000-8000-00000000e116";
        let superseded = "ffffffff-0000-4000-8000-00000000e116";
        assert!(
            store.set_fired(&wf.id, superseded, 1).unwrap(),
            "the fire lands"
        );
        assert!(
            store.redispatch(&wf.id, current, 2).unwrap(),
            "the re-fire lands"
        );
        // The run ends; the handle book keeps both keys.
        store
            .set_ended(&wf.id, drover_core::workflow::Ending::Done, None)
            .unwrap();
        wf.state = "ended:done".into();
        wf.iterations = 2;
        wf.fired_task = Some(current.into());

        // Every fired currency resolves to the OWNER row.
        for task in [current, superseded] {
            let direct = store.get(task).unwrap();
            let owner = header_wf_row(&store, task, direct)
                .expect("the fired handle carries the owner row");
            assert_eq!(owner.id, wf.id, "the owner of {task}");
        }
        // The direct hit still wins for the workflow currency.
        wf.fired_task = Some(current.into());
        let direct = store.get(&wf.id).unwrap();
        assert_eq!(
            header_wf_row(&store, &wf.id, direct.clone())
                .expect("direct")
                .id,
            wf.id,
            "the workflow's own row — no bridge needed"
        );
        // And the header, fed the owner row, speaks where the run
        // stands — the reference stays the handle the operator typed.
        let owner = header_wf_row(&store, current, store.get(current).unwrap()).expect("owner");
        assert_eq!(
            log_header(current, Some(&owner), "aud1"),
            "== eeeeeeee-0000-4000-8000-00000000e116 (aud1) — ended:done → done =="
        );
        // A letter's dispatched task: no workflow-fired task — None, the
        // bare header stands (the envelope's arc speaks on its own face).
        let env = store
            .queue_envelope("local", "review", "look", "me")
            .unwrap();
        let letter_task = "10809ef7-ad81-413e-b011-03536a7191a6";
        store.set_envelope_delivered(&env.id, letter_task).unwrap();
        assert!(header_wf_row(&store, letter_task, store.get(letter_task).unwrap()).is_none());
        // A resumed dialog's task: the same None (the live header answers).
        let resumed = "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7";
        store
            .track_resume_task("local", "Fleet-chat", resumed)
            .unwrap();
        assert!(header_wf_row(&store, resumed, store.get(resumed).unwrap()).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The tasks row's words (the third family's machine face): the
    /// store's OWN status leads, the host's own word rides beside while
    /// live (the 1022 hang was a `live` task whose word never moved —
    /// the diagnosis wanted exactly that cell), the stamps say when —
    /// `since` the birth while live, `ended` when the poll saw the end.
    /// No clamps: an empty dialog prints empty (the door always names
    /// the work).
    #[test]
    fn the_tasks_row_speaks_status_host_and_the_stamps() {
        let rt =
            |status: &str, dialog: &str, word: Option<&str>, created: u64, ended: Option<u64>| {
                ResumeTask {
                    id: 1,
                    agent: "local".into(),
                    dialog: dialog.into(),
                    task_id: "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7".into(),
                    announced: true,
                    status: status.into(),
                    created_at: created,
                    ended_at: ended,
                    status_word: word.map(|w| w.into()),
                    status_word_at: created,
                }
            };
        // Live with the host's word: the 1022-diagnosis shape. The stamp
        // speaks the machine's own offset (wave 1421) — the row's currency
        // and `drover log`'s are the same clock.
        assert_eq!(
            tasks_row(&rt(
                "live",
                "Echo w1132",
                Some("running"),
                1_796_904_125_000,
                None
            )),
            format!(
                "6ed42fbf   live     local      Echo w1132  since {} · running",
                age_stamp_in(1_796_904_125_000, drover_core::local_offset_secs())
            )
        );
        // Live, never probed: no invented word, just the birth stamp.
        assert_eq!(
            tasks_row(&rt("live", "Echo w1132", None, 0, None)),
            format!(
                "6ed42fbf   live     local      Echo w1132  since {}",
                age_stamp_in(0, drover_core::local_offset_secs())
            )
        );
        // Ended: the poll's end stamp, no host word.
        assert_eq!(
            tasks_row(&rt(
                "done",
                "Echo w1132",
                Some("running"),
                0,
                Some(86_400_000)
            )),
            format!(
                "6ed42fbf   done     local      Echo w1132  ended {}",
                age_stamp_in(86_400_000, drover_core::local_offset_secs())
            )
        );
        // Stalled (the 1022 ceiling's own word) and a long dialog clipped
        // to the family's cell (shorten's ellipsis is one budgeted column).
        let mut long = rt(
            "stalled",
            "a very long dialog label that keeps going well past the cell budget",
            None,
            0,
            None,
        );
        long.task_id = "aaaaaaaa-1111-0000-0000-000000000001".into();
        let row = tasks_row(&long);
        assert!(
            row.starts_with("aaaaaaaa   stalled  local      "),
            "the id8 and the status lead the row: {row}"
        );
        assert!(
            row.contains("…"),
            "the dialog rides shortened, not raw: {row}"
        );
    }

    /// The resumed task's header words carry the state: the 1128 law kept
    /// this reference bare because the state "spoke on its own face" — but
    /// that face was the transcript (the LLM's), unreachable to a script,
    /// and a live task's trail is empty by design. The status rides where
    /// the machine reads.
    #[test]
    fn a_task_reference_name_carries_the_status() {
        let rt = |status: &str| ResumeTask {
            id: 1,
            agent: "local".into(),
            dialog: "Echo w1132".into(),
            task_id: "6ed42fbf-b4d6-4de0-84d3-f9c320fb9bd7".into(),
            announced: true,
            status: status.into(),
            created_at: 0,
            ended_at: None,
            status_word: None,
            status_word_at: 0,
        };
        assert_eq!(
            task_reference_name(&rt("live")),
            "resumed \"Echo w1132\" on local — live"
        );
        assert_eq!(
            task_reference_name(&rt("failed")),
            "resumed \"Echo w1132\" on local — failed"
        );
    }

    /// The machine's JSON mouth answers the board's question (the 1130
    /// parity): each dump row carries `holder` beside EVERY legacy field —
    /// the scripts' old reads (`.[].state`, `.[].note`, …) stay byte-stable,
    /// the new key rides the SAME derivation the board and `drover list`
    /// speak. The holder table exact per state, the key set complete.
    #[test]
    fn the_dump_row_speaks_the_holder_beside_every_legacy_field() {
        let now = drover_core::now_ms();
        let wf = |state: &str, gate: bool, wake: Option<u64>| Workflow {
            id: "6c85dafb-f2f1-4a34-ae20-4e900039e397".into(),
            name: "w1130".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: gate,
            state: state.into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: wake,
            fired_task_status: None,
        };
        let row = dump_row(&wf("needs_human:x", true, None)).unwrap();
        assert_eq!(row["holder"], "you", "a parked gate answers you: {row}");
        // The ALWAYS-present legacy keys all ride — a script's existing
        // reads are safe. (The Option fields — fired_task/note/wake_at/
        // fired_task_status — skip when None: the pre-existing dump
        // contract, asserted below on a row that carries them.)
        for key in [
            "id",
            "name",
            "state",
            "sources",
            "join",
            "dst_agent",
            "prompt",
            "verify",
            "max_iterations",
            "require_gate",
            "iterations",
            "created_at",
            "state_changed_at",
        ] {
            assert!(
                row.get(key).is_some(),
                "the legacy key `{key}` still rides: {row}"
            );
        }
        // An Option-carrying row: the skip-if-none fields ride when Some,
        // beside the holder.
        let mut with_opts = wf("armed", false, Some(now + 60_000));
        with_opts.fired_task = Some("aaaaaaaa-1111-0000-0000-000000000009".into());
        with_opts.note = Some("progress".into());
        with_opts.fired_task_status = Some("running".into());
        let row = dump_row(&with_opts).unwrap();
        for key in ["fired_task", "note", "wake_at", "fired_task_status"] {
            assert!(
                row.get(key).is_some(),
                "the present `{key}` rides beside the holder: {row}"
            );
        }
        let row = dump_row(&wf("armed", false, Some(now + 60_000))).unwrap();
        assert_eq!(row["holder"], "wake", "a pending timer answers wake: {row}");
        let row = dump_row(&wf("armed", false, None)).unwrap();
        assert_eq!(
            row["holder"], "local",
            "an ungated armed run answers its dst as typed: {row}"
        );
        let row = dump_row(&wf("ended:done", false, None)).unwrap();
        assert_eq!(row["holder"], "done", "an ending speaks itself: {row}");
    }

    /// The inbox row's tail (wave 742): a queued letter speaks its newest
    /// delivery why instead of the bare word `queued` — the quick-scan
    /// surface must tell "fresh" from "the host refuses". The reply still
    /// wins; other states keep the bare word.
    #[test]
    fn inbox_tail_says_the_delivery_why_on_a_stuck_letter() {
        use drover_core::envelope::Envelope;
        let mk = |state: &str, reply: Option<&str>, note: Option<&str>| Envelope {
            id: "e".into(),
            to_agent: "kkk".into(),
            topic: "t".into(),
            payload: "p".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: 1,
            delivered_at: None,
            delivery_note: note.map(std::convert::Into::into),
        };
        let stuck = mk(
            "queued",
            None,
            Some("delivery retry: autonomous mode is not enabled"),
        );
        assert_eq!(
            inbox_tail(&stuck),
            "delivery retry: autonomous mode is not enabled",
            "the why replaces the bare `queued`"
        );
        let answered = mk(
            "replied",
            Some("the answer"),
            Some("delivery retry: ancient"),
        );
        assert_eq!(inbox_tail(&answered), "the answer", "the reply wins");
        let fresh = mk("queued", None, None);
        assert_eq!(
            inbox_tail(&fresh),
            "p",
            "no why — the payload's head previews (the verdict owns its cell)"
        );
        let failed = mk("failed", None, None);
        assert_eq!(
            inbox_tail(&failed),
            "p",
            "a spent letter without words previews its payload too"
        );
        // The delivered carrier's why (the wave-968/970 surface): a dead
        // host holding the answer speaks on the row's tail the same way a
        // stuck queued letter does — "delivered" alone read as fresh.
        let quiet = mk(
            "delivered",
            None,
            Some("the answer did not come from local: probe timed out — still waiting"),
        );
        assert_eq!(
            inbox_tail(&quiet),
            "the answer did not come from local: probe timed out — still waiting",
            "the silence replaces the bare `delivered`"
        );
        let landed = mk("delivered", None, None);
        assert_eq!(
            inbox_tail(&landed),
            "p",
            "a clean landed letter previews its payload — the class rides the verdict cell"
        );
    }

    /// The row's VERDICT cell: the UI row leads with its mark
    /// (◐/→/✓/✗) — the scripting surface used to carry no verdict at
    /// all, so a replied letter read like a failure why unless you
    /// divined the tail. The class word rides its own grid cell now,
    /// and the tail's fallback previews the payload's head instead of
    /// saying the class twice.
    #[test]
    fn inbox_row_speaks_the_verdict_and_the_tail_previews() {
        use drover_core::envelope::Envelope;
        let mk = |state: &str, reply: Option<&str>, note: Option<&str>| Envelope {
            id: "e".into(),
            to_agent: "kkk".into(),
            topic: "t".into(),
            payload: "p".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: 1,
            delivered_at: None,
            delivery_note: note.map(std::convert::Into::into),
        };
        let now = 1_000_000_000u64;
        for state in ["queued", "delivered", "replied", "failed"] {
            let row = inbox_row(&mk(state, None, None), now);
            assert!(
                row.contains(state),
                "the verdict cell speaks the class: {row}"
            );
        }
        // A replied letter's tail is the ANSWER — distinguishable now by
        // the verdict cell beside it (the old row had neither).
        let row = inbox_row(&mk("replied", Some("the answer"), None), now);
        assert!(
            row.contains("the answer"),
            "the reply rides the tail: {row}"
        );
        // A stuck letter names its why, not a bare class.
        let row = inbox_row(
            &mk("queued", None, Some("delivery retry: host refuses")),
            now,
        );
        assert!(
            row.contains("delivery retry"),
            "the why rides the tail: {row}"
        );
        // A fresh letter previews its payload's HEAD — one row, one line.
        let mut fresh = mk("queued", None, None);
        fresh.payload = "deploy the fleet\nsecond line".into();
        let row = inbox_row(&fresh, now);
        assert!(row.contains("deploy the fleet"), "the payload head: {row}");
        assert!(
            !row.contains("second line"),
            "the tail stays one line: {row}"
        );
    }

    /// The `--full` dump speaks the state WORDS beside the machine class
    /// (the bare `failed` was the 1105 form — a withdrawal rendered as a
    /// plain failure), carries the engine's newest why on its own line,
    /// and a withdrawal gets NO reply section (a stop is not an answer).
    /// The payload stays verbatim — the pipe consumes the real bytes.
    #[test]
    fn the_full_dump_speaks_the_cause_and_skips_the_withdrawn_reply() {
        use drover_core::envelope::{Envelope, WITHDRAWN_BY_OPERATOR};
        let mk = |state: &str, reply: Option<&str>, note: Option<&str>| Envelope {
            id: "e".into(),
            to_agent: "kkk".into(),
            topic: "t".into(),
            payload: "the body".into(),
            from: "drover-kkk".into(),
            state: state.into(),
            task_id: None,
            reply: reply.map(std::convert::Into::into),
            created_at: 1,
            delivered_at: None,
            delivery_note: note.map(std::convert::Into::into),
        };
        // WITHDRAWN: the cause rides the state line, the reply section is
        // absent, the payload stays verbatim.
        let withdrawn = mk("failed", Some(WITHDRAWN_BY_OPERATOR), None);
        let lines = inbox_full_lines(&withdrawn);
        let joined = lines.join("\n");
        assert!(
            joined.contains("state failed — withdrawn by operator"),
            "the class AND the cause: {joined}"
        );
        assert!(
            !lines.iter().any(|l| l.contains("--- reply ---")),
            "a stop is not an answer: {joined}"
        );
        assert!(
            joined.contains("the body"),
            "the payload stays verbatim: {joined}"
        );
        // STUCK QUEUED: the words beside the class, the newest why on its
        // own line (the 742 word was invisible in this dump).
        let stuck = mk("queued", None, Some("delivery retry: host refuses"));
        let lines = inbox_full_lines(&stuck);
        let joined = lines.join("\n");
        assert!(
            joined.contains("state queued — waiting for delivery"),
            "the words beside the class: {joined}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l == "note delivery retry: host refuses"),
            "the engine's why rides its own line: {joined}"
        );
        // REPLIED: the words say answered, the answer keeps its section.
        let replied = mk("replied", Some("the answer"), None);
        let joined = inbox_full_lines(&replied).join("\n");
        assert!(joined.contains("state replied — answered"), "{joined}");
        assert!(
            joined.contains("--- reply ---") && joined.contains("the answer"),
            "the answer keeps its section: {joined}"
        );
        // CLEAN LANDED: the words, and no note line when the store holds
        // no why.
        let lines = inbox_full_lines(&mk("delivered", None, None));
        assert!(
            lines
                .join("\n")
                .contains("state delivered — in the agent's context"),
            "the words: {lines:?}"
        );
        assert!(
            !lines.iter().any(|l| l.starts_with("note ")),
            "no why — no note line: {lines:?}"
        );
    }
}

#[cfg(test)]
mod doc_gate_tests {
    /// Wave 875: the audit's plain `cargo doc --no-deps` must FAIL on a doc
    /// warning, not just print one. The 165/750 class recurred a third time
    /// (867 rode 868–874 unseen) because plain doc builds exit 0 while
    /// printing, and CI's `-D warnings` gate is a surface nobody watches.
    /// The gate therefore lives in the workspace Cargo.toml
    /// (`[workspace.lints.rustdoc]`, every warn-by-default lint denied) and
    /// each member wires `workspace = true`. This pin keeps the table and
    /// the wiring from being dropped: deleting either goes red HERE, in the
    /// gate everybody runs, not only in doc builds.
    #[test]
    fn the_workspace_denies_rustdoc_warnings_and_every_member_wires_it() {
        let ws = include_str!("../../../Cargo.toml");
        let table_body = ws
            .split("[workspace.lints.rustdoc]")
            .nth(1)
            .expect("the [workspace.lints.rustdoc] table must exist");
        // The table runs to the next workspace section (or EOF); its keys
        // are the warn-by-default rustdoc lints — the exact set CI's
        // RUSTDOCFLAGS=-D warnings catches, no fewer, no more.
        let table = table_body
            .split("\n[")
            .next()
            .expect("the table body is non-empty");
        for lint in [
            "bare_urls",
            "broken_footnote",
            "broken_intra_doc_links",
            "invalid_codeblock_attributes",
            "invalid_html_tags",
            "invalid_markdown_table",
            "invalid_rust_codeblocks",
            "private_intra_doc_links",
            "redundant_explicit_links",
            "unused_footnote_definition",
        ] {
            let key_line = table
                .lines()
                .any(|l| l.trim().starts_with(lint) && l.contains("\"deny\""));
            assert!(key_line, "rustdoc lint {lint} must be denied: {table}");
        }
        for (member, manifest) in [
            ("drover-core", include_str!("../../drover-core/Cargo.toml")),
            ("drover-tui", include_str!("../Cargo.toml")),
            ("drover-app", include_str!("../../drover-app/Cargo.toml")),
        ] {
            let wired = manifest
                .split("[lints]")
                .nth(1)
                .map(|body| {
                    body.split("\n[")
                        .next()
                        .expect("the [lints] body is non-empty")
                        .lines()
                        .any(|l| l.trim() == "workspace = true")
                })
                .unwrap_or(false);
            assert!(wired, "{member} must wire the workspace lints");
        }
    }
}
