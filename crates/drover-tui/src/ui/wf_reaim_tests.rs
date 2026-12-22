//! The board cursor follows ITS workflow through a re-sort (the
//! agents' sel_name lesson, board edition): rows re-sort on every
//! publish (state sections move), so a bare index slides onto a
//! different workflow while the operator is aiming — `y` would
//! approve a stranger. The tick re-aims by the recorded id through
//! the same rows the cursors speak.

use super::*;
use crate::ui::direct_mode_tests::ui_with_engine;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn board_two(a_state: &str, b_state: &str) -> Board {
    let mk = |id: &str, name: &str, state: &str| drover_core::workflow::Workflow {
        id: id.into(),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: state.into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    Board {
        workflows: vec![mk("a", "wA", a_state), mk("b", "wB", b_state)],
        ..Default::default()
    }
}

/// THE pin: the operator aims at `b` (second parked row); a peer
/// approval moves `a` out of NEEDS YOU, the rows re-sort to [b, a] —
/// the cursor must still name `b`. The bare index stayed at 1 and
/// pointed at `a`: a later `y` approved a stranger.
#[test]
fn the_board_cursor_follows_its_workflow_through_a_re_sort() {
    let (mut ui, _cap) = ui_with_engine();
    let first = board_two("needs_human", "needs_human");
    ui.record_wf_sel(&first, 1);
    assert_eq!(ui.wf_sel_id, "b");
    let after = board_two("fired", "needs_human");
    let rows = board_rows(&after);
    assert_eq!(
        rows.iter().map(|(w, _)| w.id.as_str()).collect::<Vec<_>>(),
        ["b", "a"],
        "the publish re-sorted the sections"
    );
    ui.retarget_workflow(&after);
    assert_eq!(ui.wf_idx, 0, "the cursor moved WITH b");
    assert_eq!(
        rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
        Some("b"),
        "the cursor still names the aimed workflow"
    );
}

/// THE pin: the keyboard LANDING on the board aims the highlighted row
/// as a real selection. Tab into [2] (the real router): the ▸ the
/// operator reads is recorded; a workflow arming above before the first
/// movement re-sorts the rows and the tick re-aims — the aim stays on
/// the row that was read. The old world left wf_sel_id empty on
/// landing: the bare index slid onto the stranger and `y` approved it.
#[test]
fn a_landing_on_the_board_aims_the_highlighted_row() {
    let (mut ui, _cap) = ui_with_engine();
    let first = board_two("needs_human", "needs_human");
    ui.board.blocking_write().workflows = first.workflows.clone();
    ui.view = View::Screen;
    handle_key(&mut ui, &first, key(KeyCode::Tab)).unwrap();
    assert_eq!(ui.view, View::Workflows, "the Tab lands on the board");
    assert_eq!(ui.wf_idx, 0, "the landing highlights the head");
    assert_eq!(ui.wf_sel_id, "a", "the highlight IS the recorded aim");
    // A peer arms a new workflow while the operator reads: the publish
    // sorts the newcomer above (NEEDS YOU, newest first).
    let mk = |id: &str| drover_core::workflow::Workflow {
        id: id.into(),
        name: id.into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "needs_human".into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    let mut after = first.clone();
    after.workflows.insert(0, mk("c"));
    let rows = board_rows(&after);
    assert_eq!(
        rows.iter().map(|(w, _)| w.id.as_str()).collect::<Vec<_>>(),
        ["c", "a", "b"],
        "the newcomer landed above the read row"
    );
    ui.retarget_workflow(&after);
    assert_eq!(ui.wf_idx, 1, "the cursor moved WITH a");
    assert_eq!(
        rows.get(ui.wf_idx).map(|(w, _)| w.id.as_str()),
        Some("a"),
        "y still names the row the operator read"
    );
}

/// The digit jump lands the same law: `2` from [3] records the aim, and
/// pressing `2` ON the board re-records the current aim (the pin stays
/// fresh). An empty board lands bare: nothing to pin, no panic.
#[test]
fn the_digit_landing_records_and_an_empty_board_lands_bare() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_two("needs_human", "needs_human");
    ui.board.blocking_write().workflows = board.workflows.clone();
    ui.view = View::Hosts;
    handle_key(&mut ui, &board, key(KeyCode::Char('2'))).unwrap();
    assert_eq!(ui.view, View::Workflows);
    assert_eq!(ui.wf_sel_id, "a", "the digit landing records the aim");
    handle_key(&mut ui, &board, key(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('2'))).unwrap();
    assert_eq!(ui.wf_idx, 1);
    assert_eq!(ui.wf_sel_id, "b", "the re-landing refreshes the pin");
    // Empty board: the landing stores the empty identity; the tick's
    // retarget bails (the documented no-pin world).
    let empty = Board::default();
    handle_key(&mut ui, &empty, key(KeyCode::Char('2'))).unwrap();
    assert!(ui.wf_sel_id.is_empty(), "nothing to pin on an empty board");
    ui.retarget_workflow(&empty);
    assert_eq!(ui.wf_idx, 0, "the bare cursor clamps to the empty board");
}

/// A workflow gone from the board unpins the cursor and clamps it in
/// range; the second tick stays quiet (idempotent, no toast spam).
#[test]
fn a_workflow_leaving_the_board_clamps_and_unpins() {
    let (mut ui, _cap) = ui_with_engine();
    let first = board_two("needs_human", "needs_human");
    ui.record_wf_sel(&first, 1);
    let gone = board_two("ended:ok", "ended:ok");
    let mut gone = gone;
    gone.workflows.pop(); // only `a` remains
    ui.retarget_workflow(&gone);
    assert!(ui.wf_sel_id.is_empty(), "the gone identity unpins");
    assert_eq!(ui.wf_idx, 0, "the cursor clamped into what remains");
    ui.retarget_workflow(&gone);
    assert!(ui.wf_sel_id.is_empty(), "the second tick stays quiet");
}

/// A filter that hides the watched row leaves the narrowed list
/// alone — the identity stays recorded for when the filter clears.
#[test]
fn a_filter_hiding_the_watched_row_leaves_the_shown_list_alone() {
    let (mut ui, _cap) = ui_with_engine();
    let first = board_two("needs_human", "needs_human");
    ui.record_wf_sel(&first, 1);
    let after = board_two("fired", "needs_human");
    ui.wf_idx = 0;
    ui.wf_filter.set_text("wA"); // shows only `a`; hides the watched `b`
    ui.wf_filter.typing = false;
    ui.retarget_workflow(&after);
    assert_eq!(ui.wf_idx, 0, "the narrowed list keeps its cursor");
    assert_eq!(ui.wf_sel_id, "b", "the identity survives the filter");
}

/// The real key path records what it moves onto (the wheel and the
/// jump share record_wf_sel — one writer, one truth).
#[test]
fn the_cursor_records_what_it_moves_onto() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_two("needs_human", "needs_human");
    ui.view = View::Workflows;
    handle_key(&mut ui, &board, key(KeyCode::Char('j'))).unwrap();
    assert_eq!(ui.wf_idx, 1);
    assert_eq!(ui.wf_sel_id, "b", "j recorded the workflow under it");
    handle_key(&mut ui, &board, key(KeyCode::Char('k'))).unwrap();
    assert_eq!(ui.wf_idx, 0);
    assert_eq!(ui.wf_sel_id, "a");
}

/// The ends join the walk (the 1176/1177 dictionary: Home/End reach the
/// SHOWN ends on every LIST — the board's list mode was the last one
/// without them). The TYPING line keeps its editor caret (the pinned
/// 794 contract: the board's query edits mid-line like every typed
/// line — Home/End are the editor's there); an APPLIED filter (the
/// caret gone) narrows the ends to the SHOWN set — never a hidden row.
#[test]
fn home_end_walk_the_shown_ends_list_and_applied_filter() {
    let (mut ui, _cap) = ui_with_engine();
    let board = board_two("needs_human", "needs_human");
    ui.view = View::Workflows;
    handle_key(&mut ui, &board, key(KeyCode::End)).unwrap();
    assert_eq!(ui.wf_idx, 1, "End is the shown tail");
    assert_eq!(ui.wf_sel_id, "b", "the aim rides the tail's identity");
    handle_key(&mut ui, &board, key(KeyCode::Home)).unwrap();
    assert_eq!(ui.wf_idx, 0, "Home is the shown head");
    // Typing keeps the editor's caret grammar (the pinned 794 contract):
    // Home/End under the caret move the CARET, never the rows.
    ui.wf_filter.typing = true;
    ui.wf_filter.set_text("wB");
    handle_key(&mut ui, &board, key(KeyCode::End)).unwrap();
    assert_eq!(ui.wf_idx, 0, "the caret's End never walks rows");
    assert!(ui.wf_filter.typing, "the caret keys never close the line");
    // An applied filter (the caret gone) narrows the ends: "wB" shows
    // only b — the ends are that one row's ends, never a hidden row's.
    ui.wf_filter.typing = false;
    handle_key(&mut ui, &board, key(KeyCode::End)).unwrap();
    assert_eq!(ui.wf_idx, 0, "the narrowed list's tail");
    handle_key(&mut ui, &board, key(KeyCode::Home)).unwrap();
    assert_eq!(ui.wf_idx, 0, "the narrowed list's head");
    assert_eq!(ui.wf_sel_id, "b");
}
