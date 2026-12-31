//! Orchestrator event journal (P2 #9) — `F3` opens the tail of what the
//! engine/peer observed: connection lifecycle, hosts joining/leaving, task
//! transitions, auto-scans. Type to filter by host or text — the letters
//! type from the first keystroke (the 1176 law; `j/k/g/G` are typeable,
//! the footer and HELP speak the same), `↑↓`/`PgUp/PgDn` move the rows,
//! `Home/End` jump the ends, `esc` close. `X` on a row that a
//! LIVE resumed task speaks through stops that task on the host (wave 770
//! — the hanging resumes of 767/769 died by kill -9 outside the product).
//! `T` on a row a task speaks through — a resumed dialog's task (771) or a
//! fired workflow's task (772) — opens that task's full transcript. ⏎ on a
//! row that names a workflow (fired/re-fired by task id, parked/ended by
//! uuid) lands the board cursor on it, and a resumed dialog's row opens
//! its host in the tree — every row that speaks a thing is a door to it
//! (wave 879).
//!
//! The board collected these lines for a long time with nobody reading them;
//! the console is what finally looks at the pipe. The filter is substring +
//! case-insensitive across the host and the line, so `kkk` narrows to one
//! host and `fail` to failed transitions. Empty query = everything.

use crate::text_editor::TextEditor;
use crate::ui::{shorten, toast, Action, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::board::JournalLine;
use drover_core::store::ResumeTask;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

/// Default page size for `PgUp/PgDn` inside the journal.
pub const JOURNAL_PAGE: usize = 10;

/// Does an event match the query (substring, case-insensitive) against the
/// host and the line? Empty query matches everything.
pub fn matches(line: &JournalLine, query: &str) -> bool {
    let q = query.to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    line.agent
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase()
        .contains(&q)
        || line.line.to_ascii_lowercase().contains(&q)
}

/// The events the console shows for a query — order preserved (newest first,
/// as the peer reports them); empty query is the fast path.
pub fn visible<'a>(entries: &'a [JournalLine], query: &str) -> Vec<&'a JournalLine> {
    if query.is_empty() {
        return entries.iter().collect();
    }
    entries.iter().filter(|e| matches(e, query)).collect()
}

/// The words a journal row verb speaks when its row is missing (the 841
/// rule — the footer advertises `X stop · T read`, and on an empty list
/// both used to just reopen with no words). The situation decides: an
/// empty journal says events land as they happen; rows the filter hides
/// say so (the render's own "no events match" line, echoed).
pub(crate) fn row_missing_words(entries: &[JournalLine]) -> String {
    if entries.is_empty() {
        "the journal is empty — events land as they happen".into()
    } else {
        "no rows match the filter".into()
    }
}

/// Clamp a cursor to a list length (guards render and selection after the
/// visible set shrinks).
pub fn clamp_cursor(cursor: usize, n: usize) -> usize {
    if n == 0 {
        0
    } else {
        cursor.min(n - 1)
    }
}

/// Move a cursor by `delta` rows (negative up), clamped to `[0, n-1]`.
pub fn move_cursor(cursor: usize, n: usize, delta: i64) -> usize {
    clamp_cursor((cursor as i64 + delta).max(0) as usize, n)
}

/// Refresh an open journal against the board's live entry list (P2 #9
/// dobór): the F3 modal stays open and keeps up with events the engine/peer
/// add while you watch, instead of freezing at the open-time snapshot. `live`
/// is newest-first (as the peer reports); the stored `entries` are replaced
/// in place.
///
/// Cursor policy: if the user is pinned at the newest end (`cursor == 0`)
/// they stay there, so fresh events stream in at the top and are always
/// visible; if they scrolled into history, the highlighted row follows a
/// fixed entry down as new arrivals push the list (anchor by content).
pub fn refresh(entries: &mut Vec<JournalLine>, live: &[JournalLine], cursor: &mut usize) {
    let was = std::mem::replace(entries, live.to_vec());
    if was.is_empty() {
        *cursor = 0;
        return;
    }
    if *cursor == 0 {
        return; // following the newest: the top stays the newest
    }
    let live_len = live.len();
    let delta = live_len as isize - was.len() as isize;
    *cursor = ((*cursor as isize) + delta).clamp(0, live_len.saturating_sub(1) as isize) as usize;
}

/// The first row of a `h`-row window that keeps the cursor visible (with one
/// row of context between it and the bottom of the window).
pub fn window_start(cursor: usize, h: usize) -> usize {
    if h == 0 {
        return 0;
    }
    cursor.saturating_sub(h - 1)
}

/// Relative age of an event ("42s", "5m 3s", "2h 4m", "1d 2h") for the row.
/// Seconds matter here: the journal is read minutes after the fact, so a
/// minute-granular age ("0m") would hide exactly what changed.
pub fn age(ms: u64) -> String {
    let total_s = ms / 1000;
    let (m, s) = (total_s / 60, total_s % 60);
    let (h, m) = (m / 60, m % 60);
    let (d, h) = (h / 24, h % 24);
    if d > 0 {
        // The age cell pads to 8 (`{age:>8}`) — 7 chars by construction.
        // Numeric days past "98d 23h" (8 chars already at 99) would shove
        // the row grid the same way the host cell's pad-only format did;
        // a corrupt future timestamp saturates into huge day counts too.
        // The saturating word stays honest about "more".
        if d > 98 {
            return "99d+".into();
        }
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

/// The host cell of a journal row: EXACTLY 16 columns for any roster name —
/// short names pad, long names truncate with `…` (the fleet-search family
/// contract `{:<W}` + `shorten`, wave 786). The row grid is sel(2) +
/// age(9) + host(16) = the 27-col PREFIX the hscroll math assumes; a
/// pad-only `{host:<16}` let a long `--name` shove the line text right,
/// desynced ←/→ scrolling, and left a ragged text column (the fix rides
/// wave 811's "the journal speaks names" — the cell now holds the grid it
/// names).
pub(crate) fn host_cell(host: &str) -> String {
    // Pad by DISPLAY COLUMNS (wave 932, the 871 discipline in this family's
    // own cell): `shorten` caps the cut at 16 columns, but a wide-glyph name
    // is 2 cells per char — a char-counted `{:<16}` pad under-padded it and
    // the grid drifted right past the 27 columns the hscroll math assumes.
    let cell = shorten(host, 16);
    let pad = 16usize.saturating_sub(unicode_width::UnicodeWidthStr::width(cell.as_str()));
    let mut out = cell;
    for _ in 0..pad {
        out.push(' ');
    }
    out
}

/// The resume-task row a journal row points at, if any: the resume
/// family's rows carry the task's short id (`resumed "…" on <agent> →
/// task <id8>`, `task <id8> queued|running on <agent>`), and the CALLER's
/// row list is the truth about what the door may touch — the `X` stop
/// (770) passes the LIVE rows only (an ended task cannot be stopped), the
/// `T` transcript door (771) passes ALL rows (an ended task's output is
/// still worth reading). An 8-char id is a prefix match by design; the
/// confirm question names the dialog and the host, so the operator sees
/// WHAT they stop. Pure (unit-tested).
pub fn resume_row_target<'a>(rows: &'a [ResumeTask], row: &JournalLine) -> Option<&'a ResumeTask> {
    rows.iter().find(|rt| {
        row.line
            .contains(&drover_core::engine::short_id(&rt.task_id))
    })
}

/// The fired workflow a journal row points at, if any: the fired/re-fired
/// lines carry the task's short id (`workflow N fired · iter i/max → <id8>
/// on <dst>`), and the store's fired-task workflows are the truth (wave
/// 772). Same contract as [`resume_row_target`]: the CALLER's list is what
/// the door may touch. The NAME leg (wave 1019, live find: the operator
/// sat on an `ended` row, pressed T and was refused while the task's
/// transcript existed): the ended/stalled/tick-error lines name the
/// workflow — the same parse the ⏎ door rides ([`line_workflow_name`]) —
/// and a UNIQUE name with a fired task reads its transcript too. An
/// AMBIGUOUS name (several runs) is not an address for a silent verb:
/// `None` — and [`row_verbs`] then leaves `T read` unsold (the 909 rule,
/// the verb edition: the ⏎ door's own name leg keeps its spoken refusal).
/// Pure (unit-tested).
pub fn workflow_row_target<'a>(
    wfs: &'a [drover_core::workflow::Workflow],
    row: &JournalLine,
) -> Option<&'a drover_core::workflow::Workflow> {
    if let Some(wf) = wfs.iter().find(|wf| {
        wf.fired_task
            .as_deref()
            .is_some_and(|t| row.line.contains(&drover_core::engine::short_id(t)))
    }) {
        return Some(wf);
    }
    let name = line_workflow_name(&row.line)?;
    let hits: Vec<&drover_core::workflow::Workflow> = wfs
        .iter()
        .filter(|wf| wf.name == name && wf.fired_task.is_some())
        .collect();
    if hits.len() == 1 {
        Some(hits[0])
    } else {
        None
    }
}

/// The SELECTED row's verb truth (wave 773): `X` stops a live resumed
/// task, `T` reads any task row (a resume — live or ended — or a fired
/// workflow's task). Local store reads, recomputed at open / on every
/// key / on the per-frame live refresh — a hint that refuses is a small
/// lie, so the footer carries exactly what acts here.
pub(crate) fn row_verbs(
    store: &drover_core::store::Store,
    row: Option<&JournalLine>,
) -> (bool, bool) {
    let Some(row) = row else {
        return (false, false);
    };
    let live = store.live_resume_tasks().unwrap_or_default();
    let can_stop = resume_row_target(&live, row).is_some();
    let all = store.all_resume_tasks().unwrap_or_default();
    let wfs = store.fired_task_workflows().unwrap_or_default();
    let can_read =
        resume_row_target(&all, row).is_some() || workflow_row_target(&wfs, row).is_some();
    (can_stop, can_read)
}

/// Where a journal row's door leads (wave 879): a resumed dialog's row
/// names its HOST (the tree), a workflow's row names the BOARD row —
/// fired/re-fired lines carry the task's short id (the store's book, the
/// [`workflow_row_target`] truth), and the armed/parked/ended/stalled
/// lines carry the workflow's NAME (the [`line_workflow_name`] leg, the
/// name the store resolves — the gate park is the row the operator most
/// wants to reach, `!! N needs you` and the journal speak of the same
/// thing; the birth row from wave 1422 opens its row the same way).
/// Precedence mirrors the `T` door: resume first, then the book, then the
/// uuid. `None` = the row speaks about nothing a surface holds
/// (connection noise, scans, roster churn) — ⏎ says so and stays.
#[derive(Debug)]
pub enum RowJump {
    /// Open this workflow on the board, the cursor on its row.
    Workflow { id: String, name: String },
    /// Open the hosts tree, the cursor on this host.
    Host(String),
}

/// The workflow NAME a lifecycle line speaks (`workflow N armed/fired/
/// ended/stalled/parked/tick error …`) — the token up to the next known
/// verb. The journal rows carry the NAME (the human handle), not the uuid;
/// fired lines additionally carry the task's short id (the
/// [`workflow_row_target`] leg). Pure (unit-tested).
#[must_use]
pub fn line_workflow_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("workflow ")?;
    let cut = [
        " fired",
        " re-fired",
        " armed",
        " ended",
        " stalled",
        " tick error",
        " parked",
    ]
    .iter()
    .filter_map(|k| rest.find(k))
    .min()?;
    Some(rest[..cut].trim_end())
}

/// The selected row's door — [`resume_row_target`]/[`workflow_row_target`]
/// for the reachables plus the name leg for the parked/ended/stalled
/// lines. The workflow list is the STORE's full history (a parked gate
/// row never fired — a fired-task filter would never hold it). The name
/// leg speaks the resolver's truth (the wave-909 rule, the display
/// edition): a name that answers to SEVERAL workflows is not an address —
/// `Err` with honest words, never a silent first-row ride (two runs of
/// the same name sit in the store's history; the first match would open a
/// run the journal row never spoke about). `Ok(None)` = the row speaks
/// about nothing a surface holds (connection noise, scans, roster churn)
/// — ⏎ says so and stays. Pure (unit-tested).
pub fn row_door(
    resume_rows: &[ResumeTask],
    wfs: &[drover_core::workflow::Workflow],
    row: &JournalLine,
) -> Result<Option<RowJump>, String> {
    if let Some(rt) = resume_row_target(resume_rows, row) {
        return Ok(Some(RowJump::Host(rt.agent.clone())));
    }
    if let Some(wf) = workflow_row_target(wfs, row) {
        return Ok(Some(RowJump::Workflow {
            id: wf.id.clone(),
            name: wf.name.clone(),
        }));
    }
    if let Some(name) = line_workflow_name(&row.line) {
        let hits: Vec<&drover_core::workflow::Workflow> =
            wfs.iter().filter(|wf| wf.name == name).collect();
        return match hits.len() {
            0 => Ok(None),
            1 => Ok(Some(RowJump::Workflow {
                id: hits[0].id.clone(),
                name: hits[0].name.clone(),
            })),
            n => Err(format!(
                "'{name}' names {n} workflows — the name is ambiguous, open the row from the board"
            )),
        };
    }
    Ok(None)
}

/// Whether the footer may advertise `⏎ open` for the row under the
/// cursor — the 773 rule (a hint that refuses is a small lie), the
/// door edition. Bounded store reads, computed at paint.
pub(crate) fn row_can_open(store: &drover_core::store::Store, row: Option<&JournalLine>) -> bool {
    let Some(row) = row else {
        return false;
    };
    let all = store.all_resume_tasks().unwrap_or_default();
    let wfs = store.list().unwrap_or_default();
    matches!(row_door(&all, &wfs, row), Ok(Some(_)))
}

/// The workflow's journal door (wave 881, shared in 882): the F3 journal
/// opened with the filter prefilled to the workflow's NAME — the currency
/// its lifecycle lines speak (`workflow <name> parked/fired/ended`) — so
/// the newest line of exactly this run sits under the cursor. The board
/// row's `J` and the full-screen contract's `J` share this one
/// construction. The X/T verbs ask the FILTER's first row (the live
/// refresh's own contract, 773) — a fired run advertises its transcript,
/// an ended one without an id8 keeps quiet.
pub(crate) fn open_workflow_journal(
    ui: &mut Ui,
    journal: Vec<JournalLine>,
    wf: &drover_core::workflow::Workflow,
) {
    let query = TextEditor::new(wf.name.as_str(), false);
    let (can_stop, can_read) = {
        let rows = visible(&journal, query.as_str());
        row_verbs(&ui.store, rows.first().copied())
    };
    ui.modal = Some(Modal::Journal {
        entries: journal,
        query,
        cursor: 0,
        can_stop,
        can_read,
        hx: 0,
    });
}

/// The journal modal's keys — the interactive layer over the pure
/// filtering: the filter is a REAL EDITOR FROM THE FIRST KEYSTROKE (the
/// 795 law, extended to this family by wave 1176 — the inbox never stole
/// a letter, and a query that begins with `j`/`k`/`g`/`G` was
/// untypeable from an empty line: "joined" landed as "oined", the live
/// find of the 1175 pass). The letters serve the query; the ROW
/// NAVIGATION lives on the keys that never collide with text: ↑↓ move,
/// PgUp/PgDn page (both ALWAYS — with text too, the 884 rule's other
/// half), Home/End jump the ends; ←/→ hscroll long lines while the
/// query is empty (the hint paints only where a line actually
/// overflows — wave 890) and move the CARET once it has text (wave
/// 793). X/T are NOT letters: they act on the row the cursor sits on —
/// mid-filter too (the filter found that row; there is no arrow
/// substitute for stop/read; there is no lowercase twin left behind —
/// every letter types now, and `X`/`T` stay verbs). The editor itself
/// is wave 793's: ctrl+a/e ends, ctrl+u/k/w/d kill/delete mid-line —
/// not append-only. esc closes, and so does F3 again (the opener
/// toggles — the 759 family).
pub(crate) fn journal_key(
    ui: &mut Ui,
    entries: Vec<drover_core::board::JournalLine>,
    mut query: TextEditor,
    mut cursor: usize,
    hx: usize,
    key: &KeyEvent,
) -> Result<()> {
    let n = visible(&entries, query.as_str()).len();
    cursor = clamp_cursor(cursor, n);
    // Write the mutated state back after every edit; the Esc/Enter
    // arms close outright and never re-create the modal. The LETTERS
    // are the filter's from the first keystroke (wave 1176 — the 795
    // law family-wide; the old empty-query browse arms ate the first
    // `j` of "joined"): they fall through to the editor arm and TYPE.
    // The ROW NAVIGATION lives on the keys that never collide with
    // text: ↑↓ move, PgUp/PgDn page, Home/End jump the ends — always
    // (the 884 rule's other half: with text too). X/T stay row verbs
    // on any query state (no arrow substitute). ←/→ scroll long lines
    // horizontally (P2 #9 dobór) while the query is empty; once it has
    // text they move the CARET (the editor owns them, wave 793). F3 is
    // the journal's own opener: pressed again it closes — but that arm
    // lives ABOVE the swallow, in the surface-verb intercept (ui.rs,
    // the 1311 wave): the whole 759 family works over the reading
    // modals, and the repeat landed here once and ate the next keys
    // into its filter (the 890 live trap).
    let reopen = |ui: &mut Ui,
                  entries: Vec<drover_core::board::JournalLine>,
                  query: TextEditor,
                  cursor: usize,
                  hx: usize| {
        // Wave 773: every re-open recomputes the row's verb truth — the
        // footer hints follow the cursor and the filter.
        let sel = crate::journal::visible(&entries, query.as_str())
            .get(cursor)
            .copied();
        let (can_stop, can_read) = crate::journal::row_verbs(&ui.store, sel);
        ui.modal = Some(Modal::Journal {
            entries,
            query,
            cursor,
            can_stop,
            can_read,
            hx,
        });
    };
    match key.code {
        KeyCode::Left if query.as_str().is_empty() => {
            reopen(ui, entries, query, cursor, hx.saturating_sub(1));
            Ok(())
        }
        KeyCode::Right if query.as_str().is_empty() => {
            reopen(ui, entries, query, cursor, hx.saturating_add(1));
            Ok(())
        }
        KeyCode::Down => {
            reopen(
                ui,
                entries,
                query,
                crate::journal::move_cursor(cursor, n, 1),
                hx,
            );
            Ok(())
        }
        KeyCode::Up => {
            reopen(
                ui,
                entries,
                query,
                crate::journal::move_cursor(cursor, n, -1),
                hx,
            );
            Ok(())
        }
        KeyCode::PageDown => {
            reopen(
                ui,
                entries,
                query,
                crate::journal::move_cursor(cursor, n, crate::journal::JOURNAL_PAGE as i64),
                hx,
            );
            Ok(())
        }
        KeyCode::PageUp => {
            reopen(
                ui,
                entries,
                query,
                crate::journal::move_cursor(cursor, n, -(crate::journal::JOURNAL_PAGE as i64)),
                hx,
            );
            Ok(())
        }
        KeyCode::Home => {
            reopen(ui, entries, query, 0, hx);
            Ok(())
        }
        KeyCode::End => {
            reopen(ui, entries, query, n.saturating_sub(1), hx);
            Ok(())
        }
        KeyCode::Char('X') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            // STOP the live resumed task this row speaks about (wave 770,
            // the waves-767/769 pain): the row the cursor is on is the
            // thing you mean — INCLUDING mid-filter (the filter found it;
            // the verb acts on what the filter found, wave 880's flow).
            // The store's live rows decide — anything else refuses
            // honestly and the journal STAYS OPEN (no resurrecting, no
            // lost filter). Lowercase x keeps feeding the filter:
            // matching is case-insensitive, nothing is lost (only a
            // capital X mid-word reads as the verb — wave 884's j/k/g/G
            // boundary does NOT extend here: X/T have no arrow
            // substitute).
            let Some(selected) = crate::journal::visible(&entries, query.as_str())
                .get(cursor)
                .copied()
            else {
                // The dispatcher already took the modal — an early return
                // here would CLOSE the journal silently (the invisible-
                // modal class, found by the wave-793 pins: press X with a
                // typed filter matching nothing). Reopen unchanged instead:
                // the modal stays, the key honestly refuses — and SPEAKS
                // (the 841 rule: the footer advertises `X stop`; a verb
                // with no row under it says the situation's words).
                toast(ui, row_missing_words(&entries), true);
                reopen(ui, entries, query, cursor, hx);
                return Ok(());
            };
            let live = ui.store.live_resume_tasks().unwrap_or_default();
            match resume_row_target(&live, selected) {
                Some(rt) => {
                    // The question names the dialog and the host — the
                    // operator confirms a CONCRETE stop, never an id
                    // alone (the peer uuid lesson, wave 766). The clip
                    // speaks DISPLAY COLUMNS (the 868/872 discipline): a
                    // wide-glyph title rode twice its 40-char budget into
                    // the question and blew the confirm popup wide; a
                    // glyph straddling the cut drops.
                    let title = crate::ui::shorten(
                        &drover_core::workflow::strip_ansi(rt.dialog.trim()),
                        40,
                    );
                    ui.modal = Some(Modal::Confirm {
                        question: format!(
                            "stop the resumed \"{title}\" task {} on {}?",
                            drover_core::engine::short_id(&rt.task_id),
                            rt.agent
                        ),
                        then_do: Box::new(Action::StopResumeTask {
                            task: rt.task_id.clone(),
                            host: rt.agent.clone(),
                        }),
                        // The question replaces the journal — resolving it
                        // (yes or no) hands the journal BACK (wave 800, the
                        // live find: answering the stop question closed the
                        // journal to nothing). The held journal wakes fresh:
                        // the render pre-step re-reads the board each frame.
                        restore: Some(Box::new(Modal::Journal {
                            entries,
                            query,
                            cursor,
                            can_stop: true,
                            can_read: true,
                            hx,
                        })),
                    });
                }
                None => {
                    toast(
                        ui,
                        "X stops a live resumed task — this row is not one".into(),
                        true,
                    );
                }
            }
            Ok(())
        }
        KeyCode::Char('T') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            // READ the resumed task this row speaks about, in full (wave
            // 771): the receipt door 768 gave the CLI (`drover log
            // <task-id>`) now opens from the row itself — the operator
            // watches the work in the journal, the evidence should live
            // there too. Ended rows match too (ALL resume rows): a host
            // that forgot the task falls back to the store's receipt.
            // Like X: the verb acts mid-filter (no arrow substitute);
            // lowercase t types, matching is case-insensitive.
            let Some(selected) = crate::journal::visible(&entries, query.as_str())
                .get(cursor)
                .copied()
            else {
                // Same as X: an early return would silently close the
                // journal (the modal is already taken) — reopen unchanged,
                // with the situation's words (the 841 rule: the footer
                // advertises `T read`; a verb with no row speaks).
                toast(ui, row_missing_words(&entries), true);
                reopen(ui, entries, query, cursor, hx);
                return Ok(());
            };
            let rows = ui.store.all_resume_tasks().unwrap_or_default();
            if let Some(rt) = resume_row_target(&rows, selected) {
                // Wave 843 (the 800 family): the transcript REPLACES the
                // journal — the held journal rides in the modal and esc
                // returns it (a reading surface never closes itself; the
                // X door's restore, generalized to the T door).
                let restore = Some(Box::new(Modal::Journal {
                    entries,
                    query,
                    cursor,
                    can_stop: true,
                    can_read: true,
                    hx,
                }));
                crate::ui::open_resume_transcript(ui, rt, restore);
                return Ok(());
            }
            // Wave 772: the same door for a FIRED workflow's task — the
            // fired/re-fired line's short id names the workflow's own task,
            // the board's `t` transcript opens from here too (verify
            // journal rides, the title is the workflow's name).
            let wfs = ui.store.fired_task_workflows().unwrap_or_default();
            match workflow_row_target(&wfs, selected) {
                Some(wf) => {
                    let restore = Some(Box::new(Modal::Journal {
                        entries,
                        query,
                        cursor,
                        can_stop: true,
                        can_read: true,
                        hx,
                    }));
                    crate::ui::open_task_transcript(ui, wf, restore);
                }
                None => {
                    toast(
                        ui,
                        "T reads a fired or resumed task's transcript — this row is not one".into(),
                        true,
                    );
                }
            }
            Ok(())
        }
        KeyCode::Backspace | KeyCode::Char(_) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            query.handle_key(key);
            let n = visible(&entries, query.as_str()).len();
            reopen(ui, entries, query, clamp_cursor(cursor, n), hx);
            Ok(())
        }
        KeyCode::Enter => {
            // The row's DOOR (wave 879): ⏎ opens what the row speaks of —
            // a workflow on the board (the cursor rides to its row; the
            // gate park's park-line is the same NEEDS YOU the header
            // shouts), a resumed dialog's host in the tree. A row with no
            // door refuses in words and STAYS (the X/T contract: the
            // dispatcher already took the modal — an early return here
            // would close the journal silently; reopen unchanged). Esc
            // remains the plain close.
            let Some(selected) = crate::journal::visible(&entries, query.as_str())
                .get(cursor)
                .copied()
            else {
                toast(ui, row_missing_words(&entries), true);
                reopen(ui, entries, query, cursor, hx);
                return Ok(());
            };
            let resume_rows = ui.store.all_resume_tasks().unwrap_or_default();
            let wfs = ui.store.list().unwrap_or_default();
            match row_door(&resume_rows, &wfs, selected) {
                Ok(Some(RowJump::Workflow { id, name })) => {
                    let board = ui.board.blocking_read().clone();
                    let rows = crate::workflows::wf_rows(&board, ui);
                    match rows.iter().position(|(w, _)| w.id == id) {
                        Some(i) => {
                            // The landing IS the feedback: [2] under the
                            // cursor's row, the contract panel beside it.
                            ui.modal = None;
                            ui.view = crate::ui::View::Workflows;
                            ui.record_wf_sel(&board, i);
                        }
                        None => {
                            // The board is a snapshot and the filter narrows
                            // it: the words name which one bit (the 872
                            // discipline — hidden is NOT absent).
                            let on_board = board.workflows.iter().any(|w| w.id == id);
                            toast(
                                ui,
                                if on_board {
                                    crate::workflows::FILTER_HIDES_EVERY_ROW.to_string()
                                } else {
                                    format!("workflow {name} is not on the board (yet)")
                                },
                                true,
                            );
                            reopen(ui, entries, query, cursor, hx);
                        }
                    }
                }
                Ok(Some(RowJump::Host(name))) => {
                    let board = ui.board.blocking_read().clone();
                    match crate::hosts::aim_hosts_at(ui, &board, &name) {
                        Ok(()) => {
                            ui.modal = None;
                            ui.view = crate::ui::View::Hosts;
                        }
                        Err(words) => {
                            // The name answers to several hosts (or left the
                            // roster) — the resolver's words refuse the ride
                            // (the wave-909 rule, the landing edition) and
                            // the journal STAYS (esc remains the close).
                            toast(ui, words, true);
                            reopen(ui, entries, query, cursor, hx);
                        }
                    }
                }
                Ok(None) => {
                    toast(
                        ui,
                        "⏎ opens the row's workflow or host — this row names neither".into(),
                        true,
                    );
                    reopen(ui, entries, query, cursor, hx);
                }
                Err(words) => {
                    // The name answers to several workflows — an address it
                    // is not (the wave-909 rule, the display edition): the
                    // words say so and the journal STAYS (the dispatcher
                    // already took the modal; esc remains the close).
                    toast(ui, words, true);
                    reopen(ui, entries, query, cursor, hx);
                }
            }
            Ok(())
        }
        KeyCode::Esc => {
            ui.modal = None;
            Ok(())
        }
        _ => {
            // The filter is a REAL editor (wave 793): ←/→ with a typed
            // query move the caret (the empty line browses — the hscroll
            // arms above), Delete and the ctrl-chords (a/e/u/k/w/d/y)
            // edit mid-line. TRUE = the editor's grammar — re-clamp the
            // window; FALSE = a foreign key (an F-chord, paging) — the
            // modal stays open, unchanged — never re-created out from
            // under the operator.
            if query.handle_key(key) {
                let n = visible(&entries, query.as_str()).len();
                reopen(ui, entries, query, clamp_cursor(cursor, n), hx);
            } else {
                reopen(ui, entries, query, cursor, hx);
            }
            Ok(())
        }
    }
}

// === the modal's own renderer (the wave-147 mirror) =======================

/// Render the event journal (P2 #9): a query line, then the windowed event
/// rows with the selected one highlighted. Newest on top (the board reports
/// newest first); age is relative — seconds matter, the journal is read right
/// after the fact.
#[allow(clippy::too_many_arguments)] // a renderer needs its inputs
pub(crate) fn render_journal(
    f: &mut ratatui::Frame,
    area: Rect,
    entries: &[drover_core::board::JournalLine],
    query: &TextEditor,
    cursor: &mut usize,
    hx: &mut usize,
    // The selected row's verb truth (wave 773): the footer advertises
    // X/T only where the keys ACT — a hint that refuses is a small lie.
    // `can_open` rides the same rule (wave 879): computed at PAINT from
    // the row under the cursor, the freshest possible truth.
    can_stop: bool,
    can_read: bool,
    can_open: bool,
) {
    let filtered = crate::journal::visible(entries, query.as_str());
    let n = filtered.len();
    *cursor = crate::journal::clamp_cursor(*cursor, n);

    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.saturating_sub(3).max(1);
    let start = crate::journal::window_start(*cursor, body_h);
    let now = drover_core::now_ms();
    // P2 #9 dobór: ←/→ scroll long lines horizontally. The row prefix is
    // 27 cols (▸ / age / host); the line gets the rest. hx clamps against
    // the widest VISIBLE line (a narrowed filter re-clamps — no drift).
    let inner_w = area.width.saturating_sub(2) as usize;
    const PREFIX: usize = 2 + 9 + 16;
    let line_w = inner_w.saturating_sub(PREFIX);
    let widest = filtered
        .iter()
        .map(|e| unicode_width::UnicodeWidthStr::width(e.line.as_str()))
        .max()
        .unwrap_or(0);
    *hx = crate::hscroll::clamp_h(*hx, widest, line_w);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    let suffix = format!("  {n} of {}", entries.len());
    rows.push(Line::from(crate::filter_line::filter_line_spans(
        "",
        query,
        &suffix,
        inner_w as u16,
        true,
    )));
    for (i, e) in filtered.iter().enumerate().skip(start).take(body_h) {
        let host = e.agent.as_deref().unwrap_or("relay");
        let age = crate::journal::age(now.saturating_sub(e.t));
        let sel = i == *cursor;
        rows.push(Line::from(vec![
            Span::styled(if sel { "▸ " } else { "  " }, Style::new().fg(PAL.accent)),
            Span::styled(format!("{age:>8} "), Style::new().fg(PAL.subtext)),
            Span::styled(
                host_cell(host),
                if sel {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.accent)
                },
            ),
            Span::styled(
                crate::hscroll::window(&e.line, *hx, line_w),
                if sel {
                    Style::new().fg(PAL.accent).bold()
                } else {
                    Style::new().fg(PAL.text)
                },
            ),
        ]));
    }
    if n == 0 {
        rows.push(Line::from(Span::styled(
            "no events match",
            Style::new().fg(PAL.subtext),
        )));
    }
    rows.push(Line::from(Span::styled(
        {
            // Wave 773: the footer speaks the row's verbs — X/T only where
            // they act, whole segments yield when narrow (the 741 rule;
            // the fixed 92-col modal gives an inner line of ~90). Wave 884:
            // the MOVEMENT letters serve the filter once it has text — the
            // movement words name what still moves (X/T keep acting on the
            // row mid-filter: no arrow substitute).
            let typing = !query.as_str().is_empty();
            let mut segs: Vec<String> = vec!["type to filter".into()];
            if can_stop {
                segs.push("X stop".into());
            }
            if can_read {
                segs.push("T read".into());
            }
            if can_open {
                segs.push("⏎ open".into());
            }
            if typing {
                segs.extend([
                    "↑↓ move".to_string(),
                    "PgUp/PgDn page".to_string(),
                    "←/→ caret".to_string(),
                    "esc close".to_string(),
                ]);
            } else {
                segs.extend([
                    "↑↓ move".to_string(),
                    "PgUp/PgDn page".to_string(),
                    "Home/End top/end".to_string(),
                ]);
                // The arrows are honest no-ops when every line fits the
                // window (the clamp refuses: widest ≤ line_w keeps x at 0)
                // — advertising a verb that cannot act is the 773 lie
                // (wave 890 live find: three → presses at 150 cols moved
                // nothing and the footer kept promising). The hint yields
                // with the narrow segments; the xN+ marker rides only on
                // real scroll.
                if widest > line_w {
                    segs.push(if *hx > 0 {
                        format!("←/→ hscroll · x{}+", *hx)
                    } else {
                        "←/→ hscroll".to_string()
                    });
                }
                segs.push("esc close".to_string());
            }
            crate::ui::verbs_line(area.width.saturating_sub(2) as usize, &segs, 1)
        },
        Style::new().fg(PAL.subtext),
    )));
    let title = if query.as_str().is_empty() {
        " event journal · live ".to_string()
    } else {
        format!(" event journal · {} ", query.as_str())
    };
    let p = Paragraph::new(rows)
        .block(
            Block::new()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(PAL.accent))
                .title(title),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(p, area);
}

#[cfg(test)]
mod render_smoke_tests {
    use super::*;

    fn frame_string(w: u16, h: u16, draw: impl FnOnce(&mut ratatui::Frame, Rect)) -> String {
        let backend = ratatui::backend::TestBackend::new(w, h);
        let mut term = ratatui::Terminal::new(backend).unwrap();
        term.draw(|f| draw(f, Rect::new(0, 0, w, h))).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn render_journal_paints_its_title_and_entry() {
        let entries = vec![JournalLine {
            t: drover_core::now_ms(),
            agent: Some("local".into()),
            line: "workflow wf-1 fired".into(),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(80, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(s.contains(" event journal · live "), "title: {s}");
        assert!(s.contains("workflow wf-1 fired"), "the entry renders: {s}");
    }

    /// The footer's `⏎ open` obeys the 773 rule: it paints only where the
    /// door EXISTS (computed at paint from the row under the cursor) — a
    /// hint that refuses is a small lie.
    #[test]
    fn the_footer_advertises_open_only_where_the_door_is() {
        // The hint rides in as `can_open` — computed at paint from the row
        // (the store read lives at the call site, ui.rs). Here: the flag's
        // honesty — it paints where true, nowhere else.
        let entries = vec![
            JournalLine {
                t: drover_core::now_ms(),
                agent: Some("local".into()),
                line: "workflow c9d1e2f3-1111-2222-3333-444455556666 parked at gate".into(),
            },
            JournalLine {
                t: drover_core::now_ms(),
                agent: Some("relay".into()),
                line: "host joined".into(),
            },
        ];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let with_door = frame_string(92, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                true,
            );
        });
        assert!(
            with_door.contains("⏎ open"),
            "a door row earns the hint: {with_door}"
        );
        let mut cursor = 1usize; // the noise row
        let without = frame_string(92, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(!without.contains("⏎ open"), "no door, no hint: {without}");
    }

    /// The hscroll hint obeys the same honesty (wave 890 live find): at a
    /// wide geometry the line window outgrows every line — the arrows are
    /// honest no-ops (the clamp keeps x at 0) and the footer must not
    /// advertise a verb that cannot act. Wide frame on purpose: at 80 cols
    /// the segment YIELDS to the width (the 741 rule) and the pin would
    /// prove nothing.
    #[test]
    fn the_footer_hides_hscroll_when_every_line_fits() {
        let entries = vec![JournalLine {
            t: drover_core::now_ms(),
            agent: Some("local".into()),
            line: "workflow wf-1 armed".into(),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(150, 30, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(
            !s.contains("hscroll"),
            "nothing overflows — no verb to sell: {s}"
        );
        assert!(s.contains("esc close"), "the footer still speaks: {s}");
    }

    /// And where a line DOES overflow the hint returns — with the `xN+`
    /// marker once the offset is real (the wave-19 machine, 871 columns).
    /// The pin paints the modal rect full-frame, so the window is 121
    /// columns of line; the 130-col line overflows, the footer fits.
    #[test]
    fn the_footer_advertises_hscroll_where_a_line_overflows() {
        let entries = vec![JournalLine {
            t: drover_core::now_ms(),
            agent: Some("local".into()),
            line: format!("workflow {} armed", "q".repeat(115)),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(150, 30, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(s.contains("←/→ hscroll"), "a wide line earns the hint: {s}");
        hx = 5;
        let scrolled = frame_string(150, 30, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(
            scrolled.contains("x5+"),
            "a real offset carries the marker: {scrolled}"
        );
        assert!(
            !scrolled.contains("workflow"),
            "the slice starts past the head: {scrolled}"
        );
    }

    /// Wave 884: once the query has text the letters are the filter's —
    /// the footer names what still moves (the 773 rule: a hint that
    /// lies about the keys is a lie).
    #[test]
    fn the_typed_footer_speaks_the_editors_movement() {
        let entries = vec![JournalLine {
            t: 0,
            agent: Some("local".into()),
            line: "task aaaa1111 running on local".into(),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(92, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::new("task", false),
                &mut cursor,
                &mut hx,
                true,
                true,
                false,
            );
        });
        assert!(s.contains("↑↓ move"), "the editor's movement words: {s}");
        assert!(s.contains("←/→ caret"), "the caret words: {s}");
        assert!(s.contains("X stop"), "the row verbs act mid-filter: {s}");
        assert!(
            !s.contains("j/k move"),
            "j/k do not move a typed filter: {s}"
        );
        assert!(
            !s.contains("g/G top"),
            "g/G do not jump a typed filter: {s}"
        );
    }

    /// A long roster name renders the TRUNCATED 16-col cell (family
    /// contract): the row grid holds and the full 30-char name never paints
    /// (old code drew it verbatim, shoving the line text right).
    #[test]
    fn a_long_host_name_renders_the_sixteen_column_cell() {
        let entries = vec![JournalLine {
            t: drover_core::now_ms(),
            agent: Some("w812-really-long-hostname-for-the-grid-check".into()),
            line: "left".into(),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(80, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(s.contains("w812-really-lon…"), "truncated cell: {s}");
        assert!(
            !s.contains("w812-really-long-hostname"),
            "full name leaked: {s}"
        );
    }

    #[test]
    fn the_footer_speaks_the_rows_verbs_only_where_they_act() {
        // Wave 773: X/T are advertised where they ACT — a hint that
        // refuses is a small lie.
        let entries = vec![JournalLine {
            t: 0,
            agent: Some("local".into()),
            line: "task aaaa1111 running on local".into(),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(92, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                true,
                true,
                false,
            );
        });
        assert!(s.contains("X stop"), "can_stop speaks: {s}");
        assert!(s.contains("T read"), "can_read speaks: {s}");
        let s = frame_string(92, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                false,
                false,
                false,
            );
        });
        assert!(!s.contains("X stop"), "no X where it cannot act: {s}");
        assert!(!s.contains("T read"), "no T where it cannot act: {s}");
    }

    #[test]
    fn the_footer_yields_whole_segments_when_narrow() {
        // The 741 rule for hint lines: a CLIPPED hint is a lie about the
        // keys; the wide-only segments give way WHOLE, `esc close` (kept)
        // survives the narrowest frame.
        let entries = vec![JournalLine {
            t: 0,
            agent: Some("local".into()),
            line: "task aaaa1111 running on local".into(),
        }];
        let mut cursor = 0usize;
        let mut hx = 0usize;
        let s = frame_string(34, 12, |f, a| {
            render_journal(
                f,
                a,
                &entries,
                &crate::text_editor::TextEditor::default(),
                &mut cursor,
                &mut hx,
                true,
                true,
                false,
            );
        });
        assert!(s.contains("esc close"), "the kept segment stays: {s}");
        assert!(
            s.contains("type to filter · esc close"),
            "the head segment + the kept tail: {s}"
        );
        assert!(
            !s.contains("X stop"),
            "middle segments yield whole, in tail order: {s}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn enter_key() -> KeyEvent {
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
    }

    /// THE wave-873 pin (the column discipline reaching the confirm
    /// question): a wide-glyph dialog title rode twice its 40-char
    /// budget into the question — 40 CJK chars are 80 columns, and the
    /// confirm popup grew to ~120 columns for a 40-column title. The
    /// clip speaks columns now (shorten: glyph boundary, honest …).
    #[test]
    fn x_on_a_cjk_titled_resume_row_keeps_the_question_at_its_column_budget() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let dialog = format!("проверь {}", "长".repeat(38)); // 47 chars — 84 columns
        ui.store
            .track_resume_task("local", &dialog, "task-aaaaw873-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-aaaaw873-rest-of-it");
        let entries = vec![ev(Some("local"), &format!("task {short} running on local"))];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: true,
            can_read: false,
            hx: 0,
        });
        journal_key(
            &mut ui,
            entries.clone(),
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('X'),
        )
        .unwrap();
        let Some(Modal::Confirm { question, .. }) = std::mem::take(&mut ui.modal) else {
            panic!("X on a live resume row must open the stop confirm");
        };
        let w = unicode_width::UnicodeWidthStr::width(question.as_str());
        assert!(
            w <= 95,
            "the CJK title rides its COLUMN budget, not its char count: {w} cols in {question:?}"
        );
        assert!(question.contains('…'), "the cut names itself: {question:?}");
        assert!(
            question.contains("local") && question.contains(&short),
            "the question still names the host and the task: {question:?}"
        );
    }

    /// The transcript modal's title rides the same column discipline:
    /// 48 wide-glyph chars painted 96 columns into a 92-col frame — the
    /// frame clipped the ellipsis off the tail. The cap is columns now.
    #[test]
    fn t_on_a_cjk_titled_resume_row_caps_the_title_at_columns() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let dialog = format!("диалог {}", "中".repeat(48)); // 49 chars — 97 columns
        ui.store
            .track_resume_task("local", &dialog, "task-ccccw873-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-ccccw873-rest-of-it");
        let entries = vec![ev(Some("local"), &format!("task {short} running on local"))];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: true,
            hx: 0,
        });
        journal_key(
            &mut ui,
            entries.clone(),
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('T'),
        )
        .unwrap();
        let Some(Modal::TaskTranscript { wf_name, .. }) = std::mem::take(&mut ui.modal) else {
            panic!("T on a resume row must open the transcript");
        };
        let w = unicode_width::UnicodeWidthStr::width(wf_name.as_str());
        assert!(
            w <= 48,
            "the title rides its COLUMN budget (the 92-col frame): {w} cols in {wf_name:?}"
        );
        assert!(wf_name.ends_with('…'), "the cut names itself: {wf_name:?}");
    }

    #[test]
    fn t_on_a_resume_row_opens_the_transcript_with_the_receipt() {
        // Wave 771: `T` reads the resumed task in FULL, from the row
        // itself — the store's receipt rides (the honest fallback when
        // the host no longer keeps the task), the TaskGet job is in
        // flight.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store
            .track_resume_task("local", "Echo w771-alive", "task-bbbb7771-rest-of-it")
            .unwrap();
        ui.store
            .record(
                "resume-ended",
                "task-bbbb7771-rest-of-it",
                "resumed \"Echo w771-alive\" on local — done\nalive-again",
            )
            .unwrap();
        let short = drover_core::engine::short_id("task-bbbb7771-rest-of-it");
        let entries = vec![ev(Some("local"), &format!("task {short} running on local"))];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('T'),
        )
        .unwrap();
        let Some(Modal::TaskTranscript {
            wf_name,
            job,
            receipt,
            task,
            ..
        }) = std::mem::take(&mut ui.modal)
        else {
            panic!("T on a resume row must open the transcript");
        };
        assert_eq!(wf_name, "Echo w771-alive", "the title is the dialog");
        assert!(job.is_some(), "the TaskGet job is in flight");
        assert!(task.is_none(), "the task arrives from the drain");
        assert!(receipt.is_some(), "the store's receipt rides");
    }

    /// The name leg the workflow rows ride on (`line_workflow_name`): a
    /// lifecycle line speaks its workflow's NAME — every known verb
    /// strips, non-workflow rows name nothing. Direct pins: the
    /// doc-comment's "unit-tested" claim is backed by a test of its own
    /// (the 0.14 rule — a claim no test backs is a doc lie waiting to
    /// rot; this one lived on `workflow_row_target`'s coattails).
    #[test]
    fn the_line_name_strips_every_lifecycle_verb_and_refuses_noise() {
        assert_eq!(
            line_workflow_name("workflow ship fired · iter 1/3 → t on prod"),
            Some("ship")
        );
        assert_eq!(
            line_workflow_name("workflow ship re-fired · iter 2/3 → t on prod"),
            Some("ship")
        );
        assert_eq!(line_workflow_name("workflow ship ended done"), Some("ship"));
        assert_eq!(line_workflow_name("workflow ship stalled"), Some("ship"));
        assert_eq!(
            line_workflow_name("workflow ship armed → prod"),
            Some("ship"),
            "the birth line (wave 1422) speaks its name too — the ⏎ door rides the same leg"
        );
        assert_eq!(
            line_workflow_name("workflow ship parked at gate: no sources — vacuously met"),
            Some("ship")
        );
        assert_eq!(
            line_workflow_name("workflow ship tick error — boom"),
            Some("ship")
        );
        assert_eq!(
            line_workflow_name("task abcd1234 ended done on prod"),
            None,
            "non-workflow rows name nothing"
        );
        assert_eq!(line_workflow_name(""), None);
    }

    /// The 879 door: ⏎ opens what the row speaks of. The pure map first —
    /// resume rows walk to the HOST, workflow rows (fired by the book's
    /// task id, parked/ended by the uuid in the line) walk to the BOARD,
    /// noise walks nowhere — then the real handler lands each door.
    #[test]
    fn the_row_door_walks_resume_then_book_then_uuid_then_nowhere() {
        let wf = |id: &str, name: &str, fired: Option<&str>| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: fired.map(Into::into),
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        let uuid = "a5f3c9d1-1111-2222-3333-444455556666";
        let booked = wf("wf-book", "booked", Some("task-aaaabook-rest-of-it"));
        let parked = wf(uuid, "w879-parked", None);
        let wfs = vec![booked, parked];
        let resume = vec![live("Echo w879-alive", "task-aaaares-rest-of-it")];
        let res_short = drover_core::engine::short_id("task-aaaares-rest-of-it");
        let book_short = drover_core::engine::short_id("task-aaaabook-rest-of-it");
        // A resumed row: the HOST door wins (the T-door precedence).
        match row_door(
            &resume,
            &wfs,
            &ev(Some("local"), &format!("task {res_short} running on local")),
        ) {
            Ok(Some(RowJump::Host(host))) => assert_eq!(host, "local", "the dialog's host"),
            other => panic!("resume row opens the host, got {other:?}"),
        }
        // A fired line: the book's task id names the workflow.
        match row_door(
            &[],
            &wfs,
            &ev(
                Some("local"),
                &format!("workflow wf-book fired · iter 1/1 → {book_short} on local"),
            ),
        ) {
            Ok(Some(RowJump::Workflow { id, name })) => {
                assert_eq!((id.as_str(), name.as_str()), ("wf-book", "booked"))
            }
            other => panic!("fired row opens the workflow, got {other:?}"),
        }
        // A parked-at-gate line: the NAME names the workflow — the row the
        // operator most wants to reach (the NEEDS YOU the header shouts).
        // The line shape is the engine's park_line (879).
        match row_door(
            &[],
            &wfs,
            &ev(
                Some("relay"),
                "workflow w879-parked parked at gate: no sources — the join is vacuously met: approve to dispatch",
            ),
        ) {
            Ok(Some(RowJump::Workflow { id, name })) => {
                assert_eq!((id.as_str(), name.as_str()), (uuid, "w879-parked"))
            }
            other => panic!("parked row opens the workflow, got {other:?}"),
        }
        // An ended line: the name leg too (the row lives in the ended group).
        match row_door(
            &[],
            &wfs,
            &ev(Some("local"), "workflow w879-parked ended done"),
        ) {
            Ok(Some(RowJump::Workflow { name, .. })) => assert_eq!(name, "w879-parked"),
            other => panic!("ended row opens the workflow, got {other:?}"),
        }
        // An ARMED line (the 1422 birth row): the name leg too — a birth
        // this console did not cause opens its row, the way a park does
        // (the operator reads the journal, the board answers where the
        // row stands).
        match row_door(
            &[],
            &wfs,
            &ev(Some("relay"), "workflow w879-parked armed → local"),
        ) {
            Ok(Some(RowJump::Workflow { id, name })) => {
                assert_eq!((id.as_str(), name.as_str()), (uuid, "w879-parked"))
            }
            other => panic!("armed row opens the workflow, got {other:?}"),
        }
        // A line that NAMES no workflow of ours is no door — even with the
        // prefix (a name the store never held must not jump somewhere).
        assert!(matches!(
            row_door(
                &[],
                &wfs,
                &ev(Some("relay"), "workflow stranger parked at gate")
            ),
            Ok(None)
        ));
        // Connection noise names nothing a surface holds.
        assert!(matches!(
            row_door(&resume, &wfs, &ev(Some("relay"), "host joined")),
            Ok(None)
        ));
    }

    /// The wave-909 rule, the display edition: the store's history may hold
    /// SEVERAL runs of one name (a cancelled run re-armed under the same
    /// name), and the lifecycle line speaks only the NAME. A first-match
    /// ride would open a run the row never spoke about — the door refuses
    /// with honest words instead, and the footer sells no `⏎ open` for it.
    /// The id8 leg (fired lines) is untouched: the task id is an address.
    #[test]
    fn a_duplicated_workflow_name_is_not_an_address_the_door_says_so() {
        let wf = |id: &str, name: &str| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "armed".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 1,
            state_changed_at: 1,
            wake_at: None,
            fired_task_status: None,
        };
        let older = wf("wf-old", "dup");
        let newer = wf("wf-new", "dup");
        let wfs = vec![older, newer];
        let err = row_door(&[], &wfs, &ev(Some("relay"), "workflow dup parked at gate"))
            .expect_err("a duplicated name is refused, never a silent first-row ride");
        assert!(
            err.contains("'dup' names 2 workflows") && err.contains("ambiguous"),
            "the words mirror the wire's: {err}"
        );
        assert!(
            !err.contains("wf-old") && !err.contains("wf-new"),
            "neither uuid is silently picked: {err}"
        );
        // The footer does not sell a door that refuses (the store's own
        // history is what the paint-time check reads).
        let (ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        for w in &wfs {
            ui.store.insert(w).unwrap();
        }
        let line = ev(Some("relay"), "workflow dup parked at gate");
        assert!(
            !row_can_open(&ui.store, Some(&line)),
            "no ⏎ open hint on an ambiguous row"
        );
        // A unique name still opens (the id8 leg would too — the pin above).
        let solo = vec![wf("wf-new", "dup")];
        match row_door(
            &[],
            &solo,
            &ev(Some("relay"), "workflow dup parked at gate"),
        ) {
            Ok(Some(RowJump::Workflow { id, .. })) => assert_eq!(id, "wf-new"),
            other => panic!("a unique name is an address, got {other:?}"),
        }
    }

    #[test]
    fn enter_lands_the_door_and_refuses_without_one() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let uuid = "b7c1d2e3-aaaa-bbbb-cccc-ddddeeeeffff";
        let wf = drover_core::workflow::Workflow {
            id: uuid.into(),
            name: "w879-door".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human:no sources — the join is vacuously met".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        };
        let _ = ui.store.insert(&wf);
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![wf];
        }
        // ⏎ on the park line (the engine's park_line shape — the NAME, the
        // journal row the park now speaks, wave 879): the journal closes,
        // [2] opens with the cursor ON that workflow (the recorded aim —
        // the 780 currency).
        let entries = vec![ev(
            Some("relay"),
            "workflow w879-door parked at gate: no sources — the join is vacuously met: approve to dispatch",
        )];
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &enter_key(),
        )
        .unwrap();
        assert!(ui.modal.is_none(), "the door closes the journal");
        assert_eq!(ui.view, crate::ui::View::Workflows, "the board opens");
        assert_eq!(ui.wf_sel_id, uuid, "the cursor aims the spoken workflow");
        // A resumed row: the host lands in the tree (the roster has local).
        ui.view = crate::ui::View::Screen;
        ui.store
            .track_resume_task("local", "Echo w879-host", "task-aaaahost-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-aaaahost-rest-of-it");
        let entries = vec![ev(
            Some("local"),
            &format!("resumed \"Echo w879-host\" on local → task {short}"),
        )];
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &enter_key(),
        )
        .unwrap();
        assert_eq!(
            ui.view,
            crate::ui::View::Hosts,
            "the tree opens on the host"
        );
        assert!(ui.modal.is_none());
        // A host the roster does not hold: the words speak, the journal
        // STAYS (the invisible-modal class).
        ui.store
            .track_resume_task("ghost", "Echo ghost", "task-aaaagh-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-aaaagh-rest-of-it");
        let entries = vec![ev(
            Some("ghost"),
            &format!("resumed \"Echo ghost\" on ghost → task {short}"),
        )];
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &enter_key(),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "a refused door keeps the journal open"
        );
        assert!(ui
            .toasts
            .iter()
            .any(|t| t.text().contains("not in the roster")));
        // Twins share one name (two consoles on one machine): the landing
        // is the resolver's truth — the name is not an address, the words
        // refuse, the journal STAYS (the wave-909 rule, the landing
        // edition). The roster's ORDER must not decide: the first twin
        // never swallows the ride silently.
        ui.store
            .track_resume_task("dup", "Echo dup-twin", "task-aaaadup-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-aaaadup-rest-of-it");
        {
            let mut b = ui.board.blocking_write();
            let mut first = crate::ui::direct_mode_tests::agent("dup");
            first.id = "twin-a".into();
            let mut second = crate::ui::direct_mode_tests::agent("dup");
            second.id = "twin-b".into();
            b.agents = vec![first, second];
        }
        let entries = vec![ev(
            Some("dup"),
            &format!("resumed \"Echo dup-twin\" on dup → task {short}"),
        )];
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &enter_key(),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "an ambiguous host door keeps the journal open"
        );
        assert!(
            ui.toasts.iter().any(|t| {
                t.text().contains("'dup' names 2 hosts") && t.text().contains("ambiguous")
            }),
            "the resolver's words refuse the landing: {:?}",
            ui.toasts
        );
        // A UNIQUE name still lands on its host (the resolver, not luck):
        // collapse the twins to one and the same row rides again.
        {
            let mut b = ui.board.blocking_write();
            let mut solo = crate::ui::direct_mode_tests::agent("dup");
            solo.id = "twin-b".into();
            b.agents = vec![solo];
        }
        let entries = vec![ev(
            Some("dup"),
            &format!("resumed \"Echo dup-twin\" on dup → task {short}"),
        )];
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &enter_key(),
        )
        .unwrap();
        assert_eq!(
            ui.view,
            crate::ui::View::Hosts,
            "a unique name is an address — the tree opens on the host"
        );
        assert!(ui.modal.is_none());
        // A noise row: the refusal speaks and the journal stays.
        let entries = vec![ev(Some("relay"), "host joined")];
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &enter_key(),
        )
        .unwrap();
        assert!(matches!(ui.modal, Some(Modal::Journal { .. })));
        assert!(
            ui.toasts.iter().any(|t| t.text().contains("names neither")),
            "the no-door refusal speaks"
        );
    }

    #[test]
    fn t_on_a_non_resume_row_refuses_and_keeps_the_journal_open() {
        // The honest refusal: T reads resumed-task rows only, the journal
        // stays open (the invisible-modal class), the toast says why.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev(Some("local"), "host joined")];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('T'),
        )
        .unwrap();
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "a refusal keeps the journal open"
        );
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("not one") && t.text().contains("transcript")),
            "the refusal speaks: {:?}",
            ui.toasts.iter().map(|t| t.text()).collect::<Vec<_>>()
        );
    }

    fn mk_wf(id: &str, prompt: &str) -> drover_core::workflow::Workflow {
        drover_core::workflow::Workflow {
            id: id.into(),
            name: id.into(),
            sources: Vec::new(),
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: prompt.into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 0,
            wake_at: None,
            fired_task_status: None,
        }
    }

    #[test]
    fn workflow_row_target_matches_fired_lines_by_id_lifecycle_by_name() {
        // Wave 772: the fired/re-fired line's short id names the
        // workflow's task — T opens the board's own transcript door from
        // the journal. Wave 1019: the LIFECYCLE lines (ended/stalled/…)
        // name the workflow — a unique name with a fired task reads it
        // (the name-leg pin lives below).
        let mut wf = mk_wf("w772", "echo w772-alive");
        wf.fired_task = Some("task-cccc7772-rest-of-it".into());
        let short = drover_core::engine::short_id("task-cccc7772-rest-of-it");
        let fired = ev(
            Some("local"),
            &format!("workflow w772 fired · iter 1/1 → {short} on local"),
        );
        assert!(workflow_row_target(&[wf.clone()], &fired).is_some());
        let refired = ev(
            Some("local"),
            &format!("workflow w772 re-fired · iter 2/3 → {short} on local"),
        );
        assert!(workflow_row_target(&[wf.clone()], &refired).is_some());
        let plain = ev(Some("local"), "host joined");
        assert!(workflow_row_target(&[wf], &plain).is_none());
        // A workflow WITHOUT a fired task matches nothing.
        let bare = mk_wf("w772b", "echo bare");
        assert!(workflow_row_target(&[bare], &fired).is_none());
    }

    #[test]
    fn the_ended_rows_name_reads_the_task_too() {
        // Wave 1019 (live find): the operator sat on an `ended` row,
        // pressed T and was refused while the task's transcript existed —
        // the line names the workflow, and a UNIQUE name with a fired
        // task reads it. An ambiguous name (several runs) is not an
        // address for a silent verb: None — `row_verbs` then leaves
        // `T read` unsold (the 909 rule, the verb edition; the ⏎ door's
        // own name leg keeps its SPOKEN refusal). A workflow without a
        // fired task never reads.
        let mut wf = mk_wf("w1019", "echo alive");
        wf.fired_task = Some("task-dddd1019-rest-of-it".into());
        let ended = ev(Some("local"), "workflow w1019 ended done");
        assert!(
            workflow_row_target(&[wf.clone()], &ended).is_some(),
            "the ended row reads the workflow's task by its name"
        );
        let stalled = ev(Some("local"), "workflow w1019 stalled");
        assert!(workflow_row_target(&[wf.clone()], &stalled).is_some());
        let mut twin = mk_wf("w1019", "echo again");
        twin.fired_task = Some("task-dddd1019-twin-run".into());
        assert!(
            workflow_row_target(&[wf.clone(), twin], &ended).is_none(),
            "an ambiguous name is not an address for a silent verb"
        );
        let bare = mk_wf("w1019p", "echo parked");
        let parked = ev(
            Some("local"),
            "workflow w1019p parked at gate: no sources — vacuously met",
        );
        assert!(
            workflow_row_target(&[bare], &parked).is_none(),
            "a workflow without a fired task never reads"
        );
    }

    #[test]
    fn the_doors_words_survive_the_matchers_name_leg() {
        // The ⏎ door rides the matcher first: with the name leg added, a
        // unique ended name must door exactly as before (the same
        // workflow), and an ambiguous name must STILL fall through to the
        // door's own leg and speak the 909 refusal.
        let mut wf = mk_wf("w1019", "echo alive");
        wf.fired_task = Some("task-dddd1019-rest-of-it".into());
        let ended = ev(Some("local"), "workflow w1019 ended done");
        match row_door(&[], &[wf.clone()], &ended) {
            Ok(Some(RowJump::Workflow { name, .. })) => assert_eq!(name, "w1019"),
            other => panic!("the unique ended name doors to the board: {other:?}"),
        }
        let mut twin = mk_wf("w1019", "echo again");
        twin.fired_task = Some("task-dddd1019-twin-run".into());
        match row_door(&[], &[wf, twin], &ended) {
            Err(words) => assert!(
                words.contains("ambiguous"),
                "the 909 refusal survives: {words}"
            ),
            other => panic!("the ambiguous name refuses in words: {other:?}"),
        }
    }

    #[test]
    fn the_transcript_returns_the_journal_on_esc() {
        // Wave 843 (the 800 family): the journal's `T` REPLACES the
        // journal with the transcript — and esc must put the operator
        // back MID-READ, the filter and the cursor riding along (a
        // reading surface never closes itself). The old code closed to
        // nothing: the journal was gone, the filter gone with it.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        ui.store
            .track_resume_task("local", "Echo w843-alive", "task-eeee843-rest-of-it")
            .unwrap();
        let short = drover_core::engine::short_id("task-eeee843-rest-of-it");
        let entries = vec![
            ev(Some("local"), "host joined"),
            ev(Some("local"), &format!("task {short} running on local")),
        ];
        let mut query = crate::text_editor::TextEditor::default();
        query.insert("running");
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: query.clone(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(&mut ui, entries, query, 0, 0, &key('T')).unwrap();
        let restore = match std::mem::take(&mut ui.modal) {
            Some(Modal::TaskTranscript { restore, .. }) => {
                assert!(restore.is_some(), "the journal rides in the modal");
                restore
            }
            other => panic!("T on a resume row must open the transcript: {other:?}"),
        };
        // The transcript goes back and the REAL dispatcher answers esc —
        // the journal returns with the operator's state.
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "Echo w843-alive".into(),
            agent: "local".into(),
            task: None,
            scroll: 0,
            hx: 0,
            at_tail: false,
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: None,
            restore,
            filter: None,
            applied: String::new(),
            history: Vec::new(),
            hcur: 0,
        });
        let board = ui.board.blocking_read().clone();
        crate::ui::handle_key(
            &mut ui,
            &board,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        )
        .unwrap();
        let Some(Modal::Journal { query, cursor, .. }) = std::mem::take(&mut ui.modal) else {
            panic!("esc from the transcript must return the journal");
        };
        assert_eq!(query.as_str(), "running", "the filter rides along");
        assert_eq!(cursor, 0, "the cursor rides along");
    }

    #[test]
    fn t_on_a_fired_row_opens_the_workflows_transcript() {
        // Wave 772 guard, real handler: a fired line + the workflow in the
        // store → T opens the SAME transcript the board's t opens (verify
        // journal rides, the title is the workflow's name).
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let mut wf = mk_wf("w772", "echo w772-alive");
        wf.fired_task = Some("task-cccc7772-rest-of-it".into());
        ui.store.insert(&wf).unwrap();
        let short = drover_core::engine::short_id("task-cccc7772-rest-of-it");
        let entries = vec![ev(
            Some("local"),
            &format!("workflow w772 fired · iter 1/1 → {short} on local"),
        )];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(
            &mut ui,
            entries,
            crate::text_editor::TextEditor::default(),
            0,
            0,
            &key('T'),
        )
        .unwrap();
        let Some(Modal::TaskTranscript {
            wf_name,
            agent,
            job,
            receipt,
            restore,
            ..
        }) = std::mem::take(&mut ui.modal)
        else {
            panic!("T on a fired row must open the workflow's transcript");
        };
        assert_eq!(wf_name, "w772", "the title is the workflow's name");
        assert_eq!(agent, "local");
        assert!(job.is_some(), "the TaskGet job is in flight");
        assert!(receipt.is_none(), "a workflow transcript has no receipt");
        // Wave 843: BOTH transcript doors from the journal carry the
        // journal back (the fired door, like the resume door).
        assert!(
            restore.is_some(),
            "the journal rides through the fired door"
        );
    }

    fn ev(agent: Option<&str>, line: &str) -> JournalLine {
        JournalLine {
            t: 0,
            agent: agent.map(String::from),
            line: line.into(),
        }
    }

    #[test]
    fn empty_query_matches_everything() {
        assert!(matches(&ev(Some("kkk"), "host joined"), ""));
        let e = ev(None, "connected");
        assert!(matches(&e, ""));
    }

    #[test]
    fn case_insensitive_substring_on_host_and_line() {
        assert!(matches(&ev(Some("kkk"), "host joined"), "KKK"));
        assert!(matches(&ev(Some("kkk"), "task t-1 → Failed"), "FAILED"));
        assert!(matches(&ev(None, "connected · session ab1"), "session"));
        assert!(!matches(&ev(Some("kkk"), "host joined"), "zzz"));
        assert!(!matches(&ev(None, "connected"), "kkk")); // relay has no host
    }

    #[test]
    fn visible_preserves_order_and_shrinks() {
        let entries = vec![
            ev(Some("beta"), "host joined"),
            ev(None, "connected"),
            ev(Some("alpha"), "task t-9 → Failed"),
            ev(Some("beta"), "scanned · 3 clis"),
        ];
        let out = visible(&entries, "beta");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].line, "host joined");
        assert_eq!(out[1].line, "scanned · 3 clis"); // order kept, newest first
        assert!(visible(&entries, "zzz").is_empty());
    }

    #[test]
    fn visible_empty_query_is_fast_path_same_len() {
        let entries = vec![ev(Some("a"), "1"), ev(None, "2")];
        assert_eq!(visible(&entries, "").len(), 2);
    }

    #[test]
    fn clamp_and_move_stay_in_bounds() {
        assert_eq!(clamp_cursor(99, 3), 2);
        assert_eq!(clamp_cursor(1, 0), 0);
        assert_eq!(move_cursor(0, 5, 1), 1);
        assert_eq!(move_cursor(4, 5, 1), 4);
        assert_eq!(move_cursor(0, 5, -3), 0);
        assert_eq!(move_cursor(0, 0, 3), 0);
        assert_eq!(move_cursor(3, 5, -5), 0);
        assert_eq!(move_cursor(3, 5, 2), 5 - 1);
    }

    #[test]
    fn window_start_keeps_cursor_visible() {
        assert_eq!(window_start(0, 10), 0);
        assert_eq!(window_start(5, 10), 0);
        assert_eq!(window_start(10, 10), 1); // one row of context below
        assert_eq!(window_start(25, 10), 16);
        assert_eq!(window_start(9, 10), 0);
        assert_eq!(window_start(5, 0), 0);
    }

    #[test]
    fn age_has_second_granularity_then_rolls_up() {
        assert_eq!(age(0), "0s");
        assert_eq!(age(5_000), "5s");
        assert_eq!(age(65_000), "1m 5s");
        assert_eq!(age(3_600_000 + 120_000), "1h 2m");
        assert_eq!(age(86_400_000 + 7_200_000), "1d 2h");
    }

    /// The age cell never exceeds the `{age:>8}` pad (7 chars max at every
    /// branch boundary): the row grid's age column is 9 wide by
    /// construction, and a wider age would shove every later cell right —
    /// the same drift the host cell's pad-only format had. Found BY this
    /// pin: the days branch grew unbounded (`age(u64::MAX)` = 17 chars,
    /// and "99d 23h" — a 3-month-old entry — was already 8).
    #[test]
    fn age_never_exceeds_the_eight_column_pad() {
        assert_eq!(age(98 * 86_400_000 + 23 * 3_600_000), "98d 23h");
        assert_eq!(age(99 * 86_400_000), "99d+");
        for ms in [
            0,
            999,
            59_000,
            59_999,
            60_000,
            3_599_999,
            3_600_000,
            86_399_999,
            86_400_000,
            31_622_400_000, // a year
            u64::MAX,
        ] {
            let a = age(ms);
            assert!(
                a.chars().count() <= 7,
                "age({ms}) = {a:?} breaks the 8-col pad"
            );
        }
    }

    /// The host cell holds EXACTLY 16 columns for any roster name (the
    /// fleet-search family contract): short pads, 16 stays, long truncates
    /// with `…` — and the whole row prefix stays the 27 columns the
    /// hscroll math assumes. Old code was pad-only: a 30-char `--name`
    /// widened the cell to 30 and pushed the line text right.
    #[test]
    fn host_cell_holds_sixteen_columns_for_any_name() {
        use super::host_cell;
        // Short name pads to exactly 16.
        assert_eq!(host_cell("kkk"), "kkk             ");
        assert_eq!(host_cell("kkk").chars().count(), 16);
        // Exactly 16 survives untouched (no ellipsis on a fitting name).
        let fit = "exactly-sixteen1";
        assert_eq!(host_cell(fit), fit);
        // Long name truncates: 15 chars + `…` = 16 columns, cell stays 16.
        let long = "w812-really-long-hostname-for-the-grid-check";
        let cell = host_cell(long);
        assert_eq!(cell.chars().count(), 16, "cell: {cell:?}");
        assert!(cell.ends_with('…'), "cell: {cell:?}");
        assert!(cell.starts_with("w812-really-lon"), "cell: {cell:?}");
        // Multibyte names truncate on a char boundary, no panic, same 16.
        let cyrillic = " очень-длинное-имя-хоста-в-журнале-для-проверки";
        let cell = host_cell(cyrillic);
        assert_eq!(cell.chars().count(), 16, "cell: {cell:?}");
        // Wave 932 (the 871 discipline in this family's own cell): the pad
        // speaks DISPLAY columns. A wide name is 2 cells per char — the old
        // char-counted `{:<16}` pad under-padded it (8 glyphs = 16 columns
        // got 8 MORE spaces) and the grid drifted past the 27 columns the
        // hscroll math assumes.
        let wide = host_cell("测试主机名字很长");
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(wide.as_str()),
            16,
            "16 columns, not 24: {wide:?}"
        );
        let wide_cut = host_cell("测试主机名字更长的名字");
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(wide_cut.as_str()),
            16,
            "the cut is a column cut too: {wide_cut:?}"
        );
    }

    #[test]
    fn refresh_replaces_with_live_newest_first() {
        let mut entries = vec![ev(Some("kkk"), "host joined")];
        let live = vec![
            ev(Some("beta"), "workflow w fired"),
            ev(Some("kkk"), "host joined"),
        ];
        let mut cursor = 0;
        refresh(&mut entries, &live, &mut cursor);
        assert_eq!(entries, live, "live list replaces the snapshot");
        assert_eq!(cursor, 0, "pinned at the newest end follows new arrivals");
    }

    #[test]
    fn refresh_pinned_top_stays_on_the_newest() {
        // New events stream in above the top row; a cursor at the top keeps
        // showing the newest (auto-follow), not the row that used to be top.
        let mut entries = vec![ev(Some("a"), "old"), ev(None, "connect")];
        let live = vec![
            ev(Some("b"), "new"),
            ev(Some("a"), "old"),
            ev(None, "connect"),
        ];
        let mut cursor = 0;
        refresh(&mut entries, &live, &mut cursor);
        assert_eq!(cursor, 0);
        assert_eq!(entries[0].line, "new");
    }

    #[test]
    fn refresh_scrolled_history_anchors_content_down() {
        // newest-first: entries = [E3,E2,E1,E0], cursor 2 sits on E1.
        let mut entries = vec![
            ev(None, "e3"),
            ev(None, "e2"),
            ev(None, "e1"),
            ev(None, "e0"),
        ];
        // Two rows arrive at the top → [E5,E4,E3,E2,E1,E0]; E1 slides to idx 4.
        let live = vec![
            ev(None, "e5"),
            ev(None, "e4"),
            ev(None, "e3"),
            ev(None, "e2"),
            ev(None, "e1"),
            ev(None, "e0"),
        ];
        let mut cursor = 2;
        refresh(&mut entries, &live, &mut cursor);
        assert_eq!(entries, live);
        assert_eq!(cursor, 4, "highlight follows the same entry, not the index");
    }

    #[test]
    fn refresh_empty_live_resets_cursor() {
        let mut entries = vec![ev(Some("a"), "old")];
        let mut cursor = 3;
        refresh(&mut entries, &[], &mut cursor);
        assert!(entries.is_empty());
        assert_eq!(cursor, 0);
    }

    fn live(dialog: &str, task_id: &str) -> ResumeTask {
        ResumeTask {
            id: 1,
            agent: "local".into(),
            dialog: dialog.into(),
            task_id: task_id.into(),
            announced: true,
            status: "live".into(),
            created_at: 0,
            ended_at: None,
            status_word: Some("running".into()),
            status_word_at: 0,
        }
    }

    #[test]
    fn resume_row_target_matches_by_callers_rows() {
        // Wave 770/771: the door's row list is the truth — `X` passes the
        // LIVE rows (an ended task cannot be stopped), `T` passes ALL rows
        // (an ended task's output is still worth reading).
        let rt = live("Echo w770-alive", "task-aaaaw770-rest-of-it");
        let short = drover_core::engine::short_id("task-aaaaw770-rest-of-it");
        let start = ev(
            Some("local"),
            &format!("resumed \"Echo w770-alive\" on local → task {short}"),
        );
        let middle = ev(Some("local"), &format!("task {short} running on local"));
        let live = vec![rt.clone()];
        assert!(resume_row_target(&live, &start).is_some());
        assert!(resume_row_target(&live, &middle).is_some());
        let plain = ev(Some("local"), "host joined");
        assert!(resume_row_target(&live, &plain).is_none());
        // The stop's truth: an ended task is not in the LIVE list, so its
        // row matches nothing for X — but T's ALL-rows list still matches.
        let ended = ev(Some("local"), &format!("task {short} ended failed — boom"));
        assert!(resume_row_target(&[], &ended).is_none());
        let mut ended_row = rt;
        ended_row.status = "failed".into();
        let all = vec![ended_row];
        assert!(
            resume_row_target(&all, &ended).is_some(),
            "T reaches an ended task's transcript"
        );
    }
}

// === wave 793: the journal filter is a real editor =========================

#[cfg(test)]
mod filter_editor_tests {
    use super::*;
    use crate::text_editor::TextEditor;

    fn plain(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn ev_line(agent: &str, line: &str) -> JournalLine {
        JournalLine {
            t: drover_core::now_ms(),
            agent: Some(agent.into()),
            line: line.into(),
        }
    }

    /// One key through the REAL handler; answers the modal's (query,
    /// cursor, hx) after the reopen — the modal stays open or the helper
    /// panics (the invisible-modal class must not creep back in).
    fn press(
        ui: &mut Ui,
        entries: &[JournalLine],
        e: TextEditor,
        cursor: usize,
        hx: usize,
        key: &KeyEvent,
    ) -> (TextEditor, usize, usize) {
        journal_key(ui, entries.to_vec(), e, cursor, hx, key).unwrap();
        let Some(Modal::Journal {
            query, cursor, hx, ..
        }) = std::mem::take(&mut ui.modal)
        else {
            panic!("the journal must stay open through an editing key");
        };
        // Put the modal back: the helper's caller may keep pressing or
        // assert on it — the journal SURVIVES an editing key.
        ui.modal = Some(Modal::Journal {
            entries: entries.to_vec(),
            query: query.clone(),
            cursor,
            can_stop: false,
            can_read: false,
            hx,
        });
        (query, cursor, hx)
    }

    #[test]
    fn typed_query_arrows_move_the_caret_and_the_insert_lands_mid_line() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev_line("local", "host joined")];
        let (q, _c, _h) = press(
            &mut ui,
            &entries,
            TextEditor::new("task running", false),
            0,
            0,
            &plain(KeyCode::Left),
        );
        assert_eq!(
            q.cursor(),
            "task running".len() - 1,
            "← steps the caret back"
        );
        let (q, _c, _h) = press(&mut ui, &entries, q, 0, 0, &key('b'));
        assert_eq!(q.as_str(), "task runninbg", "the insert lands AT the caret");
    }

    #[test]
    fn ctrl_u_kills_the_query_back_to_its_start() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev_line("local", "host joined")];
        let (q, _c, _h) = press(
            &mut ui,
            &entries,
            TextEditor::new("running", false),
            0,
            0,
            &ctrl('u'),
        );
        assert_eq!(q.as_str(), "", "ctrl+u kills the line back from the caret");
    }

    #[test]
    fn empty_query_arrows_still_scroll_the_lines() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev_line("local", "x".repeat(80).as_str())];
        let (q, _c, hx) = press(
            &mut ui,
            &entries,
            TextEditor::default(),
            0,
            0,
            &plain(KeyCode::Right),
        );
        assert_eq!(hx, 1, "the empty line browses: ←/→ hscroll the lines");
        assert!(q.as_str().is_empty());
        // Once the query has text the arrows are the caret's, hx holds.
        let mut q2 = TextEditor::new("abc", false);
        q2.set_cursor(1);
        let (q2, _c, hx2) = press(&mut ui, &entries, q2, 0, 1, &plain(KeyCode::Right));
        assert_eq!(q2.cursor(), 2, "→ steps the caret");
        assert_eq!(hx2, 1, "hscroll does not drift while the caret moves");
    }

    #[test]
    fn x_on_a_typed_but_empty_filter_keeps_the_journal_open() {
        // Found by the pins (wave 793): the dispatcher already TOOK the
        // modal, so the verbs' early return on an empty filtered list
        // silently CLOSED the journal — the invisible-modal class. The
        // reopen keeps it open and the key honestly refuses. Wave 884
        // keeps the verb mid-filter on purpose (the filter found the
        // row; X has no arrow substitute) — this boundary is exactly
        // where the refusal lives.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev_line("local", "host joined")];
        let (q, c, h) = press(
            &mut ui,
            &entries,
            TextEditor::new("zzz-no-match", false),
            0,
            0,
            &key('X'),
        );
        assert_eq!(q.as_str(), "zzz-no-match", "the filter survives untouched");
        assert_eq!((c, h), (0, 0));
        let Some(Modal::Journal { .. }) = std::mem::take(&mut ui.modal) else {
            panic!("X on an empty filtered list must keep the journal open");
        };
        // The 841 rule: the key honestly refuses AND speaks (the footer
        // advertises `X stop`; a verb with no row under it says the
        // situation's words).
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no rows match the filter")),
            "X on an empty filtered list speaks: {:?}",
            ui.toasts
        );
    }

    /// Wave 884, the live find: the journal advertised "type to filter"
    /// while j/k/g/G (and X/T) were dispatched as navigation/verbs BEFORE
    /// the editor — a workflow named with a k could not be searched
    /// ("w884-blocked" landed as "w884-bloced"). The letters type once
    /// the query has text; the browse grammar keeps the empty line.
    #[test]
    fn a_typed_query_takes_the_letters_and_the_empty_line_browses() {
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev_line("local", "workflow w884-blocked ended blocked")];
        let mut q = TextEditor::default();
        let mut c = 0usize;
        let mut h = 0usize;
        for ch in "w884-blocked".chars() {
            let (nq, nc, nh) = press(&mut ui, &entries, q, c, h, &key(ch));
            q = nq;
            c = nc;
            h = nh;
        }
        assert_eq!(
            q.as_str(),
            "w884-blocked",
            "every letter lands — j/k/g/G/X/T included"
        );
        assert_eq!((c, h), (0, 0), "typing does not move the cursor");

        // The same needle with a g in the middle: "w884-gate".
        let mut q = TextEditor::default();
        for ch in "w884-gate".chars() {
            let (nq, ..) = press(&mut ui, &entries, q, 0, 0, &key(ch));
            q = nq;
        }
        assert_eq!(q.as_str(), "w884-gate", "g/G type too");

        // The line is a real editor FROM THE FIRST KEYSTROKE (wave 1176):
        // j/k TYPE on an empty query too — the rows move with the ARROWS
        // (Down/Up arms below). Two rows so a needle has somewhere to go.
        // X/T deliberately stay row verbs on ANY query state — the row
        // verbs have no arrow substitute (see the X arm's comment).
        let two = vec![
            ev_line("local", "workflow w884-blocked ended blocked"),
            ev_line("local", "host joined"),
        ];
        let (q, ..) = press(&mut ui, &two, TextEditor::default(), 0, 0, &key('j'));
        assert_eq!(q.as_str(), "j", "the first letter types (1176)");
        let (q, ..) = press(&mut ui, &two, TextEditor::default(), 0, 0, &key('k'));
        assert_eq!(q.as_str(), "k", "k types too");
    }

    #[test]
    fn t_on_an_empty_filtered_list_speaks_and_keeps_the_journal_open() {
        // T's twin (the 841 rule): the footer advertises `T read`; with no
        // row under the cursor it used to reopen silently. Same contract
        // as X — the journal stays, the words teach the situation. Wave
        // 884 keeps the verb mid-filter on purpose (no arrow substitute).
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev_line("local", "host joined")];
        let (q, c, h) = press(
            &mut ui,
            &entries,
            TextEditor::new("zzz-no-match", false),
            0,
            0,
            &key('T'),
        );
        assert_eq!(q.as_str(), "zzz-no-match", "the filter survives untouched");
        assert_eq!((c, h), (0, 0));
        let Some(Modal::Journal { .. }) = std::mem::take(&mut ui.modal) else {
            panic!("T on an empty filtered list must keep the journal open");
        };
        assert!(
            ui.toasts
                .iter()
                .any(|t| t.text().contains("no rows match the filter")),
            "T on an empty filtered list speaks: {:?}",
            ui.toasts
        );
    }

    #[test]
    fn the_empty_journal_says_events_land_as_they_happen() {
        // The second situation of row_missing_words: a journal with NO
        // events at all (fresh db before the first scan) speaks its own
        // words — "no rows match the filter" would be a lie (there is no
        // filter hiding anything).
        assert_eq!(
            crate::journal::row_missing_words(&[]),
            "the journal is empty — events land as they happen"
        );
        let entries = vec![ev_line("local", "host joined")];
        assert_eq!(
            crate::journal::row_missing_words(&entries),
            "no rows match the filter"
        );
    }

    #[test]
    fn the_filter_line_keeps_the_suffix_columns_on_a_long_query() {
        let q = TextEditor::new("фильтр-журнала-".repeat(10).as_str(), false);
        let spans = crate::filter_line::filter_line_spans("", &q, "  9 of 51", 90, true);
        let joined: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert!(
            joined.ends_with("  9 of 51"),
            "the counter keeps its columns — the old render pushed it off the modal edge"
        );
        let total: usize = spans.iter().map(|s| s.width()).sum();
        assert!(total <= 90, "the line fits the modal: {total}");
    }

    #[test]
    fn the_caret_rides_its_position_and_multibyte_text_does_not_panic() {
        let mut q = TextEditor::new("поиск-в-журнале", false);
        q.set_cursor("поиск-".len());
        let spans = crate::filter_line::filter_line_spans("", &q, "  2 of 9", 60, true);
        let joined: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert!(
            joined.contains("поиск-▕в-журнале"),
            "the caret sits between the halves, not glued to the end: {joined}"
        );
    }
}
