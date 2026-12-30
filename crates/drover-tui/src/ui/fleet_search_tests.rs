//! The FLEET history search (wave 786): `S` on [3] fans ONE query out to
//! every drivable host's own BM25 index; the merged hits land in the drain
//! (same-query form only), rows tagged with the host that owns the dialog,
//! failures as notes. The cited-context ask goes to the hit's OWN host.

use super::direct_mode_tests::{ui_with_engine, FAKE_WIRE_ASKS};
use super::*;
use drover_core::remote_agents_shared::SessionSearchHit;

/// The park-law ceiling (detached_verb_tests wording): «instant» means
/// «not a multi-second park» — 3 s survives a loaded machine and still
/// speaks every wire bound red.
const PARK_CEILING: std::time::Duration = std::time::Duration::from_secs(3);

fn press(code: KeyCode) -> KeyEvent {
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

fn fleet_form(query: &str) -> Modal {
    Modal::FleetSearchForm {
        query: crate::text_editor::TextEditor::new(query, true),
    }
}

/// The roster the fleet tests drive: local first, ra0 second (both
/// drivable), drover last (send-only — it keeps no index and must
/// never be asked).
fn fleet_roster(ui: &mut Ui) {
    let mut b = ui.board.blocking_write();
    b.agents = vec![
        direct_mode_tests::agent("local"),
        direct_mode_tests::agent("ra0"),
        {
            let mut a = direct_mode_tests::agent("drover");
            a.accepts_commands = false;
            a
        },
    ];
}

#[test]
fn s_on_the_hosts_view_opens_the_fleet_search_form() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.view = View::Hosts;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('S'))).unwrap();
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "S opens the fleet search form: {:?}",
        ui.modal
    );
    // The per-host `/` keeps its own door: lowercase s is not it.
    ui.modal = None;
    handle_key(&mut ui, &board, press(KeyCode::Char('s'))).unwrap();
    assert!(
        !matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "lowercase s must not open the fleet form"
    );
}

#[test]
fn the_fleet_ask_reaches_every_drivable_host_and_never_a_send_only_one() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    fleet_roster(&mut ui);
    // A UNIQUE needle: the capture static is shared across parallel
    // tests — the assert filters by it (the kill-capture's rule).
    ui.modal = Some(fleet_form("needle-flt-786"));
    let board = ui.board.blocking_read().clone();
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the fan-out must not park the console"
    );
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "the form stays with the query on screen"
    );
    let pending = ui.fleet_search.as_ref().expect("the ask is pending");
    assert_eq!(
        pending.asked,
        vec!["local".to_string(), "ra0".to_string()],
        "roster order, drivable only"
    );
    // The spawned workers reach the fake wire: one search ask per
    // drivable host, never to the send-only peer. (The fake answers Ok
    // — no list — so each piece comes back empty and the drain still
    // completes honestly.)
    ui.drain_until(&|ui| ui.fleet_search.is_none());
    let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
    let mut mine: Vec<&str> = asks
        .iter()
        .filter(|(_, k, q)| *k == "search" && q == "needle-flt-786")
        .map(|(a, _, _)| a.as_str())
        .collect();
    mine.sort();
    assert_eq!(
        mine,
        vec!["local", "ra0"],
        "one ask per drivable host: {asks:?}"
    );
    assert!(
        asks.iter().all(|(a, _, _)| a != "drover"),
        "a send-only peer is never asked: {asks:?}"
    );
    let Some(Modal::Info { body, .. }) = &ui.modal else {
        panic!("all-empty answers land as the honest Info: {:?}", ui.modal);
    };
    assert!(body.contains("no hits for"), "{body}");
    assert!(body.contains("across 2 hosts"), "{body}");
}

#[test]
fn a_fleet_with_no_drivable_hosts_refuses_honestly_and_the_form_stays() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    {
        let mut b = ui.board.blocking_write();
        let mut a = direct_mode_tests::agent("drover");
        a.accepts_commands = false;
        b.agents = vec![a];
    }
    ui.modal = Some(fleet_form("needle"));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no drivable hosts to search")),
        "the refusal speaks: {:?}",
        ui.toasts
    );
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "the form stays (nothing was asked)"
    );
}

#[test]
fn the_merged_hits_land_in_roster_order_and_a_failed_host_speaks_a_note() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    fleet_roster(&mut ui);
    ui.modal = Some(fleet_form("needle"));
    // The fleet WAIT is built by hand — exactly the state the Enter
    // handler leaves (forms.rs: the drivable hosts in roster order,
    // answers empty) minus the spawned workers: a synthetic piece
    // racing the real per-host answers is a coin flip on a loaded
    // runner (the 1380 class — the CI red on 594917a was this shape in
    // the pane-form family), and the merge law below needs the drain
    // to see exactly this test's two pieces.
    ui.fleet_search = Some(crate::ui::FleetPending {
        query: "needle".into(),
        asked: vec!["ra0".into(), "local".into()],
        answers: Vec::new(),
    });
    // Pieces arrive out of order: ra0 first (a failure), local last
    // (two hits). The merge presents roster order, not arrival order.
    ui.job_tx
        .send(JobDone::FleetPiece {
            agent: "ra0".into(),
            query: "needle".into(),
            outcome: Err("no reply within the bound".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "one piece of two — the form keeps waiting"
    );
    ui.job_tx
        .send(JobDone::FleetPiece {
            agent: "local".into(),
            query: "needle".into(),
            outcome: Ok(vec![hit(1), hit(2)]),
        })
        .unwrap();
    ui.drain_jobs();
    let Some(Modal::FleetHits { rows, notes, .. }) = &ui.modal else {
        panic!("the last piece merges: {:?}", ui.modal);
    };
    let hosts: Vec<&str> = rows.iter().map(|r| r.agent.as_str()).collect();
    assert_eq!(hosts, vec!["local", "local"], "roster order wins");
    let seqs: Vec<u32> = rows.iter().map(|r| r.hit.seq).collect();
    assert_eq!(seqs, vec![1, 2], "per-host rank preserved");
    assert_eq!(notes, &vec!["ra0: no reply within the bound".to_string()]);
}

#[test]
fn a_stale_fleet_piece_never_replaces_a_retyped_or_closed_form() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    fleet_roster(&mut ui);
    ui.modal = Some(fleet_form("needle"));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    // The operator edits the query: the pending answer belongs to an
    // older search — the form must survive untouched.
    handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
    ui.job_tx
        .send(JobDone::FleetPiece {
            agent: "local".into(),
            query: "needle".into(),
            outcome: Ok(vec![hit(1)]),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { .. })),
        "a stale piece never replaces the retyped form"
    );
    // Closed form: the hits are never resurrected out of nowhere.
    ui.modal = None;
    ui.fleet_search = None;
    ui.job_tx
        .send(JobDone::FleetPiece {
            agent: "ra0".into(),
            query: "needle".into(),
            outcome: Ok(vec![hit(1)]),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "a closed surface is never resurrected");
}

#[test]
fn enter_on_a_fleet_hit_asks_the_hits_own_host_for_the_context() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    // A UNIQUE session id: the capture static is shared across parallel
    // tests — the assert filters by it (the kill-capture's rule).
    let mut h = hit(7);
    h.session_id = "s-flt-786-get".into();
    // ra0 must EXIST (the send-only guard checks the roster) — the
    // focused host stays local, so a hit row on ra0 discriminates the
    // aim: the ask must go to the ROW's host, not the focused one.
    fleet_roster(&mut ui);
    ui.modal = Some(Modal::FleetHits {
        rows: vec![
            crate::fleet_search::FleetRow {
                agent: "ra0".into(),
                hit: h,
            },
            crate::fleet_search::FleetRow {
                agent: "local".into(),
                hit: hit(8),
            },
        ],
        cursor: 0,
        notes: vec!["kkk: the host is slow".to_string()],
        win: 0,
    });
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    // The spawned worker races the test — wait for the CAPTURE itself
    // (a bounded poll on the shared static), not for a modal flip: the
    // fake's Ok keeps the hits, so the modal never changes.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
        if asks
            .iter()
            .any(|(a, k, id)| a == "ra0" && *k == "get" && id == "s-flt-786-get")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the context ask never reached the hit's own host: {asks:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The fake wire answers SessionGet with plain Ok (no transcript) —
    // the drain keeps the hits; the CAPTURE is the proof of the aim.
    ui.drain_jobs();
    let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
    let mine: Vec<&(String, &str, String)> = asks
        .iter()
        .filter(|(_, k, id)| *k == "get" && id == "s-flt-786-get")
        .collect();
    assert_eq!(
        mine,
        vec![&("ra0".to_string(), "get", "s-flt-786-get".to_string())],
        "the hit's OWN host answers the context ask: {asks:?}"
    );
    let Some(Modal::FleetHits { cursor, notes, .. }) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(*cursor, 0, "a no-transcript answer keeps the view");
    assert_eq!(
        notes,
        &vec!["kkk: the host is slow".to_string()],
        "the notes survive the peek"
    );
}

#[test]
fn a_fleet_transcript_lands_and_esc_returns_to_the_hits_with_the_notes() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let rows = vec![crate::fleet_search::FleetRow {
        agent: "ra0".into(),
        hit: hit(7),
    }];
    ui.modal = Some(Modal::FleetHits {
        rows: rows.clone(),
        cursor: 0,
        notes: vec!["kkk: the host is slow".to_string()],
        win: 0,
    });
    ui.job_tx
        .send(JobDone::FleetCited {
            session_id: "s7".into(),
            seq: 7,
            outcome: Ok(Some(vec![
                drover_core::remote_agents_shared::SessionMessage {
                    role: "user".into(),
                    text: "the matched turn".into(),
                    ts: None,
                    waiting: None,
                },
            ])),
        })
        .unwrap();
    ui.drain_jobs();
    let Some(Modal::FleetTranscript {
        rows: tr,
        notes,
        messages,
        ..
    }) = &ui.modal
    else {
        panic!("the transcript opens: {:?}", ui.modal);
    };
    assert_eq!(tr[0].agent, "ra0");
    assert_eq!(notes.len(), 1, "the notes ride along");
    assert_eq!(messages.len(), 1);
    // Esc returns to the fleet hits — with the notes (the failed
    // hosts' words survive the peek).
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    let Some(Modal::FleetHits {
        rows: back,
        notes: back_notes,
        cursor,
        ..
    }) = &ui.modal
    else {
        panic!("esc returns to the hits: {:?}", ui.modal);
    };
    assert_eq!(back[0].hit.session_id, "s7");
    assert_eq!(back_notes.len(), 1);
    assert_eq!(*cursor, 0);
}

// ── the fan-out says what it's doing (wave 1312, the live find) ────────
//
// While the fan-out ran, the form sat idle-looking: the operator read
// the silence as a lost keypress and pressed ⏎ again — which re-fired
// the whole ask AND reset the pending (duplicate BM25 asks on every
// remote host, answers collected so far thrown away). The state says
// itself: a counting row rides the form, and a repeat speaks instead
// of re-asking.

fn pending_1_of_2(query: &str) -> FleetPending {
    FleetPending {
        query: query.to_string(),
        asked: vec!["local".to_string(), "ra0".to_string()],
        answers: vec![("local".to_string(), Ok(Vec::<SessionSearchHit>::new()))],
    }
}

#[test]
fn the_pending_form_counts_the_answered_hosts() {
    // The conditional-word law (settings' BROKEN/STORE): the row rides
    // ONLY while answers are outstanding — the healthy single-shot form
    // keeps its clean geometry.
    let q = crate::text_editor::TextEditor::new("wave", true);
    let (_, rows, _) = crate::forms::fleet_search_form_rows(&q, None);
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("hosts answered"))),
        "no pending row while nothing is pending"
    );
    let (_, rows, _) = crate::forms::fleet_search_form_rows(&q, Some(&pending_1_of_2("wave")));
    let text: Vec<String> = rows
        .iter()
        .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        text.iter()
            .any(|t| t.contains("searching · 1 of 2 hosts answered")),
        "the count speaks: {text:?}"
    );
    assert!(
        text.iter().any(|t| t.contains("hits replace this form")),
        "the consequence rides the row: {text:?}"
    );
    // Every host answered: the drain is about to replace the form — the
    // row goes quiet (the count would be a stale word).
    let mut done = pending_1_of_2("wave");
    done.answers
        .push(("ra0".to_string(), Ok(Vec::<SessionSearchHit>::new())));
    let (_, rows, _) = crate::forms::fleet_search_form_rows(&q, Some(&done));
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("hosts answered"))),
        "a ready pending speaks no counting row"
    );
}

#[test]
fn a_repeat_enter_speaks_instead_of_re_firing_the_fan_out() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    fleet_roster(&mut ui);
    let needle = "dup-flt-1312";
    ui.modal = Some(fleet_form(needle));
    ui.fleet_search = Some(pending_1_of_2(needle));
    let before = FAKE_WIRE_ASKS
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, k, q)| *k == "search" && q == needle)
        .count();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    let after = FAKE_WIRE_ASKS
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, k, q)| *k == "search" && q == needle)
        .count();
    assert_eq!(before, after, "the repeat must not re-ask the fleet");
    // The collected answer survives: a re-fire would have reset the
    // pending to zero answers.
    let p = ui.fleet_search.as_ref().expect("the pending stands");
    assert_eq!(
        p.answers.len(),
        1,
        "the collected answer was not thrown away"
    );
    let t = ui.toasts.last().expect("the repeat spoke").text.clone();
    assert!(
        t.starts_with("already searching"),
        "the refusal names itself: {t}"
    );
    assert!(t.contains("1 of 2"), "the count rides the words: {t}");
}

#[test]
fn a_changed_query_still_fires_a_fresh_ask() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    fleet_roster(&mut ui);
    // The old ask is pending on "old-flt"; the operator edited the
    // query to "new-flt-1312" — a new question, the ask is legal (the
    // drain drops the old pieces).
    ui.modal = Some(fleet_form("new-flt-1312"));
    ui.fleet_search = Some(pending_1_of_2("old-flt"));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    let p = ui.fleet_search.as_ref().expect("the fresh ask is pending");
    assert_eq!(
        p.query, "new-flt-1312",
        "the new question rides the pending"
    );
    assert_eq!(p.answers.len(), 0, "the fresh pending starts empty");
    assert!(
        matches!(ui.modal, Some(Modal::FleetSearchForm { ref query }) if query.as_str() == "new-flt-1312"),
        "the form stays with the new query"
    );
}
