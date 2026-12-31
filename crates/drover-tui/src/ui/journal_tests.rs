//! P2 #9: F3 opens the orchestrator event journal, type filters by
//! host/text on the REAL handler (`modal_key`), j/k + PgUp/PgDn + g/G move
//! the cursor, Esc closes for real. Guards the "journal swallows the
//! keyboard after Esc" class of bug.
use super::*;

fn press(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn esc() -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn ev(agent: Option<&str>, line: &str) -> drover_core::board::JournalLine {
    drover_core::board::JournalLine {
        t: 1_700_000_000_000,
        agent: agent.map(String::from),
        line: line.into(),
    }
}

fn board_with_journal() -> (Ui, drover_core::board::Board) {
    let ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-journal.db"))),
        wake: mpsc::channel::<()>(1).0,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req: mpsc::channel::<UiRequest>(1).0,
        job_tx: std::sync::mpsc::channel::<JobDone>().0,
        jobs: std::sync::mpsc::channel::<JobDone>().1,
        send_tx: std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP).0,
        read_tx: std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP).0,
        companion_runner: None,
        log_mouth: None,
        strip_host: None,
        view: View::Workflows,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        last_pane_sel: Default::default(),
        pending_pane: None,
        fleet_search: None,
        search_pending: None,
        src_pending: None,
        cited_pending: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_multi: Vec::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        link_hover: None,
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    };
    {
        let mut b = ui.board.blocking_write();
        b.journal = vec![
            ev(Some("kkk"), "host joined"),
            ev(Some("kkk"), "scanned · 3 clis"),
            ev(None, "connected · session ab12"),
            ev(Some("beta"), "task t-9 → Failed"),
        ];
    }
    let board = ui.board.blocking_read().clone();
    (ui, board)
}

#[test]
fn f3_opens_the_journal_tail_from_a_list_view() {
    let (mut ui, board) = board_with_journal();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    match &ui.modal {
        Some(Modal::Journal {
            entries,
            query,
            cursor,
            hx,
            ..
        }) => {
            assert_eq!(entries.len(), 4, "the board tail is snapshotted");
            assert_eq!(query.as_str(), "", "fresh filter");
            assert_eq!(*cursor, 0);
            assert_eq!(*hx, 0, "fresh journal starts un-scrolled");
        }
        other => panic!("F3 must open the journal, got {other:?}"),
    }
}

#[test]
fn f3_on_the_open_journal_closes_it_for_real() {
    // The 890 live trap: the operator reads the journal and presses F3
    // again to leave — the header's "F3 journal" reads as a toggle, and
    // the whole F-family behaves that way (F1/F4 close theirs on any
    // key, ctrl+k closes the palette — the 759 family). The key landed
    // NOWHERE: the fall-through editor arm ate it, the journal stayed,
    // and the next typing went into the filter. The repeated opener
    // closes — and the close arm RETURNS (no re-creation: the
    // invisible-modal class).
    let (mut ui, board) = board_with_journal();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::Journal { .. })),
        "the journal is open"
    );
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    assert!(ui.modal.is_none(), "F3 again closes — no invisible modal");
    // The keys are free: the next F3 re-opens (a toggle, not a dead
    // state).
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::Journal { .. })),
        "F3 re-opens after its own close"
    );
    // Mid-filter too: F-keys are not letters (the 884 rule is about
    // LETTERS) — the toggle answers on a typed query the same way.
    handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
    match &ui.modal {
        Some(Modal::Journal { query, .. }) => {
            assert_eq!(query.as_str(), "e", "the letter types first");
        }
        _ => panic!("modal stays open for the letter"),
    }
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    assert!(ui.modal.is_none(), "F3 closes mid-filter as well");
}

#[test]
fn typing_filters_and_arrows_move_for_real() {
    let (mut ui, board) = board_with_journal();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    // Type `e` — only the beta host's line matches ("beta", "Failed");
    // a, d, l, t would also type.
    handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
    match &ui.modal {
        Some(Modal::Journal { query, cursor, .. }) => {
            assert_eq!(query.as_str(), "e");
            assert_eq!(*cursor, 0);
        }
        _ => panic!("modal stays open"),
    }
    // Wave 884 (the live find: "w884-blocked" landed as
    // "w884-bloced"): with a typed query the letters are the
    // filter's — `j` TYPES; the shown rows move with the ARROWS.
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    match &ui.modal {
        Some(Modal::Journal { query, cursor, .. }) => {
            assert_eq!(query.as_str(), "ej", "j types into the query");
            assert_eq!(*cursor, 0, "typing does not move the cursor");
        }
        _ => panic!("modal stays open"),
    }
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    match &ui.modal {
        Some(Modal::Journal { query, cursor, .. }) => {
            assert_eq!(query.as_str(), "e", "backspace edits, the arrow moves");
            assert_eq!(*cursor, 1, "↓ walks the shown rows mid-filter");
        }
        _ => panic!("modal stays open"),
    }
    // Backspace clears the filter; the full tail is visible again and
    // the letters are STILL the filter's (wave 1176 — the line is a real
    // editor from the first keystroke): `j` types, the rows move with
    // the ARROWS.
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    match &ui.modal {
        Some(Modal::Journal { query, .. }) => {
            assert_eq!(query.as_str(), "j", "the first letter types (1176)");
        }
        _ => panic!("modal stays open"),
    }
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    match &ui.modal {
        Some(Modal::Journal { cursor, .. }) => {
            assert_eq!(*cursor, 1, "the arrow walks the visible rows");
        }
        _ => panic!("modal stays open"),
    }
    // A nonsense query empties the visible set and clamps to 0.
    handle_key(&mut ui, &board, press(KeyCode::Char('z'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('z'))).unwrap();
    match &ui.modal {
        Some(Modal::Journal { query, cursor, .. }) => {
            assert_eq!(query.as_str(), "zz");
            assert_eq!(*cursor, 0, "clamped when nothing matches");
        }
        _ => panic!("modal stays open"),
    }
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc must close the journal");
}

#[test]
fn a_query_beginning_with_a_browse_letter_types_whole() {
    // THE 1175 live datum: typing "joined" into an EMPTY journal filter
    // landed as "oined" — the first `j` was the browse grammar's (the
    // 884-era empty-query arms), and every query that begins with
    // j/k/g/G was untypeable. The 795 law family-wide (wave 1176): the
    // line is a real editor FROM THE FIRST KEYSTROKE; the letters are
    // the filter's. Red on the old code (the `j` moved the cursor, the
    // query stayed empty).
    let (mut ui, board) = board_with_journal();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    for c in "joined".chars() {
        handle_key(&mut ui, &board, press(KeyCode::Char(c))).unwrap();
    }
    match &ui.modal {
        Some(Modal::Journal { query, .. }) => {
            assert_eq!(
                query.as_str(),
                "joined",
                "the needle lands whole — no letter is browse-food"
            );
        }
        _ => panic!("modal stays open"),
    }
}

#[test]
fn page_home_end_and_esc_for_real() {
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-journal2.db"))),
        wake: mpsc::channel::<()>(1).0,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req: mpsc::channel::<UiRequest>(1).0,
        job_tx: std::sync::mpsc::channel::<JobDone>().0,
        jobs: std::sync::mpsc::channel::<JobDone>().1,
        send_tx: std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP).0,
        read_tx: std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP).0,
        companion_runner: None,
        log_mouth: None,
        strip_host: None,
        view: View::Workflows,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: Vec::new(),
        pane_idx: 0,
        pane_sel: None,
        last_pane_sel: Default::default(),
        pending_pane: None,
        fleet_search: None,
        search_pending: None,
        src_pending: None,
        cited_pending: None,
        screen: String::new(),
        scroll: 0,
        screen_h: 0,
        screen_w: 150,
        tree_h: 0,
        history: 0,
        input: crate::text_editor::TextEditor::new("", false),
        hist: crate::input_history::InputHistory::default(),
        direct: false,
        direct_buf: String::new(),
        clip: String::new(),
        ticks: 0,
        wf_idx: 0,
        wf_sel_id: String::new(),
        wf_multi: Vec::new(),
        wf_filter: crate::wf_filter::WfFilter::default(),
        seen_wf: std::collections::HashMap::new(),
        wf_boot_seeded: false,
        seen_env: std::collections::HashMap::new(),
        mail_boot_seeded: false,
        hit: Hit::default(),
        wf_item_of: Vec::new(),
        tree_idx: 0,
        tree_sel: None,
        tree_offset: 0,
        expanded: std::collections::HashSet::new(),
        pane_activity: std::collections::HashMap::new(),
        fleet: Default::default(),
        prev_aim: None,
        copy: None,
        copy_search: None,
        copy_search_back: false,
        copy_last_back: false,
        copy_last: None,
        copy_hit: None,
        mouse_sel: None,
        mouse_gest: Default::default(),
        link_hover: None,
        modal: None,
        detail: None,
        detail_scroll: 0,
        detail_hx: 0,
        detail_h: 0,
        card_scroll: std::collections::HashMap::new(),
        card_h: 0,
        card_agent: None,
        modal_h: 0,
        toasts: Vec::new(),
        notify_mode: crate::notify::NotifyMode::Off,
        term_caps: crate::notify::TermCaps::default(),
        notif_prev: None,
        cfg: drover_core::config::UiConfig::default(),
        scrollback: drover_core::config::DEFAULT_SCROLLBACK,
        poll_ticks: 1,
    };
    {
        let mut b = ui.board.blocking_write();
        b.journal = (0..25)
            .map(|i| ev(Some("kkk"), &format!("event {i}")))
            .collect();
    }
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    // PgDn steps by a page; PgUp back; Home/End jump.
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 10, .. })));
    handle_key(&mut ui, &board, press(KeyCode::PageDown)).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 20, .. })));
    handle_key(&mut ui, &board, press(KeyCode::End)).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 24, .. })));
    handle_key(&mut ui, &board, press(KeyCode::Home)).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 0, .. })));
    // g/G too.
    // The letters are the filter's now (wave 1176): G/g TYPE, the ends
    // ride Home/End (the legs above).
    handle_key(&mut ui, &board, press(KeyCode::Char('G'))).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::Journal { query, .. }) if query.as_str() == "G"),
        "G types into the filter"
    );
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('g'))).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::Journal { query, .. }) if query.as_str() == "g"),
        "g types into the filter"
    );
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    // Esc closes for real — the guard class (see key_close_tests).
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc must close the journal");
}

#[test]
fn f3_journal_refreshes_live_against_a_growing_board() {
    let (mut ui, board) = board_with_journal();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { cursor: 0, .. })));
    // A peer event lands after the snapshot was taken.
    let mut live = board.journal.clone();
    live.insert(0, ev(None, "host beta left"));
    if let Some(Modal::Journal {
        entries, cursor, ..
    }) = &mut ui.modal
    {
        crate::journal::refresh(entries, &live, cursor); // render() each frame
        assert_eq!(entries.len(), 5, "new events are picked up live");
        assert_eq!(entries[0].line, "host beta left", "newest on top");
        assert_eq!(*cursor, 0, "pinned at the newest end auto-follows");
    }
}

#[test]
fn journal_arrows_scroll_long_lines_and_esc_still_closes() {
    // P2 #9 dobór on the real handler: ←/→ must scroll the hx offset
    // (so a long event line's tail is readable), saturate at 0, survive a
    // filter, and Esc must still close — no regression to the esc guard.
    let (mut ui, board) = board_with_journal();
    handle_key(&mut ui, &board, press(KeyCode::F(3))).unwrap();
    // Left at 0 saturates; Right advances.
    handle_key(&mut ui, &board, press(KeyCode::Left)).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 0, .. })));
    handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Right)).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
    // hx survives a filter narrowing; with text the letters type
    // (wave 884) and the shown rows move with the ARROWS.
    handle_key(&mut ui, &board, press(KeyCode::Char('e'))).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
    handle_key(&mut ui, &board, press(KeyCode::Char('j'))).unwrap();
    assert!(matches!(&ui.modal, Some(Modal::Journal { hx: 2, .. })));
    let typed = match &ui.modal {
        Some(Modal::Journal { query, .. }) => query.as_str().to_string(),
        _ => String::new(),
    };
    assert_eq!(typed, "ej", "j types mid-filter");
    handle_key(&mut ui, &board, press(KeyCode::Backspace)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Down)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::Journal {
            hx: 2,
            cursor: 1,
            ..
        })
    ));
    // Esc still closes for real (the invisible-modal guard).
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the journal after hscroll");
}

// --- the T door's restore (wave 843): esc hands the journal back ----------
//
// The 1322 live hunt: T on the journal's fired row opened the task
// transcript over the board — and TWO escs left the transcript standing
// while the loop rendered (the clock moved) and ctrl+q still worked. The
// pin drives the same round trip on the REAL handlers: T opens, esc
// restores, the second esc closes — the reader is never held.

fn seed_fired_wf(ui: &Ui) -> drover_core::workflow::Workflow {
    let task_id = "11111111-2222-3333-4444-555555555555".to_string();
    let wf = drover_core::workflow::Workflow {
        id: "wf-t-door".into(),
        name: "wjt".into(),
        sources: Vec::new(),
        join: drover_core::workflow::Join::All,
        dst_agent: "local".into(),
        prompt: "echo hi".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "ended:done".into(),
        iterations: 1,
        fired_task: Some(task_id),
        note: None,
        created_at: 1,
        state_changed_at: 1,
        wake_at: None,
        fired_task_status: None,
    };
    ui.store.insert(&wf).unwrap();
    wf
}

fn journal_over_fired_row(ui: &mut Ui, wf: &drover_core::workflow::Workflow) {
    let short = drover_core::engine::short_id(wf.fired_task.as_deref().unwrap());
    {
        let mut b = ui.board.blocking_write();
        b.journal = vec![ev(
            Some("local"),
            &format!("workflow wjt fired · iter 1/1 → {short} on local"),
        )];
    }
    ui.modal = Some(Modal::Journal {
        entries: ui.board.blocking_read().journal.clone(),
        query: crate::text_editor::TextEditor::default(),
        cursor: 0,
        can_stop: true,
        can_read: true,
        hx: 0,
    });
}

#[test]
fn the_journal_t_door_esc_hands_the_journal_back() {
    let (mut ui, board) = board_with_journal();
    let store = std::env::temp_dir().join(format!("drover-jt-door-{}.db", uuid::Uuid::new_v4()));
    ui.store = std::sync::Arc::new(Store::load(store));
    let wf = seed_fired_wf(&ui);
    journal_over_fired_row(&mut ui, &wf);
    // T opens the task transcript, the journal riding in the restore.
    handle_key(&mut ui, &board, press(KeyCode::Char('T'))).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { .. })),
        "T opens the fired task's transcript"
    );
    // esc #1: no filter line was opened — the journal must come back.
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(
        matches!(&ui.modal, Some(Modal::Journal { .. })),
        "esc hands the journal back (the 843 restore) — the transcript never holds the reader"
    );
    // esc #2: the journal itself closes for real (no invisible residue).
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    assert!(ui.modal.is_none(), "the second esc closes the journal");
}
