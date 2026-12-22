//! P1.4 — transcript of a workflow's *fired* task, as a pure layer.
//!
//! The board shows only a truncated `note` (≤500 chars); when a workflow
//! `failed`, you need the WHOLE runner output. The console pulls the full
//! [`AutonomousTask`] over the wire (`TaskGet` on the destination host,
//! through the `UiRequest` channel — never a private connection) and renders
//! it here. ANSI escape garbage is stripped (same `strip_ansi` the board
//! uses); scrolling is plain line math, unit-tested.

use crate::text_editor::TextEditor;
use crate::ui::{shorten, toast, JobDone, Modal, Ui, PAL};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::remote_agents_shared::{
    AutonomousTask, SessionMessage, SessionSearchHit, TaskStatus,
};
use drover_core::workflow::strip_ansi;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

/// PgUp/PgDn step inside the transcript (render clamps against total).
pub const TRANSCRIPT_PAGE: usize = 20;

/// Short label for the task's lifecycle status (wire form is lowercase).
pub fn status_label(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Queued => "queued",
        TaskStatus::Running => "running",
        TaskStatus::Done => "done",
        TaskStatus::Failed => "failed",
    }
}

/// `mm ago` for a Unix-ms timestamp; `—` when absent.
fn age(ts: Option<u64>, now: u64) -> String {
    match ts {
        Some(t) => format!(
            "{} ago",
            drover_core::engine::fmt_age(now.saturating_sub(t))
        ),
        None => "—".into(),
    }
}

/// Header facts above the raw output: the task's id8 handle, status, exit
/// code, timestamps. The handle speaks the same id8 currency as the journal
/// lines and the board cards (the 811/814 class, closed on the third pass
/// in wave 821 — this was the last surface still rendering the full uuid);
/// `drover log <id8>` opens the evidence the handle names.
pub fn transcript_header(task: &AutonomousTask, now_ms: u64) -> Vec<String> {
    vec![
        format!("task     {}", drover_core::engine::short_id(&task.id)),
        format!("status   {}", status_label(task.status)),
        match task.exit_code {
            Some(c) => format!("exit     {c}"),
            None => "exit     —".into(),
        },
        format!("created  {}", age(Some(task.created_at), now_ms)),
        format!("started  {}", age(task.started_at, now_ms)),
        format!("finished {}", age(task.finished_at, now_ms)),
    ]
}

/// Clean output text → screen lines. ANSI-stripped; trailing CR removed;
/// an empty string yields no lines.
pub(crate) fn clean_lines(s: &str) -> Vec<String> {
    let cleaned = strip_ansi(s);
    cleaned
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect()
}

/// The full body: captured output (`result`), then `error` when present.
/// "(no output)" when the task carries neither — never a silently empty
/// modal. `result`/`error` are NOT truncated (that's the point vs `note`).
pub fn transcript_body(task: &AutonomousTask) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let result = task.result.as_deref().unwrap_or("");
    let error = task.error.as_deref().unwrap_or("");
    let r_lines = clean_lines(result.trim_end_matches('\n'));
    let e_lines = clean_lines(error.trim_end_matches('\n'));
    if !r_lines.is_empty() {
        out.push("── output ──".into());
        out.extend(r_lines);
    }
    if !e_lines.is_empty() {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push("── error ──".into());
        out.extend(e_lines);
    }
    if out.is_empty() {
        out.push("(no output)".into());
    }
    out
}

/// Every rendered line (header + blank separator + body). Total line count
/// for scroll clamping. (Production renders the pieces separately since
/// the narrowing — the header never filters away; the tests read the
/// whole.)
#[cfg_attr(not(test), allow(dead_code))]
pub fn transcript_lines(task: &AutonomousTask, now_ms: u64) -> Vec<String> {
    let mut lines = transcript_header(task, now_ms);
    lines.push(String::new());
    lines.extend(transcript_body(task));
    lines
}

/// The narrowing (the 1142 family, herdr #1825): case-insensitive
/// substring per line; an empty query is the honest passthrough.
pub fn filter_lines(lines: &[String], query: &str) -> Vec<String> {
    let q = query.to_ascii_lowercase();
    lines
        .iter()
        .filter(|l| q.is_empty() || l.to_ascii_lowercase().contains(&q))
        .cloned()
        .collect()
}

/// The narrowed line list: the header facts ALWAYS render (the task's
/// identity never filters away — a counter over matches means nothing
/// without knowing which task they belong to), the body narrows.
pub fn transcript_lines_filtered(
    task: &AutonomousTask,
    now_ms: u64,
    query: &str,
) -> (Vec<String>, usize, usize) {
    let header = transcript_header(task, now_ms);
    let body = transcript_body(task);
    let shown = filter_lines(&body, query);
    let narrowed = !query.is_empty();
    let mut lines = header;
    lines.push(String::new());
    lines.extend(shown.iter().cloned());
    (lines, shown.len(), if narrowed { body.len() } else { 0 })
}

/// Clamp a scroll offset: can't scroll past the last full page; an empty
/// body scrolls nowhere.
pub fn clamp_scroll(scroll: usize, total: usize, visible: usize) -> usize {
    scroll.min(total.saturating_sub(visible))
}

/// Wave 1225: the transcript rides the tail — the `\[1]` contract (herdr's
/// "output follows at the bottom, stays pinned when you navigate into
/// history", ported to the screen in wave 1155) lands on the reading
/// surface that watches a live task. A reader with the tail visible rides
/// the ~2s refetch: `usize::MAX` is the key handler's own "last page"
/// spelling — the render clamp lands it on the NEW tail. A reader scrolled
/// into history keeps their place: the top-anchored scroll pins by
/// construction, so the refetch must not touch their offset.
pub fn follow_tail(at_tail: bool, old_scroll: usize) -> usize {
    if at_tail {
        usize::MAX
    } else {
        old_scroll
    }
}

/// Wave 798: the transcript LIVES. The one-shot `TaskGet` (BACKLOG #15)
/// froze the modal at the moment of its fill: opened on a task still in
/// flight, it read `running / (no output)` forever — the completion you
/// opened the transcript for never arrived, though the board row next to
/// it flipped to `done` (the wave-639/797 class, last snapshot surface).
/// While the open modal holds a non-terminal task and nothing is in
/// flight, the console quietly re-fetches every [`REFRESH_TICKS`]; a
/// terminal state and a receipt (the host forgot the task — wave 771)
/// stop the polling.
pub const REFRESH_TICKS: u32 = 8; // ~2 s at the loop's 250 ms tick

/// Truth table for the quiet re-fetch: a job already in flight or a
/// receipt (terminal by definition) never re-arms; a held snapshot must
/// be queued or running to be worth a wire read. A `None` task (the
/// initial fill) is the in-flight job's business, not the refresher's.
pub fn needs_refresh(
    task: Option<&AutonomousTask>,
    job_in_flight: bool,
    has_receipt: bool,
) -> bool {
    if job_in_flight || has_receipt {
        return false;
    }
    matches!(
        task.map(|t| t.status),
        Some(TaskStatus::Queued) | Some(TaskStatus::Running)
    )
}

/// The cadence gate on top of [`needs_refresh`]: the tick the loop calls
/// this on must align with [`REFRESH_TICKS`] — the wire read is real, so
/// it breathes at ~2 s, not at every idle tick.
pub fn refresh_due(
    ticks: u32,
    task: Option<&AutonomousTask>,
    job_in_flight: bool,
    has_receipt: bool,
) -> bool {
    ticks % REFRESH_TICKS == 0 && needs_refresh(task, job_in_flight, has_receipt)
}

/// Wave 799: the verify journal rides the workflow's BOARD heartbeat, not
/// the task's wire poll. The engine records the verify pass BEFORE the
/// board sees the workflow ended — so a board row newer than the
/// timestamp we last read the journal at guarantees fresh evidence (a
/// local store read, no wire). `None` board row (workflow dropped) or an
/// unchanged row stays quiet.
pub fn verify_stale(board_wf: Option<&drover_core::Workflow>, verify_ts: u64) -> bool {
    matches!(board_wf, Some(w) if w.state_changed_at > verify_ts)
}

/// The transcript modal's keys: the vertical scroll (j/k, PgUp/PgDn,
/// g/G with the render-side clamp), the horizontal scroll (←/→), the
/// `/` filter (the 1142 family), the iteration walk (p/n — wave 1146),
/// and esc. Everything else is the pure `transcript` layer's data.
#[allow(clippy::too_many_arguments)] // the modal's full state
pub(crate) fn transcript_key(
    ui: &mut Ui,
    wf_name: String,
    agent: String,
    task: Option<drover_core::remote_agents_shared::AutonomousTask>,
    scroll: usize,
    hx: usize,
    at_tail: bool,
    verify: Vec<String>,
    wf_id: Option<String>,
    verify_ts: u64,
    receipt: Option<String>,
    job: Option<u64>,
    restore: Option<Box<Modal>>,
    mut filter: Option<TextEditor>,
    mut applied: String,
    history: Vec<(String, u32)>,
    hcur: usize,
    key: &KeyEvent,
) -> Result<()> {
    let mut sc = scroll;
    let mut hh = hx;
    // The ride state (wave 1225): up-moves into history unpin, the end
    // jumps mark the reader as riding; down-moves leave the verdict to
    // the paint (it re-derives tail visibility on every frame).
    let mut riding = at_tail;
    match key.code {
        KeyCode::Esc => {
            // The peel (the 1142 family): text clears, then the line
            // closes, and only at the last level the 843 restore (the
            // journal's `T` hands the operator back mid-read) or the
            // close.
            match filter.as_ref().map(TextEditor::as_str) {
                Some(t) if !t.is_empty() => {
                    if let Some(f) = filter.as_mut() {
                        f.clear();
                    }
                    sc = 0;
                }
                Some(_) => {
                    filter = None;
                }
                None => {
                    ui.modal = restore.map(|m| *m);
                    return Ok(());
                }
            }
        }
        KeyCode::Char('/') if filter.is_none() => {
            filter = Some(TextEditor::new("", false));
            sc = 0;
        }
        KeyCode::Enter if filter.is_some() => {
            if let Some(f) = filter.take() {
                if f.as_str() != applied {
                    sc = 0;
                }
                applied = f.as_str().to_string();
            }
        }
        _ if filter.is_some() => {
            // The line owns its letters FROM THE FIRST KEYSTROKE (wave
            // 1176 — the 795 law family-wide); the row navigation lives on
            // the keys that never collide with text — ALWAYS (the
            // journal's law). Space stays the page twin on an empty line
            // (the transcript's own grammar, both branches); with text it
            // types.
            let empty_line = filter.as_ref().map_or(true, |f| f.as_str().is_empty());
            match key.code {
                KeyCode::Down => sc = sc.saturating_add(1),
                KeyCode::Up => {
                    sc = sc.saturating_sub(1);
                    riding = false;
                }
                KeyCode::PageDown => {
                    sc = sc.saturating_add(crate::transcript::TRANSCRIPT_PAGE);
                }
                KeyCode::Char(' ') if empty_line => {
                    sc = sc.saturating_add(crate::transcript::TRANSCRIPT_PAGE);
                }
                KeyCode::PageUp => {
                    sc = sc.saturating_sub(crate::transcript::TRANSCRIPT_PAGE);
                    riding = false;
                }
                KeyCode::Home => {
                    sc = 0;
                    riding = false;
                }
                KeyCode::End => {
                    sc = usize::MAX;
                    riding = true;
                }
                _ => {
                    if let Some(f) = filter.as_mut() {
                        // TRUE = an edit — the window restarts; FALSE = a
                        // foreign key — the reader's place stands.
                        if f.handle_key(key) {
                            sc = 0; // the list moved — the window restarts
                        }
                    }
                }
            }
        }
        KeyCode::Down | KeyCode::Char('j') => sc = sc.saturating_add(1),
        KeyCode::Up | KeyCode::Char('k') => {
            sc = sc.saturating_sub(1);
            riding = false;
        }
        KeyCode::PageDown | KeyCode::Char(' ') => {
            sc = sc.saturating_add(crate::transcript::TRANSCRIPT_PAGE);
        }
        KeyCode::PageUp => {
            sc = sc.saturating_sub(crate::transcript::TRANSCRIPT_PAGE);
            riding = false;
        }
        KeyCode::Home | KeyCode::Char('g') => {
            sc = 0;
            riding = false;
        }
        // Render clamps against the real total; usize::MAX lands on the last page.
        KeyCode::End | KeyCode::Char('G') => {
            sc = usize::MAX;
            riding = true;
        }
        KeyCode::Left => hh = hh.saturating_sub(1),
        KeyCode::Right => hh = hh.saturating_add(1),
        KeyCode::Char('p') if history.len() >= 2 => {
            // The iteration walk (wave 1146): the paper-trail the 826
            // book keeps. Boundary presses speak honestly and keep the
            // reader on their row.
            if hcur == 0 {
                toast(
                    ui,
                    format!("iteration 1 of {} — nothing earlier", history.len()),
                    false,
                );
            } else {
                return walk_iteration(
                    ui,
                    wf_name,
                    agent,
                    verify,
                    wf_id,
                    verify_ts,
                    receipt,
                    restore,
                    applied,
                    history,
                    hcur - 1,
                );
            }
        }
        KeyCode::Char('n') if history.len() >= 2 => {
            if hcur + 1 >= history.len() {
                toast(
                    ui,
                    format!(
                        "iteration {} of {} — nothing later",
                        hcur + 1,
                        history.len()
                    ),
                    false,
                );
            } else {
                return walk_iteration(
                    ui,
                    wf_name,
                    agent,
                    verify,
                    wf_id,
                    verify_ts,
                    receipt,
                    restore,
                    applied,
                    history,
                    hcur + 1,
                );
            }
        }
        _ => {}
    }
    ui.modal = Some(Modal::TaskTranscript {
        wf_name,
        agent,
        task,
        scroll: sc,
        hx: hh,
        at_tail: riding,
        verify,
        wf_id,
        verify_ts,
        receipt,
        job,
        restore,
        filter,
        applied,
        history,
        hcur,
    });
    Ok(())
}

/// One step of the iteration walk (wave 1146): the workflow's PREVIOUS or
/// NEXT fired task from the 826 book, loaded the open's own way — a
/// detached bounded `TaskGet` (BACKLOG #15; the console never waits on
/// the wire). A walk is NEW content: the window restarts (scroll 0) —
/// but it is the SAME reading surface: the verify journal stays (the
/// workflow's evidence covers every iteration), the applied narrowing
/// RIDES (a needle keeps applying — the 1143 law's extension: the walk
/// must not silently lift the reader's narrowing), the filter line stays
/// closed (the walk is only reachable with no line open), and the 843
/// restore stays intact — esc still returns whatever the transcript
/// replaced.
#[allow(clippy::too_many_arguments)]
fn walk_iteration(
    ui: &mut Ui,
    wf_name: String,
    agent: String,
    verify: Vec<String>,
    wf_id: Option<String>,
    verify_ts: u64,
    receipt: Option<String>,
    restore: Option<Box<Modal>>,
    applied: String,
    history: Vec<(String, u32)>,
    target: usize,
) -> Result<()> {
    use drover_core::remote_agents_shared::Command;
    let (task_id, _iteration) = history[target].clone();
    let job = crate::ui::next_job_id();
    let tx = ui.job_tx.clone();
    let req = ui.req.clone();
    let wire_agent = agent.clone();
    std::thread::spawn(move || {
        let res = drover_core::models::task_get_outcome(
            drover_core::models::run_bounded(
                &req,
                &wire_agent,
                Command::TaskGet {
                    id: task_id.clone(),
                },
                drover_core::models::CMD_REPLY_TIMEOUT,
            ),
            &task_id,
        );
        let _ = tx.send(JobDone::Task { job, task: res });
    });
    ui.modal = Some(Modal::TaskTranscript {
        wf_name,
        agent,
        task: None, // the honest loading row until the reply lands
        scroll: 0,
        hx: 0,
        at_tail: false, // new content: the window restarts, paint re-derives
        verify,
        wf_id,
        verify_ts,
        receipt,
        job: Some(job),
        restore,
        filter: None,
        applied,
        history,
        hcur: target,
    });
    Ok(())
}

// === the history-search renders ============================================

/// The hits list's rows: the hint header, the windowed hit rows (provider,
/// title, `[role]` tag — user in peach, else accent — and the highlighted
/// snippet) and the `… N of M` tail.
/// How many hit rows the window shows (`hits_rows` windows around the
/// cursor by the same number) — one PgUp/PgDn step moves the cursor by
/// exactly this page.
pub(crate) const HITS_VISIBLE: usize = 12;

/// The painted hit-row's width (the `hits_rows` shape: provider 9 +
/// title 24 + role 8 + snippet 46) — the budget needs it to count each
/// hit's WRAP at the popup's inner width. Keep in sync with `hits_rows`.
pub(crate) const HITS_ROW_W: usize = 87;

/// The hint header's width (" hits — j/k move · PgUp/PgDn page · g/G
/// ends · ⏎ context · o screen · esc close ").
pub(crate) const HITS_HEADER_W: usize = 80;

/// The shared hits budget (the 868/869 contract, wave 870): how many hit
/// rows fit THIS terminal's popup — the popup is content-sized
/// (`picker_popup`, the wave-86 lesson reaching the hits), clamped on a
/// short terminal, and the chrome wraps at the popup's own inner width:
/// the header, EACH hit's row wrap (`row_w / iw`, rounded up), the tail
/// and the honest extras (the fleet's failure notes). The const stays
/// the ceiling on roomy terminals; one row is the floor.
pub(crate) fn hits_core_budget(
    area_h: u16,
    area_w: u16,
    total: usize,
    header_w: usize,
    row_w: usize,
    extra_rows: usize,
    ceil: usize,
) -> usize {
    let aw = usize::from(area_w);
    let elastic = (aw * 60 / 100).max(6);
    let content = (row_w.max(header_w) + 2).min(aw);
    let iw = elastic.max(content).saturating_sub(2).max(1);
    let hdr = header_w.div_ceil(iw).max(1);
    let rr = row_w.div_ceil(iw).max(1);
    let avail = usize::from(area_h)
        .saturating_sub(4) // the clamped popup's own border rows
        .saturating_sub(hdr + extra_rows + 1); // the tail when the list overflows
    let roomy = avail / rr.max(1);
    ceil.min(total.min(roomy.max(1)))
}

/// The per-host hits budget (`hits_rows` windows around the cursor by
/// this number; the page rides the published `win`). `wait` reserves the
/// row of the fetching word (wave 1315) — the geometry arm and the paint
/// pass the same flag, the 868/869 contract holds under either dispatch.
pub(crate) fn hits_rows_budget(
    area_h: u16,
    area_w: u16,
    total: usize,
    ceil: usize,
    wait: bool,
) -> usize {
    hits_core_budget(
        area_h,
        area_w,
        total,
        HITS_HEADER_W,
        HITS_ROW_W,
        usize::from(wait),
        ceil,
    )
}

pub(crate) fn hits_rows(
    hits: &[SessionSearchHit],
    agent: &str,
    cited: Option<&(String, String, u32)>,
    cursor: usize,
    window: usize,
) -> (&'static str, Vec<Line<'static>>) {
    // The fetching word (wave 1315, the family law's last doors): while
    // THIS view's cursor row's transcript is on the wire, the view says
    // so — the silence used to read as a lost key and a repeat ⏎ re-fired
    // the ask. One row, only for its own ask (the conditional-word law).
    let waiting = cited.is_some_and(|(a, s, q)| {
        *a == agent
            && hits
                .get(cursor)
                .is_some_and(|h| h.session_id == *s && h.seq == *q)
    });
    let height = window.min(hits.len());
    let start = cursor.saturating_sub(height / 2);
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        " hits — j/k move · PgUp/PgDn page · g/G ends · ⏎ context · o screen · esc close ",
        Style::new().fg(PAL.subtext),
    ))];
    if waiting {
        rows.push(Line::from(Span::styled(
            "fetching the transcript · the view replaces this list",
            Style::new().fg(PAL.accent),
        )));
    }
    for (i, h) in hits.iter().enumerate().skip(start).take(height) {
        let sel = i == cursor;
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        rows.push(Line::from(vec![
            Span::styled(format!("{:<9}", h.provider), Style::new().fg(PAL.subtext)),
            Span::styled(shorten(&h.title, 24), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!("  [{}] ", h.role),
                Style::new().fg(if h.role == "user" {
                    PAL.peach
                } else {
                    PAL.accent
                }),
            ),
            Span::styled(shorten(&h.snippet, 46), style),
        ]));
    }
    if hits.len() > height {
        // The tail counts what the window actually covers — clamped to the
        // list (the wave-153 honesty class; the dialogs picker grew the
        // same overshoot in wave 641: at the end it read "… N+6 of N").
        let seen = (start + height).min(hits.len());
        rows.push(Line::from(Span::styled(
            format!("… {seen} of {}", hits.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    (" history search ", rows)
}

/// The cited-context rows around one hit: the hit's header, then every
/// message's role mark with up to four lines of its text. `None` when the
/// cursor has no hit — the caller skips the frame's modal entirely.
pub(crate) fn view_rows(
    hits: &[SessionSearchHit],
    cursor: usize,
    messages: &[SessionMessage],
) -> Option<(&'static str, Vec<Line<'static>>)> {
    let h = hits.get(cursor)?;
    let mut rows: Vec<Line> = vec![
        Line::from(vec![
            Span::styled("context of ", Style::new().fg(PAL.subtext)),
            Span::styled(shorten(&h.title, 46), Style::new().fg(PAL.text)),
        ]),
        Line::from(Span::styled(
            format!("{} · message {} of this session", h.provider, h.seq),
            Style::new().fg(PAL.subtext),
        )),
        Line::from(""),
    ];
    for m in messages {
        let role_style = match m.role.as_str() {
            "user" => Style::new().fg(PAL.peach),
            "assistant" => Style::new().fg(PAL.accent),
            _ => Style::new().fg(PAL.subtext),
        };
        rows.push(Line::from(Span::styled(
            format!("{} ▸", m.role),
            role_style,
        )));
        for line in m.text.lines().take(4) {
            rows.push(Line::from(Span::styled(
                format!("  {line}"),
                Style::new().fg(PAL.text),
            )));
        }
    }
    rows.push(Line::from(""));
    rows.push(Line::from(Span::styled(
        "esc/⏎ back to the hits",
        Style::new().fg(PAL.subtext),
    )));
    Some((" cited context ", rows))
}

// === the modal's own renderer (the wave-147 mirror) =======================

/// The transcript's footer sells only the verbs that can act (the 773
/// rule — the journal's 871 words): `esc close` always speaks; the
/// vertical family (`↑↓ scroll · PgUp/PgDn page · Home/End top/end ·
/// n/total` while the filter line is OPEN — the letters are the line's
/// then, wave 1176; `↑↓/j/k scroll · PgUp/PgDn page · g/G top/end ·
/// n/total` when no line holds the keys) only where the body overflows —
/// `clamp_scroll` keeps the offset at 0 otherwise, so those keys are
/// honest no-ops; `←/→ hscroll`
/// (· `x{hx}+` once scrolled — the journal's words) only where a line is
/// wider than the window (`clamp_h` refuses otherwise); the iteration
/// walk (`p prev` / `n next`, wave 1146) only where a NEIGHBOUR exists —
/// at the first iteration `p` is not sold, at the last `n` is not. A
/// transcript that fits both ways reads just `esc close`. `esc` rides
/// LAST — the reading family's word order (inbox `esc inbox`, detail
/// `esc back`, the journal's footer) — and the line is WIDTH-fitted
/// whole-segment (`verbs_line`, keep = 1): narrow geometry yields whole
/// segments, never crops mid-word.
/// The footer's words + the narrowing counter (the 1142 family): the
/// counter rides FIRST when a filter holds.
#[allow(clippy::too_many_arguments)]
pub(crate) fn transcript_footer(
    total: usize,
    body_h: usize,
    widest: usize,
    inner_w: usize,
    scroll: usize,
    hx: usize,
    narrowed: bool,
    shown: usize,
    body_total: usize,
    hcur: usize,
    hlen: usize,
    // The filter line's state (wave 1176): while it is OPEN the letters
    // are the line's (the 795 law) — the footer sells the row navigation
    // the keys that never collide with text carry, never j/k/g/G.
    line_open: bool,
    typing: bool,
) -> String {
    let mut segs: Vec<String> = Vec::new();
    let tall = total > body_h;
    let wide = widest > inner_w;
    if narrowed {
        // The narrowing is the news: the counter rides FIRST (the shout
        // ranking — the words that moved are what the reader came for),
        // and `/` stays sold while the applied narrowing holds (the Info
        // footer's muscle — the way back to the line must be named).
        segs.push(
            crate::help::info_counter(shown, body_total, true)
                .trim_start()
                .to_string(),
        );
        segs.push("/ refine".into());
    }
    if tall {
        if line_open {
            segs.push("↑↓ scroll".into());
            segs.push("PgUp/PgDn page".into());
            segs.push("Home/End top/end".into());
            if typing {
                segs.push("←/→ caret".into());
            }
        } else {
            segs.push("↑↓/j/k scroll".into());
            segs.push("PgUp/PgDn page".into());
            segs.push("g/G top/end".into());
        }
    }
    if wide {
        segs.push(if hx > 0 {
            format!("←/→ hscroll · x{hx}+")
        } else {
            "←/→ hscroll".into()
        });
    }
    if tall {
        segs.push(format!("{}/{}", scroll + 1, total.max(1)));
    }
    if hlen >= 2 {
        // The walk sells only its live verbs (the 773 rule): the
        // boundary's absent neighbour is not advertised.
        if hcur > 0 {
            segs.push("p prev".into());
        }
        if hcur + 1 < hlen {
            segs.push("n next".into());
        }
    }
    segs.push("esc close".into());
    // The width-yield (the journal's 741/884 rule — wave 944, live find at
    // 60×16): whole segments give way from the tail of the yieldable range,
    // `esc close` never yields (keep = 1 — the modal's way out; the 941
    // lesson: words of the way out live in the modal). The old join let the
    // popup crop the tail mid-word (`←/→ hs│`) and hide `esc close`
    // entirely while every word in it still acted.
    crate::ui::verbs_line(inner_w, &segs, 1)
}

#[allow(clippy::too_many_arguments)] // a renderer needs its inputs
pub(crate) fn render_task_transcript(
    f: &mut ratatui::Frame,
    area: Rect,
    wf_name: &str,
    agent: &str,
    task: Option<&drover_core::remote_agents_shared::AutonomousTask>,
    scroll: &mut usize,
    hx: &mut usize,
    at_tail: &mut bool,
    verify: &[String],
    receipt: Option<&str>,
    query: &str,
    filter: Option<&crate::text_editor::TextEditor>,
    history: &[(String, u32)],
    hcur: usize,
) {
    // The iteration word (wave 1146): which of the workflow's fired tasks
    // is on screen. `None` for a resume transcript — no book, no word.
    let iter_word = if history.is_empty() {
        None
    } else {
        Some(format!(
            "iteration {} of {}",
            history[hcur].1,
            history.len()
        ))
    };
    let Some(task) = task else {
        // The resume receipt (wave 771): the host no longer keeps the
        // task, the store's record IS the honest answer — not a loading
        // lie, not a dead end.
        if let Some(rc) = receipt {
            let mut rows = vec![
                Line::from(Span::styled(
                    "the host no longer keeps this task — the store's receipt:",
                    Style::new().fg(PAL.subtext),
                )),
                Line::from(""),
            ];
            rows.extend(
                crate::transcript::clean_lines(rc)
                    .into_iter()
                    .map(Line::from),
            );
            rows.push(Line::from(""));
            rows.push(Line::from(Span::styled(
                "esc close",
                Style::new().fg(PAL.subtext),
            )));
            let p = Paragraph::new(rows).wrap(Wrap { trim: false }).block(
                Block::new()
                    .borders(Borders::ALL)
                    .border_style(Style::new().fg(PAL.accent))
                    .title(format!(" task transcript — {wf_name} ")),
            );
            f.render_widget(p, area);
            return;
        }
        // BACKLOG #15: the wire read runs on a detached worker — this frame
        // is the honest "on its way", not a lie about the task. The walk's
        // loading frame names WHICH iteration is on its way (1146).
        let loading = match &iter_word {
            Some(w) => format!("loading {w} from {agent}…"),
            None => format!("loading transcript from {agent}…"),
        };
        let rows = vec![
            Line::from(Span::styled(loading, Style::new().fg(PAL.subtext))),
            Line::from(""),
            Line::from(Span::styled("esc cancel", Style::new().fg(PAL.subtext))),
        ];
        let p = Paragraph::new(rows).block(
            Block::new()
                .borders(Borders::ALL)
                .border_style(Style::new().fg(PAL.accent))
                .title(format!(" task transcript — {wf_name} ")),
        );
        f.render_widget(p, area);
        return;
    };
    // The narrowing (the 1142 family): the live query narrows the BODY
    // (output + error) while the header facts ALWAYS render — the task's
    // identity never filters away (a counter means nothing without
    // knowing which task the matches belong to). The verify journal
    // renders unchanged below.
    let narrowed = !query.is_empty();
    let body_total = transcript_body(task).len();
    let (mut lines, shown_body_len, _body_total) =
        transcript_lines_filtered(task, drover_core::now_ms(), query);
    // The verify journal renders unchanged below the (narrowed) body.
    lines.extend(verify.iter().cloned());
    let total = lines.len();
    // Inside the border: a head line + a hint line + the windowed body.
    // The open filter line eats one body row (the 868 contract extends to
    // the line — the footer is chrome and never a body row).
    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h
        .saturating_sub(2)
        .saturating_sub(usize::from(filter.is_some()))
        .max(1);
    let inner_w = area.width.saturating_sub(2) as usize;
    *scroll = crate::transcript::clamp_scroll(*scroll, total, body_h);
    // The ride verdict (wave 1225): tail visible ⇔ follow. A short body
    // is trivially at the tail (the reader sees all of it — new output
    // lands below and they keep seeing it); one `k` unpins, the paint
    // re-derives on every frame.
    *at_tail = *scroll + body_h >= total;
    let widest = lines
        .iter()
        .map(|l| unicode_width::UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(0);
    *hx = crate::hscroll::clamp_h(*hx, widest, inner_w);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 3);
    // The head line names the reader's place (1146): the host, the task
    // handle, and — on a workflow with a fire book — WHICH iteration.
    let mut head = format!(
        "agent {agent} · task {}",
        drover_core::engine::short_id(&task.id)
    );
    if let Some(w) = &iter_word {
        head.push_str(&format!(" · {w}"));
    }
    rows.push(Line::from(Span::styled(head, Style::new().fg(PAL.subtext))));
    // An empty narrowed body speaks its honest row (the 153 rule —
    // never a silently empty modal).
    if narrowed && shown_body_len == 0 && body_h > 0 {
        rows.push(Line::from(Span::styled(
            "no rows match the filter",
            Style::new().fg(PAL.subtext),
        )));
    }
    for l in lines.iter().skip(*scroll).take(body_h) {
        rows.push(Line::from(crate::hscroll::window(l, *hx, inner_w)));
    }
    if let Some(f) = filter {
        // The counter rides the line's suffix (the 793/794 shape): the
        // narrowing's news is `N of M` over the BODY rows.
        let suffix = if narrowed {
            format!(
                "  {}",
                crate::help::info_counter(shown_body_len, body_total, true).trim_start()
            )
        } else {
            String::new()
        };
        rows.push(Line::from(crate::filter_line::filter_line_spans(
            " / ▏ ",
            f,
            &suffix,
            inner_w as u16,
            true,
        )));
    }
    rows.push(Line::from(Span::styled(
        crate::transcript::transcript_footer(
            total,
            body_h,
            widest,
            inner_w,
            *scroll,
            *hx,
            narrowed,
            shown_body_len,
            body_total,
            hcur,
            history.len(),
            filter.is_some(),
            filter.is_some_and(|f| !f.as_str().is_empty()),
        ),
        Style::new().fg(PAL.subtext),
    )));
    let p = Paragraph::new(rows).block(
        Block::new()
            .borders(Borders::ALL)
            .border_style(Style::new().fg(PAL.accent))
            .title(format!(" task transcript — {wf_name} ")),
    );
    f.render_widget(p, area);
}

#[cfg(test)]
mod render_smoke_tests {
    use super::*;

    /// Wave 643: the hits tail names the window honestly at BOTH ends —
    /// the dialogs picker grew the same overshoot in 641 (`… N+6 of N`
    /// at the end) and the hits shared the formula.
    #[test]
    fn hits_tail_names_the_window_and_clamps_at_the_end() {
        use drover_core::remote_agents_shared::SessionSearchHit;
        let mk = |i: usize| SessionSearchHit {
            provider: "opencode".into(),
            session_id: format!("s{i}"),
            title: format!("dialog {i}"),
            role: "user".into(),
            snippet: format!("match {i}"),
            ts: None,
            seq: i as u32,
            score: 1.0,
            match_count: 1,
            cwd: None,
        };
        let hits: Vec<SessionSearchHit> = (0..30).map(mk).collect();
        // Mid-list: the window covers 3..17.
        let (_, rows) = hits_rows(&hits, "", None, 10, HITS_VISIBLE);
        let tail = rows
            .last()
            .unwrap()
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(tail.contains("… 16 of 30"), "the mid tail: {tail}");
        // The end: clamped, never past the list.
        let (_, rows) = hits_rows(&hits, "", None, 29, HITS_VISIBLE);
        let tail = rows
            .last()
            .unwrap()
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(tail.contains("… 30 of 30"), "the end tail: {tail}");
        // A short list shows no tail at all.
        let (_, rows) = hits_rows(&hits[..3], "", None, 0, HITS_VISIBLE);
        assert_eq!(rows.len(), 4, "header + 3 hits, no tail");
    }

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

    // === the narrowing (the 1142 family on the transcript) ===

    /// A body with repeating + mixed-case rows for the filter pins.
    fn finder_task() -> AutonomousTask {
        AutonomousTask {
            result: Some("alpha One\nbeta two\nALPHA three\ngamma four".into()),
            error: Some("boom failed".into()),
            ..render_task()
        }
    }

    fn press_key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, crossterm::event::KeyModifiers::NONE)
    }

    /// One press through the REAL handler: the modal is snapshotted from
    /// the Ui itself (the two-phase borrow cannot pass &mut ui and
    /// &mut ui.modal together).
    fn press_on(ui: &mut Ui, code: KeyCode) {
        let Some(Modal::TaskTranscript {
            wf_name,
            agent,
            task,
            scroll,
            hx,
            at_tail,
            verify,
            wf_id,
            verify_ts,
            receipt,
            job,
            restore,
            filter,
            applied,
            history,
            hcur,
        }) = ui.modal.clone()
        else {
            panic!("press_on needs an open transcript");
        };
        transcript_key(
            ui,
            wf_name,
            agent,
            task,
            scroll,
            hx,
            at_tail,
            verify,
            wf_id,
            verify_ts,
            receipt,
            job,
            restore,
            filter,
            applied,
            history,
            hcur,
            &press_key(code),
        )
        .unwrap();
    }

    #[test]
    fn filter_lines_is_case_insensitive_and_empty_is_passthrough() {
        let lines = vec![
            "alpha One".to_string(),
            "beta two".to_string(),
            "ALPHA three".to_string(),
        ];
        assert_eq!(filter_lines(&lines, "alpha").len(), 2, "any case matches");
        assert_eq!(filter_lines(&lines, "ALPHA").len(), 2);
        assert_eq!(filter_lines(&lines, "").len(), 3, "empty = the whole body");
        assert!(
            filter_lines(&lines, "zeta").is_empty(),
            "a miss narrows to none"
        );
    }

    /// The header facts NEVER filter away: a counter over matches means
    /// nothing without knowing which task they belong to.
    #[test]
    fn the_header_survives_the_narrowing() {
        let t = finder_task();
        let (lines, shown, total) = transcript_lines_filtered(&t, 1_000_000, "alpha");
        let joined: Vec<&String> = lines.iter().collect();
        assert!(
            joined.iter().any(|l| l.contains("task")),
            "the header facts always render: {joined:?}"
        );
        assert_eq!(shown, 2, "only the matching body rows count");
        assert_eq!(total, 8, "the body total is the UNNARROWED count");
    }

    /// The round-trip through the REAL handler: `/` opens, letters type,
    /// ⏎ applies (the narrowing holds, the line closes), esc peels text →
    /// line → and the final level honors the 843 restore.
    /// The loading-modal shape with a task/filter per call.
    fn open_t(ui: &mut Ui, task: Option<AutonomousTask>, restore: Option<Box<Modal>>) {
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task,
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
    }

    #[test]
    fn the_transcript_filter_round_trips_through_transcript_key() {
        let t = finder_task();
        let mut ui = crate::ui::job_tests::bare();
        let fields = |ui: &Ui| -> (Option<crate::text_editor::TextEditor>, String, usize) {
            match &ui.modal {
                Some(Modal::TaskTranscript {
                    filter,
                    applied,
                    scroll,
                    ..
                }) => (filter.clone(), applied.clone(), *scroll),
                _ => (None, String::new(), 0),
            }
        };
        open_t(&mut ui, Some(t.clone()), None);
        // `/` opens the line.
        press_on(&mut ui, KeyCode::Char('/'));
        let (f, a, _) = fields(&ui);
        assert!(f.is_some() && a.is_empty(), "a fresh line opens");
        // Letters type — the transcript never closes mid-word.
        for ch in "alpha".chars() {
            press_on(&mut ui, KeyCode::Char(ch));
        }
        let (f, a, sc) = fields(&ui);
        assert_eq!(
            f.as_ref().map(|e| e.as_str()),
            Some("alpha"),
            "the letters typed"
        );
        assert!(a.is_empty(), "nothing applied until ⏎");
        assert_eq!(sc, 0, "the list moved — the window restarts");
        // ⏎ applies: the narrowing holds, the line closes.
        press_on(&mut ui, KeyCode::Enter);
        let (f, a, _) = fields(&ui);
        assert!(f.is_none(), "the line closed");
        assert_eq!(a, "alpha", "the applied narrowing holds");
        // `/` reopens fresh.
        press_on(&mut ui, KeyCode::Char('/'));
        let (f, _, _) = fields(&ui);
        assert_eq!(f.as_ref().map(|e| e.as_str()), Some(""), "fresh line");
        // Esc on the empty line closes the line; the applied survives.
        press_on(&mut ui, KeyCode::Esc);
        let (f, a, _) = fields(&ui);
        assert!(f.is_none() && a == "alpha");
        // Esc with no line: the final level — no restore means the close.
        press_on(&mut ui, KeyCode::Esc);
        assert!(
            ui.modal.is_none(),
            "esc without a line closes (restore None)"
        );
    }

    /// The 843 restore at the peel's last level: the journal's `T`
    /// transcript hands the journal back mid-read.
    #[test]
    fn the_final_esc_hands_the_restored_surface_back() {
        let t = finder_task();
        let journal = Modal::Journal {
            entries: Vec::new(),
            query: crate::text_editor::TextEditor::default(),
            cursor: 0,
            can_stop: false,
            can_read: false,
            hx: 0,
        };
        let mut ui = crate::ui::job_tests::bare();
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: Some(t.clone()),
            scroll: 0,
            hx: 0,
            at_tail: false,
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: None,
            restore: Some(Box::new(journal)),
            filter: None,
            applied: String::new(),
            history: Vec::new(),
            hcur: 0,
        });
        press_on(&mut ui, KeyCode::Esc);
        assert!(
            matches!(ui.modal, Some(Modal::Journal { .. })),
            "the last esc returns the reading surface"
        );
    }

    /// THE REFETCH PIN (the wave's signature wrinkle): a running task's
    /// ~2s refresh must not silently lift the reader's narrowing — the
    /// filter and the applied query ride fill_task.
    #[test]
    fn the_narrowing_survives_a_live_refetch() {
        use crate::ui::JobDone;
        let mut ui = crate::ui::job_tests::bare();
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "w".into(),
            agent: "local".into(),
            task: Some(finder_task()),
            scroll: 2,
            hx: 0,
            at_tail: false,
            verify: Vec::new(),
            wf_id: None,
            verify_ts: 0,
            receipt: None,
            job: Some(7),
            restore: None,
            filter: Some(crate::text_editor::TextEditor::new("alpha", false)),
            applied: String::new(),
            history: Vec::new(),
            hcur: 0,
        });
        let mut fresh = finder_task();
        fresh.result = Some("alpha One\nalpha Two\nbeta three".into());
        ui.job_tx
            .send(JobDone::Task {
                job: 7,
                task: Ok(Some(fresh)),
            })
            .unwrap();
        ui.drain_jobs();
        match &ui.modal {
            Some(Modal::TaskTranscript {
                filter,
                applied: _,
                task,
                ..
            }) => {
                assert_eq!(
                    filter.as_ref().map(|e| e.as_str()),
                    Some("alpha"),
                    "the open line survives the refetch"
                );
                let Some(t) = task else {
                    panic!("the fresh task landed")
                };
                let narrowed = filter_lines(&transcript_body(t), "alpha");
                assert_eq!(narrowed.len(), 2, "the narrowing reads the FRESH body");
            }
            other => panic!("the refetch killed the transcript: {other:?}"),
        }
    }

    /// The verify journal renders UNCHANGED under the narrowing (the 1143
    /// contract, pinned by the 1144 live sweep: the verify legs ran
    /// LLM-free via the echo runner and the journal rode every narrowed
    /// frame — the WHY behind the verdict never filters away, the output
    /// does).
    #[test]
    fn the_verify_journal_renders_unchanged_while_narrowed() {
        let t = finder_task();
        let verify = vec![
            "── verify journal ──".into(),
            "[00:03:39] $ echo verified-1144".into(),
            "exit 0".into(),
        ];
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let filter = crate::text_editor::TextEditor::new("alpha", false);
        let frame = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf-name",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "alpha",
                Some(&filter),
                &[],
                0,
            );
        });
        assert!(
            frame.contains("── verify journal ──") && frame.contains("exit 0"),
            "the journal rides the narrowed frame untouched: {frame}"
        );
        assert!(
            !frame.contains("beta two"),
            "the output still narrows: {frame}"
        );
    }

    /// The paint: narrowed rows only + the counter + the line; a miss
    /// speaks its honest row (never a silently empty modal).
    #[test]
    fn the_narrowed_frame_paints_matches_counter_and_honest_miss() {
        let t = finder_task();
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let filter = crate::text_editor::TextEditor::new("alpha", false);
        let frame = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf-name",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &[],
                None,
                "alpha",
                Some(&filter),
                &[],
                0,
            );
        });
        assert!(frame.contains("alpha One"), "the match renders: {frame}");
        assert!(!frame.contains("beta two"), "the non-match is gone");
        assert!(
            frame.contains("2 of 8"),
            "the counter over the body: {frame}"
        );
        assert!(
            frame.contains("/ refine"),
            "the way back to the line is sold: {frame}"
        );
        assert!(
            frame.contains("/ ▏ alpha"),
            "the line paints with its query"
        );
        let empty = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf-name",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &[],
                None,
                "zeta",
                Some(&crate::text_editor::TextEditor::new("zeta", false)),
                &[],
                0,
            );
        });
        assert!(
            empty.contains("no rows match the filter") && empty.contains("0 of 8"),
            "a miss speaks honestly: {empty}"
        );
    }

    fn render_task() -> AutonomousTask {
        AutonomousTask {
            id: "t-123".into(),
            initiator: None,
            prompt: "do the thing".into(),
            status: TaskStatus::Failed,
            result: None,
            error: Some("boom".into()),
            created_at: 1_000_000,
            started_at: Some(1_001_000),
            finished_at: Some(1_061_000),
            exit_code: Some(1),
        }
    }

    #[test]
    fn render_task_transcript_paints_its_title_and_head() {
        let t = render_task();
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = vec!["── verify journal ──".into()];
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf-name",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(s.contains(" task transcript — wf-name "), "title: {s}");
        assert!(s.contains("agent local · task t-123"), "the head line: {s}");
        assert!(
            s.contains("── verify journal ──"),
            "the verify journal rides: {s}"
        );
    }

    /// Wave 821: the frame speaks id8 at BOTH id sites — the head line and
    /// the facts row — and the full uuid is painted nowhere (the 814-style
    /// discriminating pin: the third pass closes the class).
    #[test]
    fn render_paints_the_id8_handle_and_never_the_full_uuid() {
        let mut t = render_task();
        t.id = "6ed42fbf-9c31-4b2e-a1d7-5f3c2b8e9041".into();
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf-name",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(
            s.contains("agent local · task 6ed42fbf"),
            "head line id8: {s}"
        );
        assert!(s.contains("task     6ed42fbf"), "facts row id8: {s}");
        assert!(
            !s.contains("6ed42fbf-9c31"),
            "the full uuid painted nowhere: {s}"
        );
    }

    /// The paint derives the ride verdict from tail visibility on every
    /// frame (wave 1225): a short body is trivially riding, the top of a
    /// tall body is not, and arriving at the tail resumes the ride.
    ///
    /// A body of `n` numbered rows — the growth a live refetch delivers.
    fn streamed_task(lines: usize) -> AutonomousTask {
        let body: Vec<String> = (0..lines).map(|i| format!("out-{i}")).collect();
        AutonomousTask {
            status: TaskStatus::Running,
            result: Some(body.join("\n")),
            ..render_task()
        }
    }

    #[test]
    fn the_paint_derives_the_ride_verdict_from_tail_visibility() {
        let short = streamed_task(4);
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let mut riding = false;
        frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "w",
                "local",
                Some(&short),
                &mut scroll,
                &mut hx,
                &mut riding,
                &[],
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(riding, "a short body is trivially at the tail");
        // The top of a tall body: the reader is in history — pinned.
        let tall = streamed_task(40);
        let mut riding = false;
        frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "w",
                "local",
                Some(&tall),
                &mut scroll,
                &mut hx,
                &mut riding,
                &[],
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(!riding, "the top of a tall body is not the tail");
        // Arriving at the tail (G lands as usize::MAX, the clamp settles
        // onto the last page) resumes the ride.
        scroll = usize::MAX;
        let mut riding = false;
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "w",
                "local",
                Some(&tall),
                &mut scroll,
                &mut hx,
                &mut riding,
                &[],
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(riding, "the tail is visible — the ride is on");
        assert!(s.contains("out-39"), "the last row is on screen: {s}");
        assert!(!s.contains("out-0"), "the head of the body is not: {s}");
    }

    /// The pinned read keeps its rows while the task grows (the 1155
    /// contract's second leg): the reader's place holds — the appended
    /// tail slides UNDER the window, it does not drag the reader.
    #[test]
    fn the_pinned_read_keeps_its_rows_while_the_task_grows() {
        let before = streamed_task(40);
        let after = streamed_task(45);
        let mut scroll = 5usize;
        let mut hx = 0usize;
        let mut riding = false;
        let a = frame_string(80, 20, |f, aa| {
            render_task_transcript(
                f,
                aa,
                "w",
                "local",
                Some(&before),
                &mut scroll,
                &mut hx,
                &mut riding,
                &[],
                None,
                "",
                None,
                &[],
                0,
            );
        });
        // The refetch with a pinned reader keeps their offset — the same
        // window over the grown body.
        let mut scroll = 5usize;
        let mut riding = false;
        let b = frame_string(80, 20, |f, aa| {
            render_task_transcript(
                f,
                aa,
                "w",
                "local",
                Some(&after),
                &mut scroll,
                &mut hx,
                &mut riding,
                &[],
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(
            a.contains("out-0") && b.contains("out-0"),
            "the window's rows hold: {a}"
        );
        assert!(
            !b.contains("out-13"),
            "the row that slid in below the window is not shown: {b}"
        );
        assert!(
            !b.contains("out-44"),
            "the grown tail is under the window — pinned, not riding: {b}"
        );
        assert!(!riding, "the reader is not at the tail");
    }

    /// The footer sells only the verbs that can act (the 773 rule, the
    /// journal's 871 words): a transcript that fits both ways reads just
    /// `esc close` — the page/position/hscroll words stay unpainted,
    /// because `clamp_scroll`/`clamp_h` make those keys honest no-ops.
    /// Rendered through the REAL renderer: the frame must not promise a
    /// verb the reader cannot use.
    #[test]
    fn the_footer_hides_the_verbs_that_cannot_act() {
        let t = render_task(); // a short body: fits an 80×20 window
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(s.contains("esc close"), "the footer still speaks: {s}");
        assert!(
            !s.contains("hscroll"),
            "no line overflows — the hint must stay silent: {s}"
        );
        assert!(
            !s.contains("PgUp/PgDn"),
            "the body fits — the page verb cannot act: {s}"
        );
        assert!(
            !s.contains("↑↓"),
            "the body fits — the scroll verb cannot act: {s}"
        );
        assert!(
            !s.contains("· 1/"),
            "no overflow — no reading place to name: {s}"
        );
    }

    /// A tall body EARNS the vertical family — and the footer names the
    /// reading place (`1/total`, the inbox/detail words); a body of short
    /// lines still earns no hscroll hint.
    #[test]
    fn a_tall_transcript_sells_the_page_and_names_the_place() {
        let mut t = render_task();
        t.error = None;
        t.result = Some(
            (0..40)
                .map(|i| format!("line {i} of the run output"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let total = transcript_lines(&t, 1_061_000).len();
        assert_eq!(
            transcript_footer(total, 16, 30, 78, 0, 0, false, 0, 0, 0, 0, false, false),
            format!("↑↓/j/k scroll · PgUp/PgDn page · g/G top/end · 1/{total} · esc close")
        );
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(s.contains("↑↓/j/k scroll"), "tall earns scroll: {s}");
        assert!(s.contains("PgUp/PgDn page"), "tall earns paging: {s}");
        assert!(s.contains("g/G top/end"), "tall earns the ends: {s}");
        assert!(
            s.contains(&format!("1/{total}")),
            "the reading place is named: {s}"
        );
        assert!(
            !s.contains("hscroll"),
            "short lines earn no horizontal hint: {s}"
        );
    }

    /// Wave 944 (live find at 60×16): the footer is WIDTH-fitted whole-
    /// segment (`verbs_line`, keep = 1) — the journal's 741/884 rule. At
    /// the narrow popup's inner 53 columns a tall+wide transcript used to
    /// join everything and let the popup crop the tail mid-word:
    /// `…g/G top/end · ←/→ hs│` — `hscroll` cut in half and `esc close`
    /// (the modal's way out) invisible entirely.
    #[test]
    fn the_footer_yields_whole_segments_and_keeps_esc_close() {
        // The exact 60×16 body arithmetic: tall (total 40 > body 8) and
        // wide (widest 60 > inner 53) — every vertical verb acts.
        let f = transcript_footer(40, 8, 60, 53, 0, 0, false, 0, 0, 0, 0, false, false);
        assert_eq!(
            f, "↑↓/j/k scroll · PgUp/PgDn page · esc close",
            "whole segments, least-important first, esc kept:\n{f}"
        );
        assert!(
            !f.contains("hs ") || f.ends_with("esc close"),
            "no mid-word cut survives: {f}"
        );
        // Even the scroll family yields before the way out: a tiny window
        // reads just `esc close` (keep = 1 is the floor, never empty).
        let f = transcript_footer(40, 8, 60, 12, 0, 0, false, 0, 0, 0, 0, false, false);
        assert_eq!(f, "esc close", "the way out is the last to yield: {f}");
        // Scrolled once, the hscroll segment carries its marker — and
        // yields WHOLE when the width runs out (never `←/→ hs` half-word).
        let f = transcript_footer(40, 8, 60, 53, 3, 5, false, 0, 0, 0, 0, false, false);
        assert_eq!(
            f, "↑↓/j/k scroll · PgUp/PgDn page · esc close",
            "the xN+ marker yields with its segment: {f}"
        );
    }

    /// Standard stability: a wide-enough popup carries EVERY segment —
    /// the width-yield must not move the standard frame a character.
    #[test]
    fn the_footer_keeps_every_segment_at_the_standard_width() {
        let f = transcript_footer(40, 8, 120, 90, 0, 0, false, 0, 0, 0, 0, false, false);
        assert_eq!(
            f,
            "↑↓/j/k scroll · PgUp/PgDn page · g/G top/end · ←/→ hscroll · 1/40 · esc close"
        );
    }

    /// Rendered through the REAL renderer at the narrow popup's own rect
    /// (55×12 — `centered(60×14 body, 92%, 88%)`): the frame carries the
    /// whole `esc close` and no cropped half-word at its right edge.
    #[test]
    fn the_narrow_transcript_frame_keeps_the_way_out_whole() {
        let mut t = render_task();
        t.error = Some(
            "follow-up failed: > build · mimo-v2.6-flash-free ERROR: usage limit reached \
             for the free tier — the wide line earns the hscroll word"
                .into(),
        );
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        let s = frame_string(55, 12, |f, a| {
            render_task_transcript(
                f,
                a,
                "w944",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(
            s.contains("esc close"),
            "the way out reads whole in the frame:\n{s}"
        );
        assert!(
            !s.contains("hs│") && !s.contains("hs┐") && !s.contains("hs└"),
            "no half-word rides the border: {s}"
        );
    }

    /// A wide line EARNS the hscroll hint (the journal's words), and the
    /// `xN+` marker rides only on a real offset: at the head it's absent,
    /// one Right later it speaks — while a fitting body shows no vertical
    /// family at all.
    #[test]
    fn a_wide_line_earns_the_hscroll_hint_and_the_marker_rides_real_scroll() {
        let mut t = render_task();
        t.error = None;
        t.result = Some("w".repeat(200));
        assert_eq!(
            transcript_footer(9, 16, 200, 78, 0, 0, false, 0, 0, 0, 0, false, false),
            "←/→ hscroll · esc close",
            "wide earns the hint, the marker waits for a real offset"
        );
        assert_eq!(
            transcript_footer(9, 16, 200, 78, 0, 1, false, 0, 0, 0, 0, false, false),
            "←/→ hscroll · x1+ · esc close",
            "one column scrolled — the marker speaks"
        );
        let verify: Vec<String> = Vec::new();
        for (hx, marker) in [(0usize, false), (1usize, true)] {
            let mut scroll = 0usize;
            let mut h = hx;
            let s = frame_string(80, 20, |f, a| {
                render_task_transcript(
                    f,
                    a,
                    "wf",
                    "local",
                    Some(&t),
                    &mut scroll,
                    &mut h,
                    &mut false,
                    &verify,
                    None,
                    "",
                    None,
                    &[],
                    0,
                );
            });
            assert!(
                s.contains("←/→ hscroll"),
                "a 200-col line overflows 78 — the hint is earned: {s}"
            );
            assert_eq!(
                s.contains("x1+"),
                marker,
                "the marker rides only on real scroll: {s}"
            );
            assert!(
                !s.contains("PgUp/PgDn"),
                "the body fits vertically — no page verb: {s}"
            );
        }
    }

    #[test]
    fn render_task_transcript_shows_the_honest_loading_row() {
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "wf-name",
                "local",
                None,
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[],
                0,
            );
        });
        assert!(
            s.contains("loading transcript from local…"),
            "BACKLOG #15's honest loading row: {s}"
        );
    }

    #[test]
    fn render_task_transcript_falls_back_to_the_store_receipt() {
        // Wave 771: the host forgot the task — the store's receipt IS the
        // honest answer, not a loading lie and not a dead end.
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        let s = frame_string(80, 20, |f, a| {
            render_task_transcript(
                f,
                a,
                "Echo w771",
                "local",
                None,
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                Some("resumed \"Echo w771\" on local — failed\ncancelled by user"),
                "",
                None,
                &[],
                0,
            );
        });
        assert!(
            s.contains("the store's receipt"),
            "the receipt is named as such: {s}"
        );
        assert!(s.contains("cancelled by user"), "the receipt body: {s}");
        assert!(!s.contains("loading"), "no loading lie: {s}");
    }

    // === the iteration walk (wave 1146, the 826 book's reader) ===

    /// The modal with a fire book: the operator is on the LAST iteration
    /// (the `t` door lands there), scrolled and narrowed — the walk must
    /// keep the reading surface and restart only the window.
    fn open_walk(ui: &mut Ui, history: Vec<(String, u32)>, hcur: usize) {
        ui.modal = Some(Modal::TaskTranscript {
            wf_name: "wloop".into(),
            agent: "local".into(),
            task: Some(walked_task("t-3", "third body")),
            scroll: 3,
            hx: 1,
            at_tail: false,
            verify: vec!["── verify journal ──".into()],
            wf_id: Some("wf-1".into()),
            verify_ts: 42,
            receipt: None,
            job: None,
            restore: None,
            filter: None,
            applied: "needle".into(),
            history,
            hcur,
        });
    }

    fn walked_task(id: &str, body: &str) -> AutonomousTask {
        AutonomousTask {
            id: id.into(),
            result: Some(body.into()),
            ..render_task()
        }
    }

    #[allow(clippy::type_complexity)] // the modal's full state, read back
    fn walk_fields(
        ui: &Ui,
    ) -> (
        Vec<(String, u32)>,
        usize,
        usize,
        usize,
        Option<u64>,
        Option<AutonomousTask>,
        String,
        Vec<String>,
        Option<Box<Modal>>,
    ) {
        match &ui.modal {
            Some(Modal::TaskTranscript {
                history,
                hcur,
                scroll,
                hx,
                job,
                task,
                applied,
                verify,
                restore,
                ..
            }) => (
                history.clone(),
                *hcur,
                *scroll,
                *hx,
                *job,
                task.clone(),
                applied.clone(),
                verify.clone(),
                restore.clone(),
            ),
            other => panic!("the walk must stay in the transcript: {other:?}"),
        }
    }

    #[test]
    fn p_and_n_walk_the_iterations_and_the_narrowing_rides() {
        let mut ui = crate::ui::job_tests::bare();
        let hist = vec![
            ("t-1".to_string(), 1),
            ("t-2".to_string(), 2),
            ("t-3".to_string(), 3),
        ];
        open_walk(&mut ui, hist.clone(), 2);
        // p: the last iteration steps back — a NEW load (the honest
        // loading row), a fresh window, the SAME reading surface.
        press_on(&mut ui, KeyCode::Char('p'));
        let (h, hc, sc, hx, job, task, applied, verify, restore) = walk_fields(&ui);
        assert_eq!(hc, 1, "stepped to iteration 2");
        assert_eq!(h, hist, "the book rides untouched");
        assert!(
            task.is_none() && job.is_some(),
            "the walk reloads over the wire (the detached job)"
        );
        assert_eq!((sc, hx), (0, 0), "new content — the window restarts");
        assert_eq!(
            applied, "needle",
            "the narrowing rides the walk (the 1143 law)"
        );
        assert_eq!(verify.len(), 1, "the verify journal stays (same workflow)");
        assert!(restore.is_none(), "the way out stays the way it was");
        // n walks forward again…
        press_on(&mut ui, KeyCode::Char('n'));
        let (_, hc, _, _, _, _, _, _, _) = walk_fields(&ui);
        assert_eq!(hc, 2, "back to the last iteration");
        // …and the boundary speaks honestly and keeps the reader.
        let toasts_before = ui.toasts.len();
        press_on(&mut ui, KeyCode::Char('n'));
        let (_, hc, _, _, _, _, _, _, _) = walk_fields(&ui);
        assert_eq!(hc, 2, "the last iteration holds");
        assert!(
            ui.toasts.len() > toasts_before
                && ui.toasts.last().unwrap().text().contains("nothing later"),
            "the boundary names itself: {:?}",
            ui.toasts.last().map(|t| t.text())
        );
        press_on(&mut ui, KeyCode::Char('p'));
        press_on(&mut ui, KeyCode::Char('p')); // hcur 1 -> 0
        let (_, hc, _, _, _, _, _, _, _) = walk_fields(&ui);
        assert_eq!(hc, 0, "stepped to the first iteration");
        press_on(&mut ui, KeyCode::Char('p')); // the first boundary
        let (_, hc, _, _, _, _, _, _, _) = walk_fields(&ui);
        assert_eq!(hc, 0, "the first iteration holds");
        assert!(
            ui.toasts.last().unwrap().text().contains("nothing earlier"),
            "the boundary names itself: {:?}",
            ui.toasts.last().map(|t| t.text())
        );
    }

    #[test]
    fn the_walk_keeps_esc_working_from_the_loading_row() {
        // The invisible-modal class: the walk re-stores the modal in its
        // LOADING shape (task None, job Some) — esc must still close (or
        // hand back the restore), never strand the reader.
        let mut ui = crate::ui::job_tests::bare();
        let hist = vec![("t-1".to_string(), 1), ("t-2".to_string(), 2)];
        open_walk(&mut ui, hist, 1);
        press_on(&mut ui, KeyCode::Char('p'));
        let (_, _, _, _, job, task, _, _, _) = walk_fields(&ui);
        assert!(task.is_none() && job.is_some(), "the walk is loading");
        press_on(&mut ui, KeyCode::Esc);
        assert!(ui.modal.is_none(), "esc closes the walked (loading) modal");
    }

    // === the ride's corners (wave 1226 — the 1225 family's guards) ===

    #[test]
    fn the_walk_restarts_the_ride_unpinned() {
        // A reader riding iteration 2's tail walks to iteration 1: new
        // content, the window restarts, the verdict RESETS — the walk
        // must not carry the ride onto fresh content.
        let mut ui = crate::ui::job_tests::bare();
        let hist = vec![("t-1".to_string(), 1), ("t-2".to_string(), 2)];
        open_walk(&mut ui, hist, 1);
        press_on(&mut ui, KeyCode::Char('G'));
        press_on(&mut ui, KeyCode::Char('p'));
        match &ui.modal {
            Some(Modal::TaskTranscript {
                scroll,
                at_tail,
                job,
                task,
                ..
            }) => {
                assert_eq!(*scroll, 0, "new content — the window restarts");
                assert!(!*at_tail, "the ride does not survive the walk");
                assert!(task.is_none() && job.is_some(), "the walk is loading");
            }
            other => panic!("still the transcript: {other:?}"),
        }
    }

    #[test]
    fn the_filter_line_rides_the_same_grammar() {
        // The `/` line's scroll arms (the 1176 law — row navigation
        // ALWAYS on the non-colliding keys) carry the same verdict: the
        // end jump marks the reader riding, the up-move unpins, and a
        // letter types without touching the verdict.
        let mut ui = crate::ui::job_tests::bare();
        open_t(&mut ui, Some(finder_task()), None);
        press_on(&mut ui, KeyCode::Char('/'));
        press_on(&mut ui, KeyCode::End);
        match &ui.modal {
            Some(Modal::TaskTranscript {
                scroll,
                at_tail,
                filter,
                ..
            }) => {
                assert_eq!(*scroll, usize::MAX, "End asks for the last page");
                assert!(*at_tail, "the empty line's End marks the ride");
                assert!(filter.is_some(), "the line stays open");
            }
            other => panic!("still the transcript: {other:?}"),
        }
        press_on(&mut ui, KeyCode::Up);
        match &ui.modal {
            Some(Modal::TaskTranscript { at_tail, .. }) => {
                assert!(!*at_tail, "Up unpins");
            }
            other => panic!("still the transcript: {other:?}"),
        }
        // With text the letters type (the 884 rule) and never flip the
        // verdict; the row arms still speak.
        press_on(&mut ui, KeyCode::Char('a'));
        match &ui.modal {
            Some(Modal::TaskTranscript {
                at_tail, filter, ..
            }) => {
                assert!(!*at_tail, "a letter is not a verdict change");
                assert!(
                    filter.as_ref().is_some_and(|f| f.as_str() == "a"),
                    "the letter typed: {:?}",
                    filter.as_ref().map(|f| f.as_str().to_string())
                );
            }
            other => panic!("still the transcript: {other:?}"),
        }
        press_on(&mut ui, KeyCode::End);
        match &ui.modal {
            Some(Modal::TaskTranscript { at_tail, .. }) => {
                assert!(*at_tail, "the text line's End marks the ride too");
            }
            other => panic!("still the transcript: {other:?}"),
        }
    }

    #[test]
    fn space_on_the_tail_stays_riding() {
        // The page twin cannot scroll past the clamp: riding stands until
        // an up-move or the paint's re-derivation says otherwise.
        let mut ui = crate::ui::job_tests::bare();
        open_t(&mut ui, Some(finder_task()), None);
        press_on(&mut ui, KeyCode::Char('G'));
        press_on(&mut ui, KeyCode::Char(' '));
        match &ui.modal {
            Some(Modal::TaskTranscript {
                scroll, at_tail, ..
            }) => {
                assert_eq!(*scroll, usize::MAX, "the clamp is the ceiling");
                assert!(*at_tail, "still riding");
            }
            other => panic!("still the transcript: {other:?}"),
        }
    }

    #[test]
    fn p_and_n_are_inert_without_a_book() {
        // A single-dispatch workflow (or a resume dialog, history empty):
        // nothing is walkable, the footer sells nothing — the keys are
        // honest no-ops, never a toast about a door that does not exist.
        let mut ui = crate::ui::job_tests::bare();
        open_t(&mut ui, Some(walked_task("t-1", "only")), None);
        let toasts_before = ui.toasts.len();
        press_on(&mut ui, KeyCode::Char('n'));
        press_on(&mut ui, KeyCode::Char('p'));
        assert!(
            ui.toasts.len() == toasts_before,
            "no book — no walk, no words"
        );
        match &ui.modal {
            Some(Modal::TaskTranscript { task, job, .. }) => {
                assert!(task.is_some() && job.is_none(), "the modal is untouched");
            }
            other => panic!("still the transcript: {other:?}"),
        }
    }

    #[test]
    fn the_frame_sells_the_walk_where_a_neighbour_exists() {
        let t = walked_task("t-2", "body line");
        let hist = vec![("t-1".to_string(), 1), ("t-2".to_string(), 2)];
        let mut scroll = 0usize;
        let mut hx = 0usize;
        let verify: Vec<String> = Vec::new();
        // The LAST iteration: `p prev` sold, `n next` is not (the 773
        // rule — the absent neighbour is not advertised).
        let s = frame_string(80, 24, |f, a| {
            render_task_transcript(
                f,
                a,
                "wloop",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &hist,
                1,
            );
        });
        assert!(
            s.contains("agent local · task t-2 · iteration 2 of 2"),
            "the head names the reader's place: {s}"
        );
        assert!(s.contains("p prev"), "the back neighbour sold: {s}");
        assert!(
            !s.contains("n next"),
            "no forward neighbour — not sold: {s}"
        );
        // The FIRST iteration: `n next` sold, `p prev` is not.
        let s = frame_string(80, 24, |f, a| {
            render_task_transcript(
                f,
                a,
                "wloop",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &hist,
                0,
            );
        });
        assert!(s.contains("n next"), "the forward neighbour sold: {s}");
        assert!(!s.contains("p prev"), "no back neighbour — not sold: {s}");
        // A single-dispatch workflow: no walk words at all.
        let s = frame_string(80, 24, |f, a| {
            render_task_transcript(
                f,
                a,
                "wloop",
                "local",
                Some(&t),
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &[("t-2".to_string(), 1)],
                0,
            );
        });
        assert!(
            !s.contains("p prev") && !s.contains("n next"),
            "nothing walkable — nothing sold: {s}"
        );
        assert!(
            s.contains("iteration 1 of 1"),
            "the single iteration still names itself: {s}"
        );
        // The walk's loading frame names WHICH iteration is on its way.
        let s = frame_string(80, 24, |f, a| {
            render_task_transcript(
                f,
                a,
                "wloop",
                "local",
                None,
                &mut scroll,
                &mut hx,
                &mut false,
                &verify,
                None,
                "",
                None,
                &hist,
                0,
            );
        });
        assert!(
            s.contains("loading iteration 1 of 2 from local"),
            "the loading row names the iteration: {s}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> AutonomousTask {
        AutonomousTask {
            id: "t-123".into(),
            initiator: None,
            prompt: "[workflow w | n | iteration 1/3]\n\ndo the thing".into(),
            status: TaskStatus::Failed,
            result: None,
            error: None,
            created_at: 1_000_000,
            started_at: Some(1_001_000),
            finished_at: Some(1_061_000),
            exit_code: None,
        }
    }

    #[test]
    fn status_labels_cover_all_states() {
        assert_eq!(status_label(TaskStatus::Queued), "queued");
        assert_eq!(status_label(TaskStatus::Running), "running");
        assert_eq!(status_label(TaskStatus::Done), "done");
        assert_eq!(status_label(TaskStatus::Failed), "failed");
    }

    #[test]
    fn header_shows_status_exit_and_times() {
        let mut t = task();
        t.exit_code = Some(1);
        let h = transcript_header(&t, 1_121_000);
        assert!(h.iter().any(|l| l == "task     t-123"));
        assert!(h.iter().any(|l| l == "status   failed"));
        assert!(h.iter().any(|l| l == "exit     1"));
        assert!(h.iter().any(|l| l == "started  2m ago"), "{h:?}");
        assert!(h.iter().any(|l| l == "finished 1m ago"), "{h:?}");
    }

    /// Wave 821: the facts speak the id8 handle — the journal/cards
    /// currency (the 811/814 class, third pass) — and the full uuid rides
    /// no header line. The handle the transcript prints is a working key:
    /// `drover log 6ed42fbf` opens the evidence (store pin, wave 815).
    #[test]
    fn header_speaks_the_id8_handle_not_the_full_uuid() {
        let mut t = task();
        t.id = "6ed42fbf-9c31-4b2e-a1d7-5f3c2b8e9041".into();
        let h = transcript_header(&t, 1_100_000);
        assert!(
            h.iter().any(|l| l == "task     6ed42fbf"),
            "the id8 handle in the facts: {h:?}"
        );
        assert!(
            !h.iter().any(|l| l.contains("6ed42fbf-9c31")),
            "the full uuid rides no header line: {h:?}"
        );
    }

    #[test]
    fn missing_exit_code_is_dash_not_zero() {
        let h = transcript_header(&task(), 1_100_000);
        assert!(h.iter().any(|l| l == "exit     —"), "{h:?}");
    }

    #[test]
    fn body_shows_full_output_not_truncated_note() {
        let mut t = task();
        // 500+ chars — the board note would clip this; the transcript must not.
        let big = "x".repeat(500) + "\nlast line";
        t.result = Some(big);
        let b = transcript_body(&t);
        assert!(b.iter().any(|l| l == "last line"), "{b:?}");
        let total_len: usize = b.iter().map(std::string::String::len).sum();
        assert!(total_len > 500);
    }

    #[test]
    fn ansi_garbage_is_stripped_from_output_and_error() {
        let mut t = task();
        t.result = Some("\u{1b}[91m\u{1b}[1mError:\u{1b}[0m boom".into());
        t.error = Some("\u{1b}[31mred\u{1b}[0m tail".into());
        let b = transcript_body(&t);
        assert!(b.iter().any(|l| l == "Error: boom"), "{b:?}");
        assert!(b.iter().any(|l| l == "red tail"), "{b:?}");
        assert!(!b.iter().any(|l| l.contains('\u{1b}')), "{b:?}");
    }

    #[test]
    fn error_section_follows_output_and_empty_means_no_output() {
        let mut t = task();
        assert_eq!(transcript_body(&t), vec!["(no output)".to_string()]);
        t.error = Some("spawn failed".into());
        let b = transcript_body(&t);
        assert_eq!(
            b,
            vec!["── error ──".to_string(), "spawn failed".to_string()]
        );
        t.result = Some("partial".into());
        let b = transcript_body(&t);
        let pos_out = b.iter().position(|l| l == "── output ──").unwrap();
        let pos_err = b.iter().position(|l| l == "── error ──").unwrap();
        assert!(pos_out < pos_err, "{b:?}");
    }

    #[test]
    fn crlf_and_trailing_newlines_do_not_create_junk_lines() {
        let mut t = task();
        t.result = Some("a\r\nb\r\n".into());
        let b = transcript_body(&t);
        assert!(
            b.contains(&"a".to_string()) && b.contains(&"b".to_string()),
            "{b:?}"
        );
        assert!(!b.iter().any(|l| l.ends_with('\r')), "{b:?}");
    }

    #[test]
    fn clamp_scroll_bounds() {
        assert_eq!(clamp_scroll(5, 100, 20), 5);
        assert_eq!(clamp_scroll(95, 100, 20), 80);
        assert_eq!(clamp_scroll(1000, 100, 20), 80);
        assert_eq!(
            clamp_scroll(3, 10, 20),
            0,
            "shorter than a page → no scroll"
        );
        assert_eq!(clamp_scroll(7, 0, 20), 0, "empty → no scroll");
    }

    // === the ride (wave 1225 — the 1155 family on the transcript) ===

    #[test]
    fn the_tail_rides_the_refetch_onto_the_new_last_page() {
        // The ride's spelling is the key handler's own "last page" word —
        // usize::MAX — and the paint's clamp lands it on the NEW tail: the
        // reader keeps sitting on the end, not where the end used to be.
        assert_eq!(follow_tail(true, 7), usize::MAX);
        let grown = 45;
        assert_eq!(
            clamp_scroll(follow_tail(true, 7), grown, 10),
            grown - 10,
            "the ride lands on the new last page"
        );
    }

    #[test]
    fn the_scrolled_reader_keeps_their_place_on_a_refetch() {
        assert_eq!(follow_tail(false, 7), 7, "the place survives untouched");
    }

    #[test]
    fn transcript_lines_counts_header_plus_body() {
        let mut t = task();
        t.status = TaskStatus::Done;
        t.result = Some("one\ntwo".into());
        let lines = transcript_lines(&t, 1_100_000);
        // 6 header + blank + "── output ──" + 2 body lines
        assert_eq!(lines.len(), 6 + 1 + 1 + 2);
        assert!(lines.iter().any(|l| l == "status   done"));
    }

    /// Wave 798's truth table: the quiet re-fetch arms on a held
    /// queued/running snapshot with nothing in flight and no receipt;
    /// terminal states, an in-flight job, a receipt (wave 771) and the
    /// initial-fill None all stay quiet.
    #[test]
    fn live_refresh_truth_table() {
        let mut t = task();
        t.status = TaskStatus::Running;
        assert!(needs_refresh(Some(&t), false, false), "running arms");
        t.status = TaskStatus::Queued;
        assert!(needs_refresh(Some(&t), false, false), "queued arms");
        for s in [TaskStatus::Done, TaskStatus::Failed] {
            t.status = s;
            assert!(
                !needs_refresh(Some(&t), false, false),
                "{s:?} is terminal — no re-fetch"
            );
        }
        t.status = TaskStatus::Running;
        assert!(
            !needs_refresh(Some(&t), true, false),
            "a job in flight never re-arms (one wire read at a time)"
        );
        assert!(
            !needs_refresh(Some(&t), false, true),
            "a receipt is terminal by definition (wave 771)"
        );
        assert!(
            !needs_refresh(None, false, false),
            "the initial fill is the job's business, not the refresher's"
        );
    }

    /// The cadence gate: idle ticks off the REFRESH_TICKS grid spend no
    /// wire; a terminal task never arms even on the grid.
    #[test]
    fn live_refresh_breathes_at_cadence() {
        let mut t = task();
        t.status = TaskStatus::Running;
        assert!(!refresh_due(1, Some(&t), false, false));
        assert!(!refresh_due(7, Some(&t), false, false));
        assert!(refresh_due(REFRESH_TICKS, Some(&t), false, false));
        assert!(
            refresh_due(REFRESH_TICKS * 3, Some(&t), false, false),
            "the wrapping tick keeps the grid"
        );
        t.status = TaskStatus::Done;
        assert!(!refresh_due(REFRESH_TICKS, Some(&t), false, false));
    }

    /// Wave 799's heartbeat truth table: a board row newer than the last
    /// journal read means fresh evidence; the same row and a dropped row
    /// stay quiet.
    #[test]
    fn verify_journal_follows_the_board_heartbeat() {
        let mut w = drover_core::Workflow {
            id: "w".into(),
            name: "w".into(),
            sources: vec![],
            join: drover_core::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: false,
            state: "fired".into(),
            iterations: 1,
            fired_task: None,
            note: None,
            created_at: 0,
            state_changed_at: 200,
            wake_at: None,
            fired_task_status: None,
        };
        assert!(verify_stale(Some(&w), 100), "a newer row re-reads");
        assert!(!verify_stale(Some(&w), 200), "unchanged row is quiet");
        assert!(!verify_stale(Some(&w), 500), "a future stamp is quiet too");
        w.state_changed_at = 300;
        assert!(verify_stale(Some(&w), 200), "each bump re-reads once");
        assert!(
            !verify_stale(None, 0),
            "a dropped workflow (resume path) never re-reads"
        );
    }
}

/// Wave 870 (the 868/869 contract): the hits budget follows the terminal
/// and the ROWS' own wrap — a long snippet row eats several display rows
/// at a narrow popup, and a const window painted past the fold.
#[cfg(test)]
mod window_fact_tests {
    use super::*;

    #[test]
    fn a_roomy_terminal_keeps_the_const_and_a_short_one_shrinks_to_the_fact() {
        // 150×44: the popup is content-sized (89 wide), inner 88 — every
        // hit rides one row, the header fits one → the const 12.
        assert_eq!(
            hits_rows_budget(44, 150, 40, HITS_VISIBLE, false),
            HITS_VISIBLE
        );
        // 60×16: inner 58 — each ~87-char hit row wraps into 2 display
        // rows, the header into 2 → 4 painted hits (not the const 12
        // that painted past the fold).
        assert_eq!(hits_rows_budget(16, 60, 40, HITS_VISIBLE, false), 4);
        // A whole-fitting list needs no clamp: N hits, N painted.
        assert_eq!(hits_rows_budget(44, 150, 5, HITS_VISIBLE, false), 5);
        // Absurdly small: one row is the floor — never an empty window.
        assert_eq!(hits_rows_budget(8, 60, 40, HITS_VISIBLE, false), 1);
    }

    #[test]
    fn the_core_counts_the_notes_and_the_row_wrap_honestly() {
        // The fleet's note rides below the list: one display row at a
        // wide popup, so one hit row less (uncapped by the const — the
        // const-cap is the other pin's subject).
        let bare = hits_core_budget(30, 100, 40, 70, 74, 0, 40);
        let note = hits_core_budget(30, 100, 40, 70, 74, 1, 40);
        assert_eq!(note, bare - 1, "the note costs a hit row: {note} vs {bare}");
        // At a narrow width each hit row wraps twice AND the note wraps:
        // the budget never dips below one row (the floor holds).
        let narrow_note = hits_core_budget(16, 60, 40, 70, 74, 1, 40);
        let narrow_bare = hits_core_budget(16, 60, 40, 70, 74, 0, 40);
        assert!(narrow_note <= narrow_bare, "the note never adds rows");
        assert!(
            narrow_bare >= 1 && narrow_note >= 1,
            "the floor holds: {narrow_bare}/{narrow_note}"
        );
    }
}
