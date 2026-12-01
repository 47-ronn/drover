//! The [3] hosts view — the fleet as a tree: host → its CLIs → the
//! panes running each CLI, with the agent-state dots and the fold rails.

use crate::agent_state::AgentState;
use crate::board::Board;
use crate::detail::agent_detail_lines;
use crate::ui::{hosts_tree, simple_block, state_color, TreeKind, Ui, PAL};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

pub(crate) fn render_hosts(f: &mut Frame, board: &Board, ui: &mut Ui, area: Rect) {
    let [side, detail] =
        Layout::horizontal([Constraint::Length(34), Constraint::Min(8)]).areas(area);

    // The tree, manually windowed so a click maps to exactly one row (a
    // stateful List scrolls itself, which makes row→item guesses wrong).
    let rows = hosts_tree(board, ui);
    if ui.tree_idx >= rows.len() {
        ui.tree_idx = rows.len().saturating_sub(1);
    }
    let inner_h = side.height.saturating_sub(2) as usize;
    let max_offset = rows.len().saturating_sub(inner_h);
    let mut offset = ui.tree_offset.min(max_offset);
    if ui.tree_idx < offset {
        offset = ui.tree_idx;
    } else if inner_h > 0 && ui.tree_idx >= offset + inner_h {
        offset = ui.tree_idx + 1 - inner_h;
    }
    ui.tree_offset = offset;

    let mut lines: Vec<Line> = Vec::with_capacity(inner_h);
    for (i, r) in rows.iter().enumerate().skip(offset).take(inner_h) {
        let selected = i == ui.tree_idx;
        let base = if selected {
            Style::new().fg(PAL.accent).bold()
        } else {
            Style::new().fg(PAL.text)
        };
        let mut spans = vec![Span::styled(
            format!("{}{}", r.prefix, r.caret),
            Style::new().fg(PAL.subtext),
        )];
        // P1.2: agent-state icon on pane rows (unknown = no marker).
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if let Some(p) = ui.panes.get(pi) {
                    let agent = board
                        .agents
                        .get(r.agent_idx)
                        .map(|a| a.name.as_str())
                        .unwrap_or("");
                    let state = if p.dead {
                        Some(AgentState::Dead)
                    } else {
                        ui.pane_state(agent, &p.target)
                    };
                    if let Some(st) = state {
                        spans.push(Span::styled(
                            format!("{} ", st.icon()),
                            Style::new().fg(state_color(st)),
                        ));
                    }
                }
            }
        }
        spans.push(Span::styled(r.label.clone(), base));
        if !r.detail.is_empty() {
            spans.push(Span::styled(
                format!("  {}", r.detail),
                Style::new().fg(PAL.subtext),
            ));
        }
        if r.kind == TreeKind::Pane {
            if let Some(pi) = r.pane_idx {
                if pi == ui.pane_idx && r.agent_idx == ui.agent_idx {
                    spans.push(Span::styled(" ●", Style::new().fg(PAL.green)));
                }
            }
        }
        lines.push(Line::from(spans));
    }
    if rows.is_empty() {
        lines.push(Line::from(Span::styled(
            "no hosts in the room",
            Style::new().fg(PAL.subtext),
        )));
    }
    f.render_widget(
        Paragraph::new(lines).block(simple_block(" fleet — ←/→ fold · ⏎ open ")),
        side,
    );
    ui.hit.agents = side;

    // Right: the card of the host under the cursor (or of a pane's host).
    let host_ai = rows
        .get(ui.tree_idx)
        .map(|r| r.agent_idx)
        .unwrap_or(ui.agent_idx);
    let mut card = board
        .agents
        .get(host_ai)
        .map(|a| agent_detail_lines(a, board))
        .unwrap_or_default();
    // On a CLI row, lead with that CLI: it is what the verbs act on.
    if let Some(r) = rows.get(ui.tree_idx) {
        if let Some(kind) = r.cli {
            if r.kind == TreeKind::Cli {
                card.insert(
                    0,
                    Line::from(vec![
                        Span::styled("focus ", Style::new().fg(PAL.subtext)),
                        Span::styled(
                            kind.as_str().to_string(),
                            Style::new().fg(PAL.accent).bold(),
                        ),
                        Span::styled("  — m/K act on this CLI", Style::new().fg(PAL.subtext)),
                    ]),
                );
            }
        }
    }
    f.render_widget(
        Paragraph::new(card)
            .block(simple_block(
                " host card — ⏎ dialogs · / search · m model · K key · d re-scan ",
            ))
            .wrap(Wrap { trim: false }),
        detail,
    );
}
