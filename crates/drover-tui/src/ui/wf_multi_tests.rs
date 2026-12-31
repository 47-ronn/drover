//! The board's multi-select (compozy's selection bar): `Space` marks the row
//! under the cursor, `A` marks the SHOWN rows (again clears), `Esc` peels the
//! marks before it leaves the view, and `X` cancels the ACTIVE part of the
//! selection in ONE confirm with ONE summary verdict. Pins the routing on
//! the REAL handler (the workflow_filter_tests grammar) so the "dead key"
//! and "silent verb" classes cannot regrow here.
use super::*;
use crate::workflows::MULTI_EMPTY_WORDS;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

fn press(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn esc() -> KeyEvent {
    press(KeyCode::Esc)
}

/// A gated workflow parked on the human (`needs_human` is active — `X`
/// asks about it); `ending` != None makes the row ENDED (never asked).
fn wf(id: &str, name: &str, state: &str) -> drover_core::workflow::Workflow {
    drover_core::workflow::Workflow {
        id: id.into(),
        name: name.into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: true,
        state: state.into(),
        iterations: 0,
        fired_task: None,
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    }
}

/// Two parked rows + one ended row on the board AND in the store (the
/// verbs act on the board truth; the verdicts land in the store).
fn three_rows() -> Ui {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let rows = vec![
        wf(
            "w-a",
            "alpha",
            "needs_human:no sources — the join is vacuously met",
        ),
        wf(
            "w-b",
            "beta",
            "needs_human:no sources — the join is vacuously met",
        ),
        wf("w-c", "gamma", "ended:done"),
    ];
    for w in &rows {
        let _ = ui.store.insert(w);
    }
    {
        let mut b = ui.board.blocking_write();
        b.workflows = rows;
    }
    ui.view = View::Workflows;
    ui
}

fn board_of(ui: &Ui) -> Board {
    ui.board.blocking_read().clone()
}

#[test]
fn space_marks_the_row_under_the_cursor_and_again_unmarks() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    assert_eq!(
        ui.wf_multi,
        vec!["w-a".to_string()],
        "the cursor's row is marked"
    );
    // The mark survives a walk (ids, not places) and a second Space unmarks.
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    assert_eq!(
        ui.wf_multi,
        vec!["w-a".to_string(), "w-b".to_string()],
        "the walk did not move the marks, the new row joined"
    );
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    assert_eq!(
        ui.wf_multi,
        vec!["w-a".to_string(), "w-b".to_string(), "w-c".to_string()],
        "the ENDED row marks too — X refuses it honestly later"
    );
    handle_key(&mut ui, &board, press(KeyCode::Char('k'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    assert_eq!(
        ui.wf_multi,
        vec!["w-a".to_string(), "w-c".to_string()],
        "Space toggles off"
    );
}

#[test]
fn a_marks_every_shown_row_and_pressed_again_clears_the_set() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char('A'))).unwrap();
    assert_eq!(
        ui.wf_multi,
        vec!["w-a".to_string(), "w-b".to_string(), "w-c".to_string()],
        "all three shown rows are marked"
    );
    handle_key(&mut ui, &board, press(KeyCode::Char('A'))).unwrap();
    assert!(
        ui.wf_multi.is_empty(),
        "the second press is Clear selection"
    );
}

#[test]
fn a_selects_only_the_shown_rows_when_a_filter_narrows_the_board() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    for c in "bet".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('A'))).unwrap();
    assert_eq!(
        ui.wf_multi,
        vec!["w-b".to_string()],
        "a narrowed board selects its own — the hidden rows stay unmarked"
    );
}

#[test]
fn esc_peels_the_marks_before_it_leaves_the_view() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char('A'))).unwrap();
    assert!(!ui.wf_multi.is_empty());
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.wf_multi.is_empty(), "the first esc clears the marks");
    assert_eq!(ui.view, View::Workflows, "the view did not jump");
    handle_key(&mut ui, &board, esc()).unwrap();
    assert_eq!(ui.view, View::Screen, "the second esc walks home as before");
}

#[test]
fn x_with_no_marks_speaks_and_asks_nothing() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
    assert!(ui.modal.is_none(), "no confirm on an empty selection");
    assert_eq!(
        ui.toasts.last().map(crate::ui::Toast::text),
        Some(MULTI_EMPTY_WORDS),
        "the refusal teaches the grammar"
    );
}

#[test]
fn x_asks_only_the_active_rows_and_one_summary_says_what_happened() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char('A'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("the batch confirm opened");
    };
    assert!(
        question.starts_with("cancel 2 workflows?"),
        "the ask names its own count, the ended row is not a doomed question: {question}"
    );
    assert!(
        question.contains("alpha") && question.contains("beta"),
        "the ask names the rows"
    );
    // The yes: both parked rows cancel in the store; the ended row keeps its
    // verdict; ONE summary toast names the counts; the marks are consumed.
    handle_key(&mut ui, &board, press(KeyCode::Char('y'))).unwrap();
    assert!(ui.modal.is_none(), "the confirm closed");
    for id in ["w-a", "w-b"] {
        let stored = ui.store.get(id).unwrap().expect("the row survives");
        assert!(
            stored.state.starts_with("ended:cancelled"),
            "{id} cancelled"
        );
    }
    let c = ui
        .store
        .get("w-c")
        .unwrap()
        .expect("the ended row survives");
    assert!(
        c.state.starts_with("ended:done"),
        "the standing verdict was not rewritten"
    );
    assert_eq!(
        ui.toasts.last().map(crate::ui::Toast::text),
        Some("cancelled 2"),
        "one summary — the verdict matches the ask it answers (the ask already named its count)"
    );
    assert!(ui.wf_multi.is_empty(), "the selection's verb is spent");
    assert_eq!(
        ui.locally_cancelled_wf,
        vec!["w-a".to_string(), "w-b".to_string()],
        "the quiet set joins per cancelled id"
    );
}

#[test]
fn x_refuses_honestly_when_nothing_selected_is_active() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    // Mark ONLY the ended row: j j Space (w-a, w-b, w-c — the third press
    // marks w-c; walk back twice and unmark the parked two).
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('X'))).unwrap();
    assert!(ui.modal.is_none(), "no confirm whose yes is a no-op");
    let words = ui.toasts.last().map(crate::ui::Toast::text).unwrap();
    assert!(
        words.contains("nothing active among 1 selected"),
        "the refusal names the counts: {words}"
    );
    assert!(!ui.wf_multi.is_empty(), "a refused verb consumes nothing");
}

#[test]
fn c_with_no_ended_rows_speaks_and_asks_nothing() {
    let mut ui = three_rows();
    // A live board (two parks + the done row rewired to armed) refuses the
    // sweep honestly.
    {
        let mut b = ui.board.blocking_write();
        b.workflows[2].state = "armed".into();
    }
    let board = board_of(&ui);
    handle_key(&mut ui, &board, press(KeyCode::Char('c'))).unwrap();
    assert!(ui.modal.is_none(), "no confirm on an empty pile");
    assert_eq!(
        ui.toasts.last().map(crate::ui::Toast::text),
        Some("nothing ended to clear")
    );
}

#[test]
fn c_asks_once_about_the_whole_pile_and_the_yes_sweeps_the_store() {
    let mut ui = three_rows();
    let board = board_of(&ui);
    // A mark rides an ended row: the sweep drops it with its row (the
    // title's count stays honest without waiting for a tick).
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    assert_eq!(ui.wf_multi, vec!["w-c".to_string()]);
    handle_key(&mut ui, &board, press(KeyCode::Char('c'))).unwrap();
    let Some(Modal::Confirm { question, .. }) = &ui.modal else {
        panic!("the sweep confirm opened");
    };
    assert!(
        question.starts_with("clear 1 ended workflows?"),
        "the ask names the count: {question}"
    );
    assert!(
        question.contains("drover log"),
        "the ask names where the trails stay"
    );
    handle_key(&mut ui, &board, press(KeyCode::Char('y'))).unwrap();
    assert!(ui.modal.is_none(), "the confirm closed");
    assert!(
        ui.store.get("w-c").unwrap().is_none(),
        "the ended row is swept"
    );
    assert!(
        ui.store.get("w-a").is_ok() && ui.store.get("w-a").unwrap().is_some(),
        "the parked rows are never in the broom's path"
    );
    assert_eq!(
        ui.toasts.last().map(crate::ui::Toast::text),
        Some("cleared 1 ended"),
        "the store's own count answers"
    );
    assert!(ui.wf_multi.is_empty(), "the mark dropped with its row");
    // The sweep speaks in the F3 journal too (the operator's decision —
    // the 884 mouth).
    let j = ui.board.blocking_read().journal.clone();
    assert!(
        j.iter().any(|l| l.line.contains("swept 1 ended workflows")),
        "the journal says the sweep: {:?}",
        j.iter().map(|l| &l.line).collect::<Vec<_>>()
    );
}

#[test]
fn the_help_sells_the_selection_grammar() {
    assert!(
        crate::help::HELP.contains("Space marks a row"),
        "F1 names the selection key"
    );
    assert!(
        crate::help::HELP.contains("X cancels the selection"),
        "F1 names the batch verb"
    );
    assert!(
        crate::help::HELP.contains("c sweeps the ENDED rows"),
        "F1 names the broom"
    );
}
