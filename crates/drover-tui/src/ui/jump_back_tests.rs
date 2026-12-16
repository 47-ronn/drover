//! The jump-back pins (ctrl+o) on the REAL router: the honest zero on a
//! fresh console, the flip-flop between the two last places (agent + pane,
//! landing through the pending jump), the pane-level flip on one host, the
//! gone host that holds its way back, the already-there refusal, and the
//! landing that must not steal the record.

#![cfg(test)]

use super::*;
use crate::ui::key_close_tests::bare_ui;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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

fn agent(id: &str, name: &str) -> drover_core::AgentInfo {
    drover_core::AgentInfo {
        id: id.into(),
        name: name.into(),
        mode: drover_core::remote_agents_shared::AgentMode::Bypass,
        os: "linux".into(),
        arch: "x86_64".into(),
        hostname: "h".into(),
        tags: Vec::new(),
        platform: Default::default(),
        version: "0.1.52".into(),
        autonomous: true,
        accepts_commands: true,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

/// A console aimed at host A's first pane, with a roster of two hosts.
fn ui_on_a() -> Ui {
    let mut ui = bare_ui();
    let board = ui.board.blocking_read().clone();
    let mut agents = board.agents.clone();
    agents.push(agent("id-a", "local"));
    agents.push(agent("id-b", "kkk"));
    *ui.board.blocking_write() = drover_core::Board {
        agents,
        ..board.clone()
    };
    ui.sel_id = "id-a".into();
    ui.sel_name = "local".into();
    ui.strip_host = Some("id-a".into());
    ui.panes = vec![pane("ra:0.0", "0"), pane("ra:0.1", "1")];
    ui.pane_idx = 0;
    ui.pane_sel = Some("ra:0.0".into());
    ui
}

fn ctrl_o() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL)
}

/// First press on a fresh console: nothing is recorded — the honest zero,
/// no churn, the place and the record untouched.
#[test]
fn the_first_ctrl_o_speaks_and_keeps_the_place() {
    let mut ui = ui_on_a();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_o()).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no earlier place yet")),
        "the honest zero spoke: {:?}",
        ui.toasts
    );
    assert!(ui.prev_aim.is_none(), "a refused press records nothing");
    assert_eq!(ui.sel_id, "id-a");
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:0.0"));
}

/// THE walk: A(p0) → move to B → B's list lands (pB aimed) → ctrl+o jumps
/// back to A p0 through the pending jump → the landing consumes it →
/// ctrl+o again walks forward to B — the ping-pong, each leg recorded.
#[test]
fn the_flip_flop_walks_the_two_last_places_for_real() {
    let mut ui = ui_on_a();
    let board = ui.board.blocking_read().clone();

    // The operator moves to B (the same door any switch uses); the record
    // takes the place that was left.
    let idx_b = ui.agents().iter().position(|a| a.id == "id-b").unwrap();
    ui.select_agent(idx_b);
    let prev_at_leave = ui.prev_aim.clone().expect("the leave recorded a place");
    assert_eq!(prev_at_leave.agent, "id-a");
    assert_eq!(prev_at_leave.pane.as_deref(), Some("ra:0.0"));

    // B's strip lands and aims its pane — the console now truly stands on
    // B p1.1. (After a switch the cursor CLAMPS to the strip's head: the
    // pin is None, the aimed pane is what pane() names.)
    ui.drain_panes("id-b".into(), Ok(vec![pane("ra:1.1", "1")]));
    assert_eq!(
        ui.pane().map(|p| p.target),
        Some("ra:1.1".to_string()),
        "the strip clamped onto B's pane"
    );

    // ctrl+o: cross-host land through the pending jump, the ctrl+n order.
    handle_key(&mut ui, &board, ctrl_o()).unwrap();
    assert_eq!(ui.sel_id, "id-a", "the screen moved home");
    assert_eq!(
        ui.fleet.pending_jump,
        Some(("id-a".into(), "ra:0.0".into())),
        "the pane aim rides the pending jump"
    );
    let prev_at_return = ui.prev_aim.clone().expect("the return recorded a place");
    assert_eq!(
        prev_at_return.agent, "id-b",
        "the record now names where the chord LEFT"
    );
    assert_eq!(prev_at_return.pane.as_deref(), Some("ra:1.1"));

    // The landing arrives: the pane takes the cursor, the words speak it —
    // and the record must NOT flip onto the destination (the landing is
    // the old move finishing, not a new origin).
    ui.drain_panes("id-a".into(), Ok(vec![pane("ra:0.0", "0")]));
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:0.0"));
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("→ ra:0.0")),
        "the landing spoke its quiet arrow: {:?}",
        ui.toasts
    );
    let prev_after_landing = ui.prev_aim.clone().expect("the record survived");
    assert_eq!(
        prev_after_landing.agent, "id-b",
        "the landing must not steal the record"
    );
    assert_eq!(prev_after_landing.pane.as_deref(), Some("ra:1.1"));

    // And the chord walks FORWARD again — the flip-flop.
    handle_key(&mut ui, &board, ctrl_o()).unwrap();
    assert_eq!(ui.sel_id, "id-b");
    assert_eq!(
        ui.fleet.pending_jump,
        Some(("id-b".into(), "ra:1.1".into()))
    );
}

/// The pane-level flip on ONE host: moving between panes records the pane
/// place, and ctrl+o lands on it without leaving the host.
#[test]
fn the_same_host_flip_walks_panes_and_stays_on_the_host() {
    let mut ui = ui_on_a();
    let board = ui.board.blocking_read().clone();
    ui.select_pane(1);
    let prev = ui.prev_aim.clone().expect("the pane move recorded");
    assert_eq!(prev.agent, "id-a");
    assert_eq!(prev.pane.as_deref(), Some("ra:0.0"), "the pane left behind");
    handle_key(&mut ui, &board, ctrl_o()).unwrap();
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:0.0"), "walked back a pane");
    assert_eq!(ui.sel_id, "id-a", "no host change");
    assert!(ui.fleet.pending_jump.is_none(), "a live pane lands at once");
    // And the record flipped: the next chord walks forward to ra:0.1.
    let prev = ui.prev_aim.clone().expect("the flip recorded");
    assert_eq!(prev.pane.as_deref(), Some("ra:0.1"));
}

/// The recorded host left the roster: the refusal names it (the words ride
/// in the record) and the record HOLDS — hosts rejoin.
#[test]
fn a_gone_host_names_itself_and_holds_the_record() {
    let mut ui = ui_on_a();
    let board = ui.board.blocking_read().clone();
    ui.prev_aim = Some(crate::jump_back::PrevAim {
        agent: "id-x".into(),
        name: "ghost".into(),
        pane: Some("ra:9.9".into()),
    });
    handle_key(&mut ui, &board, ctrl_o()).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost left the roster")),
        "the refusal named the departed: {:?}",
        ui.toasts
    );
    let kept = ui.prev_aim.expect("the record held");
    assert_eq!(kept.agent, "id-x", "the way back holds until it returns");
    assert_eq!(ui.sel_id, "id-a", "the standing place never moved");
}

/// The record IS the standing place: words, no move, no churn.
#[test]
fn already_there_refuses_without_churn() {
    let mut ui = ui_on_a();
    let board = ui.board.blocking_read().clone();
    ui.prev_aim = Some(crate::jump_back::PrevAim {
        agent: "id-a".into(),
        name: "local".into(),
        pane: Some("ra:0.0".into()),
    });
    handle_key(&mut ui, &board, ctrl_o()).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("you are at the earlier place")),
        "the refusal spoke: {:?}",
        ui.toasts
    );
    let kept = ui.prev_aim.expect("the record stayed");
    assert_eq!(kept.pane.as_deref(), Some("ra:0.0"));
    assert_eq!(ui.pane_sel.as_deref(), Some("ra:0.0"));
}

/// The help sells the chord (F1 must name every key the router honors).
#[test]
fn the_help_names_the_jump_back_chord() {
    assert!(
        crate::help::HELP.contains("ctrl+o"),
        "F1 names ctrl+o and its words"
    );
}
