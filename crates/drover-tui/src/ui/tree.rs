//! The hosts tree model (the view \[3\]'s spine): a host's CLIs nest under
//! it, a CLI's live panes under that, all collapsed until asked. Pure
//! builder → no console, no wire (tree_tests.rs pins the shape; the
//! console passes its selection state in, tests pass their own). Lives
//! beside the console by the 0.12 law — ui.rs stays the spine + routing
//! + types; the names ride `crate::ui::X` via ui.rs re-exports.

use super::Ui;
use drover_core::{AgentKind, Board};

/// Cap of pane children shown under one open CLI before a synthetic "… N more"
/// row; ⏎ on it reveals the rest (P2 #8).
pub(crate) const TREE_PANE_CAP: usize = 8;

/// One row of the hosts tree.
#[derive(Debug, Clone)]
pub(crate) struct TreeRow {
    pub(crate) kind: TreeKind,
    pub(crate) agent_idx: usize,
    /// Host name / CLI label / pane title.
    pub(crate) label: String,
    /// The CLI this row is (or, for a pane, the CLI it runs under).
    pub(crate) cli: Option<AgentKind>,
    pub(crate) pane_idx: Option<usize>,
    /// "▾ " (open), "▸ " (has children, closed) or "  " (leaf).
    pub(crate) caret: &'static str,
    /// Indent + rail prefix, already sized for the depth ("  ├─ ").
    pub(crate) prefix: String,
    /// Counts shown dim on the right of the label (panes · dialogs).
    pub(crate) detail: String,
    /// The host's pane AGGREGATE (waves 1410/1411, Host rows only): the
    /// one word the host's panes speak together — a held question first.
    /// `None` = nothing seen yet (honest absence, never a fake `✓`).
    pub(crate) agg: Option<drover_core::agent_state::AgentState>,
    /// Set on the synthetic "… N more" row: the expanded-key that, when added
    /// to `Ui::expanded`, reveals all of the CLI's panes at once (P2 #8).
    pub(crate) more_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeKind {
    Host,
    Cli,
    Pane,
    /// Row that marks hidden pane children of an open CLI ("… N more").
    More,
}

/// Expand/collapse key for a row (hosts by id, CLIs by host+label).
pub(crate) fn tree_key(row: &TreeRow, board: &Board) -> String {
    let id = board
        .agents
        .get(row.agent_idx)
        .map(|a| a.id.clone())
        .unwrap_or_default();
    match row.kind {
        TreeKind::Host => format!("host:{id}"),
        TreeKind::Cli => format!("cli:{id}:{}", row.label),
        TreeKind::Pane => format!("pane:{id}:{}", row.label),
        TreeKind::More => row.more_key.clone().unwrap_or_default(),
    }
}

/// The tree cursor follows ITS row (the 745/781/782 lesson, tree edition,
/// wave 784): the rows rebuild on every publish and every pane poll, and a
/// bare `tree_idx` points at a PLACE — a pane dying above or a host joining
/// slides the cursor onto a neighbor, and the card and the verbs speak a
/// row nobody aimed at. The re-aim finds the aimed row's key. A row that is
/// GONE (killed outside, pruned) keeps the cursor's PLACE, clamped — the
/// eye keeps its row — and the place's key becomes the new aim (the last
/// word is the operator's) — UNLESS the place names a FOREIGN host: a
/// subtree collapse must not hand the card to a neighbor the operator
/// never walked to, so the eye walks up to its own host row (the 1397
/// live find). A host that LEFT has no row: the place wins, as before.
/// No aim yet (boot): the cursor stays clamped where it is.
pub(crate) fn retarget_tree_idx(
    rows: &[TreeRow],
    board: &Board,
    idx: usize,
    key: Option<&str>,
) -> (usize, Option<String>) {
    let clamp = |i: usize| i.min(rows.len().saturating_sub(1));
    let Some(key) = key else {
        return (clamp(idx), None);
    };
    if let Some(i) = rows.iter().position(|r| tree_key(r, board) == key) {
        return (i, Some(key.to_string()));
    }
    let i = clamp(idx);
    // The 1397 live find — the 784 law's own sentence, kept honest: the
    // place can name a FOREIGN host. A transient empty pane list blinks a
    // whole CLI+panes subtree away; the row that slides into the aimed
    // row's place belongs to a neighbor the operator never walked to, and
    // the card, the cursor and the verbs start speaking THAT host (the
    // screen aim rides along — the console hands the operator to a
    // send-only peer they were never on). The eye keeps its HOST: walk up
    // to the aimed host's own row — a live host always has one. A host
    // that LEFT the roster has no row to walk to: the place wins (the 784
    // host-departure word stands), and a same-host place (a sibling pane
    // after one pane died) never fires this arm — the 784 pin holds.
    let aimed_host = key.split(':').nth(1).unwrap_or_default();
    let place_host = rows
        .get(i)
        .and_then(|r| board.agents.get(r.agent_idx))
        .map(|a| a.id.as_str());
    if !aimed_host.is_empty() && place_host.is_some_and(|h| h != aimed_host) {
        let ancestor = rows.iter().position(|r| {
            r.kind == TreeKind::Host
                && board
                    .agents
                    .get(r.agent_idx)
                    .is_some_and(|a| a.id == aimed_host)
        });
        if let Some(h) = ancestor {
            return (h, Some(format!("host:{aimed_host}")));
        }
    }
    (i, rows.get(i).map(|r| tree_key(r, board)))
}

/// The `expanded` key that reveals the full pane list of an open CLI
/// (P2 #8). Distinct from the CLI's own open/close key.
fn show_all_key(agent_id: &str, cli_label: &str) -> String {
    format!("more:{agent_id}:{cli_label}")
}

/// The hosts tree for the console (thin wrapper: the UI's selection state).
pub(crate) fn hosts_tree(board: &Board, ui: &Ui) -> Vec<TreeRow> {
    // The host rows' aggregate words (wave 1411): ONE derivation
    // ([Ui::pane_aggregate]) per roster agent, computed once per rebuild —
    // the aimed host's live strip, the fleet cache for the others. The
    // console's own pty and unseen panes never vote inside.
    let aimed = board
        .agents
        .get(ui.agent_idx)
        .map(|a| a.id.clone())
        .unwrap_or_default();
    let aggregates: std::collections::HashMap<
        String,
        Option<drover_core::agent_state::AgentState>,
    > = board
        .agents
        .iter()
        .map(|a| (a.id.clone(), ui.pane_aggregate(&a.id, &aimed)))
        .collect();
    build_tree(board, ui.agent_idx, &ui.panes, &aggregates, &ui.expanded)
}

/// Build the visible tree rows (only what is expanded). Pure — the console
/// passes its selection state in, tests pass their own. `aggregates` maps
/// an agent's ID to its pane-aggregate word (wave 1411): the tree rows
/// carry it as data, the renderer paints it.
pub(crate) fn build_tree(
    board: &Board,
    agent_idx: usize,
    panes_all: &[drover_core::remote_agents_shared::PaneInfo],
    aggregates: &std::collections::HashMap<String, Option<drover_core::agent_state::AgentState>>,
    expanded: &std::collections::HashSet<String>,
) -> Vec<TreeRow> {
    let mut out: Vec<TreeRow> = Vec::new();
    for (ai, a) in board.agents.iter().enumerate() {
        let kinds: Vec<AgentKind> = board
            .detected
            .get(&a.id)
            .map(|d| d.iter().map(|x| x.kind).collect())
            .unwrap_or_default();
        let dialogs = board.sessions.get(&a.id).map_or(0, |h| h.list.len());
        // Panes are fetched for the SELECTED host only (one wire call, not one
        // per host) — that is the host you clicked.
        let mine: Vec<(usize, &drover_core::remote_agents_shared::PaneInfo)> = if ai == agent_idx {
            panes_all.iter().enumerate().collect()
        } else {
            Vec::new()
        };

        // The CLI nodes: every detected CLI, plus a "shell" node when bash-ish
        // panes exist that no CLI owns.
        struct CliNode {
            label: String,
            kind: Option<AgentKind>,
            panes: Vec<usize>,
        }
        let mut nodes: Vec<CliNode> = kinds
            .iter()
            .map(|k| CliNode {
                label: k.as_str().to_string(),
                kind: Some(*k),
                panes: mine
                    .iter()
                    .filter(|(_, p)| p.command == k.as_str())
                    .map(|(i, _)| *i)
                    .collect(),
            })
            .collect();
        let shell_panes: Vec<usize> = mine
            .iter()
            .filter(|(_, p)| {
                let c = p.command.as_str();
                !kinds.iter().any(|k| k.as_str() == c)
                    && (c.contains("bash") || c.contains("sh") || c.is_empty())
            })
            .map(|(i, _)| *i)
            .collect();
        if !shell_panes.is_empty() {
            nodes.push(CliNode {
                label: "shell".into(),
                kind: None,
                panes: shell_panes,
            });
        }
        // Wave 1108 (live find): a pane whose CURRENT command is neither a
        // detected CLI nor a shell (`yes` streaming, `top`, `vim`) matched
        // NO node and was dropped from the tree SILENTLY — the strip kept
        // it, the map lost it, and `shell N panes` counted only its own
        // bucket. The fleet tree is the map of what the host's agent hosts:
        // the rest land in their own honest `other` bucket (same fold, cap,
        // and ⏎-jump grammar as every node).
        let other_panes: Vec<usize> = mine
            .iter()
            .filter(|(_, p)| {
                let c = p.command.as_str();
                !kinds.iter().any(|k| k.as_str() == c)
                    && !(c.contains("bash") || c.contains("sh") || c.is_empty())
            })
            .map(|(i, _)| *i)
            .collect();
        if !other_panes.is_empty() {
            nodes.push(CliNode {
                label: "other".into(),
                kind: None,
                panes: other_panes,
            });
        }
        let has_children = !nodes.is_empty();
        let host_key = format!("host:{}", a.id);
        let host_open = expanded.contains(&host_key);
        out.push(TreeRow {
            kind: TreeKind::Host,
            agent_idx: ai,
            // The row's word carries the id8 when the name is ambiguous
            // (wave 914): twins are tellable apart on the tree, a unique
            // name stays clean.
            label: crate::screen::row_name(&a.name, &a.id, &board.agents),
            cli: None,
            pane_idx: None,
            // The host's pane aggregate (wave 1411): the row speaks the
            // word its panes already say — even folded, even when the
            // cursor lives on a neighbor.
            agg: aggregates.get(&a.id).copied().flatten(),
            caret: if has_children {
                if host_open {
                    "▾ "
                } else {
                    "▸ "
                }
            } else {
                "  "
            },
            prefix: String::new(),
            detail: if !a.accepts_commands {
                // The relay counts connections per agent-id (proto field
                // 15; >1 = duplicates — the twin-identity class, #85: two
                // consoles on one default id blind each other). A foreign
                // record carrying the count says so on its own row — the
                // room's wiring fault is readable from any healthy console.
                // The console's OWN record is one of the rows too (the
                // relay delivers it; wave 1294's "send-only = me"): it
                // says so — `self` answers "which row is me" without a
                // card visit, and it must ride FIRST words so the 1455
                // marker stays the loudest tail.
                let self_word = if board.me == a.id { " · self" } else { "" };
                match a.connections {
                    Some(n) if n > 1 => format!("send-only{self_word} · identity ×{n}"),
                    _ => format!("send-only{self_word}"),
                }
            } else if kinds.is_empty() {
                String::new()
            } else {
                format!(
                    "{} {} · {} {}",
                    kinds.len(),
                    drover_core::workflow::plural(kinds.len(), "cli", "clis"),
                    dialogs,
                    drover_core::workflow::plural(dialogs, "dialog", "dialogs")
                )
            },
            more_key: None,
        });
        if !host_open {
            continue;
        }
        let n_nodes = nodes.len();
        for (ni, node) in nodes.iter().enumerate() {
            let node_last = ni + 1 == n_nodes;
            let cli_key = format!("cli:{}:{}", a.id, node.label);
            let cli_open = expanded.contains(&cli_key);
            let (caret, detail) = if node.panes.is_empty() {
                (
                    "  ",
                    format!(
                        "{} {}",
                        dialogs,
                        drover_core::workflow::plural(dialogs, "dialog", "dialogs")
                    ),
                )
            } else if cli_open {
                (
                    "▾ ",
                    format!(
                        "{} {}",
                        node.panes.len(),
                        drover_core::workflow::plural(node.panes.len(), "pane", "panes")
                    ),
                )
            } else {
                (
                    "▸ ",
                    format!(
                        "{} {}",
                        node.panes.len(),
                        drover_core::workflow::plural(node.panes.len(), "pane", "panes")
                    ),
                )
            };
            out.push(TreeRow {
                kind: TreeKind::Cli,
                agg: None,
                agent_idx: ai,
                label: node.label.clone(),
                cli: node.kind,
                pane_idx: None,
                caret,
                prefix: (if node_last { "  └─ " } else { "  ├─ " }).to_string(),
                detail,
                more_key: None,
            });
            if cli_open {
                let n_panes = node.panes.len();
                // P2 #8: cap the panes under one CLI; the overhang becomes a
                // synthetic "… N more" row that ⏎ expands into the rest.
                let show_all = expanded.contains(&show_all_key(&a.id, &node.label));
                let cap = if show_all || n_panes <= TREE_PANE_CAP {
                    n_panes
                } else {
                    TREE_PANE_CAP
                };
                let trunc = cap < n_panes;
                for (pi, idx) in node.panes.iter().take(cap).enumerate() {
                    let pane = &panes_all[*idx];
                    let pane_last = !trunc && pi + 1 == cap;
                    let rail = if node_last { "     " } else { "  │  " };
                    out.push(TreeRow {
                        kind: TreeKind::Pane,
                        agg: None,
                        agent_idx: ai,
                        label: format!(
                            "{}:{}",
                            pane.window,
                            if pane.dead { "dead" } else { &pane.command }
                        ),
                        cli: node.kind,
                        pane_idx: Some(*idx),
                        caret: " ",
                        prefix: format!("{rail}{} ", if pane_last { "└─ " } else { "├─ " }),
                        detail: String::new(),
                        more_key: None,
                    });
                }
                if trunc {
                    let rail = if node_last { "     " } else { "  │  " };
                    out.push(TreeRow {
                        kind: TreeKind::More,
                        agg: None,
                        agent_idx: ai,
                        label: format!("… {} more", n_panes - cap),
                        cli: node.kind,
                        pane_idx: None,
                        caret: " ",
                        prefix: format!("{rail}└─ "),
                        detail: "⏎ show all".into(),
                        more_key: Some(show_all_key(&a.id, &node.label)),
                    });
                }
            }
        }
    }
    out
}
