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

/// The ends join the walk (the 1176/1177 dictionary — Home/End reach
/// the first/last VISIBLE row; the card scroll pair g/G stays the
/// card's, so the ends needed their own keys).
#[test]
fn home_end_walk_the_tree_ends_g_g_stay_the_cards_scroll() {
    let (mut ui, board, _aim) = aimed_ui();
    let n = hosts_tree(&board, &ui).len();
    assert!(n >= 2, "the fixture has rows to walk: {n}");
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::End)).unwrap();
    assert_eq!(ui.tree_idx, n - 1, "End is the last visible row");
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&hosts_tree(&board, &ui)[n - 1], &board).as_str()),
        "the aim rides the end row's key"
    );
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::Home)).unwrap();
    assert_eq!(ui.tree_idx, 0, "Home is the first row");
    // g/G stay the card's scroll pair (wave 867): the tree cursor and
    // its aim never move.
    crate::hosts::host_keys(&mut ui, &board, page_key(KeyCode::Char('G'))).unwrap();
    assert_eq!(ui.tree_idx, 0, "G scrolls the card, never the rows");
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&hosts_tree(&board, &ui)[0], &board).as_str()),
        "the aim stays on the head row"
    );
}

// === The journal door's landing (`aim_hosts_at`, wave 879): the
// doc-comment's "unit-tested" promise becomes pins (the 0.14 rule: a
// claim a test does not back is a doc lie waiting to rot). ============

/// Two hosts answering to ONE name: same `name`, different ids (the
/// `agent()` fixture derives the id from the name, so a twin is
/// hand-built).
fn twin(name: &str, id: &str) -> drover_core::AgentInfo {
    let mut a = crate::ui::direct_mode_tests::agent(name);
    a.id = id.into();
    a
}

/// THE landing: a UNIQUE name is an address — the cursor and the card
/// name ONE host (what the journal ⏎ ride promises the operator).
#[test]
fn the_journal_door_lands_on_a_unique_name() {
    let (mut ui, _cap) = ui_with_engine();
    let board = roster(&mut ui, &["kkk", "local"]);
    crate::hosts::aim_hosts_at(&mut ui, &board, "kkk").expect("a unique name is an address");
    assert_eq!(ui.agent_idx, 0, "the card names the aimed host");
    let rows = hosts_tree(&board, &ui);
    assert_eq!(
        rows[ui.tree_idx].agent_idx, 0,
        "the cursor sits on the aimed host's row"
    );
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows[ui.tree_idx], &board).as_str()),
        "the aim carries its key (the reshapes re-seat by it)"
    );
    // And by id, the same landing — the resolver's exact-id leg.
    crate::hosts::aim_hosts_at(&mut ui, &board, "id-local").expect("an exact id is an address");
    assert_eq!(ui.agent_idx, 1, "the id lands on its own host");
}

/// A name answering to SEVERAL hosts is not an address: `Err` with the
/// resolver's words and NO landing — never a silent first-twin ride.
#[test]
fn an_ambiguous_name_refuses_the_ride_without_landing() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("dup", "id-a"), twin("dup", "id-b")];
    }
    let board = ui.board.blocking_read().clone();
    // Pre-aim at the SECOND host: a refusal must move nothing.
    assert!(crate::hosts::focus_host(&mut ui, 1), "the pre-aim lands");
    let before = (ui.agent_idx, ui.tree_idx);
    let err = crate::hosts::aim_hosts_at(&mut ui, &board, "dup")
        .expect_err("an ambiguous name is not an address");
    assert!(
        err.contains("ambiguous"),
        "the resolver's words ride: {err}"
    );
    assert_eq!(
        (ui.agent_idx, ui.tree_idx),
        before,
        "a refused ride lands nowhere (no first-twin fallback)"
    );
}

/// An unknown name is refused with the caller's word (the 841 rule) —
/// the cursor stays put and the journal stays open (its job, not ours).
#[test]
fn an_unknown_name_refuses_the_ride_without_landing() {
    let (mut ui, _cap) = ui_with_engine();
    let board = roster(&mut ui, &["kkk", "local"]);
    assert!(crate::hosts::focus_host(&mut ui, 1), "the pre-aim lands");
    let err = crate::hosts::aim_hosts_at(&mut ui, &board, "ghost")
        .expect_err("an unknown name is not an address");
    assert_eq!(err, "ghost is not in the roster");
    assert_eq!(ui.agent_idx, 1, "the pre-aim survives the refusal");
}

/// Wave 1411: hosts_tree feeds the host rows from the ONE derivation
/// ([Ui::pane_aggregate]) — the aimed host's word rides its live strip
/// (the same panes the [1] sidebar speaks), so the tree's word and the
/// strip's word cannot disagree.
#[test]
fn the_hosts_tree_host_row_speaks_the_aimed_panes_word() {
    let (mut ui, _cap) = ui_with_engine();
    let board = roster(&mut ui, &["kkk", "local"]);
    ui.agent_idx = 0;
    ui.panes = vec![pane("ra:ra0.0", "ra0")];
    // The aimed pane is SEEN and holds a question (the strip's own truth).
    ui.pane_activity.insert(
        pane_key("id-kkk", "ra:ra0.0"),
        PaneActivity {
            state: AgentState::Waiting,
            last_text: String::new(),
        },
    );
    let rows = hosts_tree(&board, &ui);
    let host = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "kkk")
        .expect("the aimed host's row exists");
    assert_eq!(
        host.agg,
        Some(AgentState::Waiting),
        "the aimed host's row speaks its strip's word"
    );
    let other = rows
        .iter()
        .find(|r| r.kind == TreeKind::Host && r.label == "local")
        .expect("the neighbor's row exists");
    assert_eq!(
        other.agg, None,
        "a host with no cached list says NOTHING (no fake ✓)"
    );
}
