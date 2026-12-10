
//! The tree cursor follows ITS row (wave 784 — the 745/781/782
//! lesson, tree edition): the \[3\] rows rebuild on every publish and
//! every pane poll, and a bare `tree_idx` pointed at a PLACE — a pane
//! dying above the aimed row (killed outside) slid the cursor onto a
//! neighbor, and the card and the verbs spoke a row nobody aimed at.
//! The merge (apply_pane_list) and the tick (retarget_agent, both
//! paths) re-aim by the recorded `tree_key`.

use super::*;
use crate::ui::direct_mode_tests::ui_with_engine;

/// Install the roster in the SHARED board (what publish does) — the
/// fixture board ships empty.
fn roster(ui: &mut Ui, names: &[&str]) -> Board {
    let mut b = ui.board.blocking_write();
    b.agents = names
        .iter()
        .map(|n| crate::ui::direct_mode_tests::agent(n))
        .collect();
    b.clone()
}

fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: format!("%{}", window),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

/// kkk selected, its three bash panes under the synthetic shell node,
/// tree unfolded down to the pane rows, cursor aimed at the MIDDLE
/// `ra1` (a pane dies above AND a live row stays below — the old
/// clamp landed on the neighbor, so the pin discriminates).
fn aimed_ui() -> (Ui, Board, usize) {
    let (mut ui, _cap) = ui_with_engine();
    let board = roster(&mut ui, &["kkk"]);
    ui.agent_idx = 0;
    ui.panes = vec![
        pane("ra:ra0.0", "ra0"),
        pane("ra:ra1.0", "ra1"),
        pane("ra:ra2.0", "ra2"),
    ];
    ui.expanded.insert("host:id-kkk".into());
    ui.expanded.insert("cli:id-kkk:shell".into());
    let rows = hosts_tree(&board, &ui);
    let aim = rows
        .iter()
        .position(|r| r.label == "ra1:bash")
        .expect("the ra1 pane row is in the tree");
    ui.tree_idx = aim;
    ui.tree_sel = Some(tree_key(&rows[aim], &board));
    (ui, board, aim)
}

/// THE pin: the aimed row keeps the cursor through a merge that
/// removed the pane ABOVE it (killed outside, the poll applied it).
/// The clamp alone would have landed on ra2 — the neighbor.
#[test]
fn the_tree_cursor_follows_its_pane_row_when_one_above_dies() {
    let (mut ui, board, aim) = aimed_ui();
    ui.apply_pane_list(vec![pane("ra:ra1.0", "ra1"), pane("ra:ra2.0", "ra2")]);
    let rows = hosts_tree(&board, &ui);
    let ra1 = rows
        .iter()
        .position(|r| r.label == "ra1:bash")
        .expect("ra1 survives the merge");
    assert_ne!(ra1, aim, "the rows really moved (the pin discriminates)");
    assert_eq!(
        ui.tree_idx,
        ra1,
        "the cursor followed the aimed row (the old place now holds {:?})",
        rows.get(aim).map(|r| r.label.as_str())
    );
    assert_eq!(
        rows[ui.tree_idx].label, "ra1:bash",
        "the card names the aim"
    );
}

/// The aimed pane is gone entirely: the cursor keeps its clamped
/// PLACE and the place's row becomes the new aim (the eye keeps its
/// row; the verbs name what the eye sees).
#[test]
fn a_gone_pane_row_clamps_and_rekeys() {
    let (mut ui, board, aim) = aimed_ui();
    ui.apply_pane_list(vec![pane("ra:ra0.0", "ra0")]);
    let rows = hosts_tree(&board, &ui);
    assert_eq!(ui.tree_idx, aim.min(rows.len() - 1), "clamped, no jump");
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
        "the place's row is the new aim"
    );
}

/// The retarget_agent EARLY RETURN used to skip the tree entirely:
/// the watched agent still standing while its SUBTREE reshaped left
/// the cursor on a neighbor. The agent path re-aims now too (and a
/// roster shift keeps the cursor on its host row through it).
#[test]
fn a_roster_shift_keeps_the_tree_cursor_on_its_host_row() {
    let (mut ui, board, _aim) = aimed_ui();
    let kkk = board.agents.iter().position(|a| a.name == "kkk").unwrap();
    ui.record_sel(kkk);
    let rows = hosts_tree(&board, &ui);
    let host_row = rows.iter().position(|r| r.agent_idx == kkk).unwrap();
    ui.tree_idx = host_row;
    ui.tree_sel = Some(tree_key(&rows[host_row], &board));
    // A host joins ABOVE kkk: the roster (sorted in publish) shifts.
    let mut joined = board.clone();
    joined
        .agents
        .insert(0, crate::ui::direct_mode_tests::agent("zed"));
    ui.retarget_agent(&joined);
    let rows2 = hosts_tree(&joined, &ui);
    let kkk2 = joined.agents.iter().position(|x| x.name == "kkk").unwrap();
    let host_row2 = rows2.iter().position(|r| r.agent_idx == kkk2).unwrap();
    assert_eq!(
        ui.tree_idx, host_row2,
        "the cursor rode kkk's host row through the shift"
    );
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows2[ui.tree_idx], &joined).as_str()),
        "the aim stays truthful after the reseat"
    );
}

// --- wave 803: the tree is a list like every other — PgUp/PgDn page
// --- it (the wave-10 board pattern's last missing surface; the page
// --- is the CURRENT panel height, and the cursor re-seats exactly
// --- like a j/k step) ----------------------------------------------

fn page_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn pagedown_moves_a_whole_page_and_re_seats_like_a_step() {
    let (mut ui, board, aim) = aimed_ui();
    let rows = hosts_tree(&board, &ui);
    ui.tree_h = 2;
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageDown)).unwrap();
    // The cursor jumped a page (aim + tree_h), not one row.
    let expect = crate::wf_filter::page_cursor(aim, rows.len(), 2, true);
    assert_eq!(ui.tree_idx, expect, "a page down, not a step");
    assert!(ui.tree_idx > aim, "it moved at all");
    // The re-seat is the j/k one: the selection names the row, the
    // card's focus follows it.
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
        "the aim rides the new row's key"
    );
}

#[test]
fn paging_clamps_at_the_ends_and_pages_back() {
    let (mut ui, board, _aim) = aimed_ui();
    let n = hosts_tree(&board, &ui).len();
    ui.tree_h = 2;
    for _ in 0..10 {
        crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageDown)).unwrap();
    }
    assert_eq!(ui.tree_idx, n - 1, "clamped at the last row");
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageUp)).unwrap();
    let rows = hosts_tree(&board, &ui);
    assert_eq!(
        ui.tree_idx,
        crate::wf_filter::page_cursor(n - 1, n, 2, false),
        "one page up from the end"
    );
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
        "the aim stays truthful through the clamp and the return"
    );
}

#[test]
fn a_page_is_one_honest_step_before_the_renderer_has_drawn() {
    // tree_h = 0 (no frame yet — a key can land before the first draw):
    // the page degrades to one step, never a divide-by-zero or a jump
    // past the end.
    let (mut ui, board, aim) = aimed_ui();
    ui.tree_h = 0;
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageDown)).unwrap();
    assert_eq!(ui.tree_idx, aim + 1, "page 0 = one step");
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::PageUp)).unwrap();
    assert_eq!(ui.tree_idx, aim, "back again");
}
