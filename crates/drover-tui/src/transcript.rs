//! P1.4 — transcript of a workflow's *fired* task, as a pure layer.
//!
//! The board shows only a truncated `note` (≤500 chars); when a workflow
//! `failed`, you need the WHOLE runner output. The console pulls the full
//! [`AutonomousTask`] over the wire (`TaskGet` on the destination host,
//! through the `UiRequest` channel — never a private connection) and renders
//! it here. ANSI escape garbage is stripped (same `strip_ansi` the board
//! uses); scrolling is plain line math, unit-tested.

use crate::ui::{shorten, Modal, Ui, PAL};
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
/// for scroll clamping.
pub fn transcript_lines(task: &AutonomousTask, now_ms: u64) -> Vec<String> {
    let mut lines = transcript_header(task, now_ms);
    lines.push(String::new());
    lines.extend(transcript_body(task));
    lines
}

/// Clamp a scroll offset: can't scroll past the last full page; an empty
/// body scrolls nowhere.
pub fn clamp_scroll(scroll: usize, total: usize, visible: usize) -> usize {
    scroll.min(total.saturating_sub(visible))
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
/// g/G with the render-side clamp), the horizontal scroll (←/→), and
/// esc. Everything else is the pure `transcript` layer's data.
#[allow(clippy::too_many_arguments)] // the modal's full state
pub(crate) fn transcript_key(
    ui: &mut Ui,
    wf_name: String,
    agent: String,
    task: Option<drover_core::remote_agents_shared::AutonomousTask>,
    scroll: usize,
    hx: usize,
    verify: Vec<String>,
    wf_id: Option<String>,
    verify_ts: u64,
    receipt: Option<String>,
    job: Option<u64>,
    restore: Option<Box<Modal>>,
    key: &KeyEvent,
) -> Result<()> {
    let mut sc = scroll;
    let mut hh = hx;
    match key.code {
        KeyCode::Esc => {
            // Wave 843 (the 800 family): the transcript that REPLACED a
            // reading surface returns it on esc — the journal's `T` holds
            // the journal, and `esc` puts the operator back mid-read.
            // `None` (the board's `t`, the detail card) closes outright.
            ui.modal = restore.map(|m| *m);
            return Ok(());
        }
        KeyCode::Down | KeyCode::Char('j') => sc = sc.saturating_add(1),
        KeyCode::Up | KeyCode::Char('k') => sc = sc.saturating_sub(1),
        KeyCode::PageDown | KeyCode::Char(' ') => {
            sc = sc.saturating_add(crate::transcript::TRANSCRIPT_PAGE);
        }
        KeyCode::PageUp => sc = sc.saturating_sub(crate::transcript::TRANSCRIPT_PAGE),
        KeyCode::Home | KeyCode::Char('g') => sc = 0,
        // Render clamps against the real total; usize::MAX lands on the last page.
        KeyCode::End | KeyCode::Char('G') => sc = usize::MAX,
        KeyCode::Left => hh = hh.saturating_sub(1),
        KeyCode::Right => hh = hh.saturating_add(1),
        _ => {}
    }
    ui.modal = Some(Modal::TaskTranscript {
        wf_name,
        agent,
        task,
        scroll: sc,
        hx: hh,
        verify,
        wf_id,
        verify_ts,
        receipt,
        job,
        restore,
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
/// this number; the page rides the published `win`).
pub(crate) fn hits_rows_budget(area_h: u16, area_w: u16, total: usize, ceil: usize) -> usize {
    hits_core_budget(area_h, area_w, total, HITS_HEADER_W, HITS_ROW_W, 0, ceil)
}

pub(crate) fn hits_rows(
    hits: &[SessionSearchHit],
    cursor: usize,
    window: usize,
) -> (&'static str, Vec<Line<'static>>) {
    let height = window.min(hits.len());
    let start = cursor.saturating_sub(height / 2);
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        " hits — j/k move · PgUp/PgDn page · g/G ends · ⏎ context · o screen · esc close ",
        Style::new().fg(PAL.subtext),
    ))];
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
/// vertical family (`↑↓/j/k scroll · PgUp/PgDn page · g/G top/end ·
/// n/total`) only where the body overflows — `clamp_scroll` keeps the
/// offset at 0 otherwise, so those keys are honest no-ops; `←/→ hscroll`
/// (· `x{hx}+` once scrolled — the journal's words) only where a line is
/// wider than the window (`clamp_h` refuses otherwise). A transcript
/// that fits both ways reads just `esc close`. `esc` rides LAST — the
/// reading family's word order (inbox `esc inbox`, detail `esc back`,
/// the journal's footer) — and the line is WIDTH-fitted whole-segment
/// (`verbs_line`, keep = 1): narrow geometry yields whole segments,
/// never crops mid-word.
pub(crate) fn transcript_footer(
    total: usize,
    body_h: usize,
    widest: usize,
    inner_w: usize,
    scroll: usize,
    hx: usize,
) -> String {
    let mut segs: Vec<String> = Vec::new();
    let tall = total > body_h;
    let wide = widest > inner_w;
    if tall {
        segs.push("↑↓/j/k scroll".into());
        segs.push("PgUp/PgDn page".into());
        segs.push("g/G top/end".into());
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
    verify: &[String],
    receipt: Option<&str>,
) {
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
        // is the honest "on its way", not a lie about the task.
        let rows = vec![
            Line::from(Span::styled(
                format!("loading transcript from {agent}…"),
                Style::new().fg(PAL.subtext),
            )),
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
    let lines = crate::transcript::transcript_lines(task, drover_core::now_ms());
    // P1.4 dobór: the verify journal rides below the task's own output —
    // the WHY behind the verdict (command, exit code, output tail).
    let mut lines = lines;
    lines.extend(verify.iter().cloned());
    let total = lines.len();
    // Inside the border: a head line + a hint line + the windowed body.
    let inner_h = area.height.saturating_sub(2) as usize;
    let body_h = inner_h.saturating_sub(2).max(1);
    let inner_w = area.width.saturating_sub(2) as usize;
    *scroll = crate::transcript::clamp_scroll(*scroll, total, body_h);
    let widest = lines
        .iter()
        .map(|l| unicode_width::UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(0);
    *hx = crate::hscroll::clamp_h(*hx, widest, inner_w);
    let mut rows: Vec<Line> = Vec::with_capacity(body_h + 2);
    let head = format!(
        "agent {agent} · task {}",
        drover_core::engine::short_id(&task.id)
    );
    rows.push(Line::from(Span::styled(head, Style::new().fg(PAL.subtext))));
    for l in lines.iter().skip(*scroll).take(body_h) {
        rows.push(Line::from(crate::hscroll::window(l, *hx, inner_w)));
    }
    rows.push(Line::from(Span::styled(
        crate::transcript::transcript_footer(total, body_h, widest, inner_w, *scroll, *hx),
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
        let (_, rows) = hits_rows(&hits, 10, HITS_VISIBLE);
        let tail = rows
            .last()
            .unwrap()
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(tail.contains("… 16 of 30"), "the mid tail: {tail}");
        // The end: clamped, never past the list.
        let (_, rows) = hits_rows(&hits, 29, HITS_VISIBLE);
        let tail = rows
            .last()
            .unwrap()
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(tail.contains("… 30 of 30"), "the end tail: {tail}");
        // A short list shows no tail at all.
        let (_, rows) = hits_rows(&hits[..3], 0, HITS_VISIBLE);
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
                &verify,
                None,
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
                &verify,
                None,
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
                &verify,
                None,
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
            transcript_footer(total, 16, 30, 78, 0, 0),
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
                &verify,
                None,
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
        let f = transcript_footer(40, 8, 60, 53, 0, 0);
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
        let f = transcript_footer(40, 8, 60, 12, 0, 0);
        assert_eq!(f, "esc close", "the way out is the last to yield: {f}");
        // Scrolled once, the hscroll segment carries its marker — and
        // yields WHOLE when the width runs out (never `←/→ hs` half-word).
        let f = transcript_footer(40, 8, 60, 53, 3, 5);
        assert_eq!(
            f, "↑↓/j/k scroll · PgUp/PgDn page · esc close",
            "the xN+ marker yields with its segment: {f}"
        );
    }

    /// Standard stability: a wide-enough popup carries EVERY segment —
    /// the width-yield must not move the standard frame a character.
    #[test]
    fn the_footer_keeps_every_segment_at_the_standard_width() {
        let f = transcript_footer(40, 8, 120, 90, 0, 0);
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
                &verify,
                None,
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
            transcript_footer(9, 16, 200, 78, 0, 0),
            "←/→ hscroll · esc close",
            "wide earns the hint, the marker waits for a real offset"
        );
        assert_eq!(
            transcript_footer(9, 16, 200, 78, 0, 1),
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
                    &verify,
                    None,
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
                &verify,
                None,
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
                &verify,
                Some("resumed \"Echo w771\" on local — failed\ncancelled by user"),
            );
        });
        assert!(
            s.contains("the store's receipt"),
            "the receipt is named as such: {s}"
        );
        assert!(s.contains("cancelled by user"), "the receipt body: {s}");
        assert!(!s.contains("loading"), "no loading lie: {s}");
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
        assert_eq!(hits_rows_budget(44, 150, 40, HITS_VISIBLE), HITS_VISIBLE);
        // 60×16: inner 58 — each ~87-char hit row wraps into 2 display
        // rows, the header into 2 → 4 painted hits (not the const 12
        // that painted past the fold).
        assert_eq!(hits_rows_budget(16, 60, 40, HITS_VISIBLE), 4);
        // A whole-fitting list needs no clamp: N hits, N painted.
        assert_eq!(hits_rows_budget(44, 150, 5, HITS_VISIBLE), 5);
        // Absurdly small: one row is the floor — never an empty window.
        assert_eq!(hits_rows_budget(8, 60, 40, HITS_VISIBLE), 1);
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
