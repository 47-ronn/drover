//! The \[2\] workflows view — the board: the list on the left (grouped
//! NEEDS YOU / running / verifying / waiting / ended), the selected
//! workflow's full
//! contract and who holds the next step on the right.

use crate::board::Board;
use crate::detail::wf_detail;
use crate::text_editor::TextEditor;
use crate::ui::{
    board_rows, open_rearm_form, open_task_transcript, shorten, simple_block, toast, Action,
    ArmFormData, Detail, Modal, Ui, View, PAL,
};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::workflow::{WfState, Workflow};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};
use ratatui::Frame;

pub(crate) fn render_workflows(f: &mut Frame, board: &Board, ui: &mut Ui, area: Rect) {
    // Master–detail, like the hosts view: the board on the left, the
    // selected workflow's full contract on the right — you no longer have to
    // press ⏎ just to learn who holds the next step.
    let (list_area, detail_area) = if area.width >= 90 {
        let [l, r] =
            Layout::horizontal([Constraint::Percentage(58), Constraint::Min(30)]).areas(area);
        (l, Some(r))
    } else {
        (area, None)
    };
    let rows = wf_rows(board, ui);
    let (items, item_of) = wf_items(
        &rows,
        ui.wf_idx,
        list_area.width as usize,
        crate::ui::board_rows(board).is_empty(),
        &board.agents,
    );
    let block = if ui.wf_filter.is_off() {
        simple_block(" workflows — the board ")
    } else {
        // The filter line lives in the title: the editor's viewport with
        // the caret at its position, and `shown of total` keeping its
        // columns (the 792/793 class — a long query used to push the
        // counter off the board edge). No caret glyph while the filter is
        // merely APPLIED (typing=false) — the field is not focused.
        let total = crate::ui::board_rows(board).len();
        let shown = rows.len();
        let inner_w = list_area.width.saturating_sub(2);
        let spans = crate::filter_line::filter_line_spans(
            " filter · ",
            &ui.wf_filter.edit,
            // The counter keeps its OWN gap (the 795 family's suffix —
            // `  ·  N of M`): glued to the query it read `w98· 0 of 0`
            // (the live find — one word, the query and the counter).
            &format!("  ·  {shown} of {total} "),
            inner_w,
            ui.wf_filter.typing,
        );
        simple_block("").title(ratatui::text::Line::from(spans))
    };
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().bg(PAL.subtext));
    let mut st = ListState::default();
    // Group headers are items too: select the ITEM that holds the workflow
    // (selecting by workflow index highlighted the wrong row).
    st.select(
        item_of
            .get(ui.wf_idx)
            .copied()
            .or(if rows.is_empty() { Some(0) } else { None }),
    );
    f.render_stateful_widget(list, list_area, &mut st);
    ui.hit.wf_list = list_area;
    ui.wf_item_of = item_of;

    if let Some(detail_area) = detail_area {
        let text = rows.get(ui.wf_idx).map_or_else(
            || ratatui::text::Text::raw("select a workflow"),
            |(w, _)| wf_detail(w, board),
        );
        // The peek joins the reading family (waves 862/865/866/867): the
        // LOGICAL rows crop — no re-wrap. A prompt or a failure note is
        // wider than the pane's share on a narrow board; the wrapping
        // paragraph ballooned display rows and pushed the note (the WHY
        // behind the verdict) below the fold of a pane that has no scroll
        // of its own. The door to the whole contract is ⏎ (862 made the
        // full screen read whole); when the peek must truncate, its last
        // row says so — the 865 inbox-preview words.
        let inner_h = detail_area.height.saturating_sub(2) as usize;
        let inner_w = detail_area.width.saturating_sub(2) as usize;
        let total = text.lines.len();
        let take = inner_h.min(total);
        let truncated = total > take;
        let body = if truncated {
            take.saturating_sub(1)
        } else {
            take
        };
        let mut shown: Vec<Line<'static>> = text
            .lines
            .iter()
            .take(body)
            .map(|l| crate::detail::hslice_line(l, 0, inner_w))
            .collect();
        if truncated {
            shown.push(Line::from(Span::styled(
                "… ⏎ reads the whole contract",
                Style::new().fg(PAL.subtext),
            )));
        }
        f.render_widget(
            Paragraph::new(shown).block(simple_block(" the contract · ⏎ full screen ")),
            detail_area,
        );
    }
}

/// The board's word for a workflow's dst host (wave 915): an exact id
/// speaks the host's name — marked when that name is ambiguous (the
/// row_name rule); a UNIQUE name stays clean (the resolver takes it to
/// exactly this host); an AMBIGUOUS name says so — nobody holds the step
/// (the dispatch refuses it, the journal speaks the resolver's words); an
/// unknown word rides as typed (the relay names the miss).
pub(crate) fn dst_word(dst: &str, roster: &[drover_core::AgentInfo]) -> String {
    if let Some(a) = roster.iter().find(|a| a.id == dst) {
        return crate::screen::row_name(&a.name, &a.id, roster);
    }
    let twins = roster.iter().filter(|a| a.name == dst).count();
    if twins > 1 {
        return format!("{dst} (ambiguous)");
    }
    dst.to_string()
}

/// Who holds the next step — the question the board exists to answer.
/// The host's word speaks dst_word (wave 915): on twins an id-dst names
/// its twin, an ambiguous name-dst refuses to pretend one. The scripting
/// surface shares this ONE derivation (`drover list`'s step cell — the
/// board and the CLI cannot drift apart).
pub(crate) fn holder(w: &Workflow, roster: &[drover_core::AgentInfo]) -> String {
    let now = drover_core::now_ms();
    match w.state_of() {
        Some(WfState::NeedsHuman { .. }) => "you".into(),
        Some(WfState::Armed) => {
            if w.sources.is_empty() {
                if w.require_gate {
                    // The gated vacuous join parks on the human at the
                    // FIRST tick — the park is store-only, no wire is
                    // touched (step_armed → join_met → gate). The arm
                    // receipt's own word (1026): "parks now (no sources)
                    // — the deadline won't fire it". Neither a pending
                    // timer nor the dst host ever holds this row: the
                    // certain next step is the approval (wave 1045 — the
                    // holder kept promising the timer/host through the
                    // pre-park window, the receipt-vs-board lie 1044
                    // fixed on the detail's wake line).
                    "you".into()
                } else if w.wake_at.is_some_and(|t| t > now) {
                    // The pure timer: an UNGATED arm with a FUTURE wake
                    // deadline has dispatched nothing yet — the deadline
                    // holds the next step, the host holds nothing. The
                    // vacuous truth below (firing and retrying at dst) is
                    // for arms WITHOUT a pending timer (the 153/154 family;
                    // wave 830: a timer mid-wait read `→ dst`).
                    "wake".into()
                } else {
                    dst_word(&w.dst_agent, roster)
                }
            } else {
                "sources".into()
            }
        }
        Some(WfState::Approved) => {
            // Nothing to wait for: the gate is RELEASED and the very next
            // tick dispatches the first iteration at dst (step_approved).
            // The HOST holds the next step — not phantom sources (the
            // vacuous-honesty family, 153/154; wave 743 live find: an
            // ungated empty-source workflow stuck on a refusing host read
            // `→ sources`). With sources the word is dst too (wave 1045,
            // the same phantom on the approved lane): the sources are
            // TERMINAL here — that is why the row parked and was approved;
            // they hold nothing. Only a world that moved under the
            // approval re-parks, and the park line speaks when it does.
            dst_word(&w.dst_agent, roster)
        }
        Some(WfState::Fired) => dst_word(&w.dst_agent, roster),
        Some(WfState::Verifying) => "verify".into(),
        Some(WfState::Ended { ending }) => ending.as_str().into(),
        None => "?".into(),
    }
}

/// The board's list items + a map from workflow index to item index (group
/// headers are items as well, so the two index spaces differ). `width` is
/// the list pane's width — the note slice takes what the row has left.
fn wf_items(
    rows: &[(Workflow, &'static str)],
    sel: usize,
    width: usize,
    board_empty: bool,
    roster: &[drover_core::AgentInfo],
) -> (Vec<ListItem<'static>>, Vec<usize>) {
    if rows.is_empty() {
        // The empty line says WHICH list is empty (the 153/154 honesty
        // class, live: the header said `filter · 0 of 1` while the body
        // claimed "no workflows" — rows existed, the filter hid them).
        // A hiding filter is not an empty board: the words are the row
        // verbs' own (row_missing_words), esc clears.
        let words = if board_empty {
            BOARD_EMPTY_WORDS
        } else {
            FILTER_HIDES_EVERY_ROW
        };
        let item = ListItem::new(Line::from(Span::styled(
            words,
            Style::new().fg(PAL.subtext),
        )));
        return (vec![item], Vec::new());
    }
    let mut items: Vec<ListItem> = Vec::new();
    let mut item_of: Vec<usize> = Vec::with_capacity(rows.len());
    let mut last_group: Option<&str> = None;
    for (i, (w, group)) in rows.iter().enumerate() {
        if last_group != Some(group) {
            last_group = Some(group);
            let style = match *group {
                "NEEDS YOU" => Style::new().fg(PAL.red).bold(),
                "running" | "verifying" => Style::new().fg(PAL.yellow),
                "waiting" => Style::new().fg(PAL.accent),
                _ => Style::new().fg(PAL.subtext),
            };
            items.push(ListItem::new(Line::from(Span::styled(
                format!("── {group} ──"),
                style,
            ))));
        }
        let selected = i == sel;
        let name_style = if selected {
            Style::new().fg(PAL.accent).bold()
        } else if *group == "NEEDS YOU" {
            Style::new().fg(PAL.red).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        // The note rides ONE line on the row, clipped (the full text lives in
        // the contract pane on the right and in `drover log`). A failure's
        // cause usually lands on the note's SECOND line (`follow-up failed: `
        // + newline + the runner's first words — wave 714's quota find), so
        // first-line-only hid the why; collapse the whole note instead.
        let mut spans = vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::new().fg(PAL.accent),
            ),
            Span::styled(w.name.clone(), name_style),
            Span::styled(
                format!(
                    "  {} {}·{}",
                    w.join.as_str(),
                    w.sources.len(),
                    dst_word(&w.dst_agent, roster)
                ),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!(" {}/{}", w.iterations, w.max_iterations),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!("  → {}", holder(w, roster)),
                Style::new().fg(if *group == "NEEDS YOU" {
                    PAL.red
                } else {
                    PAL.subtext
                }),
            ),
        ];
        // The slice gets what the row has LEFT after its real columns — a
        // long name must not squeeze the why off the row (the 717 live find:
        // `no sour` was all that survived a 52-char name at a fixed slice of
        // 34). A slice SHORTER than 24 columns cannot carry the why — it is
        // a clipped half-word pretending to be information (the live 719
        // find at the real 87-wide pane); no slice at all, the why is one ⏎
        // away. Past 120 the row has said enough.
        let used: usize = spans.iter().map(Span::width).sum();
        let budget = width.saturating_sub(used + 2).min(120);
        if budget >= 24 {
            if let Some(n) = w.note.as_deref() {
                let slice = shorten(&note_oneline(n), budget);
                spans.push(Span::styled(
                    format!("  {slice}"),
                    Style::new().fg(PAL.subtext),
                ));
            }
        }
        item_of.push(items.len());
        items.push(ListItem::new(Line::from(spans)));
    }
    (items, item_of)
}

// --- models view ---------------------------------------------------------

pub(crate) fn workflow_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;

    // P2 #6: while a filter is being typed, the editing keys feed the
    // query's REAL editor (wave 794) — j/k INCLUDED (wave 884, the
    // inbox's 795 rule: a board query naming a workflow with a j or a k
    // was untypeable, the letters moved rows instead); ↑↓/PgUp/PgDn keep
    // moving within the SHOWN rows; every other board action is frozen
    // until the user exits with Esc (clear) or Enter (keep).
    if ui.wf_filter.typing {
        return workflow_filter_keys(ui, board, key);
    }
    // Esc also clears an APPLIED (not typing) filter before it does anything
    // else — BACKLOG #6 "esc сброс". Only when the board is narrowed.
    if code == KeyCode::Esc && !ui.wf_filter.is_off() {
        ui.wf_filter.edit.clear();
        ui.record_wf_sel(board, 0);
        return Ok(());
    }

    let rows = wf_rows(board, ui);
    let n = rows.len();
    match code {
        // P2 #6: `/` starts a board filter.
        KeyCode::Char('/') => {
            ui.wf_filter.typing = true;
            ui.wf_filter.edit.clear();
            ui.record_wf_sel(board, 0);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                ui.record_wf_sel(board, (ui.wf_idx + 1).min(n - 1));
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.record_wf_sel(board, ui.wf_idx.saturating_sub(1));
        }
        // P2 #6-добор: page a long (filtered) board instead of row-by-row.
        // `screen_h` is the full console, the board list is shorter, so a
        // fixed page keeps the jump predictable with the List's auto-scroll.
        KeyCode::PageUp | KeyCode::PageDown => {
            let cur = crate::wf_filter::page_cursor(
                ui.wf_idx,
                n,
                crate::wf_filter::WF_PAGE,
                code == KeyCode::PageDown,
            );
            ui.record_wf_sel(board, cur);
        }
        KeyCode::Char('n') => {
            // The last mile for the header's shout (wave 878): `!! N needs
            // you` says `[2] then n·y` — `n` IS the "then". The cursor rides
            // the walk (record_wf_sel — the only cursor writer), the landing
            // is its own feedback (the red row under `▸`), and an empty walk
            // speaks instead of moving. The walk runs over the SHOWN rows —
            // a narrowed board walks its own questions.
            match next_needs_you(&rows, ui.wf_idx) {
                Some(i) => ui.record_wf_sel(board, i),
                None => toast(ui, needs_you_walk_words(board, &rows, ui.wf_idx), false),
            }
        }
        KeyCode::Enter => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                ui.detail = Some(Detail::Workflow(wf.id.clone()));
                // The contract opens at its head (the transcript's fill
                // semantics): a previous read's scroll must not leak into
                // another workflow's contract.
                ui.detail_scroll = 0;
                ui.detail_hx = 0;
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        KeyCode::Char('y') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                // The press-time guard (919) keeps doomed asks off the
                // store; the verdict itself — released, refused, or
                // ERROR — rides the shared words (confirm::approve_words).
                // The old `?` handed a store error to the run loop, which
                // ends the process: a transient sqlite hiccup parked the
                // UI thread up to the 5 s busy timeout and then QUIT the
                // console. An error is a verdict now — spoken, the row
                // untouched, the console alive.
                if wf.is_needs_human() {
                    let res = ui.store.approve(&wf.id);
                    let released = matches!(res, Ok(true));
                    toast(ui, crate::confirm::approve_words(&res, &wf.name), !released);
                    if released {
                        let _ = ui.wake.try_send(());
                    }
                } else {
                    toast(ui, crate::confirm::NOT_PARKED.into(), true);
                }
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        KeyCode::Char('x') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                let id = wf.id.clone();
                let name = wf.name.clone();
                // An ENDED row's verdict is known at press time: the
                // confirm would ask a question whose answer is
                // predetermined (wave 919, live find — two doomed
                // confirms answered yes in one session). y refuses dead
                // ends directly ("not parked at a gate"); x matches it.
                // The confirm stays for ACTIVE rows — a real outcome
                // exists there (the dispatched task dies with the
                // cancel), and the store may still refuse between the
                // ask and the yes (that race keeps its own honest words).
                if wf.is_active() {
                    ui.modal = Some(Modal::Confirm {
                        question: format!("cancel workflow '{name}'?"),
                        then_do: Box::new(Action::CancelWorkflow { id, name }),
                        restore: None,
                    });
                } else {
                    toast(ui, crate::confirm::verdict_words(&name, &wf.state), true);
                }
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        // P1.4 transcript: `t` on a fired workflow → full TaskGet output.
        KeyCode::Char('t') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                open_task_transcript(ui, wf, None);
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        // The board's reverse door (wave 881): `J` opens the F3 journal
        // narrowed to THIS workflow's life — the 879 door pointed journal
        // → surfaces; this is the way back. The construction is shared
        // with the full-screen contract's `J` (wave 882).
        KeyCode::Char('J') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                // The shared construction (wave 882) — the full-screen
                // contract's own `J` opens the same door.
                crate::journal::open_workflow_journal(ui, board.journal.clone(), wf);
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        // The row's bench door (wave 1030): the dst agent runs the
        // follow-up — `o` opens its screen ([1], aimed). `s` messages the
        // row's agent; this watches it. No row → the row-missing words
        // (the 841 rule); a name the roster cannot answer uniquely → the
        // resolver's words and the board STAYS.
        KeyCode::Char('o') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                let dst = wf.dst_agent.clone();
                if let Err(words) = aim_screen_at(ui, board, &dst) {
                    toast(ui, words, true);
                }
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        KeyCode::Char('a') => {
            ui.modal = Some(Modal::ArmForm(ArmFormData {
                field: 0,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                wake_in: TextEditor::new("", true),
                join_any: false,
                gate: false,
                src: TextEditor::new("", true),
            }));
        }
        // `R` (re-arm): pre-fill the arm form from the selected ENDED
        // workflow — name, dst, prompt, verify, gate and the sources as
        // `agent:task` text. Nothing re-typed, history kept (the new run
        // gets a fresh id).
        KeyCode::Char('R') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                open_rearm_form(ui, wf);
            } else {
                toast(ui, row_missing_words(board), true);
            }
        }
        KeyCode::Char('s') => {
            // The row leads (the inbox's `s` prefills the selected
            // envelope's host the same way, wave 838): the workflow's dst
            // is the agent this row ran on — messaging it is the natural
            // continuation of the row. No row → the aimed agent.
            let to = rows
                .get(ui.wf_idx)
                .map_or_else(|| ui.agent_name(), |(wf, _)| wf.dst_agent.clone());
            let to = TextEditor::new(to.as_str(), true);
            ui.modal = Some(Modal::SendForm {
                field: 0,
                to,
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
                inbox_return: None,
            });
        }
        KeyCode::Char('?') => {
            ui.modal = Some(Modal::Info {
                title: " help ".into(),
                body: crate::help::HELP.into(),
                scroll: 0,
            });
        }
        KeyCode::Esc => {
            ui.view = View::Screen;
            ui.landing_refresh();
        }
        _ => {}
    }
    Ok(())
}

/// P2 #6: the board rows the user sees — the full board when the filter is
/// off, else only the matches. Keeps selection/actions/tooltips on the same
/// list the renderer paints (never the mismatch bug).
pub(crate) fn wf_rows(board: &Board, ui: &Ui) -> Vec<(Workflow, &'static str)> {
    crate::wf_filter::filter_rows(&board_rows(board), ui.wf_filter.text())
}

/// The next question on the SHOWN board (wave 878): the first NEEDS YOU
/// row strictly AFTER the cursor, wrapping — `n n n` walks several waiting
/// workflows, and `y` then approves whatever row the walk landed on (the
/// same predicate the approve verb reads, so `n` can never point where `y`
/// refuses). `None` = the shown rows hold no other question; the key
/// speaks instead of moving (the 841 rule — an advertised verb never
/// swallows).
pub(crate) fn next_needs_you(rows: &[(Workflow, &'static str)], cursor: usize) -> Option<usize> {
    let n = rows.len();
    if n == 0 {
        return None;
    }
    let start = cursor.min(n - 1);
    (1..n)
        .map(|step| (start + step) % n)
        .find(|&i| rows[i].0.is_needs_human())
}

/// The words `n` speaks when the walk comes home empty — three situations,
/// three fixed phrases (the fixed-phrase class: one situation, one string).
/// A question hidden by the applied filter is NOT "nothing waits": the
/// header shouts `!! N needs you` while the shown rows hide it, and the
/// words must say so (the filter's own esc contract clears it).
pub(crate) fn needs_you_walk_words(
    board: &Board,
    rows: &[(Workflow, &'static str)],
    cursor: usize,
) -> String {
    let under = rows
        .get(cursor.min(rows.len().saturating_sub(1)))
        .is_some_and(|(w, _)| w.is_needs_human());
    if under {
        "the only needs-you row is under your cursor".into()
    } else if board_rows(board).iter().any(|(w, _)| w.is_needs_human()) {
        FILTER_HIDES_EVERY_ROW.into()
    } else {
        "no needs-you rows — nothing waits on you".into()
    }
}

/// The words the board speaks and RENDERS when the filter hides every row —
/// one phrase for both channels (the fixed-phrase class: the needs-you alarm
/// speaks one string everywhere, the 855 lesson — one verb, one scope).
pub(crate) const FILTER_HIDES_EVERY_ROW: &str = "the filter hides every row — esc clears it";

/// The empty board's words — ONE dictionary for two mouths: the body's
/// zero line and every row verb's toast (`y/x/t/J/s/R` on a board with no
/// rows). They used to be two spellings of one sentence — the body said
/// "a to arm one", the toasts said "a arms one" (wave 925, live: the toast
/// hid inside the contract panel's bottom border, so the split survived
/// every read of the frame's top).
pub(crate) const BOARD_EMPTY_WORDS: &str = "no workflows — a to arm one";

/// The words a row verb speaks when its row is missing (the 841 rule —
/// an advertised verb never swallows silently): the footer names
/// `y approve · x cancel · ⏎ details · t transcript · R re-arm`, and on an
/// empty board (or a filter that matches nothing) each of them used to
/// return with no words at all. The situation decides the words: the
/// board itself empty teaches `a` (the row-independent arm verb); rows
/// that the filter hides teach esc (which clears the filter — the board's
/// own esc contract, BACKLOG #6).
pub(crate) fn row_missing_words(board: &Board) -> String {
    if board_rows(board).is_empty() {
        BOARD_EMPTY_WORDS.into()
    } else {
        FILTER_HIDES_EVERY_ROW.into()
    }
}

/// Keys while a board filter is being typed (P2 #6). The query is a REAL
/// editor (wave 794, the 792/793 class): printable, Backspace, Delete and
/// the ctrl-chords (a/e/u/k/w/d/y) edit mid-line; arrows move the caret
/// once the query has text. j/k, arrows-when-empty and PgUp/PgDn move
/// within the live matches; Enter keeps the filter (closes typing); Esc
/// clears and exits. The selection is clamped to the shrinking result set
/// on every edit.
pub(crate) fn workflow_filter_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Esc => {
            ui.wf_filter.edit.clear();
            ui.wf_filter.typing = false;
            ui.record_wf_sel(board, 0);
        }
        KeyCode::Enter => {
            // Keep the filter applied; just stop typing.
            ui.wf_filter.typing = false;
            let n = wf_rows(board, ui).len();
            ui.record_wf_sel(board, crate::wf_filter::clamp_cursor(ui.wf_idx, n));
        }
        KeyCode::Down => {
            let n = wf_rows(board, ui).len();
            if n > 0 {
                ui.record_wf_sel(board, (ui.wf_idx + 1).min(n - 1));
            }
        }
        KeyCode::Up => {
            ui.record_wf_sel(board, ui.wf_idx.saturating_sub(1));
        }
        // P2 #6-добор: page the matches under an active filter too.
        KeyCode::PageUp | KeyCode::PageDown => {
            let n = wf_rows(board, ui).len();
            let cur = crate::wf_filter::page_cursor(
                ui.wf_idx,
                n,
                crate::wf_filter::WF_PAGE,
                key.code == KeyCode::PageDown,
            );
            ui.record_wf_sel(board, cur);
        }
        KeyCode::Backspace | KeyCode::Char(_) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            ui.wf_filter.edit.handle_key(&key);
            let n = wf_rows(board, ui).len();
            ui.record_wf_sel(board, crate::wf_filter::clamp_cursor(ui.wf_idx, n));
        }
        _ => {
            // The editor owns the rest of its grammar (wave 794): Delete,
            // the ctrl-chords, and ←/→ once the query has text (an empty
            // query has no caret to move — the arrows stay inert, as
            // before). Nothing here closes typing either: the board keeps
            // its frozen contract. TRUE = grammar — re-clamp; FALSE =
            // foreign (an F-chord) — the typing state stands.
            if ui.wf_filter.edit.handle_key(&key) {
                let n = wf_rows(board, ui).len();
                ui.record_wf_sel(board, crate::wf_filter::clamp_cursor(ui.wf_idx, n));
            }
        }
    }
    Ok(())
}

/// The operator reads a workflow's why where the row is: the board's row and
/// `drover list` are both single-line surfaces, but notes are multi-line (a
/// failure note is `follow-up failed: ` + newline + the runner's output).
/// Collapse every whitespace run — newlines included — into one space. The
/// verbatim multi-line text stays in `drover log <id>`.
pub(crate) fn note_oneline(note: &str) -> String {
    note.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The row's bench door (wave 1030): a workflow's `dst` IS the agent that
/// runs the follow-up — `o` opens ITS screen, the product's main surface.
/// `s` messages the row's agent; this one watches it. The address is the
/// resolver's truth (`peer::resolve_target`, the wave-909 rule, the
/// `aim_hosts_at` construction): an exact id or a UNIQUE name lands; a name
/// that answers to several hosts — two consoles on one machine each spawn a
/// companion named `local` — is not an address, and neither is a name the
/// roster does not hold. Both refuse in words and the caller stays where it
/// was (the 841 rule — an advertised verb never swallows silently). The
/// landing is the authoritative switch ([Ui::select_agent]): panes, screen,
/// copy and direct mode reset, the fresh pane list rides the read worker —
/// an alien screen never sits under the new header (the 748 class).
pub(crate) fn aim_screen_at(ui: &mut Ui, board: &Board, name: &str) -> Result<(), String> {
    let target = drover_core::peer::resolve_target(&board.agents, name)?;
    let Some(idx) = board.agents.iter().position(|a| a.id == target) else {
        return Err(format!(
            "{name} is not in the roster — the screen has no address"
        ));
    };
    ui.select_agent(idx);
    ui.view = View::Screen;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The screen door's contract, pinned once for its FIVE callers (the
    /// board's `o`, the detail's `o`, the inbox row and detail `o`, the
    /// ui.rs hits' `o`): a unique name — or the exact id — lands through
    /// the authoritative switch ([Ui::select_agent]: panes, screen, copy
    /// and direct mode reset, the 748 class), while a ghost and an
    /// ambiguous twin (two hosts, one name) refuse IN WORDS and the aim
    /// stays where it was (the 841 rule — an advertised verb never
    /// swallows silently). The wave-1107 lifecycle sweep drove the
    /// landing live; the pure layer had no pin.
    #[test]
    fn the_screen_door_lands_a_unique_name_and_refuses_ghost_and_twin_in_words() {
        let mut ui = crate::ui::key_close_tests::bare_ui();
        // select_agent records from the UI's OWN shared board — the same
        // roster the door's snapshot carries (publish keeps them equal).
        ui.board.blocking_write().agents = vec![
            test_agent("a1", "kkk"),
            test_agent("a2", "local"),
            test_agent("a3", "local"),
        ];
        let board = Board {
            agents: ui.agents(),
            ..Default::default()
        };
        ui.view = View::Workflows;
        // A unique name lands: the screen view, the aimed agent.
        aim_screen_at(&mut ui, &board, "kkk").expect("a unique name lands");
        assert_eq!(ui.view, View::Screen);
        assert_eq!(ui.sel_id, "a1");
        assert_eq!(ui.sel_name, "kkk");
        // The exact id lands too (the resolver's id arm).
        aim_screen_at(&mut ui, &board, "a2").expect("the id lands");
        assert_eq!(ui.sel_id, "a2");
        assert_eq!(ui.sel_name, "local");
        // A ghost refuses in words; the door stays where it was.
        let err = aim_screen_at(&mut ui, &board, "ghost").unwrap_err();
        assert!(
            err.contains("ghost is not in the roster"),
            "the ghost's own words: {err}"
        );
        assert_eq!(ui.view, View::Screen, "the door stays on the screen");
        assert_eq!(ui.sel_id, "a2", "the aim is unchanged");
        // An ambiguous twin (two hosts, one name) refuses in words.
        let err = aim_screen_at(&mut ui, &board, "local").unwrap_err();
        assert!(err.contains("ambiguous"), "the twin's words: {err}");
        assert_eq!(ui.sel_id, "a2", "the aim is unchanged");
    }

    fn test_agent(id: &str, name: &str) -> drover_core::AgentInfo {
        drover_core::AgentInfo {
            id: id.into(),
            name: name.into(),
            mode: drover_core::remote_agents_shared::AgentMode::Bypass,
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "h".into(),
            tags: Vec::new(),
            platform: Default::default(),
            version: "0.3.1".into(),
            autonomous: true,
            accepts_commands: true,
            connected_at: 0,
            connections: None,
            session_id: None,
            update_available: None,
        }
    }

    #[test]
    fn an_empty_source_set_holds_no_step_the_host_does() {
        // Wave 743 live find: an ungated workflow with NO sources, stuck
        // firing at a refusing host, read `→ sources` — a phantom holder.
        // The honest word is the dst it keeps knocking on (the 153/154
        // vacuous-honesty family).
        let mut w = test_wf("w743r");
        w.dst_agent = "kkk".into();
        assert_eq!(holder(&w, &[]), "kkk", "no sources — the host holds it");
        // WITH sources, the word stays the sources' (they hold the join).
        w.sources = vec![drover_core::SourceRef {
            agent: "local".into(),
            task: "t1".into(),
        }];
        assert_eq!(holder(&w, &[]), "sources");
        // The park (gate) is always the human's.
        w.state = "needs_human:no sources — the join is vacuously met".into();
        assert_eq!(holder(&w, &[]), "you");
    }

    #[test]
    fn a_timer_mid_wait_holds_the_next_step_the_host_does_not() {
        // Wave 830 live find: an ungated arm with NO sources and a FUTURE
        // wake deadline read `→ dst` while nothing had been dispatched —
        // the deadline holds the next step until it passes (the timer IS
        // the contract); the host holds nothing. Past the deadline (and
        // with no timer at all) the vacuous truth returns: dst.
        let mut w = test_wf("w830t");
        w.dst_agent = "kkk".into();
        w.wake_at = Some(drover_core::now_ms() + 120_000);
        assert_eq!(holder(&w, &[]), "wake", "the timer holds the wait");
        // The deadline passed — the next tick fires at dst.
        w.wake_at = Some(drover_core::now_ms() - 500);
        assert_eq!(
            holder(&w, &[]),
            "kkk",
            "past the deadline the host holds it"
        );
        // No timer at all: the vacuous case (743) is untouched.
        w.wake_at = None;
        assert_eq!(holder(&w, &[]), "kkk");
        // The gated park keeps the human, timer or not.
        w.wake_at = Some(drover_core::now_ms() + 120_000);
        w.require_gate = true;
        w.state = "needs_human:no sources — the join is vacuously met".into();
        assert_eq!(holder(&w, &[]), "you");
    }

    #[test]
    fn the_gated_vacuous_arm_holds_the_human_from_the_first_frame() {
        // Wave 1045 (the 1026/1044 family): the gated vacuous join parks
        // on the human at the FIRST tick — the park is store-only, the
        // arm receipt's own word (1026): "parks now (no sources) — the
        // deadline won't fire it". The holder kept promising the timer
        // (`→ wake`) or the host (`→ dst`) through the pre-park window:
        // the board contradicted the receipt, the product's core question
        // ("who holds the next step") answered nobody who holds it.
        let mut w = test_wf("w1045g");
        w.dst_agent = "kkk".into();
        w.require_gate = true;
        w.wake_at = Some(drover_core::now_ms() + 120_000);
        assert_eq!(
            holder(&w, &[]),
            "you",
            "the deadline never holds a gated vacuous row"
        );
        // No timer: the park is still the certain next step.
        w.wake_at = None;
        assert_eq!(holder(&w, &[]), "you");
        // Past the deadline: same park (the deadline frees the join).
        w.wake_at = Some(drover_core::now_ms() - 500);
        assert_eq!(holder(&w, &[]), "you");
        // With sources the word stays the sources' — they hold the join,
        // and the gate holds the dispatch past it.
        w.wake_at = None;
        w.sources = vec![drover_core::SourceRef {
            agent: "local".into(),
            task: "t1".into(),
        }];
        assert_eq!(holder(&w, &[]), "sources");
    }

    #[test]
    fn an_approved_row_holds_the_dst_not_phantom_sources() {
        // Wave 1045 (the 743 phantom on the approved lane): the sources
        // are TERMINAL on an approved row — that is why it parked and was
        // approved; they hold nothing. The next tick dispatches the first
        // iteration at dst (step_approved); only a world that moved under
        // the approval re-parks, and the park line speaks when it does.
        let mut w = test_wf("w1045a");
        w.dst_agent = "kkk".into();
        w.state = "approved".into();
        w.sources = vec![drover_core::SourceRef {
            agent: "local".into(),
            task: "t1".into(),
        }];
        assert_eq!(holder(&w, &[]), "kkk", "terminal sources hold nothing");
        // The empty case keeps the 743 truth (the dispatch at dst).
        w.sources.clear();
        assert_eq!(holder(&w, &[]), "kkk");
    }

    #[test]
    fn the_board_groups_speak_the_real_sections_and_the_help_says_so() {
        // Wave 1046: the board's real sections — NEEDS YOU / running /
        // verifying / waiting / ended (the verifying section exists since
        // the verify step; the 1040 live frame) — and the help's groups
        // line must speak THE SAME words. The pin composes the phrase from
        // the labels themselves: a future group change flips this test and
        // forces the help comb (the 1044 lesson — old words survive on
        // surfaces nobody combed).
        let states = [
            "needs_human:no sources — the join is vacuously met",
            "fired",
            "verifying",
            "armed",
            "ended:done",
        ];
        let workflows = states
            .iter()
            .map(|s| {
                let mut w = test_wf(s);
                w.state = s.to_string();
                w
            })
            .collect();
        let b = Board {
            workflows,
            ..Default::default()
        };
        let labels: Vec<&str> = board_rows(&b).iter().map(|(_, g)| *g).collect();
        assert_eq!(
            labels,
            vec!["NEEDS YOU", "running", "verifying", "waiting", "ended"],
            "the sections in board order"
        );
        // HELP hand-wraps at 72 columns (the wrap contract), so the phrase
        // may be split across lines — compare whitespace-normalized.
        let phrase = format!("grouped {}", labels.join(" / "));
        let help_flat = crate::help::HELP
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            help_flat.contains(&phrase),
            "HELP's groups line speaks the real sections: {phrase}"
        );
    }

    fn test_wf(name: &str) -> Workflow {
        Workflow {
            id: uuid::Uuid::new_v4().to_string(),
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
        }
    }

    fn gated_wf(name: &str) -> Workflow {
        let mut w = test_wf(name);
        w.require_gate = true;
        w.state = "needs_human:no sources — the join is vacuously met".into();
        w
    }

    /// The board's dst word on twins (wave 915): an exact id names its twin
    /// (id8), a unique name stays clean, an AMBIGUOUS name refuses to
    /// pretend a twin — it says `(ambiguous)` (nobody holds the step; the
    /// dispatch refuses it). Neutralize dst_word to the raw dst and the
    /// id/ambiguous legs fail.
    #[test]
    fn the_dst_word_names_twins_and_refuses_to_pretend_an_ambiguous_name() {
        fn host(id: &str, name: &str) -> drover_core::AgentInfo {
            drover_core::AgentInfo {
                id: id.into(),
                name: name.into(),
                mode: drover_core::remote_agents_shared::AgentMode::Bypass,
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: "h".into(),
                tags: Vec::new(),
                platform: Default::default(),
                version: String::new(),
                autonomous: true,
                accepts_commands: true,
                connected_at: 0,
                connections: None,
                session_id: None,
                update_available: None,
            }
        }
        let roster = vec![
            host("a1", "kkk"),
            host("a2", "local"),
            host("twin-b", "local"),
        ];
        // An exact id of a twin: the name carries ITS id8.
        assert_eq!(
            dst_word("twin-b", &roster),
            "local (twin-b)",
            "an id-dst names its twin, never the first name match"
        );
        // A uniquely named host: clean words (the id would be noise).
        assert_eq!(dst_word("a1", &roster), "kkk", "a unique host is clean");
        assert_eq!(dst_word("kkk", &roster), "kkk", "a unique name too");
        // An ambiguous NAME dst: the honest nobody word.
        assert_eq!(
            dst_word("local", &roster),
            "local (ambiguous)",
            "a name that is not an address must not pretend a twin"
        );
        // Unknown: rides as typed (the relay names the miss).
        assert_eq!(dst_word("ghost", &roster), "ghost");
        // holder speaks the same words.
        let mut w = test_wf("w915");
        w.dst_agent = "local".into();
        w.state = "approved".into();
        assert_eq!(
            holder(&w, &roster),
            "local (ambiguous)",
            "the fired-at word refuses to pretend"
        );
        w.dst_agent = "twin-b".into();
        assert_eq!(holder(&w, &roster), "local (twin-b)");
    }

    /// The walk rides the SAME rows `y` approves (board order — NEEDS YOU
    /// first) — the pure leg of the 878 contract: `n` never points where
    /// `y` refuses, wraps across the whole board, and speaks when the only
    /// question is already under the cursor.
    #[test]
    fn the_walk_lands_where_y_approves_and_wraps() {
        let rows = vec![
            (gated_wf("a"), "NEEDS YOU"),
            (gated_wf("b"), "NEEDS YOU"),
            (test_wf("c"), "running"),
            (test_wf("d"), "ended"),
        ];
        // From an ended row: the first question ahead — strictly after the
        // cursor, so the walk moves forward and wraps for the rest.
        assert_eq!(next_needs_you(&rows, 3), Some(0), "wraps to the first");
        // On the first question: the walk moves to the NEXT one (n n n
        // walks several questions; a self-land would trap the loop).
        assert_eq!(next_needs_you(&rows, 0), Some(1), "strictly after");
        assert_eq!(next_needs_you(&rows, 1), Some(0), "wrap skips running rows");
        // A cursor past the last row (a shrinking filtered board) clamps.
        assert_eq!(next_needs_you(&rows, 99), Some(0));
    }

    #[test]
    fn the_walk_speaks_when_it_cannot_move() {
        // The sole question is under the cursor: moving would lie about
        // "next" — the words say where the question IS.
        let rows = vec![(gated_wf("a"), "NEEDS YOU"), (test_wf("d"), "ended")];
        let board = Board {
            workflows: rows.iter().map(|(w, _)| w.clone()).collect(),
            ..Default::default()
        };
        assert_eq!(next_needs_you(&rows, 0), None, "no OTHER question ahead");
        assert_eq!(
            needs_you_walk_words(&board, &rows, 0),
            "the only needs-you row is under your cursor"
        );
        // Nothing waits anywhere: the words say the board is quiet.
        let quiet = vec![(test_wf("d"), "ended")];
        let board = Board {
            workflows: quiet.iter().map(|(w, _)| w.clone()).collect(),
            ..Default::default()
        };
        assert_eq!(next_needs_you(&quiet, 0), None);
        assert_eq!(
            needs_you_walk_words(&board, &quiet, 0),
            "no needs-you rows — nothing waits on you"
        );
        // A question the filter HIDES is not "nothing waits": the header
        // shouts `!! 1 needs you` while the shown rows hide it — the words
        // name the filter (esc clears it).
        let shown = vec![(test_wf("d"), "ended")];
        let board = Board {
            workflows: vec![gated_wf("hidden"), test_wf("d")],
            ..Default::default()
        };
        assert_eq!(next_needs_you(&shown, 0), None);
        assert_eq!(
            needs_you_walk_words(&board, &shown, 0),
            FILTER_HIDES_EVERY_ROW
        );
    }

    #[test]
    fn a_failure_notes_cause_is_visible_not_buried_on_line_two() {
        // The wave-714 live fixture: the quota error rode lines 2+, the row
        // showed only `follow-up failed: ` and the list table broke apart.
        let note = "follow-up failed: \n> build · big-pickle\nError: Free usage limit reached.";
        let one = note_oneline(note);
        assert!(!one.contains('\n'), "one line, no newlines: {one}");
        assert!(
            one.contains("> build · big-pickle"),
            "cause rides the line: {one}"
        );
        assert!(
            one.starts_with("follow-up failed: >"),
            "the marker keeps its cause: {one}"
        );
    }

    #[test]
    fn a_single_line_note_is_not_squeezed_into_something_else() {
        assert_eq!(note_oneline("follow-up done: ok"), "follow-up done: ok");
        assert_eq!(note_oneline(""), "");
    }

    #[test]
    fn the_clipped_row_slice_still_leads_with_the_cause() {
        // Board-row path: collapse first, then clip — the slice keeps the
        // WHY's first words, not the bare marker.
        let note = "follow-up failed: \nError: Free usage limit reached.";
        let row = shorten(&note_oneline(note), 34);
        assert!(
            row.contains("Error:"),
            "clipped slice shows the cause: {row}"
        );
    }

    #[test]
    fn the_note_slice_takes_the_room_left_after_the_real_columns() {
        // The 717 live find: a 52-char name at a fixed slice of 34 left only
        // `no sour` of the reason. The REAL geometry (wave 719): the list
        // pane is 58% of 150 = 87 outer, 85 inner. A SHORT name leaves room
        // for (most of) the reason; the long name leaves almost none — and
        // a fragment shorter than the 24-floor is skipped entirely.
        let reason = "no sources — the join is vacuously met: approve to dispatch";
        let short_used: usize = 2 + 4 + 24; // mark + w719 + join/iters/holder
        let budget = 85usize.saturating_sub(short_used + 2).min(120);
        assert!(budget >= 24, "a short name leaves a real slice: {budget}");
        assert!(
            reason.chars().count() > budget,
            "the reason clips, head shows"
        );
        let long_used: usize = 2 + 52 + 24; // the 52-char name
        let budget = 85usize.saturating_sub(long_used + 2).min(120);
        assert!(budget < 24, "a full row carries no fragment: {budget}");
    }

    #[test]
    fn a_full_row_carries_no_note_slice() {
        // Fewer than 24 columns of room: no slice at all — no clipped
        // half-word pretending to be information (the 719 live find).
        let width = 60usize;
        let used = 58usize;
        let budget = width.saturating_sub(used + 2).min(120);
        assert!(budget < 24, "no room: {budget}");
    }

    #[test]
    fn the_slice_never_carries_newlines_wherever_the_budget_lands() {
        let note = "follow-up failed: \nError: quota";
        for budget in [24usize, 34, 60, 120] {
            let slice = shorten(&note_oneline(note), budget);
            assert!(!slice.contains('\n'), "one line at {budget}: {slice}");
            assert!(
                slice.chars().count() <= budget,
                "clipped to {budget}: {slice}"
            );
        }
    }
}

#[cfg(test)]
mod empty_words_tests {
    /// The empty board is spoken by TWO mouths — the body's zero line and
    /// every row verb's toast. Wave 925 caught them spelling one sentence
    /// two ways ("a to arm one" in the body, "a arms one" in the toasts —
    /// the toast hides inside the contract panel's bottom border, so the
    /// split survived every read of the frame's top). The guard pins the
    /// SHARED sentence by its literal, so un-sharing either side falls.
    #[test]
    fn the_body_and_the_row_verbs_speak_one_sentence_on_an_empty_board() {
        let board = drover_core::Board::default();
        assert_eq!(
            super::row_missing_words(&board),
            "no workflows — a to arm one",
            "the row verbs' toast says the body's sentence, not its own dialect"
        );
    }
}
