
//! The tree cursor's STEP and PAGE contracts (waves 779/803, pinned
//! wave 936): one step serves j/k AND the wheel (the 779 router pin
//! above), and it must clamp at both ends, re-key the aim to the row
//! it landed on (the 784 reshape contract) and carry the focus with
//! it (the 649 class — the card and the verbs follow the cursor,
//! never the reverse). The page rides the RENDERER-published height
//! (tree_h — the screen_h pattern) and re-seats exactly like a step;
//! before the first paint (tree_h 0) the page is ONE row — not a
//! const, not zero.

use super::hosts_card_tests::{agent, busy_board, draw};
use super::*;

#[test]
fn the_step_clamps_at_both_ends_and_rekeys_the_landed_row() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut b = busy_board();
    b.agents.push(agent("a2", "loc", true));
    ui.view = View::Hosts;
    draw(&mut ui, &b, 110, 16);
    let rows = hosts_tree(&b, &ui);
    let n = rows.len();
    assert!(n >= 2, "two host rows to walk: {n}");
    for _ in 0..n {
        crate::hosts::step_tree_cursor(&mut ui, &b, true);
    }
    assert_eq!(ui.tree_idx, n - 1, "j clamps at the last row");
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows[n - 1], &b).as_str()),
        "the aim re-keyed to the landed row"
    );
    for _ in 0..n {
        crate::hosts::step_tree_cursor(&mut ui, &b, false);
    }
    assert_eq!(ui.tree_idx, 0, "k clamps at the first row");
    assert_eq!(
        ui.tree_sel.as_deref(),
        Some(tree_key(&rows[0], &b).as_str()),
        "and back at the top the aim is the first row's key"
    );
}

#[test]
fn the_step_carries_the_focus_with_the_cursor() {
    // The 649 class: the cursor is the single source of truth. One
    // step onto the second host's row moves agent_idx with it — the
    // card, the verbs and the tree shape all follow ONE field. The
    // focus reads the UI'S OWN board (the live path keeps it synced
    // with the engine's), so the pin syncs it the same way.
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut b = busy_board();
    b.agents.push(agent("a2", "loc", true));
    ui.view = View::Hosts;
    *ui.board.blocking_write() = b.clone();
    draw(&mut ui, &b, 110, 16);
    assert_eq!(ui.agent_idx, 0, "starts on the first host");
    crate::hosts::step_tree_cursor(&mut ui, &b, true);
    let idx = ui.agent_idx;
    assert_eq!(
        b.agents[idx].id, "a2",
        "the focus moved onto the row's host"
    );
}

#[test]
fn the_page_rides_the_painted_height_and_reseats_like_a_step() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut b = busy_board();
    b.agents.push(agent("a2", "loc", true));
    b.agents.push(agent("a3", "third", true));
    ui.view = View::Hosts;
    *ui.board.blocking_write() = b.clone();
    draw(&mut ui, &b, 110, 16);
    let n = hosts_tree(&b, &ui).len();
    assert!(n >= 3, "three host rows to page: {n}");
    // Before the first paint (tree_h 0): the page is ONE row.
    ui.tree_h = 0;
    crate::hosts::page_tree_cursor(&mut ui, &b, true);
    assert_eq!(ui.tree_idx, 1, "tree_h 0 pages by one, not by zero");
    // The painted height IS the page (the screen_h pattern): PgDn
    // rides tree_h, clamped at the last row.
    ui.tree_h = 2;
    crate::hosts::page_tree_cursor(&mut ui, &b, true);
    assert_eq!(ui.tree_idx, (1 + 2).min(n - 1), "PgDn rides tree_h");
    // PgUp rides the same page back: two rows up from the clamp.
    crate::hosts::page_tree_cursor(&mut ui, &b, false);
    assert_eq!(ui.tree_idx, 0, "PgUp rides the same page back");
    let rows = hosts_tree(&b, &ui);
    let sel = ui.tree_sel.clone();
    assert_eq!(
        sel.as_deref(),
        Some(tree_key(&rows[ui.tree_idx], &b).as_str()),
        "the page re-seats like a step: the aim is the landed row"
    );
}
