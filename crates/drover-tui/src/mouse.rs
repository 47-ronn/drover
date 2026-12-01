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
            // "needs you" → jump to the board on that workflow.
            if ui.hit.has(ui.hit.needs, col, row) {
                let idx = (row.saturating_sub(ui.hit.needs.y + 1)) as usize;
                let needs: Vec<String> = board
                    .workflows
                    .iter()
                    .filter(|w| w.is_needs_human())
                    .map(|w| w.id.clone())
                    .collect();
                if let Some(id) = needs.get(idx) {
                    ui.view = View::Workflows;
                    let rows = board_rows(board);
                    ui.wf_idx = rows.iter().position(|(w, _)| &w.id == id).unwrap_or(0);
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
