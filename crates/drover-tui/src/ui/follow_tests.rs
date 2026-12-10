
//! The announce's last mile (waves 787–791): the ◐ toast says WHERE a
//! question is held; ctrl+n puts the cursor on it. The walk runs on the
//! aimed agent's pane states (the peek keeps them fresh on every view);
//! the landing is a real select_pane — the same honest re-aim any
//! operator click gets.

use super::direct_mode_tests::ui_with_engine;
use super::*;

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

fn ctrl_n() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)
}

#[test]
fn ctrl_n_walks_the_strip_and_lands_on_the_waiting_pane() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![
        pane("ra:shell.0", "0"),
        pane("ra:shell.1", "1"),
        pane("ra:shell.2", "2"),
    ];
    // The strip's own data: 0 idle, 1 holds a question, 2 idle.
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.note_pane_text(
        "id-local", // the walk reads the id keyspace (wave 912)
        "ra:shell.1",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    ui.note_pane_text("id-local", "ra:shell.2", "bash", "kkk@host$", false);
    ui.select_pane(0);
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(
        ui.view,
        View::Screen,
        "the screen is where the answer lives"
    );
    assert_eq!(ui.pane_idx, 1, "the cursor sits on the question");
    assert_eq!(
        ui.pane_sel.as_deref(),
        Some("ra:shell.1"),
        "the pin follows (the strip refresh keeps the aim)"
    );
    // Pressing again: the question is still the only one — the walk
    // lands back on it, honestly (no lying "no waiting panes" while ◐
    // is on the aimed pane).
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(ui.pane_idx, 1);
    assert!(
        ui.toasts.iter().all(|t| !t.text.contains("no waiting")),
        "no honest-empty lie while a question is held: {:?}",
        ui.toasts
    );
    // The question answered: the same key now speaks the honest empty.
    ui.note_pane_text("id-local", "ra:shell.1", "bash", "kkk@host$", false);
    let toasts_before = ui.toasts.len();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(ui.pane_idx, 1, "nobody waits — the selection stays put");
    assert_eq!(
        ui.toasts.len(),
        toasts_before + 1,
        "the honest empty speaks"
    );
    assert!(
        ui.toasts
            .last()
            .unwrap()
            .text
            .contains("no waiting panes on local"),
        "{:?}",
        ui.toasts.last().unwrap().text
    );
}

#[test]
fn ctrl_n_from_the_board_lands_the_screen_on_the_question() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0"), pane("ra:shell.1", "1")];
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.note_pane_text(
        "id-local", // the walk reads the id keyspace (wave 912)
        "ra:shell.1",
        "bash",
        "kkk@host$\napprove? [y/n]",
        false,
    );
    ui.select_pane(0);
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(ui.view, View::Screen, "the key carries you to the screen");
    assert_eq!(ui.pane_idx, 1, "the question holds the cursor");
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:shell.1"));
}

#[test]
fn ctrl_n_in_direct_mode_belongs_to_the_agent() {
    // Direct mode is the agent's keyboard: the console verb must not
    // steal the chord (the branch sits behind the direct handover).
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0"), pane("ra:shell.1", "1")];
    ui.note_pane_text(
        "id-local", // the walk reads the id keyspace (wave 912)
        "ra:shell.1",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    ui.select_pane(0);
    ui.direct = true;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert!(ui.direct, "still the agent's keyboard");
    assert_eq!(ui.pane_idx, 0, "the cursor did not move");
    assert!(
        ui.toasts.is_empty(),
        "the console said nothing: {:?}",
        ui.toasts
    );
}
