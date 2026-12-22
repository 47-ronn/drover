//! The console's shared widget library (the herdr `ui/widgets.rs` shape):
//! the small paint helpers every view, modal and test family borrows —
//! the state colors, the form's ONE focus language, the honest row/line
//! budgets (wrapped_rows/shorten/verbs_line), the dialog picker's rows,
//! the copy-mode line, the plain block. Pure or `&mut Ui`-only; NO key
//! routing and NO wire here — ui.rs stays the spine + routing + types
//! (the 995 contract, the house rule `<5 000 on a module`). The names
//! ride `crate::ui::X` via ui.rs re-exports: the crate's import sites
//! never changed.

use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders};

use super::{Toast, Ui, CLI_TEMPLATES, PAL};
use crate::agent_state::AgentState;
use crate::copy_mode::Pos;
use crate::text_editor::TextEditor;

/// P1.2 agent-state colors (one meaning per color): working green,
/// waiting yellow (loud but not the red NEEDS YOU), idle dim, dead peach.
pub(crate) fn state_color(s: AgentState) -> Color {
    match s {
        AgentState::Working => PAL.green,
        AgentState::Waiting => PAL.yellow,
        AgentState::Idle => PAL.subtext,
        AgentState::Dead => PAL.peach,
    }
}

pub(crate) fn toast(ui: &mut Ui, text: String, err: bool) {
    tracing::info!("drover console: {text}");
    ui.toasts.push(Toast {
        text,
        added: std::time::Instant::now(),
        err,
    });
    ui.toasts.truncate(4);
}

/// The form's ONE focus language: the accent cursor bar rides the focused
/// row — placeholder or not. Label styling alone lost the driver twice
/// (wave 73: `wake in no timer …` looked identical focused and not, and
/// the typing went into the wrong field).
pub(crate) fn cursor_mark(focused: bool) -> Span<'static> {
    if focused {
        Span::styled("▏", Style::new().fg(PAL.accent))
    } else {
        Span::raw("")
    }
}

pub(crate) fn form_line(label: &str, value: &TextEditor, focused: bool) -> Line<'static> {
    let style = if focused {
        Style::new().fg(PAL.accent).bold()
    } else {
        Style::new().fg(PAL.subtext)
    };
    let (vis, _) = value.viewport(34);
    Line::from(vec![
        Span::styled(format!("{label:<10}"), style),
        Span::styled(vis, Style::new().fg(PAL.text)),
        cursor_mark(focused),
    ])
}

/// The template's label (shell / opencode / claude / codex).
pub(crate) fn cli_label(i: usize) -> &'static str {
    CLI_TEMPLATES.get(i).map_or("shell", |(n, _)| *n)
}

/// Truncate on a char boundary (never panics on multibyte titles).
/// The EXACT number of display rows a `Paragraph` with `Wrap { trim: true }`
/// paints for one logical line in `max_cols` columns — a widths-only port of
/// ratatui 0.29's `WordWrapper::process_input` (reflow.rs), so the toast box
/// sizes itself by the truth, not an estimate. The wave-873 live find: the
/// width-div-ceil estimate said 3 rows for `!! <111-col name> needs you — …`,
/// but greedy word-wrap painted 4 (`!!` holds row 1 alone — the wide word
/// hard-breaks after it), and the box clipped the fourth row — the operator's
/// next action (`then y`) invisible. Under-counting is the forbidden
/// direction; the port counts what ratatui paints.
pub(crate) fn wrapped_rows(line: &str, max_cols: usize) -> usize {
    use unicode_width::UnicodeWidthChar;
    let max = max_cols.max(1) as u16;
    let mut wrapped = 0usize;
    let mut pending_line_empty = true; // `pending_line.is_empty()`
    let mut line_width: u16 = 0;
    let mut word_width: u16 = 0;
    let mut whitespace_width: u16 = 0;
    let mut pending_ws: std::collections::VecDeque<u16> = Default::default();
    let mut non_ws_prev = false;
    for ch in line.chars() {
        let is_ws = ch.is_whitespace();
        let sw = UnicodeWidthChar::width(ch).unwrap_or(0) as u16;
        // Symbols wider than the limit are dropped, never painted.
        if sw > max {
            continue;
        }
        let word_found = non_ws_prev && is_ws;
        let trimmed_overflow = pending_line_empty && word_width + sw > max;
        let whitespace_overflow = pending_line_empty && whitespace_width + sw > max;
        if word_found || trimmed_overflow || whitespace_overflow {
            if !pending_line_empty {
                line_width += whitespace_width;
                pending_ws.clear();
                whitespace_width = 0;
            }
            pending_line_empty = false;
            line_width += word_width;
            word_width = 0;
        }
        let line_full = line_width >= max;
        let pending_word_overflow = sw > 0 && line_width + whitespace_width + word_width >= max;
        if line_full || pending_word_overflow {
            let mut remaining = max.saturating_sub(line_width);
            wrapped += 1;
            pending_line_empty = true;
            line_width = 0;
            // Whitespace up to the end of the line does not ride the next row.
            while let Some(w) = pending_ws.front() {
                if *w > remaining {
                    break;
                }
                whitespace_width -= *w;
                remaining -= *w;
                pending_ws.pop_front();
            }
            // The first whitespace of the break is not the next word's head.
            if is_ws && pending_ws.is_empty() {
                continue;
            }
        }
        if is_ws {
            whitespace_width += sw;
            pending_ws.push_back(sw);
        } else {
            word_width += sw;
        }
        non_ws_prev = !is_ws;
    }
    if pending_line_empty && word_width == 0 && whitespace_width > 0 {
        // A whitespace-only remainder paints one (empty) row.
        return wrapped + 1;
    }
    // trim: trailing whitespace drops; the rest paints one more row.
    if !pending_line_empty || word_width > 0 {
        wrapped += 1;
    }
    wrapped.max(1)
}

pub(crate) fn shorten(s: &str, n: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    // The budget is DISPLAY COLUMNS (the wave-872 discipline, the 868
    // family): a wide-glyph cell painted up to twice its char budget and
    // overran the row widths the wrap budgets count (the hits' const 87/74,
    // the board's note slices). A glyph straddling the cut is dropped —
    // пол-глифа не красимая правда; the ellipsis is one budgeted column.
    if unicode_width::UnicodeWidthStr::width(s) <= n {
        s.to_string()
    } else {
        let mut out = String::new();
        let mut w = 0usize;
        for ch in s.chars() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            if w + cw > n.saturating_sub(1) {
                break;
            }
            out.push(ch);
            w += cw;
        }
        out.push('…');
        out
    }
}

/// A hint line of ` · `-joined verb segments that YIELDS WHOLE SEGMENTS
/// when the width can't hold them (the 741 header rule, for hint lines —
/// a clipped hint is a lie about the keys). Segments are ordered
/// most-important first; the last `keep` segments never yield (`esc
/// close` and friends stay on the narrowest frame). Pure (unit-tested).
pub(crate) fn verbs_line<S: AsRef<str> + Clone>(
    width: usize,
    segments: &[S],
    keep: usize,
) -> String {
    let joined = |segs: &[S]| {
        segs.iter()
            .map(|s| s.as_ref())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    if joined(segments).chars().count() <= width {
        return joined(segments);
    }
    let yieldable = segments.len().saturating_sub(keep);
    for d in 0..=yieldable {
        let mut segs: Vec<S> = segments.to_vec();
        segs.drain(yieldable - d..yieldable);
        let line = joined(&segs);
        if line.chars().count() <= width || d == yieldable {
            return line;
        }
    }
    unreachable!("the kept-only join always returns")
}

/// The dialogs picker's rows (pure — guarded by tests): `● live mark ·
/// provider · AGE · title`. The age is the wave-78 live find: 85 untitled
/// sessions rendered as 85 identical "(без названия)" rows — nothing to
/// pick by. The age makes the rows distinguishable and speaks the SAME
/// format as the host card's dialog rows.
#[allow(clippy::too_many_arguments)] // the picker's full state + the host's word
pub(crate) fn dialog_picker_rows(
    sessions: &[drover_core::remote_agents_shared::SessionMeta],
    active: &[String],
    cursor: usize,
    query: &crate::text_editor::TextEditor,
    typing: bool,
    now: u64,
    budget: usize,
    agent: &str,
) -> Vec<Line<'static>> {
    let shown = crate::dialogs::shown(sessions, query.as_str());
    let mut rows: Vec<Line> = vec![Line::from(Span::styled(
        crate::dialogs::header_text(agent, typing),
        Style::new().fg(PAL.subtext),
    ))];
    // The filter line (the 795 family): the caret rides ITS position while
    // typing; an applied-but-idle filter claims no caret (the 794 rule);
    // the counter keeps its columns however long the query grows.
    let suffix = if query.as_str().is_empty() && !typing {
        "( / filters — title/provider/cwd )".to_string()
    } else {
        format!("  ·  {} of {}", shown.len(), sessions.len())
    };
    rows.push(Line::from(crate::filter_line::filter_line_spans(
        "filter ▏ ",
        query,
        &suffix,
        70,
        typing,
    )));
    if shown.is_empty() {
        // The words name the CAUSE (the 153 class — the src picker's
        // `(no tasks match "")` sibling): an empty query matches
        // everything, so empty shown means the host's scan found no
        // dialogs; a typed query that matches nothing keeps the match
        // words.
        let cause = if query.as_str().trim().is_empty() {
            "(no dialogs on this host yet)".to_string()
        } else {
            format!("(no dialogs match {:?})", query.as_str())
        };
        rows.push(Line::from(Span::styled(
            cause,
            Style::new().fg(PAL.subtext),
        )));
        return rows;
    }
    let rank = crate::wf_filter::shown_rank(&shown, cursor).unwrap_or(0);
    let height = budget.min(shown.len());
    let start = rank.saturating_sub(height / 2);
    for &i in shown.iter().skip(start).take(height) {
        let s = &sessions[i];
        let sel = i == cursor;
        let live = active.contains(&s.id);
        let style = if sel {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        rows.push(Line::from(vec![
            Span::styled(
                if live { " ● " } else { "   " },
                Style::new().fg(if live { PAL.green } else { PAL.subtext }),
            ),
            Span::styled(format!("{:<9}", s.provider), Style::new().fg(PAL.subtext)),
            Span::styled(
                format!(
                    "{:>7} ",
                    drover_core::engine::fmt_age(now.saturating_sub(s.updated))
                ),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(shorten(crate::dialogs::display_title(&s.title), 44), style),
        ]));
    }
    if shown.len() > height {
        // The tail counts what the window actually covers — clamped to the
        // list (the wave-153 honesty class: at the end `start + height`
        // overshot and read "… 131 of 125"). Under a filter it counts the
        // SHOWN set; the filter line carries the N-of-M against the full
        // list.
        let seen = (start + height).min(shown.len());
        rows.push(Line::from(Span::styled(
            format!("… {seen} of {}", shown.len()),
            Style::new().fg(PAL.subtext),
        )));
    }
    rows
}

// --- copy-mode line ======================================================

/// One pane line in copy mode: selection background + reversed cursor cell.
/// Columns are char indices (matches `copy_mode::Pos`); UTF-8 safe. `w` is
/// the pane's inner width in display columns: the cursor's cell is
/// `copy_mode::cursor_cell` — its own glyph while it fits, parked on the last
/// paintable glyph when the cursor walked past the cut (wave 932: a dropped
/// cell read as dead keys at the tail of a wide row).
pub(crate) fn styled_copy_line(
    text: &str,
    row: usize,
    cursor: Option<Pos>,
    sel: Option<(Pos, Pos)>,
    hits: &[(usize, usize)],
    w: usize,
) -> Line<'static> {
    use ratatui::style::Modifier;
    let len = text.chars().count();
    // Selection on THIS row, inclusive-end in Pos space → half-open char range.
    let (sel_from, sel_to) = match sel {
        Some((a, b)) if row >= a.row && row <= b.row => {
            let from = if row == a.row { a.col } else { 0 };
            let to = if row == b.row {
                (b.col + 1).min(len)
            } else {
                len
            };
            (from, to)
        }
        _ => (usize::MAX, usize::MAX),
    };
    let cursor_col = cursor
        .filter(|c| c.row == row)
        .map(|c| crate::copy_mode::cursor_cell(text, c.col, w));
    let sel_style = Style::new().bg(PAL.accent).fg(PAL.on_accent);
    // Every match of the live query, not just the one under the cursor:
    // underlined accent — distinct from the selection's solid bg.
    let hit_style = Style::new()
        .fg(PAL.accent)
        .add_modifier(Modifier::UNDERLINED);
    let cur_style = Style::new().add_modifier(Modifier::REVERSED);
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(len + 1);
    let mut col = 0usize;
    for ch in text.chars() {
        let mut style = Style::new();
        if col >= sel_from && col < sel_to {
            style = sel_style;
        } else if hits.iter().any(|(f, t)| col >= *f && col < *t) {
            style = hit_style;
        }
        if cursor_col == Some(col) {
            style = style.add_modifier(Modifier::REVERSED);
        }
        spans.push(Span::styled(ch.to_string(), style));
        col += 1;
    }
    // Cursor sitting past the last char (empty line / col 0 on empty): cell.
    if cursor_col == Some(col) {
        spans.push(Span::styled(" ".to_string(), cur_style));
    }
    Line::from(spans)
}

pub(crate) fn simple_block(title: &str) -> Block<'_> {
    Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(PAL.border))
        .title(title)
}
