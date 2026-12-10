
//! Wave 876: the announce hears the WHOLE fleet. A foreign agent's pane
//! that takes a question speaks (quiet, transition-only — the 787 rule
//! rides the same note path), and ctrl+n's last mile reaches the pane it
//! announced ACROSS agents: select_agent lands the console on the
//! asking agent, and the pending jump drops the cursor on the pane when
//! its strip arrives. The aimed agent's own contract (787–791) is
//! untouched — the strip walk still wins.

use super::direct_mode_tests::{agent, ui_with_engine};
use super::*;

fn pane(target: &str, window: &str) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: format!("%{window}"),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

fn ctrl_n() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)
}

fn two_agent_board() -> Vec<drover_core::AgentInfo> {
    vec![agent("local"), agent("kkk")]
}

fn foreign_text(
    text: &str,
) -> std::result::Result<drover_core::remote_agents_shared::CommandResult, String> {
    Ok(drover_core::remote_agents_shared::CommandResult::PaneText { text: text.into() })
}

#[test]
fn the_fleet_roster_walks_roster_order_skipping_the_aimed_and_send_only() {
    let mut roster = vec![agent("local"), agent("drover"), agent("kkk")];
    roster[1].accepts_commands = false; // the console's own send-only peer
                                        // The aimed argument is the agent's ID (the wave-912 keyspace).
    let polled: Vec<&str> = Ui::fleet_roster(&roster, "id-local")
        .into_iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(
        polled,
        vec!["kkk"],
        "the aimed agent is out, the send-only peer is out, roster order kept"
    );
}

#[test]
fn the_fleet_targets_walk_foreign_live_panes_only() {
    let (mut ui, _cap) = ui_with_engine();
    let mut roster = vec![agent("local"), agent("kkk")];
    // The cache keys IDS (the wave-912 keyspace): kkk's list lives
    // under kkk's id.
    ui.fleet.panes.insert(
        "id-kkk".into(),
        vec![pane("ra:shell.0", "0"), pane("ra:shell.9", "9")],
    );
    // A dead pane asks nothing — the walk skips it.
    let mut dead = pane("ra:dead.0", "d");
    dead.dead = true;
    ui.fleet.panes.get_mut("id-kkk").unwrap().push(dead);
    // An agent that left the roster keeps no cache entry alive.
    ui.fleet
        .panes
        .insert("id-gone".into(), vec![pane("g:a.0", "0")]);
    roster.retain(|a| a.name != "gone");
    let targets = ui.fleet_peek_targets(&roster, "id-local");
    assert_eq!(
        targets,
        vec![
            ("id-kkk".to_string(), "ra:shell.0".to_string()),
            ("id-kkk".to_string(), "ra:shell.9".to_string()),
        ],
        "roster order, dead panes skipped, departed agents skipped; the pairs carry ids"
    );
}

#[test]
fn the_fleet_walk_never_peeks_the_consoles_own_pty() {
    // A peer sharing this tmux socket lists the console's own session
    // among its panes (found live, wave 876: kkk answered `e2e:bash.0`
    // — the console's own pty). The wave-31 rule holds in the cache:
    // the console's own pty is never a pane to drive, so it is never
    // peeked, never noted, and never a jump target.
    let (mut ui, _cap) = ui_with_engine();
    ui.own_session = Some("e2e".into());
    let roster = vec![agent("local"), agent("kkk")];
    ui.fleet.panes.insert(
        "id-kkk".into(),
        vec![pane("e2e:bash.0", "0"), pane("ra:ask.0", "1")],
    );
    let targets = ui.fleet_peek_targets(&roster, "id-local");
    assert_eq!(
        targets,
        vec![("id-kkk".to_string(), "ra:ask.0".to_string())],
        "the console's own pty is not a foreign pane: {targets:?}"
    );
    assert_eq!(
        ui.first_fleet_waiting(&roster, "id-local"),
        None,
        "own-pty noise never becomes a jump target"
    );
}

#[test]
fn a_foreign_question_announces_one_quiet_toast_naming_the_agent() {
    let (mut ui, _cap) = ui_with_engine();
    ui.fleet
        .panes
        .insert("kkk".into(), vec![pane("ra:ask.0", "0")]);
    let asking = foreign_text("kkk@host$\nContinue? [y/n]");
    // The first sighting seeds silently (the 787 rule — a pane already
    // waiting shows its glyph, it does not re-tell history).
    ui.drain_read(
        ReadKind::FleetPeek {
            target: "ra:ask.0".into(),
        },
        "kkk".into(),
        asking.clone(),
    );
    assert!(
        ui.toasts.iter().all(|t| !t.text().contains("waits")),
        "the first sighting is a seed, not a toast: {:?}",
        ui.toasts
    );
    // Answered, then asked again: the TRANSITION speaks — quiet, and
    // naming the pane AND the agent (the words ctrl+n completes).
    ui.drain_read(
        ReadKind::FleetPeek {
            target: "ra:ask.0".into(),
        },
        "kkk".into(),
        foreign_text("kkk@host$"),
    );
    ui.drain_read(
        ReadKind::FleetPeek {
            target: "ra:ask.0".into(),
        },
        "kkk".into(),
        asking,
    );
    let t = ui.toasts.last().expect("the transition spoke");
    assert!(
        t.text().contains("ra:ask.0"),
        "the pane is named: {}",
        t.text()
    );
    assert!(t.text().contains("kkk"), "the agent is named: {}", t.text());
    assert!(!t.err, "a question is quiet, not loud");
    assert_eq!(
        ui.pane_state("kkk", "ra:ask.0"),
        Some(AgentState::Waiting),
        "the state map holds the foreign pane too"
    );
}

#[test]
fn a_foreign_peek_never_touches_the_strip_or_the_screen() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.fleet
        .panes
        .insert("kkk".into(), vec![pane("ra:ask.0", "0")]);
    ui.drain_read(
        ReadKind::FleetPeek {
            target: "ra:ask.0".into(),
        },
        "kkk".into(),
        foreign_text("kkk@host$\nContinue? [y/n]"),
    );
    assert_eq!(ui.panes.len(), 1, "the strip is the aimed agent's alone");
    assert!(
        ui.screen.is_empty(),
        "foreign text never paints the screen: {:?}",
        ui.screen
    );
    assert_eq!(
        ui.pane_state("id-local", "ra:shell.0"),
        Some(AgentState::Idle),
        "the aimed pane's state is untouched"
    );
}

#[test]
fn ctrl_n_jumps_across_agents_to_the_announced_question() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.select_pane(0);
    // The question lives on ANOTHER agent — the aimed strip is quiet.
    // The cache and the notes speak ids (the wave-912 keyspace).
    ui.fleet
        .panes
        .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
    ui.note_pane_text(
        "id-kkk",
        "ra:ask.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    ui.board.blocking_write().agents = two_agent_board();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(ui.view, View::Screen, "the jump lands on the screen");
    assert_eq!(
        ui.agent_name(),
        "kkk",
        "the console moved to the asking agent"
    );
    assert_eq!(
        ui.fleet.pending_jump.clone(),
        Some(("id-kkk".to_string(), "ra:ask.0".to_string())),
        "the jump rides the next strip — keyed by the waiting host's id"
    );
    // The strip lands (driven directly — the fake's list is global):
    // the cursor drops on the announced pane and the arrival speaks.
    // A NAME-carried job canonizes to the id (the modal-verb path).
    ui.drain_panes(
        "kkk".into(),
        Ok(vec![pane("ra:other.0", "0"), pane("ra:ask.0", "1")]),
    );
    assert_eq!(ui.pane_idx, 1, "the cursor sits on the question");
    assert_eq!(
        ui.pane_sel.as_deref(),
        Some("ra:ask.0"),
        "the pin follows (the strip refresh keeps the aim)"
    );
    assert!(ui.fleet.pending_jump.is_none(), "the jump is spent");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("→ ra:ask.0 (kkk)")),
        "the arrival speaks the roster's NAME: {:?}",
        ui.toasts
    );
}

#[test]
fn a_stale_fleet_cache_id_never_rides_and_a_live_one_lands_exactly() {
    // The cache speaks ids (the wave-912 keyspace), so the jump has no
    // name to mis-resolve: a stale entry whose host LEFT the roster
    // finds no row — the ride refuses honestly, the console stays (the
    // wave-909 rule: no blind ride, no lie about "no waiting panes"
    // while a ride was considered). A LIVE id lands on ITS host — even
    // when a same-named twin sits next to it in the roster.
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        let mut first = agent("dup");
        first.id = "twin-a".into();
        let mut second = agent("dup");
        second.id = "twin-b".into();
        let third = agent("kkk");
        b.agents = vec![first, second, third];
    }
    ui.select_agent(2); // aimed at kkk
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.note_pane_text("id-kkk", "ra:shell.0", "bash", "kkk@host$", false);
    // The question was announced by twin-a; twin-a then left the room —
    // the cache entry survives, the roster row is gone.
    ui.fleet
        .panes
        .insert("twin-a".into(), vec![pane("ra:ask.0", "0")]);
    ui.note_pane_text(
        "twin-a",
        "ra:ask.0",
        "bash",
        "dup@host$\nContinue? [y/n]",
        false,
    );
    // twin-a departs: the roster holds twin-b + kkk now. The tick's
    // re-aim keeps the console on kkk — by ID (the wave-912 retarget):
    // the row index moved with the departed row, the id did not.
    {
        let mut b = ui.board.blocking_write();
        let mut second = agent("dup");
        second.id = "twin-b".into();
        let third = agent("kkk");
        b.agents = vec![second, third];
    }
    let board = ui.board.blocking_read().clone();
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_name(), "kkk", "the re-aim followed the id");
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(
        ui.agent_name(),
        "kkk",
        "no ride to a host the roster cannot name — the console stays"
    );
    assert!(
        ui.fleet.pending_jump.is_none(),
        "a stale cache id spends no jump"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("no waiting panes on kkk")),
        "the honest words stand: {:?}",
        ui.toasts
    );
    // A LIVE cache id lands on ITS host — not on the first name-twin:
    // the question moves to twin-b (the cache refreshed), and the jump
    // lands the console on twin-b, the host the id names.
    ui.fleet
        .panes
        .insert("twin-b".into(), vec![pane("ra:ask.0", "0")]);
    ui.note_pane_text(
        "twin-b",
        "ra:ask.0",
        "bash",
        "dup@host$\nContinue? [y/n]",
        false,
    );
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(
        ui.agent_name(),
        "dup",
        "the jump landed on the id's own host (twin-b)"
    );
    assert_eq!(
        ui.agent_id(),
        "twin-b",
        "the RIGHT twin — the id decided, not the shared name"
    );
    assert_eq!(
        ui.fleet.pending_jump.clone(),
        Some(("twin-b".to_string(), "ra:ask.0".to_string())),
        "the jump rides the next strip"
    );
}

#[test]
fn the_jump_speaks_when_the_announced_pane_is_gone() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.select_pane(0);
    ui.fleet
        .panes
        .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
    ui.note_pane_text(
        "id-kkk",
        "ra:ask.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    ui.board.blocking_write().agents = two_agent_board();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    // The pane died between the announce and the strip's landing:
    // the jump is spent either way, and the words say what happened.
    ui.drain_panes("kkk".into(), Ok(vec![pane("ra:other.0", "0")]));
    assert!(
        ui.fleet.pending_jump.is_none(),
        "the jump never lingers past its list"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("ra:ask.0 (kkk) is gone")),
        "the honest words: {:?}",
        ui.toasts
    );
}

#[test]
fn a_manual_agent_move_cancels_the_pending_jump() {
    let (mut ui, _cap) = ui_with_engine();
    ui.fleet.pending_jump = Some(("kkk".to_string(), "ra:ask.0".to_string()));
    ui.select_agent(0);
    assert!(
        ui.fleet.pending_jump.is_none(),
        "a manual move outranks the jump"
    );
}

#[test]
fn nobody_waiting_anywhere_keeps_the_honest_words() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.select_pane(0);
    // The foreign pane is known and IDLE — nobody waits anywhere.
    ui.fleet
        .panes
        .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
    ui.note_pane_text("id-kkk", "ra:ask.0", "bash", "kkk@host$", false);
    ui.board.blocking_write().agents = two_agent_board();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(ui.agent_name(), "local", "no jump happened");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("no waiting panes on local")),
        "the honest empty speaks: {:?}",
        ui.toasts
    );
}

#[test]
fn first_fleet_waiting_walks_roster_order_and_reads_the_state_map() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = two_agent_board();
    // Id keyspace (wave 912): the cache and the notes key kkk's id.
    ui.fleet.panes.insert(
        "id-kkk".into(),
        vec![pane("ra:a.0", "0"), pane("ra:b.0", "1")],
    );
    ui.note_pane_text("id-kkk", "ra:a.0", "bash", "kkk@host$", false);
    ui.note_pane_text(
        "id-kkk",
        "ra:b.0",
        "bash",
        "kkk@host$\napprove? [y/n]",
        false,
    );
    assert_eq!(
        ui.first_fleet_waiting(&roster, "id-local"),
        Some(("id-kkk".to_string(), "ra:b.0".to_string())),
        "the waiting pane, not the idle sibling; the pair carries the id"
    );
    assert_eq!(
        ui.first_fleet_waiting(&roster, "id-kkk"),
        None,
        "the aimed agent is excluded — its own strip walk runs first"
    );
}

#[test]
fn the_aimed_strip_freshens_the_fleet_cache() {
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = two_agent_board();
    ui.select_agent(0); // local
    ui.drain_panes("local".into(), Ok(vec![pane("ra:shell.0", "0")]));
    assert_eq!(
            ui.fleet.panes.get("id-local").map(|p| p.len()),
            Some(1),
            "the cache rides the aimed strip's list (id key, wave 912) — switching away never starts blind"
        );
}

#[test]
fn a_fleet_list_landing_drops_stale_foreign_states_silently() {
    // The foreign note can outlive its pane: the list is the moment of
    // truth. A stale Waiting entry would survive a vanish forever (and
    // the aim-switch prune would then announce a death the operator
    // never watched — the e2e:bash.0 archaeology, wave 876). The
    // landing reconciles the agent's entries against its own list,
    // silently; other agents' entries stand.
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = two_agent_board();
    ui.fleet.panes.insert(
        "id-kkk".into(),
        vec![pane("ra:ask.0", "0"), pane("ra:alive.0", "1")],
    );
    ui.note_pane_text(
        "id-kkk",
        "ra:ask.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    ui.note_pane_text("id-kkk", "ra:alive.0", "bash", "kkk@host$", false);
    ui.note_pane_text("id-local", "ra:mine.0", "bash", "kkk@host$", false);
    ui.drain_read(
        ReadKind::FleetList,
        "kkk".into(),
        Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
            panes: vec![pane("ra:alive.0", "1")], // ra:ask.0 vanished
        }),
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:ask.0"),
        None,
        "the vanished pane's stale Waiting is gone"
    );
    assert_eq!(
        ui.pane_state("id-kkk", "ra:alive.0"),
        Some(AgentState::Idle),
        "the surviving pane's state stands"
    );
    assert_eq!(
        ui.pane_state("id-local", "ra:mine.0"),
        Some(AgentState::Idle),
        "another agent's entries are untouched"
    );
    assert!(
        ui.toasts.is_empty(),
        "the foreign sweep is silent (no ✝ for a pane nobody watched): {:?}",
        ui.toasts
    );
}

#[test]
fn a_blank_roster_never_wipes_the_fleet_cache() {
    // The reconnect blink: a publish with an empty roster is not a
    // departure — pruning against it would blind the foreign walk
    // until the lists re-land.
    let (mut ui, _cap) = ui_with_engine();
    ui.fleet
        .panes
        .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
    ui.poll_fleet(&[]);
    assert_eq!(
        ui.fleet.panes.get("id-kkk").map(|p| p.len()),
        Some(1),
        "a blank roster is no news, not a wipe"
    );
}

#[test]
fn the_second_ctrl_n_while_a_jump_is_in_flight_affirms_the_ride() {
    // The first press landed the console on the asking agent; the strip
    // is still empty (cleared, the list in flight). The second press
    // must NOT say "no waiting panes on kkk" — the cursor is literally
    // riding to kkk's question. It re-affirms the ride instead.
    let (mut ui, _cap) = ui_with_engine();
    ui.panes = vec![pane("ra:shell.0", "0")];
    ui.note_pane_text("id-local", "ra:shell.0", "bash", "kkk@host$", false);
    ui.select_pane(0);
    ui.fleet
        .panes
        .insert("id-kkk".into(), vec![pane("ra:ask.0", "0")]);
    ui.note_pane_text(
        "id-kkk",
        "ra:ask.0",
        "bash",
        "kkk@host$\nContinue? [y/n]",
        false,
    );
    ui.board.blocking_write().agents = two_agent_board();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert_eq!(ui.agent_name(), "kkk", "the first press jumped");
    handle_key(&mut ui, &board, ctrl_n()).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("→ ra:ask.0 (kkk)")),
        "the ride is affirmed: {:?}",
        ui.toasts
    );
    assert!(
        ui.toasts
            .iter()
            .all(|t| !t.text().contains("no waiting panes on kkk")),
        "the honest empty would lie mid-flight: {:?}",
        ui.toasts
    );
}
