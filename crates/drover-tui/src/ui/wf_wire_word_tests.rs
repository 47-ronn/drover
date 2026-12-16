//! The console-offline word (BACKLOG #46 (в), wave 1193): the engine does
//! not tick while the wire is down — a judgment-pending row would sit
//! SILENT until the link returns. The display says what holds the next
//! step: the row's note slot and the detail card speak the wire word ONLY
//! offline, ONLY on a pending state, and ONLY where the engine left no
//! note (the store's note is the engine's last word and wins).

use super::super::detail::wf_detail;
use crate::workflows::row_why;
use crate::workflows::wire_holds_the_next_step;
use drover_core::board::Board;
use drover_core::workflow::Workflow;

const WIRE_WORD: &str = "waiting for the wire — the room judges when it returns";

fn mk(id: &str, state: &str, note: Option<&str>) -> Workflow {
    drover_core::workflow::Workflow {
        id: id.into(),
        name: format!("w{id}"),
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
        note: note.map(String::from),
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    }
}

fn offline_board(w: Workflow) -> Board {
    Board {
        workflows: vec![w],
        connected: false,
        ..Default::default()
    }
}

#[test]
fn the_wire_word_speaks_only_offline_pending_and_silent() {
    // The truth table: offline + pending + no engine note = the words.
    for state in ["armed", "approved", "fired", "verifying"] {
        assert_eq!(
            wire_holds_the_next_step(state, None, false),
            Some(WIRE_WORD),
            "offline {state} with a blank note is held by the wire"
        );
    }
    // Online the engine ticks — the silence is an ordinary wait, not the
    // wire's; the words would be a lie.
    assert_eq!(
        wire_holds_the_next_step("armed", None, true),
        None,
        "online rows never speak the wire word"
    );
    // A human holds the row (needs_human) and a verdict is terminal: the
    // wire is irrelevant to both.
    assert_eq!(
        wire_holds_the_next_step("needs_human:join met (1 source)", None, false),
        None,
        "needs_human is held by a person, not the wire"
    );
    assert_eq!(
        wire_holds_the_next_step("ended:done", None, false),
        None,
        "an ended row is terminal"
    );
    // The engine's last word wins: the 969 witness (and any note) stays.
    assert_eq!(
        wire_holds_the_next_step(
            "armed",
            Some("waiting: 0/1 sources terminal — src ghost unreachable: not connected"),
            false
        ),
        None,
        "a store note outranks the wire word"
    );
    // Blank whitespace is silence.
    assert_eq!(
        wire_holds_the_next_step("armed", Some("  "), false),
        Some(WIRE_WORD),
        "a blank note is silence"
    );
}

#[test]
fn the_row_speaks_the_wire_offline_and_the_note_online() {
    // Offline + blank note: the row's why slot carries the wire word.
    let why = row_why("armed", None, false);
    assert_eq!(
        why.as_deref(),
        Some(WIRE_WORD),
        "the offline armed row says what holds it: {why:?}"
    );

    // Online the same row is silent (nothing to say — the engine ticks).
    assert_eq!(
        row_why("armed", None, true),
        None,
        "online rows never carry the wire word"
    );

    // Offline + a store note: the engine's last word rides, not the wire.
    let why = row_why(
        "armed",
        Some("waiting: 0/1 sources terminal — src ghost unreachable: x"),
        false,
    );
    assert_eq!(
        why.as_deref(),
        Some("waiting: 0/1 sources terminal — src ghost unreachable: x"),
        "the note outranks the wire word on the row: {why:?}"
    );
    // Online + a note: the one-line note (the note_oneline collapse).
    let why = row_why("armed", Some("failed: boom\n  detail"), true);
    assert_eq!(
        why.as_deref(),
        Some("failed: boom detail"),
        "the note collapses to one row line online: {why:?}"
    );
}

#[test]
fn the_detail_card_speaks_the_wire_where_the_note_would_be() {
    // Offline + blank note: the card's note line says the wire word.
    let board = offline_board(mk("a", "armed", None));
    let text = wf_detail(&board.workflows[0].clone(), &board)
        .lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains(&format!("note    {WIRE_WORD}")),
        "the card names the wire in the note slot: {text}"
    );

    // Online: no such line (the card keeps the engine's truth only).
    let mut board = offline_board(mk("a", "armed", None));
    board.connected = true;
    let text = wf_detail(&board.workflows[0].clone(), &board)
        .lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !text.contains("waiting for the wire"),
        "the online card never says the wire word: {text}"
    );

    // Offline + a store note: the note rides verbatim, the wire word does
    // not replace it.
    let board = offline_board(mk("a", "armed", Some("src ghost unreachable: x")));
    let text = wf_detail(&board.workflows[0].clone(), &board)
        .lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("note    src ghost unreachable: x") && !text.contains(WIRE_WORD),
        "the note outranks the wire word on the card: {text}"
    );
}
