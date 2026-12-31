//! The task-transcript family, verbatim from key_close_tests.rs (the
//! 1285 slice): t opens the transcript over a fake engine on the REAL
//! UiRequest channel, a finishing task lands in the open modal,
//! refresh errors keep the snapshot, the arrows scroll horizontally
//! and Esc still closes.

use super::key_close_tests::{esc, form_frame_at, key, sample_task, wf};
use super::*;

#[test]
fn t_opens_task_transcript_and_esc_closes_it() {
    // A fake engine answering TaskGet on the UiRequest channel.
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(8);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-tkey.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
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
    let engine = std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { reply, .. } = msg {
                let task = sample_task();
                let _ = reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                    task,
                }));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    // BACKLOG #15: `t` opens the transcript IMMEDIATELY in the loading
    // state (the wire read parks a detached worker, not the console)…
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript {
            task: None,
            receipt: None,
            job: Some(_),
            ..
        })
    ));
    // …the worker lands the task, and the loop's drain (each frame, like
    // `app`) delivers it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ui.drain_jobs();
        if matches!(&ui.modal, Some(Modal::TaskTranscript { task: Some(_), .. })) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the detached worker must report back"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::TaskTranscript { task, scroll, .. }) => {
            assert_eq!(task.as_ref().map(|t| t.id.as_str()), Some("t-1"));
            assert_eq!(*scroll, 0);
        }
        other => panic!("drain must fill the transcript, got {other:?}"),
    }
    // scrolling works on the real handler…
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &key(KeyCode::PageDown, KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::TaskTranscript { scroll, .. }) => {
            assert_eq!(*scroll, crate::transcript::TRANSCRIPT_PAGE);
        }
        _ => panic!("still a transcript"),
    }
    // …and Esc closes for real.
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &esc()).unwrap();
    assert!(ui.modal.is_none(), "Esc closes the transcript");
    drop(ui.req);
    let _ = engine.join();
}

/// Wave 798: the transcript LIVES — a task finishing while you read
/// lands IN the open modal. The board `t` used to fill ONCE: opened on
/// a running task, the modal froze at `running / (no output)` forever
/// (the 639/797 snapshot class on the last snapshot surface).
#[test]
fn transcript_lives_a_finishing_task_lands_in_the_open_modal() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(8);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-tlive.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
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
    // The engine: the FIRST TaskGet answers the running moment (no
    // output yet), every later one answers the finished task — the
    // completion arriving while the modal stays open.
    let asks = AtomicUsize::new(0);
    let engine = std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { reply, .. } = msg {
                let n = asks.fetch_add(1, Ordering::SeqCst);
                let mut t = sample_task();
                if n == 0 {
                    t.status = drover_core::remote_agents_shared::TaskStatus::Running;
                    t.result = None;
                    t.exit_code = None;
                } else {
                    t.status = drover_core::remote_agents_shared::TaskStatus::Done;
                    t.result = Some("w798-live-proof".into());
                }
                let _ = reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                    task: t,
                }));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    // The initial fill lands the RUNNING moment.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ui.drain_jobs();
        if matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                task: Some(t),
                ..
            }) if t.status == drover_core::remote_agents_shared::TaskStatus::Running
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the initial fill must land the running task"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    ui.drain_jobs();
    let job_after_fill = match &ui.modal {
        Some(Modal::TaskTranscript { job, .. }) => *job,
        other => panic!("the running fill: {other:?}"),
    };
    assert_eq!(job_after_fill, None, "fill consumes its job");
    // An off-cadence idle tick spends NO wire (job stays None).
    ui.refresh_transcript(1);
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { job: None, .. })),
        "off-cadence ticks don't re-arm"
    );
    // The cadence tick re-arms the wire behind the OPEN modal — the
    // discriminator: the old code had no re-arm at all.
    ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { job: Some(_), .. })),
        "the cadence tick re-arms the refetch"
    );
    // The refreshed answer lands: DONE with the reply.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ui.drain_jobs();
        if matches!(
            &ui.modal,
            Some(Modal::TaskTranscript {
                task: Some(t),
                ..
            }) if t.status == drover_core::remote_agents_shared::TaskStatus::Done
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the refreshed completion must land in the open modal"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // ONE frame of the still-open modal carries the answer — the old
    // snapshot rendered `running / (no output)` until Esc.
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("w798-live-proof"),
        "the completion is IN the frame:\n{frame}"
    );
    assert!(
        frame.contains("status   done"),
        "the status flipped in place:\n{frame}"
    );
    // A terminal task stops the polling: no re-arm on cadence.
    ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
    assert!(
        matches!(&ui.modal, Some(Modal::TaskTranscript { job: None, .. })),
        "a terminal task never re-arms"
    );
    // Esc closes for real; a refresh on a closed modal is a silent no-op.
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &esc()).unwrap();
    assert!(ui.modal.is_none());
    ui.refresh_transcript(crate::transcript::REFRESH_TICKS);
    assert!(ui.modal.is_none(), "no modal — nothing re-arms");
    drop(ui.req);
    let _ = engine.join();
}

/// Wave 798's never-closes rule: a REFRESH that finds nothing (host
/// forgot the task mid-read) keeps the held snapshot and stops the
/// polling — only the INITIAL fill answers hard with the toast.
#[test]
fn transcript_refresh_not_found_keeps_the_snapshot() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut held = sample_task();
    held.status = drover_core::remote_agents_shared::TaskStatus::Running;
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: Some(held.clone()),
        scroll: 3,
        hx: 1,
        at_tail: false,
        verify: vec!["── verify journal ──".into()],
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: Some(7),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.fill_task(7, Ok(None));
    match &ui.modal {
        Some(Modal::TaskTranscript {
            task,
            job,
            scroll,
            hx,
            receipt,
            ..
        }) => {
            assert_eq!(task.as_ref().map(|t| t.status), Some(held.status));
            assert_eq!(*job, None, "polling stops");
            assert_eq!(*scroll, 3, "the reading position survives");
            assert_eq!(*hx, 1);
            assert_eq!(*receipt, None);
        }
        other => panic!("the reading surface never closes itself: {other:?}"),
    }
    assert!(ui.toasts.is_empty(), "a refresh failure is not a toast");
}

/// The refresh's wire error is equally non-fatal mid-read: the
/// snapshot stays (the initial fill still answers hard).
#[test]
fn transcript_refresh_error_keeps_snapshot_initial_fill_still_closes() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    let mut held = sample_task();
    held.status = drover_core::remote_agents_shared::TaskStatus::Running;
    // Mid-read error: keep the snapshot, stop polling.
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: Some(held.clone()),
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: Some(7),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.fill_task(7, Err("wire down".into()));
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript {
            task: Some(_),
            job: None,
            ..
        })
    ));
    assert!(ui.toasts.is_empty());
    // The initial fill (no snapshot yet) still closes with the toast.
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt: None,
        job: Some(9),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.fill_task(9, Err("wire down".into()));
    assert!(ui.modal.is_none(), "the initial fill answers hard");
    assert!(!ui.toasts.is_empty(), "the error is spoken");
}

/// Wave 799: the verify journal follows the workflow's BOARD heartbeat
/// while the transcript is open. 798 made the task body live; the pass
/// recorded AFTER the open (the engine records verify before the board
/// sees ended) used to stay invisible for the whole read.
#[test]
fn verify_journal_lands_in_the_open_transcript_when_the_board_moves() {
    let mut ui = crate::ui::key_close_tests::bare_ui();
    ui.view = View::Workflows;
    let id = "w799-verify-heartbeat";
    // The store holds the pass (as the engine records it: command,
    // exit, output); the board row is NEWER than the modal's stamp —
    // the workflow ended while we read. A PRIVATE board (not the
    // global singleton) keeps the pin deterministic against parallel
    // tests that rewrite the shared board.
    ui.store
        .record(
            "verify",
            id,
            "$ echo verify-pass-799\nexit 0\nverify-pass-799",
        )
        .unwrap();
    let board: drover_core::SharedBoard =
        std::sync::Arc::new(tokio::sync::RwLock::new(drover_core::Board::default()));
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
        b.workflows[0].id = id.into();
        b.workflows[0].state = "ended:done".into();
        b.workflows[0].state_changed_at = 200;
    }
    ui.board = board.clone();
    let mut held = sample_task();
    held.status = drover_core::remote_agents_shared::TaskStatus::Done;
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "w799".into(),
        agent: "local".into(),
        task: Some(held),
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: Some(id.into()),
        verify_ts: 100,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    // ONE frame: the journal is read from the store and painted.
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        frame.contains("── verify journal ──"),
        "the WHY lands in the open modal:\n{frame}"
    );
    assert!(
        frame.contains("verify-pass-799"),
        "the pass's evidence is in the frame:\n{frame}"
    );
    // The stamp advanced with the read — the next quiet frame does not
    // re-read (and the modal keeps the journal).
    match &ui.modal {
        Some(Modal::TaskTranscript {
            verify_ts, verify, ..
        }) => {
            assert_eq!(*verify_ts, 200, "the heartbeat stamp moved");
            assert!(
                verify.iter().any(|l| l == "── verify journal ──"),
                "the journal stays in the modal"
            );
        }
        other => panic!("the transcript survives the refresh: {other:?}"),
    }
    // Quiet board → nothing re-reads, nothing changes.
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(frame.contains("── verify journal ──"));
    // A stale stamp on a RESUME transcript (wf_id: None) never reads,
    // even with the freshest possible row.
    ui.modal = Some(Modal::TaskTranscript {
        wf_name: "echo".into(),
        agent: "local".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        receipt: Some("receipt".into()),
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let frame = form_frame_at(&mut ui, 92, 42);
    assert!(
        !frame.contains("── verify journal ──"),
        "the resume path has no workflow to follow:\n{frame}"
    );
}

#[test]
fn transcript_arrows_scroll_horizontally_and_esc_still_closes() {
    // P1.4 dobór on the real handler: ←/→ scroll the hx offset (so a
    // long output line's tail is readable), saturate at 0, and Esc still
    // closes — no regression to the esc guard.
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(8);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    let mut ui = Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(std::env::temp_dir().join("drover-thx.db"))),
        wake,
        locally_failed_mail: Vec::new(),
        locally_cancelled_wf: Vec::new(),
        req,
        job_tx,
        jobs,
        send_tx,
        read_tx,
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
    let engine = std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            if let UiRequest::Cmd { reply, .. } = msg {
                let task = sample_task();
                let _ = reply.send(Ok(drover_core::remote_agents_shared::CommandResult::Task {
                    task,
                }));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.workflows = vec![wf(Some("t-1".into()))];
    }
    let b = board.blocking_read().clone();
    handle_key(&mut ui, &b, key(KeyCode::Char('t'), KeyModifiers::NONE)).unwrap();
    // Left at 0 saturates; Right advances hx (the offset is what renders a
    // long line's tail).
    handle_key(&mut ui, &b, key(KeyCode::Left, KeyModifiers::NONE)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript { hx: 0, .. })
    ));
    handle_key(&mut ui, &b, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &b, key(KeyCode::Right, KeyModifiers::NONE)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript { hx: 2, .. })
    ));
    // vertical scroll still works while hx is set…
    handle_key(&mut ui, &b, key(KeyCode::Char('j'), KeyModifiers::NONE)).unwrap();
    assert!(matches!(
        &ui.modal,
        Some(Modal::TaskTranscript {
            hx: 2,
            scroll: 1,
            ..
        })
    ));
    // …and Esc closes for real.
    handle_key(&mut ui, &b, key(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
    assert!(
        ui.modal.is_none(),
        "Esc closes the transcript after hscroll"
    );
    drop(ui.req);
    let _ = engine.join();
}
