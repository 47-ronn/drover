//! The hits' bench door (wave 1033): the 1030 dictionary ("open what's
//! under the cursor") reaches the search surfaces — `o` on a per-host hit
//! (`/`) or a fleet hit row (`S`) lands [1] aimed at the agent the row
//! NAMES (per-host hits carry their host in the modal; fleet rows carry
//! it in the label column). The address is the resolver's truth (the
//! 909 rule): a ghost refuses in words and the hits STAY with their
//! cursor — never a silent swallow (the 841 rule), never a lost reading
//! surface (800).

use super::*;
use crate::fleet_search::FleetRow;
use crate::ui::direct_mode_tests::{agent, ui_with_engine};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drover_core::remote_agents_shared::SessionSearchHit;

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn hit(i: usize) -> SessionSearchHit {
    SessionSearchHit {
        provider: "opencode".into(),
        session_id: format!("s{i}"),
        title: format!("dialog {i}"),
        role: "user".into(),
        snippet: format!("match {i}"),
        ts: None,
        seq: i as u32,
        score: 1.0,
        match_count: 1,
        cwd: None,
    }
}

fn board_with(agents: Vec<drover_core::AgentInfo>) -> Board {
    Board {
        agents,
        workflows: vec![],
        ..Default::default()
    }
}

/// THE pin, per-host edition: the hit was found ON `local` (the modal's
/// agent), the operator is aimed at kkk — `o` lands the screen on the
/// HIT's agent and the modal is gone (the landing is the authoritative
/// switch, the 1030 semantics: nothing of the read leaks).
#[test]
fn o_on_a_per_host_hit_lands_the_screen_on_the_hits_agent() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0); // aimed at kkk before the door
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: vec![hit(1), hit(2)],
        cursor: 0,
        win: 0,
    });

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Screen, "the screen opens");
    assert_eq!(
        ui.sel_id, "id-local",
        "the selection IS the hit's agent, not the place the cursor was"
    );
    assert!(ui.modal.is_none(), "the jump closes the hits");
}

/// The ends join the walk (the 1176/1177 dictionary): Home/End reach
/// the first/last hit like every list — the hits modals held only the
/// g/G pair; the modal stays, the cursor rides.
#[test]
fn home_end_walk_the_search_hits_ends() {
    let (mut ui, _cap) = ui_with_engine();
    let b = board_with(vec![agent("local")]);
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: vec![hit(1), hit(2), hit(3)],
        cursor: 1,
        win: 0,
    });
    handle_key(&mut ui, &b, key(KeyCode::End)).unwrap();
    match &ui.modal {
        Some(Modal::SearchHits { cursor, .. }) => {
            assert_eq!(*cursor, 2, "End is the last hit");
        }
        other => panic!("the hits stay, got {other:?}"),
    }
    handle_key(&mut ui, &b, key(KeyCode::Home)).unwrap();
    match &ui.modal {
        Some(Modal::SearchHits { cursor, .. }) => {
            assert_eq!(*cursor, 0, "Home is the first hit");
        }
        other => panic!("the hits stay, got {other:?}"),
    }
}

/// The fleet edition of the same ends: Home/End walk the MERGED rows.
#[test]
fn home_end_walk_the_fleet_hits_ends() {
    let (mut ui, _cap) = ui_with_engine();
    let b = board_with(vec![agent("kkk"), agent("local")]);
    ui.modal = Some(Modal::FleetHits {
        rows: vec![
            FleetRow {
                agent: "kkk".into(),
                hit: hit(1),
            },
            FleetRow {
                agent: "local".into(),
                hit: hit(2),
            },
            FleetRow {
                agent: "local".into(),
                hit: hit(3),
            },
        ],
        cursor: 1,
        notes: vec![],
        win: 0,
    });
    handle_key(&mut ui, &b, key(KeyCode::End)).unwrap();
    match &ui.modal {
        Some(Modal::FleetHits { cursor, .. }) => {
            assert_eq!(*cursor, 2, "End is the merged list's tail");
        }
        other => panic!("the hits stay, got {other:?}"),
    }
    handle_key(&mut ui, &b, key(KeyCode::Home)).unwrap();
    match &ui.modal {
        Some(Modal::FleetHits { cursor, .. }) => {
            assert_eq!(*cursor, 0, "Home is the merged list's head");
        }
        other => panic!("the hits stay, got {other:?}"),
    }
}

/// THE pin, fleet edition: the row carries its host in the label column —
/// `o` lands the screen on the ROW's host, whatever the operator was
/// aimed at before (the merged list spans the fleet; each row answers
/// for itself).
#[test]
fn o_on_a_fleet_row_lands_the_screen_on_the_rows_host() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0); // aimed at kkk before the door
    ui.modal = Some(Modal::FleetHits {
        rows: vec![
            FleetRow {
                agent: "kkk".into(),
                hit: hit(1),
            },
            FleetRow {
                agent: "local".into(),
                hit: hit(2),
            },
        ],
        cursor: 1, // the local row
        notes: vec![],
        win: 0,
    });

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Screen, "the screen opens");
    assert_eq!(
        ui.sel_id, "id-local",
        "the selection IS the row's host (the label column), not the first row's"
    );
    assert!(ui.modal.is_none(), "the jump closes the merged hits");
}

/// A hit whose host has left the roster: the door speaks the resolver's
/// words and the hits STAY — view, modal and cursor untouched (the 841
/// rule — an advertised verb never swallows; the 800 rule — a reading
/// surface never closes itself on a refusal).
#[test]
fn o_speaks_and_the_hits_stay_when_the_host_is_a_ghost() {
    let (mut ui, _cap) = ui_with_engine();
    let roster = vec![agent("kkk"), agent("local")];
    let b = board_with(roster);
    *ui.board.blocking_write() = b.clone();
    ui.view = View::Hosts;
    ui.select_agent(0);
    ui.modal = Some(Modal::FleetHits {
        rows: vec![
            FleetRow {
                agent: "kkk".into(),
                hit: hit(1),
            },
            FleetRow {
                agent: "ghost".into(),
                hit: hit(2),
            },
        ],
        cursor: 1, // the ghost row
        notes: vec![],
        win: 0,
    });

    handle_key(&mut ui, &b, key(KeyCode::Char('o'))).unwrap();
    assert_eq!(ui.view, View::Hosts, "the surface stays");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("ghost is not in the roster")),
        "the words name the missing address: {:?}",
        ui.toasts
    );
    match &ui.modal {
        Some(Modal::FleetHits { cursor, .. }) => {
            assert_eq!(*cursor, 1, "the cursor never moves onto a ghost");
        }
        other => panic!("the hits stay open, got {other:?}"),
    }
}

/// The advertisement (the 853 rule — every verb names itself where it
/// acts): both hint headers carry `o screen`, and the shared const
/// counts the header the popup really paints (the budget wraps the REAL
/// chrome — a stale const is a clipped tail on a narrow terminal).
#[test]
fn the_hits_headers_advertise_the_bench_door_at_their_true_width() {
    let (_, rows) = crate::transcript::hits_rows(&[hit(1)], "local", None, 0, 1);
    let header = rows[0]
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect::<String>();
    assert!(
        header.contains("o screen"),
        "the per-host header sells the door: {header}"
    );
    assert_eq!(
        unicode_width::UnicodeWidthStr::width(header.as_str()),
        crate::transcript::HITS_HEADER_W,
        "the const IS the painted width: {header}"
    );
    let (_, lines) = crate::fleet_search::fleet_hits_rows(&[], 0, &[], 0, None);
    let fleet_header = lines[0]
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect::<String>();
    assert!(
        fleet_header.contains("o screen"),
        "the fleet header sells the door: {fleet_header}"
    );
    assert_eq!(
        unicode_width::UnicodeWidthStr::width(fleet_header.as_str()),
        crate::fleet_search::FLEET_HEADER_W,
        "the fleet const IS the painted width: {fleet_header}"
    );
}
