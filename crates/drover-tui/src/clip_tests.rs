//! Wave 1151: the clip family — the console holds what it copies, and
//! ctrl+v pastes the held text into the compose line. Every yank rides
//! the one mouth (`yank_out`); the chord is free everywhere else (direct
//! mode never sees it — ctrl+v there is the pane's C-v byte, the 1014
//! law).

#![cfg(test)]

use crate::ui::{handle_key, key_close_tests::bare_ui, View};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

/// Capture patience (the storm law, ui/freeze_tests wording): the wait
/// rides an in-process worker that answers in µs on an idle machine,
/// but a loaded machine schedules everyone late — the deadline exists
/// so a broken worker FAILS instead of hanging, and it must survive
/// that storm. 30 s still bounds the red.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

fn pane_ui() -> crate::ui::Ui {
    let mut ui = bare_ui();
    ui.view = View::Screen;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui
}

/// The round trip IS the feature: copy mode's `y` yanks the line out to
/// the system clipboard AND holds it inside the console — ctrl+v lands
/// it in the compose line, caret-ready, without ever leaving drover.
#[test]
fn the_yank_holds_and_ctrl_v_pastes_into_the_compose_line() {
    let mut ui = pane_ui();
    ui.screen = "the failing check ALPHA1151".into();
    ui.screen_h = 10;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_some(), "F2 enters copy mode");
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.copy.is_none(), "y yanks and exits");
    assert_eq!(
        ui.clip, "the failing check ALPHA1151",
        "the console holds what it copied"
    );
    assert!(
        ui.toasts.iter().any(|t| t.text().contains("ctrl+v pastes")),
        "the yank teaches its own door: {:?}",
        ui.toasts.last().map(|t| t.text())
    );
    // ctrl+v: the held text lands in the compose line.
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(ui.input.as_str(), "the failing check ALPHA1151");
}

/// A draft is never clobbered: the paste lands AT THE CARET (the
/// bracketed-paste contract — paste.rs routes compose through
/// `paste_compose`), so "fix the " + ctrl+v + the held error completes
/// the prompt.
#[test]
fn ctrl_v_pastes_at_the_caret_and_keeps_the_draft() {
    let mut ui = pane_ui();
    ui.screen = "ERR-beta1151".into();
    ui.screen_h = 10;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, key(KeyCode::F(2), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert_eq!(ui.clip, "ERR-beta1151");
    // A draft in the line; the paste appends at the caret (its end).
    ui.input = crate::text_editor::TextEditor::from("fix the ");
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(ui.input.as_str(), "fix the ERR-beta1151");
}

/// Nothing held: the chord says so instead of being a dead key — the
/// advertised-verb law (wave 841) gives an advertised word exactly two
/// honest states, action or words.
#[test]
fn ctrl_v_with_nothing_held_says_so() {
    let mut ui = pane_ui();
    let board = ui.board.blocking_read().clone();
    assert!(ui.clip.is_empty());
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.input.as_str().is_empty(), "the empty line stays empty");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("nothing held — copy-mode y")),
        "the miss speaks: {:?}",
        ui.toasts.last().map(|t| t.text())
    );
}

/// A multi-line yank (V linewise) folds to ONE line on the way in — the
/// compose line's own paste contract (`paste_compose`); the held text
/// survives the paste (idempotent door, herdr's history kept simple).
#[test]
fn the_paste_folds_to_one_line_and_the_clip_survives() {
    let mut ui = pane_ui();
    ui.clip = "two\nlines".into();
    let board = ui.board.blocking_read().clone();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert_eq!(
        ui.input.as_str(),
        "two lines",
        "the compose line takes one line — the fold the bracketed paste does"
    );
    assert_eq!(ui.clip, "two\nlines", "the held text is not consumed");
}

/// Direct mode never sees the chord: ctrl+v is the pane's C-v byte (the
/// byte-decides law) and the held text waits untouched.
#[test]
fn direct_mode_keeps_ctrl_v_the_panes_byte() {
    let (mut ui, cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.clip = "held-gamma1151".into();
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.direct);
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .unwrap();
    let job = cap.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        job,
        (String::new(), false, Some("C-v".into())),
        "the pane's byte"
    );
    assert_eq!(
        ui.clip, "held-gamma1151",
        "the paste is compose's door only"
    );
    assert!(
        ui.input.as_str().is_empty(),
        "direct never touches the compose line"
    );
}

/// The mouse drag's release copies through the SAME mouth: the held slot
/// fills, so drag → ctrl+v is a door too (the 1138 drag path). The
/// geometry is the sel_ui fixture's (mouse.rs): inner origin (27, 2),
/// press (30,5) → release (32,6) yanks "mpt$ \nline f".
#[test]
fn the_drag_release_holds_for_ctrl_v_too() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    ui.view = View::Screen;
    ui.screen = "alpha beta\ngamma delta\nepsilon zeta\nprompt$ \nline five\nline six".into();
    ui.screen_h = 10;
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:1.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "1".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.hit.screen = ratatui::layout::Rect::new(26, 1, 118, 36);
    ui.hit.screen_first_row = 0;
    let board = ui.board.blocking_read().clone();
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let m = |kind: MouseEventKind, col: u16, row: u16| MouseEvent {
        kind,
        column: col,
        row,
        modifiers: KeyModifiers::NONE,
    };
    crate::mouse::handle_mouse(
        &mut ui,
        &board,
        m(MouseEventKind::Down(MouseButton::Left), 30, 5),
    );
    crate::mouse::handle_mouse(
        &mut ui,
        &board,
        m(MouseEventKind::Drag(MouseButton::Left), 32, 6),
    );
    crate::mouse::handle_mouse(
        &mut ui,
        &board,
        m(MouseEventKind::Up(MouseButton::Left), 32, 6),
    );
    assert_eq!(
        ui.clip, "mpt$ \nline f",
        "the drag release holds what it copied"
    );
    handle_key(
        &mut ui,
        &board,
        key(KeyCode::Char('v'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(
        ui.input.as_str().contains("mpt$ "),
        "ctrl+v is a drag door too"
    );
}

/// Every yank site rides the one mouth — a new copy path that emits
/// OSC52 without holding would reopen the "the text exists nowhere
/// inside the console" hole (the 998 scan-guard shape).
#[test]
fn every_yank_site_rides_the_one_mouth() {
    for src in [
        include_str!("copy_mode.rs"),
        include_str!("mouse.rs"),
        include_str!("inbox.rs"),
    ] {
        assert!(
            src.contains("yank_out("),
            "a yank site lost its hold: the file must call yank_out"
        );
        assert!(
            !src.contains("copied {n} chars · OSC52"),
            "a per-site toast is back — the words live in yank_out only"
        );
    }
}
