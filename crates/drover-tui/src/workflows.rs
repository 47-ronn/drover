//! The \[2\] workflows view — the board: the list on the left (grouped
//! NEEDS YOU / running / waiting / ended), the selected workflow's full
//! contract and who holds the next step on the right.

use crate::board::Board;
use crate::detail::wf_detail;
use crate::text_editor::TextEditor;
use crate::ui::{
    board_rows, open_rearm_form, open_task_transcript, shorten, simple_block, toast, Action,
    ArmFormData, Detail, Modal, Ui, View, PAL,
};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use drover_core::workflow::{WfState, Workflow};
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
        let text = rows.get(ui.wf_idx).map_or_else(
            || ratatui::text::Text::raw("select a workflow"),
            |(w, _)| wf_detail(w, board),
        );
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
        Some(WfState::Armed | WfState::Approved) => "sources".into(),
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
        // The note rides ONE line on the row, clipped (the full text lives in
        // the contract pane on the right and in `drover log`). A failure's
        // cause usually lands on the note's SECOND line (`follow-up failed: `
        // + newline + the runner's first words — wave 714's quota find), so
        // first-line-only hid the why; collapse the whole note instead.
        let note = w
            .note
            .as_deref()
            .map(|n| shorten(&note_oneline(n), 34))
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

pub(crate) fn workflow_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    let code = key.code;

    // P2 #6: while a filter is being typed, printable + Backspace edit the
    // query and j/k still move within the SHOWN rows; every other board
    // action is frozen until the user exits with Esc (clear) or Enter (keep).
    if ui.wf_filter.typing {
        return workflow_filter_keys(ui, board, key);
    }
    // Esc also clears an APPLIED (not typing) filter before it does anything
    // else — BACKLOG #6 "esc сброс". Only when the board is narrowed.
    if code == KeyCode::Esc && !ui.wf_filter.is_off() {
        ui.wf_filter.query.clear();
        ui.wf_idx = 0;
        return Ok(());
    }

    let rows = wf_rows(board, ui);
    let n = rows.len();
    match code {
        // P2 #6: `/` starts a board filter.
        KeyCode::Char('/') => {
            ui.wf_filter.typing = true;
            ui.wf_filter.query.clear();
            ui.wf_idx = 0;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if n > 0 {
                ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.wf_idx = ui.wf_idx.saturating_sub(1);
        }
        // P2 #6-добор: page a long (filtered) board instead of row-by-row.
        // `screen_h` is the full console, the board list is shorter, so a
        // fixed page keeps the jump predictable with the List's auto-scroll.
        KeyCode::PageUp | KeyCode::PageDown => {
            ui.wf_idx = crate::wf_filter::page_cursor(
                ui.wf_idx,
                n,
                crate::wf_filter::WF_PAGE,
                code == KeyCode::PageDown,
            );
        }
        KeyCode::Enter => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                ui.detail = Some(Detail::Workflow(wf.id.clone()));
            }
        }
        KeyCode::Char('y') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                if wf.is_needs_human() && ui.store.approve(&wf.id)? {
                    toast(ui, format!("approved {}", wf.name), false);
                    let _ = ui.wake.try_send(());
                } else {
                    toast(ui, "not parked at a gate".into(), true);
                }
            }
        }
        KeyCode::Char('x') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                let id = wf.id.clone();
                let name = wf.name.clone();
                ui.modal = Some(Modal::Confirm {
                    question: format!("cancel workflow '{name}'?"),
                    then_do: Box::new(Action::CancelWorkflow { id }),
                });
            }
        }
        // P1.4 transcript: `t` on a fired workflow → full TaskGet output.
        KeyCode::Char('t') => {
            if let Some((wf, _)) = rows.get(ui.wf_idx) {
                open_task_transcript(ui, wf);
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
            }
        }
        KeyCode::Char('s') => {
            let to = TextEditor::new(ui.agent_name().as_str(), true);
            ui.modal = Some(Modal::SendForm {
                field: 0,
                to,
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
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
            ui.refresh_panes();
            ui.refresh_screen();
        }
        _ => {}
    }
    Ok(())
}

/// P2 #6: the board rows the user sees — the full board when the filter is
/// off, else only the matches. Keeps selection/actions/tooltips on the same
/// list the renderer paints (never the mismatch bug).
pub(crate) fn wf_rows(board: &Board, ui: &Ui) -> Vec<(Workflow, &'static str)> {
    crate::wf_filter::filter_rows(&board_rows(board), &ui.wf_filter.query)
}

/// Keys while a board filter is being typed (P2 #6): printable + Backspace
/// edit the query, j/k/↑/↓ move within the live matches, Enter keeps the
/// filter (closes typing), Esc clears and exits. Clamps the selection to the
/// shrinking result set on every edit.
pub(crate) fn workflow_filter_keys(ui: &mut Ui, board: &Board, key: KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Esc => {
            ui.wf_filter.query.clear();
            ui.wf_filter.typing = false;
            ui.wf_idx = 0;
        }
        KeyCode::Enter => {
            // Keep the filter applied; just stop typing.
            ui.wf_filter.typing = false;
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::clamp_cursor(ui.wf_idx, n);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            let n = wf_rows(board, ui).len();
            if n > 0 {
                ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            ui.wf_idx = ui.wf_idx.saturating_sub(1);
        }
        // P2 #6-добор: page the matches under an active filter too.
        KeyCode::PageUp | KeyCode::PageDown => {
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::page_cursor(
                ui.wf_idx,
                n,
                crate::wf_filter::WF_PAGE,
                key.code == KeyCode::PageDown,
            );
        }
        KeyCode::Backspace => {
            ui.wf_filter.query.pop();
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::clamp_cursor(ui.wf_idx, n);
        }
        KeyCode::Char(c) => {
            ui.wf_filter.query.push(c);
            let n = wf_rows(board, ui).len();
            ui.wf_idx = crate::wf_filter::clamp_cursor(ui.wf_idx, n);
        }
        _ => {}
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
