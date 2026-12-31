//! BACKLOG #15: modal-opening user verbs (`m` model picker, `t`
//! transcript) open IMMEDIATELY and fill from detached workers — a
//! silent host delays the DATA, never the console. Guards here:
//! only the modal that started a job gets filled (a closed modal is
//! never resurrected — the invisible-modal bug class); loading keys
//! are inert (no underflow on an empty list, no empty-model write);
//! a silent host toasts and closes instead of leaving a dead modal.

use super::*;

/// The park-law ceiling (detached_verb_tests wording): «instant» means
/// «not a multi-second park» — 3 s survives a loaded machine and still
/// speaks every wire bound red.
const PARK_CEILING: std::time::Duration = std::time::Duration::from_secs(3);

/// A minimal Ui for drain/queue tests — no wire, no worker: jobs and
/// sends are pushed (or enqueued) by hand and drained by hand, so the
/// words are asserted deterministically.
pub(crate) fn bare() -> Ui {
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, _rr) = mpsc::channel::<UiRequest>(1);
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, _send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    let (read_tx, _read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    Ui {
        own_session: None,
        board: drover_core::board::shared(),
        store: Arc::new(Store::load(
            std::env::temp_dir().join(format!("drover-jobs-{}.db", uuid::Uuid::new_v4())),
        )),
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
        view: View::Hosts,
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
    }
}

fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    let mut k = KeyEvent::new(code, mods);
    k.kind = KeyEventKind::Press;
    k
}

fn loading_picker(job: u64) -> Modal {
    Modal::ModelPicker(crate::model_picker::ModelPickerState {
        path: String::new(),
        agent: "a1".into(),
        kind: AgentKind::Opencode,
        models: Vec::new(),
        current: None,
        cursor: 0,
        job: Some(job),
        query: crate::text_editor::TextEditor::new("", false),
        typing: false,
        win: 0,
    })
}

fn loading_transcript(job: u64) -> Modal {
    Modal::TaskTranscript {
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        wf_name: "w".into(),
        agent: "a1".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        receipt: None,
        job: Some(job),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    }
}

fn sample_task() -> drover_core::remote_agents_shared::AutonomousTask {
    drover_core::remote_agents_shared::AutonomousTask {
        id: "t-1".into(),
        initiator: None,
        prompt: "p".into(),
        status: drover_core::remote_agents_shared::TaskStatus::Done,
        result: None,
        error: None,
        created_at: 0,
        started_at: None,
        finished_at: None,
        exit_code: None,
    }
}

#[test]
fn model_picker_fills_from_its_job_and_points_at_the_current_model() {
    let mut ui = bare();
    ui.modal = Some(loading_picker(7));
    ui.job_tx
        .send(JobDone::Models {
            job: 7,
            current: Some("o/y".into()),
            list: vec!["o/x".into(), "o/y".into()],
            err: None,
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            models,
            current,
            cursor,
            job,
            ..
        })) => {
            assert_eq!(models, &vec!["o/x".to_string(), "o/y".to_string()]);
            assert_eq!(current.as_deref(), Some("o/y"));
            assert_eq!(*cursor, 1, "the cursor lands on the current model");
            assert!(job.is_none(), "job done — the loading state must clear");
        }
        other => panic!("the picker must stay a picker, got {other:?}"),
    }
}

#[test]
fn an_empty_list_swaps_the_loading_picker_into_the_free_text_form() {
    // A host that answered but has no model list (CLI without one):
    // the free-text form, prefilled with the current model.
    let mut ui = bare();
    ui.modal = Some(loading_picker(7));
    ui.job_tx
        .send(JobDone::Models {
            job: 7,
            current: Some("keep".into()),
            list: Vec::new(),
            err: None,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        matches!(&ui.modal, Some(Modal::ModelForm { .. })),
        "empty live list → free-text form, got {:?}",
        ui.modal
    );
}

#[test]
fn a_silent_host_toasts_and_closes_the_loading_picker() {
    // The inspect probe never answered: the picker must not linger as a
    // dead modal, and the free-text fallback must NOT appear (that
    // would look like the verb worked).
    let mut ui = bare();
    ui.modal = Some(loading_picker(7));
    ui.job_tx
        .send(JobDone::Models {
            job: 7,
            current: None,
            list: Vec::new(),
            err: Some("no reply within 30000ms — peer silent, call abandoned".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "a silent host closes the picker");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("models: no reply")),
        "the toast names the silent host: {:?}",
        ui.toasts
    );
}

#[test]
fn a_result_for_a_closed_or_newer_modal_is_dropped() {
    // The picker was esc'd before the reply landed: the result must not
    // resurrect anything (the invisible-modal bug class).
    let mut ui = bare();
    ui.job_tx
        .send(JobDone::Models {
            job: 7,
            current: None,
            list: vec!["o/x".into()],
            err: None,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "closed modal stays closed");

    // A NEWER picker (fresh job id) must not be filled by the stale job.
    ui.modal = Some(loading_picker(8));
    ui.job_tx
        .send(JobDone::Models {
            job: 7,
            current: None,
            list: vec!["o/x".into()],
            err: None,
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::ModelPicker(crate::model_picker::ModelPickerState { models, job, .. })) => {
            assert!(models.is_empty(), "stale result dropped");
            assert_eq!(*job, Some(8), "still loading its OWN job");
        }
        other => panic!("got {other:?}"),
    }
}

#[test]
fn loading_picker_keys_are_inert_no_panic_no_write() {
    // j/k over an EMPTY list used to underflow usize in the j arm
    // (`(c + 1).min(n - 1)` with n == 0); a typed char must not move a
    // cursor over nothing. None of it may reach set_model — its wire
    // call on this dead channel would park 30 s, and this test
    // timing out IS the regression.
    let mut ui = bare();
    ui.modal = Some(loading_picker(9));
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    let t0 = std::time::Instant::now();
    for c in ['j', 'k', 'a', 'x'] {
        let m = ui.modal.clone().unwrap();
        modal_key(&mut ui, &b, m, &key(KeyCode::Char(c), KeyModifiers::NONE)).unwrap();
    }
    assert!(
        t0.elapsed() < PARK_CEILING,
        "loading keys answer instantly, took {:?}",
        t0.elapsed()
    );
    match &ui.modal {
        Some(Modal::ModelPicker(crate::model_picker::ModelPickerState { models, job, .. })) => {
            assert!(
                models.is_empty() && job.is_some(),
                "still loading, untouched"
            );
        }
        other => panic!("got {other:?}"),
    }
}

#[test]
fn enter_while_loading_closes_without_writing() {
    // Enter on a loading picker closes it — there is nothing to pick,
    // so nothing may be written to the host's config.
    let mut ui = bare();
    ui.modal = Some(loading_picker(9));
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    let t0 = std::time::Instant::now();
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &key(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "Enter while loading must not reach the wire, took {:?}",
        t0.elapsed()
    );
    assert!(ui.modal.is_none(), "Enter closes the loading picker");
}

#[test]
fn fill_task_delivers_the_task_and_keeps_the_scroll_position() {
    let mut ui = bare();
    ui.modal = Some(Modal::TaskTranscript {
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        wf_name: "w".into(),
        agent: "a1".into(),
        task: None,
        scroll: 5,
        hx: 1,
        at_tail: false,
        receipt: None,
        job: Some(3),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.job_tx
        .send(JobDone::Task {
            job: 3,
            task: Ok(Some(sample_task())),
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::TaskTranscript {
            verify: _,
            task,
            job,
            scroll,
            hx,
            ..
        }) => {
            assert_eq!(task.as_ref().map(|t| t.id.as_str()), Some("t-1"));
            assert!(job.is_none(), "loading done");
            assert_eq!(
                (*scroll, *hx),
                (5, 1),
                "the user's scroll survives the fill"
            );
        }
        other => panic!("got {other:?}"),
    }
}

/// Wave 1225: a body of 45 numbered rows — the growth a live refetch
/// delivers while the reader watches.
fn grown_task() -> drover_core::remote_agents_shared::AutonomousTask {
    let body: Vec<String> = (0..45).map(|i| format!("out-{i}")).collect();
    drover_core::remote_agents_shared::AutonomousTask {
        result: Some(body.join("\n")),
        ..sample_task()
    }
}

#[test]
fn the_riding_reader_follows_the_grown_body_on_a_refetch() {
    // Wave 1225, the 1155 family: a reader sitting on the tail rides the
    // ~2s refetch — `usize::MAX` (the key handler's own "last page" word)
    // and the paint's clamp land them on the NEW tail, not where the tail
    // used to be.
    let mut ui = bare();
    ui.modal = Some(Modal::TaskTranscript {
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        wf_name: "w".into(),
        agent: "a1".into(),
        task: Some(sample_task()),
        scroll: 0,
        hx: 0,
        at_tail: true,
        receipt: None,
        job: Some(3),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.job_tx
        .send(JobDone::Task {
            job: 3,
            task: Ok(Some(grown_task())),
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::TaskTranscript {
            scroll, at_tail, ..
        }) => {
            assert_eq!(
                *scroll,
                usize::MAX,
                "the ride is armed — the paint clamps onto the new tail"
            );
            assert!(*at_tail, "still riding");
        }
        other => panic!("got {other:?}"),
    }
}

#[test]
fn the_scrolled_reader_survives_the_refetch_in_place() {
    // The contract's second leg: a reader scrolled into history keeps
    // their place — the top-anchored scroll pins by construction, the
    // refetch must not touch the offset.
    let mut ui = bare();
    ui.modal = Some(Modal::TaskTranscript {
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        wf_name: "w".into(),
        agent: "a1".into(),
        task: Some(sample_task()),
        scroll: 5,
        hx: 0,
        at_tail: false,
        receipt: None,
        job: Some(3),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.job_tx
        .send(JobDone::Task {
            job: 3,
            task: Ok(Some(grown_task())),
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::TaskTranscript {
            scroll, at_tail, ..
        }) => {
            assert_eq!(*scroll, 5, "the place survives the refetch");
            assert!(!*at_tail, "the reader is not at the tail");
        }
        other => panic!("got {other:?}"),
    }
}

#[test]
fn the_end_jump_marks_the_reader_riding_and_k_unpins() {
    // The key grammar of the ride: the end jumps mark the reader as
    // riding, up-moves into history unpin — the paint re-derives the
    // rest on every frame.
    let mut ui = bare();
    ui.modal = Some(Modal::TaskTranscript {
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        wf_name: "w".into(),
        agent: "a1".into(),
        task: Some(sample_task()),
        scroll: 0,
        hx: 0,
        at_tail: false,
        receipt: None,
        job: None,
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    let board = drover_core::board::shared();
    let b = board.blocking_read().clone();
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &key(KeyCode::Char('G'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::TaskTranscript {
            scroll, at_tail, ..
        }) => {
            assert_eq!(*scroll, usize::MAX, "G asks for the last page");
            assert!(*at_tail, "G marks the reader as riding");
        }
        other => panic!("got {other:?}"),
    }
    let m = ui.modal.clone().unwrap();
    modal_key(&mut ui, &b, m, &key(KeyCode::Char('k'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::TaskTranscript { at_tail, .. }) => {
            assert!(!*at_tail, "k unpins — the reader walks into history");
        }
        other => panic!("got {other:?}"),
    }
}

#[test]
fn fill_task_keeps_a_receipt_modal_open_when_the_host_forgot_the_task() {
    // Wave 771: a resume transcript (receipt present) stays open and
    // shows the store's receipt; a BOARD transcript (receipt: None)
    // closes with the not-found toast, as before.
    let mut ui = bare();
    ui.modal = Some(Modal::TaskTranscript {
        verify: Vec::new(),
        wf_id: None,
        verify_ts: 0,
        wf_name: "Echo w771".into(),
        agent: "a1".into(),
        task: None,
        scroll: 0,
        hx: 0,
        at_tail: false,
        receipt: Some("resumed \"Echo w771\" on a1 — done\nalive-again".into()),
        job: Some(3),
        restore: None,
        filter: None,
        applied: String::new(),
        history: Vec::new(),
        hcur: 0,
    });
    ui.job_tx
        .send(JobDone::Task {
            job: 3,
            task: Ok(None),
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::TaskTranscript {
            task, job, receipt, ..
        }) => {
            assert!(task.is_none() && job.is_none(), "filled, no longer loading");
            assert!(
                receipt.is_some(),
                "the receipt rides for the render's fallback"
            );
        }
        other => panic!("the receipt modal must stay open, got {other:?}"),
    }
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text().contains("task not found")),
        "the receipt IS the answer — no dead-end toast"
    );
    // The board path: no receipt → close + toast (unchanged).
    let mut ui = bare();
    ui.modal = Some(loading_transcript(3));
    ui.job_tx
        .send(JobDone::Task {
            job: 3,
            task: Ok(None),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "the board transcript closes");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("task not found")),
        "the honest not-found toast stays"
    );
}

#[test]
fn fill_task_closes_with_a_not_found_or_wire_error_toast() {
    // Task gone (host restarted): toast + close.
    let mut ui = bare();
    ui.modal = Some(loading_transcript(3));
    ui.job_tx
        .send(JobDone::Task {
            job: 3,
            task: Ok(None),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "not-found closes the transcript");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("task not found on a1")),
        "the toast says which host: {:?}",
        ui.toasts
    );

    // Wire failure (silent host): toast + close.
    let mut ui = bare();
    ui.modal = Some(loading_transcript(4));
    ui.job_tx
        .send(JobDone::Task {
            job: 4,
            task: Err("no reply within 30000ms — peer silent, call abandoned".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "a wire error closes the transcript");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("transcript: no reply")),
        "the toast names the silent host: {:?}",
        ui.toasts
    );
}

// === wave 745: detached sends speak from the drain, with the verb's
// === own words — the words are pinned here so a refactor cannot
// === quietly rename what the operator reads.

fn sent_failure(kind: SendKind) -> JobDone {
    JobDone::Sent {
        kind,
        agent: "local".into(),
        result: Err("no reply within 2000ms — peer silent, call abandoned".into()),
        screen: None,
    }
}

/// Every verb's failure keeps its own prefix and its own side effects
/// (what the inline handler did, now one frame later): direct keys and
/// pastes leave direct mode, compose and kill do not.
#[test]
fn each_send_verb_speaks_its_own_failure_words() {
    let mut ui = bare();
    ui.direct = true;
    ui.job_tx.send(sent_failure(SendKind::Direct)).unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("direct: no reply within 2000ms")),
        "the direct prefix: {:?}",
        ui.toasts
    );
    assert!(!ui.direct, "a failed flush leaves direct mode");

    ui.direct = true;
    ui.job_tx.send(sent_failure(SendKind::DirectPaste)).unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("paste: no reply within 2000ms")),
        "the paste prefix: {:?}",
        ui.toasts
    );
    assert!(!ui.direct, "a failed paste leaves direct mode");

    ui.direct = true;
    ui.job_tx
        .send(sent_failure(SendKind::Compose {
            target: "ra:test.0".into(),
            history: 0,
        }))
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("send: no reply within 2000ms")),
        "the compose prefix: {:?}",
        ui.toasts
    );
    assert!(ui.direct, "compose mode survives a failed ⏎");

    ui.job_tx
        .send(sent_failure(SendKind::KillPane {
            agent: "local".into(),
            target: "ra:shell.0".into(),
        }))
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("kill pane: no reply within 2000ms")),
        "the kill prefix: {:?}",
        ui.toasts
    );
}

/// The kill's ACK: the success toast names the pane and the host, and
/// the strip/screen refresh follows (what `do_action` did inline).
#[test]
fn the_kill_ack_toasts_and_refreshes() {
    let mut ui = bare();
    ui.job_tx
        .send(JobDone::Sent {
            kind: SendKind::KillPane {
                agent: "local".into(),
                target: "ra:shell.0".into(),
            },
            agent: "local".into(),
            result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            screen: None,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text == "killed ra:shell.0 on local"),
        "the ack toast: {:?}",
        ui.toasts
    );
}

/// The compose echo (the worker's post-ack read) lands on the screen
/// while the operator is still on that pane — and is NOT hung under
/// another agent's header after a switch during the reply bound (the
/// stale-screen bug class). Wave 749: the echo's history window must
/// also still MATCH the surface's current want — an echo of a scrolled
/// read landing after a snap-back drops (the history-window guard).
#[test]
fn the_compose_echo_lands_only_while_still_on_the_pane() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    ui.job_tx
        .send(JobDone::Sent {
            kind: SendKind::Compose {
                target: "ra:test.0".into(),
                history: 0,
            },
            agent: "local".into(),
            result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            screen: Some(("ra:test.0".into(), 0, "ECHO".into())),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(ui.screen, "ECHO", "the echo is the screen");
    assert_eq!(ui.history, 0, "the echo's history window applies");

    // The operator switched agents during the bound: the late echo of
    // the OLD pane must not replace the NEW agent's screen.
    {
        let mut b = ui.board.blocking_write();
        let mut second = crate::ui::direct_mode_tests::agent("other");
        second.id = "id-other".into();
        b.agents.push(second);
    }
    ui.agent_idx = 1;
    ui.screen = "the other agent's screen".into();
    ui.job_tx
        .send(JobDone::Sent {
            kind: SendKind::Compose {
                target: "ra:test.0".into(),
                history: 0,
            },
            agent: "local".into(),
            result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            screen: Some(("ra:test.0".into(), 0, "STALE".into())),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.screen, "the other agent's screen",
        "a late echo never hangs under another agent's header"
    );
    // Wave 749, the history-window guard: back on the pane (live), an
    // echo of a SCROLLED read (history 400) drops — history text must
    // not hang under the live cursor.
    ui.agent_idx = 0;
    ui.screen = "live frame".into();
    ui.job_tx
        .send(JobDone::Sent {
            kind: SendKind::Compose {
                target: "ra:test.0".into(),
                history: drover_core::config::DEFAULT_SCROLLBACK,
            },
            agent: "local".into(),
            result: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
            screen: Some((
                "ra:test.0".into(),
                drover_core::config::DEFAULT_SCROLLBACK,
                "STALE SCROLLED".into(),
            )),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(ui.screen, "live frame", "the mismatched window drops");
}

/// The withdraw's drain-driven half: the wave-744 honesty survives the
/// detach — the outcome words, the journal record, the row flip, the
/// local-hold (the board must not clobber the ✗ back). A closed inbox
/// keeps everything but the row flip — the modal is not resurrected.
#[test]
fn the_withdraw_speaks_late_and_still_honest() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let env = ui.store.queue_envelope("local", "w745", "p", "me").unwrap();
    ui.store
        .set_envelope_failed(&env.id, "withdrawn by operator")
        .unwrap();
    let mut row = env.clone();
    row.state = "delivered".into();
    row.task_id = Some("task-745".into());
    ui.modal = Some(Modal::Inbox {
        mail: vec![row],
        cursor: 0,
        query: crate::text_editor::TextEditor::default(),
        typing: false,
    });
    // The PRESS side of the contract (the store write above is its
    // doing): membership of the quiet set is taken at the press —
    // the board's delivered → failed transition rides the wake and
    // must stay quiet while this test drives only the LATE drain
    // (the 961 split: press = membership + store, drain = verdict).
    ui.locally_failed_mail.push(env.id.clone());
    ui.job_tx
        .send(sent_failure(SendKind::Withdraw {
            task: "task-745".into(),
            host: "local".into(),
            envelope: env.id.clone(),
        }))
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("the cancel did not land")
                && t.text.contains("no reply within 2000ms")),
        "the wave-744 words ride the drain: {:?}",
        ui.toasts
    );
    assert!(
        ui.locally_failed_mail.contains(&env.id),
        "the flip is locally held against the stale board"
    );
    match &ui.modal {
        Some(Modal::Inbox { mail, .. }) => {
            assert_eq!(mail[0].state, "failed", "the open row shows ✗");
        }
        other => panic!("the inbox stays open, got {other:?}"),
    }
    // The journal carries the evidence, verbatim host and reason.
    let lines = ui.store.envelopes().unwrap();
    assert!(
        lines.iter().any(|e| e.id == env.id),
        "the row is in the store"
    );
    // A CLOSED inbox: the flip holds, no modal comes back.
    let mut ui2 = bare();
    // The press (offscreen) took the quiet-set membership; it lives
    // on the Ui, not in the modal — closing the inbox does not spend
    // it, and the drain only speaks the verdict (the 961 split).
    ui2.locally_failed_mail.push("e-closed".into());
    ui2.job_tx
        .send(sent_failure(SendKind::Withdraw {
            task: "task-746".into(),
            host: "local".into(),
            envelope: "e-closed".into(),
        }))
        .unwrap();
    ui2.drain_jobs();
    assert!(
        ui2.toasts.iter().any(|t| t.text.contains("did not land")),
        "the words speak regardless: {:?}",
        ui2.toasts
    );
    assert!(ui2.modal.is_none(), "no modal is resurrected");
    assert!(ui2.locally_failed_mail.contains(&"e-closed".to_string()));
}

/// The 961 wiring pin: the EMITTER passes the quiet set. The press
/// (the real `x`, through the dispatcher) joins `locally_failed_mail`;
/// the board's caught-up `failed` must arrive SILENT in
/// note_envelopes — while a failure the console only watched stays
/// loud. Dropping the pass-through resurrects the ghost toast
/// (`mail → … FAILED` stacked over the withdraw verdict); this pin
/// falls exactly there.
#[test]
fn the_emitter_quiets_the_withdraws_lifecycle_transition() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let queued = ui
        .store
        .queue_envelope("nosuchhost", "ghostw", "sits queued", "me")
        .unwrap();
    let board = drover_core::board::shared();
    {
        board.blocking_write().envelopes = vec![queued.clone()];
    }
    // First sight: silent (the boot-quiet contract).
    ui.note_envelopes(&board.blocking_read());
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
        "a first-sight letter never toasts: {:?}",
        ui.toasts
    );
    // The REAL press through the dispatcher.
    ui.modal = Some(Modal::Inbox {
        mail: vec![queued.clone()],
        cursor: 0,
        query: crate::text_editor::TextEditor::default(),
        typing: false,
    });
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.locally_failed_mail.contains(&queued.id),
        "the press joined the quiet set"
    );
    // The board catches up (the wake made the tick fast): the
    // emitter must NOT speak the ghost.
    {
        let mut failed = queued.clone();
        failed.state = "failed".into();
        board.blocking_write().envelopes = vec![failed];
    }
    ui.note_envelopes(&board.blocking_read());
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("FAILED")),
        "our own recall is not a failure: {:?}",
        ui.toasts
    );
    // The honest audit lives: a letter the console only WATCHED
    // (delivered, then failed — no withdraw) still toasts loudly.
    let mut watched = ui
        .store
        .queue_envelope("otherhost", "watched", "not mine", "me")
        .unwrap();
    watched.state = "delivered".into();
    {
        board.blocking_write().envelopes = vec![watched.clone()];
    }
    ui.note_envelopes(&board.blocking_read());
    let mut watched_failed = watched;
    watched_failed.state = "failed".into();
    {
        board.blocking_write().envelopes = vec![watched_failed];
    }
    ui.note_envelopes(&board.blocking_read());
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("mail → otherhost FAILED")),
        "a failure we did not cause stays loud: {:?}",
        ui.toasts
    );
}

/// The workflow factory for the 962 pins: a live `armed` row, the
/// shape the board carries (the 845 factory's fields).
fn wf962(state: &str) -> drover_core::Workflow {
    wf962_id("wf-962", "w962", state)
}

/// The same factory with an explicit identity (the 57-family pins need
/// several rows in one board).
fn wf962_id(id: &str, name: &str, state: &str) -> drover_core::Workflow {
    drover_core::Workflow {
        id: id.into(),
        name: name.into(),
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
        note: None,
        created_at: 1,
        state_changed_at: 1,
        wake_at: None,
        fired_task_status: None,
    }
}

/// The 962 wiring pin (the 961 emitter pin's twin, workflows carrier):
/// the REAL cancel press (board `x` → confirm `y`, through
/// handle_key) joins `locally_cancelled_wf`; the board's caught-up
/// `ended:cancelled` must arrive SILENT in note_changes — while a
/// cancel the console only WATCHED (a CLI twin's store write riding
/// the same board) stays loud. Dropping the quiet check resurrects
/// the red ghost (`{name} ended: cancelled` stacked over the press's
/// `cancelled {name}` — the 961 ghost class on this carrier); this
/// pin falls exactly there.
#[test]
fn the_confirm_quiets_the_cancels_board_catchup() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    ui.store.insert(&wf962("armed")).unwrap();
    let board = drover_core::board::shared();
    {
        board.blocking_write().workflows = vec![wf962("armed")];
    }
    // First snapshot seeds silently (history is not news).
    ui.note_changes(&board.blocking_read());
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("ended")),
        "the seed never toasts: {:?}",
        ui.toasts
    );
    // The REAL press: `x` on the board row opens the confirm, `y`
    // cancels in the store.
    ui.view = View::Workflows;
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    match &ui.modal {
        Some(Modal::Confirm { question, .. }) => assert!(
            question.contains("cancel workflow 'w962'?"),
            "x on an active row asks: {question}"
        ),
        other => panic!("x on an active row confirms, got {other:?}"),
    }
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("cancelled w962")),
        "the press speaks its verdict: {:?}",
        ui.toasts
    );
    assert!(
        ui.locally_cancelled_wf.contains(&"wf-962".to_string()),
        "the press joined the quiet set"
    );
    // The board catches up (the wake made the tick fast): the
    // emitter must NOT speak the ghost.
    {
        board.blocking_write().workflows = vec![wf962("ended:cancelled")];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("ended: cancelled")),
        "our own cancel is not news: {:?}",
        ui.toasts
    );
    // The honest audit lives: a cancel the console only WATCHED (the
    // CLI twin: its own store, its own hand) is not in the set — the
    // ending still toasts loudly.
    let mut watched = wf962("armed");
    watched.id = "wf-962w".into();
    watched.name = "w962w".into();
    ui.store.insert(&watched).unwrap();
    {
        board.blocking_write().workflows = vec![wf962("ended:cancelled"), watched.clone()];
    }
    ui.note_changes(&board.blocking_read()); // new row seeds silently
    let mut watched_ended = watched;
    watched_ended.state = "ended:cancelled".into();
    {
        board.blocking_write().workflows = vec![wf962("ended:cancelled"), watched_ended];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("w962w ended: cancelled")),
        "a cancel we did not cause stays loud: {:?}",
        ui.toasts
    );
}

/// The 962 quiet set speaks the MACHINE's words (the 1359 law's reader
/// half, the ghost edition): the press's verdict is the ending the machine
/// parsed, not an exact byte string — a machine-legal spelling of the
/// catch-up (`"ended:Cancelled"`; the store's write guard accepts it) is
/// the same verdict arriving, and the exact-byte compare resurrected the
/// red ghost the press already buried.
#[test]
fn the_quiet_set_reads_the_machines_cancelled_too() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    ui.store.insert(&wf962("armed")).unwrap();
    let board = drover_core::board::shared();
    {
        board.blocking_write().workflows = vec![wf962("armed")];
    }
    ui.note_changes(&board.blocking_read()); // seed silently
    ui.view = View::Workflows;
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(
        ui.locally_cancelled_wf.contains(&"wf-962".to_string()),
        "the press joined the quiet set"
    );
    // The catch-up rides a machine-legal spelling of the same verdict.
    {
        board.blocking_write().workflows = vec![wf962("ended:Cancelled")];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("ended: cancelled")),
        "the machine's cancelled is our own cancel: {:?}",
        ui.toasts
    );
    // The spend worked too (the set reads the machine): a re-ending to
    // done speaks again — the audit lives past the set.
    {
        board.blocking_write().workflows = vec![wf962("ended:done")];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("w962 ended: done")),
        "the re-ending is news again: {:?}",
        ui.toasts
    );
}

/// The 1118 sweep's hole (BACKLOG #57): a workflow that armed and DIED
/// before the board ever saw it alive (arm → fired → refused → failed
/// inside one engine tick) arrived as a new-to-us row already
/// `ended:failed` — the seed used to swallow it ("just an arm"), but
/// the loop broke while the operator was elsewhere, the break family's
/// own law. The seed truth table: needs-human speaks, a break-ending
/// speaks its words (and rings the bell), done/cancelled stay silent.
#[test]
fn an_unseen_break_speaks_armed_and_died_while_done_stays_silent() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    // Seed the console with a live row so the next snapshot is a diff,
    // not the boot seed (the boot seed stays history — the recipe's
    // arm happens under a RUNNING console).
    ui.store.insert(&wf962("armed")).unwrap();
    let board = drover_core::board::shared();
    {
        board.blocking_write().workflows = vec![wf962("armed")];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.toasts.is_empty(),
        "the seed stays silent: {:?}",
        ui.toasts
    );
    // The CLI hand arms two workflows and both die inside one tick:
    // the console's first sight of them is already their endings.
    let died = wf962_id("wf-1118", "w1118", "ended:failed");
    let done = wf962_id("wf-1118d", "w1118d", "ended:done");
    {
        board.blocking_write().workflows = vec![wf962("armed"), died, done];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("w1118 ended: failed (armed and died before the board saw it)")),
        "the unseen break speaks its words: {:?}",
        ui.toasts
    );
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("w1118d")),
        "an unseen done stays silent (forward progress): {:?}",
        ui.toasts
    );
    // The row is consumed: the next identical frame is quiet (once per
    // sight — the map, not the arm, decides).
    ui.note_changes(&board.blocking_read());
    assert_eq!(
        ui.toasts
            .iter()
            .filter(|t| t.text.contains("armed and died"))
            .count(),
        1,
        "once per sight, not once per frame: {:?}",
        ui.toasts
    );
}

/// The live find of wave 1188 (the 983 law's workflows twin): a console
/// that booted into an EMPTY room used to re-seed forever — the empty
/// `seen_wf` map kept routing every arrival into the boot-seed branch,
/// so the first workflow the console ever saw (its operator armed it
/// from the CLI minutes later!) was swallowed as "boot history". The
/// flag decides now; the arrival is judged by the seed truth table.
#[test]
fn an_empty_room_console_judges_its_first_arrival_not_boot_seeds_it() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    let board = drover_core::board::shared();
    // Boot into an EMPTY room: the boot seed consumes the empty snapshot.
    ui.note_changes(&board.blocking_read());
    assert!(ui.wf_boot_seeded, "the boot seed ran once");
    assert!(ui.toasts.is_empty(), "the empty boot stays silent");
    // The operator arms from the CLI; the workflow dies within one tick:
    // the console's first sight of it is already the verdict.
    let died = wf962_id("wf-1188", "w1188", "ended:failed");
    {
        board.blocking_write().workflows = vec![died];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("w1188 ended: failed (armed and died before the board saw it)")),
        "the first arrival is news, not boot history: {:?}",
        ui.toasts
    );
}

/// The stale window (the 961 first-fix lesson, workflows carrier):
/// between the press and the tick the console keeps reading the
/// PRE-cancel board (the row still `armed`) — such frames must NOT
/// spend the quiet id; the caught-up frame is quieted BY THE SET,
/// and only then is the id spent (no leak).
#[test]
fn the_quiet_set_survives_the_stale_frames_between_press_and_tick() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    ui.store.insert(&wf962("armed")).unwrap();
    let board = drover_core::board::shared();
    {
        board.blocking_write().workflows = vec![wf962("armed")];
    }
    ui.note_changes(&board.blocking_read()); // seed
    ui.view = View::Workflows;
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    assert!(ui.locally_cancelled_wf.contains(&"wf-962".to_string()));
    // The stale frames (the publish has not caught up): no
    // transition, no spend — the set holds the knowledge.
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.locally_cancelled_wf.contains(&"wf-962".to_string()),
        "a stale frame must not spend the quiet id"
    );
    // The caught-up frame: quieted BY THE SET, then spent.
    {
        board.blocking_write().workflows = vec![wf962("ended:cancelled")];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("ended: cancelled")),
        "the catch-up is quiet: {:?}",
        ui.toasts
    );
    assert!(
        ui.locally_cancelled_wf.is_empty(),
        "the board agreed — the id is spent (no leak)"
    );
}

/// The audit lives past the set: after the board agreed (the id
/// spent), the engine's own newest-wins re-ending
/// (`ended:cancelled` → `ended:done`, its race between engine paths)
/// speaks again — the operator must hear a workflow they cancelled
/// actually complete.
#[test]
fn a_reending_after_the_board_agreed_speaks_again() {
    let (mut ui, _cap) = crate::ui::direct_mode_tests::ui_with_engine();
    ui.store.insert(&wf962("armed")).unwrap();
    let board = drover_core::board::shared();
    {
        board.blocking_write().workflows = vec![wf962("armed")];
    }
    ui.note_changes(&board.blocking_read()); // seed
    ui.view = View::Workflows;
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('x'), KeyModifiers::NONE)).unwrap();
    let snap = board.blocking_read().clone();
    crate::ui::handle_key(&mut ui, &snap, key(KeyCode::Char('y'), KeyModifiers::NONE)).unwrap();
    {
        board.blocking_write().workflows = vec![wf962("ended:cancelled")];
    }
    ui.note_changes(&board.blocking_read()); // quiet + spent
    assert!(ui.locally_cancelled_wf.is_empty(), "the id is spent");
    // The re-ending (the engine's own ending wins over the cancel):
    let mut done = wf962("ended:done");
    done.note = Some("follow-up done: ok".into());
    {
        board.blocking_write().workflows = vec![done];
    }
    ui.note_changes(&board.blocking_read());
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("w962 ended: done")),
        "a re-ending after the board agreed is news again: {:?}",
        ui.toasts
    );
}

/// A host that stopped answering fills the bounded queue: the next
/// send refuses at the DOOR with an honest toast (the wave-24
/// send-side honesty), instead of piling up unbounded. A queue whose
/// worker is GONE refuses just as loudly — feedback never hides a
/// fault.
#[test]
fn a_full_send_queue_refuses_and_says_so() {
    let cmd = || drover_core::remote_agents_shared::Command::PaneSend {
        target: "ra:test.0".into(),
        text: "x".into(),
        enter: false,
        keys: None,
    };
    // bare()'s queue has no live worker: the disconnected refusal.
    let mut ui = bare();
    ui.direct = true;
    ui.send_detached("local", SendKind::Direct, cmd());
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("direct:") && t.text.contains("the send worker is gone")),
        "a dead worker is heard: {:?}",
        ui.toasts
    );
    assert!(!ui.direct, "a refused send leaves direct mode");

    // A LIVE bounded queue with no consumer: SEND_QUEUE_CAP sends land
    // quietly, the next one refuses at the door.
    let mut ui = bare();
    ui.direct = true;
    let (tx, rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    ui.send_tx = tx;
    std::mem::forget(rx); // nobody consumes: the queue really fills
    for _ in 0..SEND_QUEUE_CAP {
        ui.send_detached("local", SendKind::Direct, cmd());
    }
    assert!(
        ui.toasts.is_empty(),
        "the queue took every send quietly: {:?}",
        ui.toasts
    );
    ui.send_detached("local", SendKind::Direct, cmd());
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("direct:") && t.text.contains("send queue is full")),
        "the refusal is honest: {:?}",
        ui.toasts
    );
    assert!(!ui.direct, "a refused send leaves direct mode");
}

#[test]
fn the_diag_answer_fills_the_open_modal_by_job_id_and_a_stranger_drops() {
    // The `D` probe (wave 1157): the drain is identity-guarded — the OPEN
    // modal whose job matches gets the report; a closed or re-aimed modal
    // (a different job id, or no modal at all) drops it — never resurrects
    // (the 822 contract, diag edition).
    let mut ui = bare();
    ui.modal = Some(Modal::HostDiag {
        name: "kkk".into(),
        job: 41,
        res: None,
    });
    // A STRANGER's answer first: an older probe (different job) whose
    // reply landed after the operator re-asked — it must be dropped, the
    // modal keeps reading.
    ui.job_tx
        .send(JobDone::Diag {
            job: 40,
            res: Ok("stale probe".into()),
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::HostDiag { res, .. }) => {
            assert!(res.is_none(), "a stranger's job must not fill: {res:?}");
        }
        other => panic!("the modal must stay open, got {other:?}"),
    }
    // The matching job lands: the report rides verbatim.
    ui.job_tx
        .send(JobDone::Diag {
            job: 41,
            res: Ok("wire answered in 6 ms\n\nup 20:25".into()),
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::HostDiag {
            res: Some(Ok(report)),
            ..
        }) => {
            assert_eq!(
                report, "wire answered in 6 ms\n\nup 20:25",
                "the matching job fills the modal"
            );
        }
        other => panic!("the matching job must fill the modal with the report, got {other:?}"),
    }
    // A CLOSED modal is never resurrected: the answer arrives after esc —
    // the drain finds no HostDiag and nothing reopens.
    ui.modal = None;
    ui.job_tx
        .send(JobDone::Diag {
            job: 42,
            res: Err("late refusal".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "a closed modal never resurrects");
}
