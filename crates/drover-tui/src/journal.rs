//! Orchestrator event journal (P2 #9) — `F3` opens the tail of what the
//! engine/peer observed: connection lifecycle, hosts joining/leaving, task
//! transitions, auto-scans. Type to filter by host or text, `j/k`/arrows
//! move, `PgUp/PgDn` page, `g/G` jump, `esc` close. `X` on a row that a
//! LIVE resumed task speaks through stops that task on the host (wave 770
//! — the hanging resumes of 767/769 died by kill -9 outside the product).
//! `T` on a row a task speaks through — a resumed dialog's task (771) or a
//! fired workflow's task (772) — opens that task's full transcript.
//!
//! The board collected these lines for a long time with nobody reading them;
//! the console is what finally looks at the pipe. The filter is substring +
//! case-insensitive across the host and the line, so `kkk` narrows to one
//! host and `fail` to failed transitions. Empty query = everything.

use crate::ui::{toast, Action, Modal, Ui, PAL};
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
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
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
/// the door may touch. Pure (unit-tested).
pub fn workflow_row_target<'a>(
    wfs: &'a [drover_core::workflow::Workflow],
    row: &JournalLine,
) -> Option<&'a drover_core::workflow::Workflow> {
    wfs.iter().find(|wf| {
        wf.fired_task
            .as_deref()
            .is_some_and(|t| row.line.contains(&drover_core::engine::short_id(t)))
    })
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

/// The journal modal's keys — the interactive layer over the pure
/// filtering: j/k move, PgUp/PgDn page, g/G ends, ←/→ hscroll long
/// lines, type-to-filter (letters feed, Enter keeps), esc closes.
pub(crate) fn journal_key(
    ui: &mut Ui,
    entries: Vec<drover_core::board::JournalLine>,
    mut query: String,
    mut cursor: usize,
    hx: usize,
    key: &KeyEvent,
) -> Result<()> {
    let n = visible(&entries, &query).len();
    cursor = clamp_cursor(cursor, n);

    let n = crate::journal::visible(&entries, &query).len();
    cursor = crate::journal::clamp_cursor(cursor, n);
    // Write the mutated state back after every edit; the Esc/Enter
    // arms close outright and never re-create the modal. Navigation
    // (j/k, PgUp/PgDn, g/G) is dispatched BEFORE the printable arm —
    // same order as the workflows-board filter, so j/k stay moves
    // while a query is being typed. ←/→ scroll long lines
    // horizontally (P2 #9 dobór).
    let reopen = |ui: &mut Ui,
                  entries: Vec<drover_core::board::JournalLine>,
                  query: String,
                  cursor: usize,
                  hx: usize| {
        // Wave 773: every re-open recomputes the row's verb truth — the
        // footer hints follow the cursor and the filter.
        let sel = crate::journal::visible(&entries, &query)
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
        KeyCode::Left => {
            reopen(ui, entries, query, cursor, hx.saturating_sub(1));
            Ok(())
        }
        KeyCode::Right => {
            reopen(ui, entries, query, cursor, hx.saturating_add(1));
            Ok(())
        }
        KeyCode::Down | KeyCode::Char('j') => {
            reopen(
                ui,
                entries,
                query,
                crate::journal::move_cursor(cursor, n, 1),
                hx,
            );
            Ok(())
        }
        KeyCode::Up | KeyCode::Char('k') => {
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
        KeyCode::Home | KeyCode::Char('g') => {
            reopen(ui, entries, query, 0, hx);
            Ok(())
        }
        KeyCode::End | KeyCode::Char('G') => {
            reopen(ui, entries, query, n.saturating_sub(1), hx);
            Ok(())
        }
        KeyCode::Char('X') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            // STOP the live resumed task this row speaks about (wave 770,
            // the waves-767/769 pain): the row the cursor is on is the
            // thing you mean. The store's live rows decide — anything
            // else refuses honestly and the journal STAYS OPEN (no
            // resurrecting, no lost filter). Lowercase x keeps feeding
            // the filter: matching is case-insensitive, nothing is lost.
            let Some(selected) = crate::journal::visible(&entries, &query)
                .get(cursor)
                .copied()
            else {
                return Ok(());
            };
            let live = ui.store.live_resume_tasks().unwrap_or_default();
            match resume_row_target(&live, selected) {
                Some(rt) => {
                    // The question names the dialog and the host — the
                    // operator confirms a CONCRETE stop, never an id
                    // alone (the peer uuid lesson, wave 766).
                    let title = drover_core::workflow::strip_ansi(rt.dialog.trim());
                    let mut title: String = title.chars().take(40).collect();
                    if rt.dialog.chars().count() > 40 {
                        title.push('…');
                    }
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
            let Some(selected) = crate::journal::visible(&entries, &query)
                .get(cursor)
                .copied()
            else {
                return Ok(());
            };
            let rows = ui.store.all_resume_tasks().unwrap_or_default();
            if let Some(rt) = resume_row_target(&rows, selected) {
                crate::ui::open_resume_transcript(ui, rt);
                return Ok(());
            }
            // Wave 772: the same door for a FIRED workflow's task — the
            // fired/re-fired line's short id names the workflow's own task,
            // the board's `t` transcript opens from here too (verify
            // journal rides, the title is the workflow's name).
            let wfs = ui.store.fired_task_workflows().unwrap_or_default();
            match workflow_row_target(&wfs, selected) {
                Some(wf) => crate::ui::open_task_transcript(ui, wf),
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
        KeyCode::Backspace => {
            query.pop();
            let n = crate::journal::visible(&entries, &query).len();
            reopen(
                ui,
                entries,
                query,
                crate::journal::clamp_cursor(cursor, n),
                hx,
            );
            Ok(())
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            query.push(c);
            let n = crate::journal::visible(&entries, &query).len();
            reopen(
                ui,
                entries,
                query,
                crate::journal::clamp_cursor(cursor, n),
                hx,
            );
            Ok(())
        }
        KeyCode::Enter => {
            // Read-only: Enter is just another way to close.
            ui.modal = None;
            Ok(())
        }
        KeyCode::Esc => {
            ui.modal = None;
            Ok(())
        }
        _ => {
            // Unknown key: modal stays open (unchanged).
            reopen(ui, entries, query, cursor, hx);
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
    query: &str,
    cursor: &mut usize,
    hx: &mut usize,
    // The selected row's verb truth (wave 773): the footer advertises
    // X/T only where the keys ACT — a hint that refuses is a small lie.
    can_stop: bool,
    can_read: bool,
) {
    let filtered = crate::journal::visible(entries, query);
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
        .map(|e| e.line.chars().count())
        .max()
        .unwrap_or(0);
    *hx = crate::hscroll::clamp_h(*hx, widest, line_w);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    rows.push(Line::from(Span::styled(
        format!(" {query}▕  {n} of {}", entries.len()),
        Style::new().fg(PAL.accent).bold(),
    )));
    for (i, e) in filtered.iter().enumerate().skip(start).take(body_h) {
        let host = e.agent.as_deref().unwrap_or("relay");
        let age = crate::journal::age(now.saturating_sub(e.t));
        let sel = i == *cursor;
        rows.push(Line::from(vec![
            Span::styled(if sel { "▸ " } else { "  " }, Style::new().fg(PAL.accent)),
            Span::styled(format!("{age:>8} "), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!("{host:<16}"),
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
            // the fixed 92-col modal gives an inner line of ~90).
            let mut segs: Vec<String> = vec!["type to filter".into()];
            if can_stop {
                segs.push("X stop".into());
            }
            if can_read {
                segs.push("T read".into());
            }
            segs.extend([
                "j/k move".to_string(),
                "PgUp/PgDn page".to_string(),
                "g/G top/end".to_string(),
                if *hx > 0 {
                    format!("←/→ hscroll · x{}+", *hx)
                } else {
                    "←/→ hscroll".to_string()
                },
                "esc close".to_string(),
            ]);
            crate::ui::verbs_line(area.width.saturating_sub(2) as usize, &segs, 1)
        },
        Style::new().fg(PAL.subtext),
    )));
    let title = if query.is_empty() {
        " event journal · live ".to_string()
    } else {
        format!(" event journal · {query} ")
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
            render_journal(f, a, &entries, "", &mut cursor, &mut hx, false, false);
        });
        assert!(s.contains(" event journal · live "), "title: {s}");
        assert!(s.contains("workflow wf-1 fired"), "the entry renders: {s}");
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
            render_journal(f, a, &entries, "", &mut cursor, &mut hx, true, true);
        });
        assert!(s.contains("X stop"), "can_stop speaks: {s}");
        assert!(s.contains("T read"), "can_read speaks: {s}");
        let s = frame_string(92, 12, |f, a| {
            render_journal(f, a, &entries, "", &mut cursor, &mut hx, false, false);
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
            render_journal(f, a, &entries, "", &mut cursor, &mut hx, true, true);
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
            query: String::new(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(&mut ui, entries, String::new(), 0, 0, &key('T')).unwrap();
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

    #[test]
    fn t_on_a_non_resume_row_refuses_and_keeps_the_journal_open() {
        // The honest refusal: T reads resumed-task rows only, the journal
        // stays open (the invisible-modal class), the toast says why.
        let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
        let entries = vec![ev(Some("local"), "host joined")];
        ui.modal = Some(Modal::Journal {
            entries: entries.clone(),
            query: String::new(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(&mut ui, entries, String::new(), 0, 0, &key('T')).unwrap();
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
    fn workflow_row_target_matches_fired_lines_only() {
        // Wave 772: the fired/re-fired line's short id names the
        // workflow's task — T opens the board's own transcript door from
        // the journal.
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
            query: String::new(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        });
        journal_key(&mut ui, entries, String::new(), 0, 0, &key('T')).unwrap();
        let Some(Modal::TaskTranscript {
            wf_name,
            agent,
            job,
            receipt,
            ..
        }) = std::mem::take(&mut ui.modal)
        else {
            panic!("T on a fired row must open the workflow's transcript");
        };
        assert_eq!(wf_name, "w772", "the title is the workflow's name");
        assert_eq!(agent, "local");
        assert!(job.is_some(), "the TaskGet job is in flight");
        assert!(receipt.is_none(), "a workflow transcript has no receipt");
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
