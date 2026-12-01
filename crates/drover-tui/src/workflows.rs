//! The [2] workflows view — the board: the list on the left (grouped
//! NEEDS YOU / running / waiting / ended), the selected workflow's full
//! contract and who holds the next step on the right.

use crate::board::Board;
use crate::detail::wf_detail;
use crate::ui::{shorten, simple_block, wf_rows, Ui, PAL};
use drover_core::workflow::WfState;
use drover_core::workflow::Workflow;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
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
    let (items, item_of) = wf_items(&rows, ui.wf_idx);
    let title = if ui.wf_filter.is_off() {
        " workflows — the board ".to_string()
    } else {
        let total = crate::ui::board_rows(board).len();
        let shown = rows.len();
        let cursor = if ui.wf_filter.typing { "▕" } else { "" };
        format!(
            " filter · {} {cursor}· {shown} of {total} ",
            ui.wf_filter.query
        )
    };
    let list = List::new(items)
        .block(simple_block(&title))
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
        let text = rows
            .get(ui.wf_idx)
            .map(|(w, _)| wf_detail(w, board))
            .unwrap_or_else(|| ratatui::text::Text::raw("select a workflow"));
        f.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .block(simple_block(" the contract · ⏎ full screen ")),
            detail_area,
        );
    }
}

/// Who holds the next step — the question the board exists to answer.
fn holder(w: &Workflow) -> String {
    match w.state_of() {
        Some(WfState::NeedsHuman { .. }) => "you".into(),
        Some(WfState::Armed) | Some(WfState::Approved) => "sources".into(),
        Some(WfState::Fired) => w.dst_agent.clone(),
        Some(WfState::Verifying) => "verify".into(),
        Some(WfState::Ended { ending }) => ending.as_str().into(),
        None => "?".into(),
    }
}

/// The board's list items + a map from workflow index to item index (group
/// headers are items as well, so the two index spaces differ).
fn wf_items(rows: &[(Workflow, &'static str)], sel: usize) -> (Vec<ListItem<'static>>, Vec<usize>) {
    if rows.is_empty() {
        let item = ListItem::new(Line::from(Span::styled(
            "no workflows — a to arm one",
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
        // The note, first line only, clipped to the row (the full text lives
        // in the contract pane on the right).
        let note = w
            .note
            .as_deref()
            .map(|n| shorten(n.lines().next().unwrap_or(""), 34))
            .unwrap_or_default();
        item_of.push(items.len());
        items.push(ListItem::new(Line::from(vec![
            Span::styled(
                if selected { "▸ " } else { "  " },
                Style::new().fg(PAL.accent),
            ),
            Span::styled(w.name.clone(), name_style),
            Span::styled(
                format!("  {} {}·{}", w.join.as_str(), w.sources.len(), w.dst_agent),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!(" {}/{}", w.iterations, w.max_iterations),
                Style::new().fg(PAL.subtext),
            ),
            Span::styled(
                format!("  → {}", holder(w)),
                Style::new().fg(if *group == "NEEDS YOU" {
                    PAL.red
                } else {
                    PAL.subtext
                }),
            ),
            Span::styled(format!("  {note}"), Style::new().fg(PAL.subtext)),
        ])));
    }
    (items, item_of)
}

// --- models view ---------------------------------------------------------
