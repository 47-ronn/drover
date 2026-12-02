//! The mouse: clicks select (hosts tree, workflow rows, needs-you) and
//! expand branches; the wheel scrolls the screen and moves list
//! selections. Live-proven with raw SGR injections (the wave-84 pass).

use crate::board::Board;
use crate::ui::{board_rows, hosts_tree, tree_key, TreeKind, Ui, View};
use crossterm::event::MouseEvent;

/// Mouse: direct manipulation (herdr-style). Click a host to select it, click
/// a workflow row to focus it, click "needs you" to jump there, wheel to
/// scroll the terminal. Modals keep the keyboard contract (Esc), so clicks
/// are ignored while one is open.
pub(crate) fn handle_mouse(ui: &mut Ui, board: &Board, m: MouseEvent) {
    use crossterm::event::{MouseButton, MouseEventKind};
    if ui.modal.is_some() || ui.detail.is_some() {
        return;
    }
    let (col, row) = (m.column, m.row);
    match m.kind {
        MouseEventKind::ScrollUp => {
            if ui.view == View::Screen {
                ui.scroll_by(3);
            } else if ui.view == View::Workflows {
                ui.wf_idx = ui.wf_idx.saturating_sub(1);
            } else {
                ui.model_idx = ui.model_idx.saturating_sub(1);
                ui.agent_idx = ui.model_idx;
            }
        }
        MouseEventKind::ScrollDown => {
            if ui.view == View::Screen {
                ui.scroll_by(-3);
            } else if ui.view == View::Workflows {
                let n = board_rows(board).len();
                if n > 0 {
                    ui.wf_idx = (ui.wf_idx + 1).min(n - 1);
                }
            } else {
                let n = ui.agents().len();
                if n > 0 {
                    ui.model_idx = (ui.model_idx + 1).min(n - 1);
                    ui.agent_idx = ui.model_idx;
                }
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // Hosts sidebar → the clicked tree row.
            if ui.hit.has(ui.hit.agents, col, row) {
                if ui.view == View::Hosts {
                    let line = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                    let idx = ui.tree_offset + line;
                    let rows = hosts_tree(board, ui);
                    if idx < rows.len() {
                        ui.tree_idx = idx;
                        let r = rows[idx].clone();
                        // Click = select, and open the branch if there is one
                        // (the compozy "click a parent → its children drop
                        // down" behaviour). Clicking a pane row dives into it.
                        if r.agent_idx != ui.agent_idx {
                            let a = ui.agents();
                            if let Some(a) = a.get(r.agent_idx) {
                                if a.accepts_commands {
                                    ui.select_agent(r.agent_idx);
                                } else {
                                    ui.agent_idx = r.agent_idx;
                                    ui.panes.clear();
                                    ui.screen.clear();
                                }
                            }
                        }
                        let key = tree_key(&r, board);
                        match r.kind {
                            TreeKind::Host | TreeKind::Cli => {
                                if r.caret.trim() != " " && !ui.expanded.remove(&key) {
                                    ui.expanded.insert(key);
                                }
                            }
                            TreeKind::Pane => {
                                ui.view = View::Screen;
                                if let Some(pi) = r.pane_idx {
                                    ui.select_pane(pi);
                                }
                            }
                            TreeKind::More => {
                                if let Some(k) = &r.more_key {
                                    ui.expanded.insert(k.clone());
                                }
                            }
                        }
                    }
                } else {
                    let idx = (row.saturating_sub(ui.hit.agents.y + 1)) as usize;
                    if idx < ui.agents().len() {
                        ui.select_agent(idx);
                    }
                }
                return;
            }
            // "needs you" → jump to the board on that workflow. Only rows
            // the box PAINTS are clickable (wave 651): the borders are not
            // rows (the top one used to underflow onto the first parked run),
            // and when more runs are parked than fit, the rows beyond the
            // shown names are invisible — a click there (and on the
            // disclosure row) opens [2] on the FIRST parked run instead of
            // jumping to a workflow the operator cannot see.
            if ui.hit.has(ui.hit.needs, col, row) {
                if row <= ui.hit.needs.y {
                    return;
                }
                let inner_row = (row.saturating_sub(ui.hit.needs.y + 1)) as usize;
                let inner_h = usize::from(ui.hit.needs.height.saturating_sub(2));
                if inner_row >= inner_h {
                    return; // the bottom border and below
                }
                let needs: Vec<String> = board
                    .workflows
                    .iter()
                    .filter(|w| w.is_needs_human())
                    .map(|w| w.id.clone())
                    .collect();
                let (shown, more) = crate::screen::needs_you_visible(inner_h, needs.len());
                let id = if inner_row < shown {
                    needs.get(inner_row).cloned()
                } else if more > 0 {
                    // The disclosure row: show them all on [2].
                    needs.first().cloned()
                } else {
                    None
                };
                if let Some(id) = id {
                    ui.view = View::Workflows;
                    let rows = board_rows(board);
                    ui.wf_idx = rows.iter().position(|(w, _)| w.id == id).unwrap_or(0);
                }
                return;
            }
            // Workflow rows: the clicked LIST ITEM maps back to a workflow
            // (group headers are items too, so the index spaces differ).
            if ui.view == View::Workflows && ui.hit.has(ui.hit.wf_list, col, row) {
                let item = (row.saturating_sub(ui.hit.wf_list.y + 1)) as usize;
                if let Some(idx) = ui.wf_item_of.iter().position(|&x| x == item) {
                    ui.wf_idx = idx;
                }
                return;
            }
            // Panes strip: pick by horizontal position (segments of ~14 cols).
            if ui.view == View::Screen && ui.hit.has(ui.hit.panes, col, row) && !ui.panes.is_empty()
            {
                let rel = col.saturating_sub(ui.hit.panes.x) as usize;
                let idx = if ui.panes.is_empty() {
                    0
                } else {
                    (rel / 14).min(ui.panes.len() - 1)
                };
                ui.select_pane(idx);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod needs_you_click_tests {
    //! Wave 651 (live find under load): the needs-you box clicked past what
    //! it paints — the top border underflowed onto the FIRST parked run, and
    //! with five runs parked the bottom border mapped onto an INVISIBLE fifth
    //! workflow. A click lands only on a row the box paints; the disclosure
    //! row (and only it, among the hidden) opens [2] on the first parked run.

    use super::*;
    use crate::ui::direct_mode_tests::ui_with_engine;
    use crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::layout::Rect;

    fn click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn five_parked() -> (Ui, Board) {
        let (mut ui, _cap) = ui_with_engine();
        let now = drover_core::now_ms();
        let mk = |id: &str, name: &str| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![
                mk("a", "w651a"),
                mk("b", "w651b"),
                mk("c", "w651c"),
                mk("d", "w651d"),
                mk("e", "w651e"),
            ];
        }
        ui.view = View::Screen;
        // The stand's box: 6 rows tall (4 inner), 26 wide.
        ui.hit.needs = Rect::new(0, 20, 26, 6);
        let b = ui.board.blocking_read().clone();
        (ui, b)
    }

    #[test]
    fn a_click_on_a_painted_row_jumps_to_that_workflow() {
        let (mut ui, b) = five_parked();
        handle_mouse(&mut ui, &b, click(10, 21)); // inner row 0
        assert_eq!(ui.view, View::Workflows, "the jump happens");
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("a"),
            "the first parked run: {}",
            rows.get(ui.wf_idx)
                .map(|(w, _)| w.name.clone())
                .unwrap_or_default()
        );
        handle_mouse(&mut ui, &b, click(10, 22)); // inner row 1
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("b"),
            "the second row is the second run"
        );
    }

    #[test]
    fn a_click_on_a_hidden_row_never_jumps_to_an_invisible_workflow() {
        let (mut ui, b) = five_parked();
        // The bottom border row: the old mapping landed on needs[4] — the
        // fifth run, which the four-row box does not paint.
        handle_mouse(&mut ui, &b, click(10, 25));
        assert_eq!(ui.view, View::Screen, "a border is not a row: no jump");
        // The top border used to underflow (saturating) onto row 0.
        handle_mouse(&mut ui, &b, click(10, 20));
        assert_eq!(ui.view, View::Screen, "the top border is not a row either");
    }

    #[test]
    fn the_disclosure_row_opens_the_board_on_the_first_parked_run() {
        let (mut ui, b) = five_parked();
        // inner row 3 = the `… +2 more — [2]` row (three names above it).
        handle_mouse(&mut ui, &b, click(10, 24));
        assert_eq!(ui.view, View::Workflows, "the disclosure opens [2]");
        let rows = board_rows(&b);
        assert_eq!(
            rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
            Some("a"),
            "on the FIRST parked run, not a hidden one"
        );
    }

    #[test]
    fn four_parked_rows_stay_fully_clickable() {
        let (mut ui, _cap) = ui_with_engine();
        let now = drover_core::now_ms();
        let mk = |id: &str, name: &str| drover_core::workflow::Workflow {
            id: id.into(),
            name: name.into(),
            sources: Vec::new(),
            join: drover_core::workflow::Join::All,
            dst_agent: "local".into(),
            prompt: "p".into(),
            verify: None,
            max_iterations: 1,
            require_gate: true,
            state: "needs_human".into(),
            iterations: 0,
            fired_task: None,
            note: None,
            created_at: now,
            state_changed_at: now,
            wake_at: None,
        };
        {
            let mut b = ui.board.blocking_write();
            b.workflows = vec![
                mk("a", "w651a"),
                mk("b", "w651b"),
                mk("c", "w651c"),
                mk("d", "w651d"),
            ];
        }
        ui.view = View::Screen;
        ui.hit.needs = Rect::new(0, 20, 26, 6);
        let b = ui.board.blocking_read().clone();
        handle_mouse(&mut ui, &b, click(10, 24)); // inner row 3 — the 4th name
        assert_eq!(
            ui.view,
            View::Workflows,
            "all four rows jump (no more-row yet)"
        );
        let rows = board_rows(&b);
        assert_eq!(rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()), Some("d"));
    }

    /// Guard so the module never rots into a compile-only shape: keys still
    /// route through handle_key on the same state (the box is mouse-only).
    #[test]
    fn the_board_jump_lands_on_a_real_workflow_row() {
        let (mut ui, b) = five_parked();
        ui.view = View::Workflows;
        ui.wf_idx = 0;
        // j moves within the board (the jump target must be a real item).
        crate::ui::handle_key(
            &mut ui,
            &b,
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE),
        )
        .unwrap();
        assert!(ui.wf_idx >= 1, "j moves on the board");
    }
}
