//! Wave 745 live find (#24): the roster is the engine's (sorted in
//! publish, managed hosts first) — a peer leaving or a host joining
//! shifts rows UNDER the bare index, and the strip/screen hung under
//! another host's header (ctrl+k built "kill on drover" out of local's
//! panes). The selection is keyed by ID (the wave-912 address truth,
//! the wave-909 resolver's console edition): re-aim moves the index, a
//! gone host resets the strip honestly, like an explicit switch — and
//! a NAME-TWIN never captures the re-aim, because the name is display,
//! the id is the address.

use super::direct_mode_tests::{agent, ui_with_engine};
use super::*;
use drover_core::remote_agents_shared::PaneInfo;

fn press(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

/// Replace the roster in the SHARED board (what publish does) and return
/// the snapshot clone (what the console loop passes to retarget).
fn roster(ui: &mut Ui, names: &[&str]) -> Board {
    let mut b = ui.board.blocking_write();
    b.agents = names.iter().map(|n| agent(n)).collect();
    b.clone()
}

/// Two same-named hosts (two consoles, two companions named `local`)
/// with DIFFERENT ids — the twin world the wave-909/911 family lives
/// in. The ids are explicit so the fixtures read like the roster does.
fn twin(id: &str) -> drover_core::AgentInfo {
    let mut a = agent("local");
    a.id = id.into();
    a
}

#[test]
fn the_reaim_follows_the_id_never_the_first_name_twin() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("twin-a"), twin("twin-b"), agent("kkk")];
    }
    // The operator aims at the SECOND twin (the tree row's click).
    ui.point_agent(1);
    assert_eq!(ui.agent_id(), "twin-b");
    assert_eq!(ui.sel_id, "twin-b", "the aim records the id");
    // A join sorts in FRONT of the twins: rows shift, the id stays.
    let board = {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("kkk"), twin("twin-a"), twin("twin-b")];
        b.clone()
    };
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 2, "the index moved with the rows");
    assert_eq!(
        ui.agent_id(),
        "twin-b",
        "the aim is still the SAME twin — not the first `local` in the roster"
    );
    // A NAME-keyed re-aim would land on twin-a here (first match) —
    // the exact silent mis-aim the wave-909 resolver refuses on the
    // wire; the console edition refuses it in the state.
}

#[test]
fn the_name_survives_the_departure_for_the_words_only() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("twin-a"), twin("twin-b")];
    }
    ui.point_agent(1); // watching twin-b, named `local`
    assert_eq!(ui.sel_name, "local", "the words' name rides along");
    // twin-b leaves: the roster can no longer resolve the id to a
    // name — the gone-toast still speaks the NAME (from the recorded
    // cache), not a bare id.
    let board = {
        let mut b = ui.board.blocking_write();
        b.agents = vec![twin("twin-a")];
        b.clone()
    };
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 0, "the explicit-switch reset");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("local left the roster")),
        "the words carry the departed NAME: {:?}",
        ui.toasts
    );
    // The reset landed on the roster's first row; the address records
    // THAT host (the words' name cache let go of twin-b's).
    assert_eq!(ui.agent_id(), "twin-a");
}

#[test]
fn a_host_joining_in_front_moves_the_index_not_the_target() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0); // watching `local`, index 0
                      // A managed host joined and sorts in front: `local` is now index 1.
    let board = roster(&mut ui, &["kkk", "local"]);
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 1, "the selection follows the NAME");
    assert_eq!(ui.agent_name(), "local");
    assert_eq!(ui.sel_name, "local");
}

#[test]
fn reaim_moves_only_the_index_and_keeps_the_strip() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    // The pane strip and the screen belong to `local` — a re-aim is a
    // pure index move, they must stay (no reset, no wire).
    ui.panes = vec![PaneInfo {
        target: "ra:keep.0".into(),
        pane_id: "%9".into(),
        session: "ra".into(),
        window: "keep".into(),
        command: "bash".into(),
        dead: false,
    }];
    let board = roster(&mut ui, &["kkk", "local", "ghost"]);
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 1);
    assert_eq!(ui.panes.len(), 1, "the strip stays: same agent, new place");
    assert!(ui.toasts.is_empty(), "a silent re-aim makes no noise");
}

#[test]
fn the_watched_host_leaving_resets_the_strip_and_speaks() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0); // watching `local`
    ui.panes = vec![PaneInfo {
        target: "ra:gone.0".into(),
        pane_id: "%8".into(),
        session: "ra".into(),
        window: "gone".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.screen = "stale screen".into();
    // `local` left the room: only `kkk` remains.
    let board = roster(&mut ui, &["kkk"]);
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 0, "the selection lands on the survivor");
    assert_eq!(ui.sel_name, "kkk");
    assert!(ui.panes.is_empty(), "the stale strip is reset");
    assert!(ui.screen.is_empty(), "the stale screen is reset");
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("local left")),
        "a roster-driven reset says what happened: {:?}",
        ui.toasts
    );
}

#[test]
fn the_reset_is_quiet_on_the_second_tick_of_the_same_empty_roster() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0); // watching `local`
                      // The loss the test simulates happens AFTER a life: the console saw
                      // the populated roster before it emptied (the boot-before-publish
                      // hold is the wave-1153 case, pinned in place_tests).
    ui.roster_seen = true;
    let board = roster(&mut ui, &[]);
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 0);
    assert_eq!(ui.sel_name, "");
    assert_eq!(ui.toasts.len(), 1, "the lost host spoke once");
    // A second tick on the still-empty roster stays quiet (idempotent).
    ui.retarget_agent(&board);
    assert_eq!(ui.toasts.len(), 1, "no repeated toast on a settled reset");
}

#[test]
fn point_agent_records_the_name_so_wheel_moves_survive_a_roster_change() {
    let (mut ui, _cap) = ui_with_engine();
    let _ = roster(&mut ui, &["kkk", "local"]);
    ui.point_agent(1); // the send-only focus path (also the wheel
                       // onto a send-only tree row)
    assert_eq!(
        ui.sel_name, "local",
        "the aim is recorded, not just the index"
    );
    // The roster reshuffles: the wheel-moved selection still lands on local.
    let board = roster(&mut ui, &["local", "kkk"]);
    ui.retarget_agent(&board);
    assert_eq!(ui.agent_idx, 0);
    assert_eq!(ui.agent_name(), "local");
}

#[test]
fn m_on_an_empty_board_opens_the_inbox_and_esc_closes_it() {
    // BACKLOG #25 resolution (wave 746, live-proven): the wave-745
    // "Tab/M dead on [2] until Esc" was a CAPTURE-SLICE artifact — the
    // inbox paints centered (rows 8+ of 44), the hunt sliced rows 1-6
    // and saw "nothing". The routing itself is correct: M opens the
    // inbox on the EMPTY board, the open inbox swallows Tab/F3/digits
    // (its keys own the keyboard), one Esc closes it and revives the
    // list views. This pin keeps that contract honest.
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.view = View::Screen;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
    assert_eq!(ui.view, View::Workflows);
    handle_key(&mut ui, &board, press(KeyCode::Char('M'))).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::Inbox { .. })),
        "M opens the inbox on an empty board"
    );
    // While it is open, the list-view verbs are ITS keys.
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    assert!(ui.modal.is_some(), "F3 does not cut through the open inbox");
    handle_key(&mut ui, &board, press(KeyCode::Char('3'))).unwrap();
    assert_eq!(ui.view, View::Workflows, "digits do not cut through");
    // One Esc closes it — silently and completely (never re-created).
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the inbox");
    handle_key(&mut ui, &board, press(KeyCode::Char('3'))).unwrap();
    assert_eq!(ui.view, View::Hosts, "the keyboard is alive again");
}

#[test]
fn the_m_open_reads_the_letter_the_board_mirror_misses() {
    // The wave-979 live race, fixed at the source: a letter landed in
    // the store (the CLI writes the shared db directly) while the
    // engine's board mirror was still a tick old — `M → ⏎` inside the
    // window opened the NEIGHBOR's detail. The opener reads the STORE
    // (the 963 rule on the read side): the letter is in the open
    // inbox the moment it exists, not on the next publish.
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.view = View::Screen;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
    ui.store
        .queue_envelope("local", "w980", "body", "me")
        .expect("the letter queued");
    assert!(
        ui.board.blocking_read().envelopes.is_empty(),
        "the board mirror is stale — the engine has not published"
    );
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('M'))).unwrap();
    match &ui.modal {
        Some(Modal::Inbox { mail, .. }) => {
            assert_eq!(mail.len(), 1, "the store's letter is in the open inbox");
            assert_eq!(mail[0].topic, "w980", "the right letter, not a neighbor");
        }
        other => panic!("M opens the inbox, got {other:?}"),
    }
}

#[test]
fn tab_landing_keeps_the_owned_strip_and_clears_the_alien_one() {
    // Wave 748, the wave-745/#24 contract made precise: a plain Tab
    // cycle (same agent) keeps the strip — the frame on display is the
    // agent's own, real data, and the fresh read replaces it in place
    // (no flash). But the hosts-view wheel moves the selection WITHOUT
    // a refresh, so after a wheel move the strip belongs to the
    // PREVIOUS agent — landing on [1] must clear it AT PRESS: another
    // agent's panes never sit under the new header, even for the
    // reply bound.
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("local"), agent("kkk")];
    }
    ui.record_sel(0);
    // The strip describes local (the harness preloaded it).
    ui.view = View::Screen;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [3]
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [1]
    assert_eq!(ui.view, View::Screen);
    assert!(
        !ui.panes.is_empty(),
        "the agent's own strip survives its own landing (no flash)"
    );
    // The wheel moves the cursor to kkk without touching the strip:
    // local's panes are now ALIEN on this selection.
    ui.point_agent(1);
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [2]
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [3]
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap(); // → [1]
    assert_eq!(ui.agent_name(), "kkk");
    assert!(
        ui.panes.is_empty(),
        "the alien strip clears at press — local's panes never hang under kkk's header"
    );
    assert_eq!(
        ui.strip_host.as_deref(),
        Some("id-kkk"), // the strip speaks ids (wave 912)
        "ownership followed the wheel"
    );
}
