//! Wave 747 — the wave-22/23/745 tail: the USER verbs stopped parking
//! the console. Resume/search/picker/pane-start/rescan spawn a worker
//! and return at once; the answer lands in the drain with the verb's
//! own words; a closed or re-aimed surface is never resurrected.

use super::direct_mode_tests::{ui_with_engine, FakePaneAnswers, FAKE_WIRE_ASKS};
use super::*;
use crate::ui::key_close_tests::esc;
use drover_core::remote_agents_shared::{PaneInfo, SessionMessage, SessionSearchHit};

/// The park-law ceiling: «instant» means «not a multi-second park» —
/// these laws speak the 10 s–60 s wire bounds red, never scheduling
/// noise. 3 s rides above the accepted 2-s `cmd_bg` residue and survives
/// a loaded machine (the 2026-12-22 compile storm lied a 300-ms bound
/// red and cost a wave to a false gate).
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

fn pane(target: &str, window: &str) -> PaneInfo {
    PaneInfo {
        target: target.into(),
        pane_id: target.into(),
        session: "ra".into(),
        window: window.into(),
        command: "bash".into(),
        dead: false,
    }
}

/// The arm form with a prefilled spine (the picker tests' builder): the
/// spine guard (wave 143) refuses an empty contract before the picker.
fn arm_form(dst: &str) -> Modal {
    Modal::ArmForm(ArmFormData {
        join_any: false,
        field: 8,
        name: TextEditor::new("wf-spine", true),
        dst: TextEditor::from(dst),
        prompt: TextEditor::new("p", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        gate: false,
        src: TextEditor::new("", true),
    })
}

#[test]
fn resume_enter_returns_at_once_and_the_answer_speaks_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::ResumeForm {
        agent: "local".into(),
        agent_id: "aid".into(),
        provider: "opencode".into(),
        id: "s9".into(),
        title: "fix the build".into(),
        prompt: crate::text_editor::TextEditor::new("go", true),
    });
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the resume ask must not park the console"
    );
    assert!(ui.modal.is_none(), "the form closes at submit");
    assert!(
        ui.toasts.is_empty(),
        "the answer is not in yet — no words invented at press"
    );
    // The fake wire answers Ok → the drain speaks the verb's words.
    ui.drain_until_toast("resume queued");
}

#[test]
fn a_resume_failure_speaks_verbatim_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    ui.job_tx
        .send(JobDone::Resumed {
            agent: "local".into(),
            title: "fix".into(),
            outcome: Err("no reply within the bound".into()),
        })
        .unwrap();
    ui.drain_until_toast("resume: no reply within the bound");
}

#[test]
fn resume_submit_on_an_autonomous_off_host_refuses_before_the_wire() {
    // The border keeps its own gate (wave 1010): the doors speak the
    // roster's truth earlier, but a form that somehow stands on a
    // non-autonomous host is refused HERE — no wire job is spawned, the
    // toast carries the roster's words (the host's own answer would say
    // the same, one round trip later).
    let (mut ui, cap) = ui_with_engine();
    {
        let mut host = direct_mode_tests::agent("local");
        host.autonomous = false;
        ui.board.blocking_write().agents = vec![host];
    }
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::ResumeForm {
        agent: "local".into(),
        agent_id: "aid".into(),
        provider: "opencode".into(),
        id: "s9".into(),
        title: "fix the build".into(),
        prompt: crate::text_editor::TextEditor::new("go", true),
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(ui.modal.is_none(), "the form closes at the refusal");
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text().contains("resume needs autonomous mode")),
        "the refusal rides the toast: {:?}",
        ui.toasts
    );
    assert!(
        cap.try_recv().is_err(),
        "no wire job rides a roster-refused resume"
    );
}

#[test]
fn a_queued_resume_leaves_a_tracked_row_for_the_engine_poll() {
    let (mut ui, _cap) = ui_with_engine();
    ui.job_tx
        .send(JobDone::Resumed {
            agent: "local".into(),
            title: "fix the build".into(),
            outcome: Ok(
                drover_core::remote_agents_shared::CommandResult::TaskQueued {
                    id: "task-9".into(),
                },
            ),
        })
        .unwrap();
    ui.drain_until_toast("resumed");
    // BACKLOG #29: the console's resume door tracks the queued task —
    // the engine's poll list carries it live and unannounced, so the
    // F3 journal will speak the start and the end after the toast.
    let live = ui.store.live_resume_tasks().expect("tracking read");
    assert_eq!(live.len(), 1, "one queued resume = one tracked row");
    assert_eq!(live[0].agent, "local");
    assert_eq!(live[0].dialog, "fix the build", "the TUI speaks the title");
    assert_eq!(live[0].task_id, "task-9");
    assert!(!live[0].announced, "the engine announces, not the door");
}

#[test]
fn the_dialog_chain_speaks_the_hosts_name_not_its_uuid() {
    // Wave 766, live find: ⏎ on a host row built the DialogPicker with
    // the peer's UUID, and the UUID rode ResumeForm → the wire ask →
    // the only immediate feedback (`resumed "…" on 26acd364-… → task
    // …`); the search form's no-hits word did the same. The roster's
    // word is the NAME — every other verb speaks it.
    use drover_core::remote_agents_shared::SessionMeta;
    let (mut ui, _cap) = ui_with_engine();
    let uuid = "26acd364-642c-4ee7-b743-183252da57d7";
    {
        let mut b = ui.board.blocking_write();
        b.agents[0].id = uuid.into();
        b.agents[0].name = "local".into();
        b.agents[0].accepts_commands = true;
        b.sessions.insert(
            uuid.into(),
            drover_core::board::HostSessions {
                list: vec![SessionMeta {
                    provider: "opencode".into(),
                    id: "s9".into(),
                    title: "fix the build".into(),
                    updated: 0,
                    cwd: None,
                    resumable: true,
                }],
                active: Vec::new(),
            },
        );
    }
    ui.view = View::Hosts;
    ui.tree_idx = 0;
    ui.agent_idx = 0;
    let board = ui.board.blocking_read().clone();
    crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    let picker = match ui.modal.clone() {
        Some(m @ Modal::DialogPicker { .. }) => m,
        other => panic!("⏎ on a host opens the dialogs picker, got {other:?}"),
    };
    // ⏎ inside the picker: the resume form rides the same word.
    match picker {
        Modal::DialogPicker {
            agent,
            agent_id,
            sessions,
            active,
            cursor,
            win,
            ..
        } => {
            let host_id = agent_id.clone();
            crate::dialogs::picker_key(
                &mut ui,
                agent,
                agent_id,
                sessions,
                active,
                cursor,
                crate::text_editor::TextEditor::new("", false),
                false,
                win,
                &press(KeyCode::Enter),
            )
            .unwrap();
            match &ui.modal {
                Some(Modal::ResumeForm {
                    agent, agent_id, ..
                }) => {
                    assert_eq!(agent, "local", "the resume form speaks the name");
                    assert_eq!(
                        agent_id, &host_id,
                        "the HOST's id rides the door (the 909 law — the runner word aims by it)"
                    );
                }
                other => panic!("⏎ on a resumable row opens the resume form, got {other:?}"),
            }
        }
        _ => unreachable!(),
    }
}

#[test]
fn search_enter_keeps_the_form_and_the_drain_fills_hits() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::SearchForm {
        agent: "local".into(),
        query: crate::text_editor::TextEditor::new("needle", true),
    });
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the search ask must not park the console"
    );
    assert!(
        matches!(ui.modal, Some(Modal::SearchForm { .. })),
        "the form stays with the query on screen"
    );
    // The fake wire answers Ok (no list) → "no hits" Info.
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::Info { .. })));
    let Some(Modal::Info { body, .. }) = &ui.modal else {
        unreachable!()
    };
    assert!(body.contains("no hits for"), "honest empty answer: {body}");
    assert!(body.contains("needle"), "the query names the search");
}

#[test]
fn a_search_answer_for_a_closed_or_retyped_form_is_dropped() {
    // Retyped query: the answer belongs to an older search — the form
    // the operator is typing into must survive untouched.
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::SearchForm {
        agent: "local".into(),
        query: crate::text_editor::TextEditor::new("needle", true),
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
    ui.job_tx
        .send(JobDone::Searched {
            agent: "local".into(),
            query: "needle".into(),
            outcome: Ok(vec![hit(1)]),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        matches!(ui.modal, Some(Modal::SearchForm { .. })),
        "a stale answer never replaces the form"
    );
    // Closed form: the hits are never resurrected out of nowhere.
    ui.modal = None;
    ui.job_tx
        .send(JobDone::Searched {
            agent: "local".into(),
            query: "needle".into(),
            outcome: Ok(vec![hit(1)]),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "a closed surface is never resurrected");
}

#[test]
fn rescan_press_returns_at_once_and_speaks_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.view = View::Hosts;
    let host = ui.agent().expect("focused host");
    let t0 = std::time::Instant::now();
    rescan(&mut ui, &host);
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the scan ask must not park the console for RESCAN_WAIT"
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("scan of local started")),
        "the press says the scan is on its way: {:?}",
        ui.toasts
    );
    // The fake wire answers the scan with the journal's own verdict words →
    // the drain closes the loop with the same words the F3 row carries.
    ui.drain_until_toast("local scanned · 1 clis");
    // Twins law: the outcome toast is the reply composed exactly like the
    // journal note (name + engine::scan_words) — one fact, both mouths.
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("local scanned · 1 clis · 2 dialogs · 2 live")),
        "the toast speaks the journal's verdict verbatim: {:?}",
        ui.toasts
    );
    // The outcome ends the started promise (wave 1440): the stale
    // started-fact is retired, never stacked next to the verdict.
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("scan of local started")),
        "the verdict retires the start toast: {:?}",
        ui.toasts
    );
    // The still-running note is the worker's honest timeout word.
    ui.job_tx
        .send(JobDone::Scanned {
            host: "local".into(),
            words: "scan of local still running — board updates when it lands".into(),
            err: false,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("still running — board updates when it lands")),
        "the timeout keeps its words"
    );
}

/// A landed outcome always retires the start toast — even the honest
/// timeout word and a verbatim error end the started promise (wave 1440).
#[test]
fn every_scanned_outcome_retires_the_started_toast() {
    // The error branch: the wire refused → the started toast must go.
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.view = View::Hosts;
    let host = ui.agent().expect("focused host");
    rescan(&mut ui, &host);
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("scan of local started")),
        "the press promises the scan: {:?}",
        ui.toasts
    );
    ui.job_tx
        .send(JobDone::Scanned {
            host: "local".into(),
            words: "the host refused the scan".into(),
            err: true,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("the host refused")),
        "the error speaks: {:?}",
        ui.toasts
    );
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("scan of local started")),
        "an error is also an ending — the start toast goes: {:?}",
        ui.toasts
    );

    // Twin presses stack identical start toasts; ONE verdict retires both
    // (a second press of the same scan has no separate promise to keep).
    rescan(&mut ui, &host);
    rescan(&mut ui, &host);
    let starts = ui
        .toasts
        .iter()
        .filter(|t| t.text.contains("scan of local started"))
        .count();
    assert_eq!(starts, 2, "twin presses promise twice");
    ui.job_tx
        .send(JobDone::Scanned {
            host: "local".into(),
            words: "local scanned · 1 clis · 2 dialogs · 2 live".into(),
            err: false,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("scan of local started")),
        "one verdict ends both promises: {:?}",
        ui.toasts
    );
}

#[test]
fn pane_start_returns_at_once_and_the_strip_lands_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::PaneForm {
        field: 1,
        agent: crate::text_editor::TextEditor::new("local", true),
        name: crate::text_editor::TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the pane-start ask must not park the console"
    );
    assert!(ui.modal.is_none(), "the form closes at submit");
    assert!(ui.toasts.is_empty(), "no words invented at press");
    // The fake wire answers Ok → the toast (the verb's words) + the aim.
    ui.drain_until_toast("pane 'shell'");
    assert_eq!(
        ui.pending_pane.as_ref().map(|p| p.name.as_str()),
        Some("shell"),
        "wave 703: the started pane is aimed at"
    );
    // The detached pane list lands it (same host only) — the pending
    // ask resolves onto the started pane.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                panes: vec![pane("ra:shell.0", "shell")],
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.panes.iter().any(|p| p.target == "ra:shell.0"));
    assert_eq!(ui.pane_idx, 0, "the started pane is selected");
    assert_eq!(ui.pending_pane, None, "the ask resolved");
    // A pane list for ANOTHER host lands nowhere.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "kkk".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                panes: vec![pane("ra:other.0", "other")],
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(!ui.panes.iter().any(|p| p.target == "ra:other.0"));
}

#[test]
fn a_pane_start_failure_speaks_verbatim_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    ui.job_tx
        .send(JobDone::PaneStarted {
            agent: "local".into(),
            name: "shell".into(),
            cli: 0,
            outcome: Err("the host is gone".into()),
        })
        .unwrap();
    ui.drain_until_toast("start pane: the host is gone");
    assert_eq!(ui.pending_pane, None, "a failed start aims nowhere");
}

/// Wave 782 live find (BACKLOG #31): the peer answers Ok to a pane
/// start with a DUPLICATE window name and starts nothing — the
/// acceptance toast lied forever. Wave 783: the pane list is the
/// judge — a name that was already listed AT the ask aims at the
/// existing pane and corrects the toast (no new window appeared).
#[test]
fn a_duplicate_pane_name_gets_the_honest_correction_from_the_list() {
    let (mut ui, _cap) = ui_with_engine();
    // An empty fixture (default `Ok` answers) under the global lock:
    // the detached list fired by the drain must not race a foreign
    // fixture into the verdict.
    let _guard = FakePaneAnswers::panes(vec![]);
    // The operator sits on the host: the strip holds local's list with
    // `shell` ALREADY there (the duplicate the peer will refuse).
    ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
    ui.panes = vec![pane("ra:shell.0", "shell"), pane("ra:bash.0", "bash")];
    ui.job_tx
        .send(JobDone::PaneStarted {
            agent: "local".into(),
            name: "shell".into(),
            cli: 0,
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
        })
        .unwrap();
    ui.drain_until_toast("pane 'shell'");
    assert!(
        ui.pending_pane.as_ref().is_some_and(|p| p.was_listed),
        "the before-state says the name was already listed"
    );
    // The fresh list shows the SAME panes: nothing new appeared.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                panes: vec![pane("ra:shell.0", "shell"), pane("ra:bash.0", "bash")],
            }),
        })
        .unwrap();
    ui.drain_until_toast("was already listed");
    assert_eq!(ui.pending_pane, None, "the ask is spent on the verdict");
    assert_eq!(
        ui.pane_sel.as_deref(),
        Some("ra:shell.0"),
        "the existing pane is aimed at (the closest truth to the ask)"
    );
}

/// THE 895 pin: the pane was started via the form's editable
/// `on agent` field — the ask lives on kkk while the operator aims at
/// local. The AIMED host's silent lists must NOT judge the ask (the
/// old rule declared the pane "never appeared" while it lived on
/// kkk's own tmux); only kkk's own list spends it — honestly, and
/// without jumping the strip off the aimed host.
#[test]
fn a_pane_started_on_another_host_is_judged_by_its_own_hosts_lists() {
    let (mut ui, _cap) = ui_with_engine();
    let _guard = FakePaneAnswers::panes(vec![]);
    ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
    ui.panes = vec![pane("ra:bash.0", "bash")];
    ui.job_tx
        .send(JobDone::PaneStarted {
            agent: "kkk".into(),
            name: "shell".into(),
            cli: 0,
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
        })
        .unwrap();
    ui.drain_until_toast("pane 'shell' (shell) on kkk");
    let ask = ui.pending_pane.clone().expect("the ask rides");
    assert_eq!(ask.agent, "kkk", "the ask carries the pane's own host");
    // Two silent lists from the AIMED host: under the old rule these
    // declared the pane "never appeared". They are not the judge.
    let silent = Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
        panes: vec![pane("ra:bash.0", "bash")],
    });
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: silent.clone(),
        })
        .unwrap();
    ui.drain_jobs();
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: silent,
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.pending_pane
            .as_ref()
            .is_some_and(|p| p.agent == "kkk" && p.polls == 0),
        "the aimed host's lists cannot judge a kkk pane: {:?}",
        ui.pending_pane
    );
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("never appeared")),
        "no verdict words from the wrong host's lists"
    );
    // The pane's OWN host answers with the pane: the ask is spent,
    // honestly and silently (the acceptance toast already spoke; the
    // strip stays on the aimed host).
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "kkk".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
                panes: vec![pane("ra:shell.0", "shell")],
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.pending_pane, None,
        "the pane's own host's list spent the ask"
    );
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("never appeared")),
        "the pane appeared — no lie after the fact"
    );
    assert!(
        ui.pane_sel.is_none(),
        "the strip keeps the aimed host's panes: no cross-host jump"
    );
}

/// The patience branch of the verdict: a start the lists never confirm
/// speaks after two silent checks instead of riding forever (the
/// backlog-31 mitigator's "never appeared").
#[test]
fn a_start_that_never_appears_speaks_after_two_silent_lists() {
    let (mut ui, _cap) = ui_with_engine();
    let _guard = FakePaneAnswers::panes(vec![]);
    ui.strip_host = Some("id-local".into()); // the strip speaks ids (wave 912)
    ui.panes = vec![pane("ra:bash.0", "bash")];
    ui.job_tx
        .send(JobDone::PaneStarted {
            agent: "local".into(),
            name: "shell".into(),
            cli: 0,
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
        })
        .unwrap();
    ui.drain_until_toast("pane 'shell'");
    let ask = ui.pending_pane.clone().expect("the ask rides");
    assert!(!ask.was_listed, "the name was not listed at the ask");
    // First silent list: patience, no verdict words yet.
    let list = Ok(drover_core::remote_agents_shared::CommandResult::PaneList {
        panes: vec![pane("ra:bash.0", "bash")],
    });
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: list.clone(),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.pending_pane.as_ref().map(|p| p.polls),
        Some(1),
        "one silent check counted, the ask still rides"
    );
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("never appeared")),
        "no verdict words after the first silent check"
    );
    // Second silent list: the ask speaks its honest word and is spent.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: list,
        })
        .unwrap();
    ui.drain_until_toast("never appeared");
    assert_eq!(ui.pending_pane, None, "the ask is spent");
    assert_eq!(ui.pane_sel, None, "nothing to aim at: the selection stands");
}

#[test]
fn cited_jump_lands_only_while_the_cursor_is_on_the_cited_hit() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: vec![hit(1), hit(2)],
        cursor: 0,
        win: 0,
    });
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the cited-context ask must not park the console"
    );
    assert!(
        matches!(ui.modal, Some(Modal::SearchHits { .. })),
        "the hits view stays while the answer is in flight"
    );
    // The REAL worker's word is consumed first (the 1380 class: a
    // synthetic answer racing the spawned worker is a coin flip on a
    // loaded runner — the CI red on 594917a was exactly this shape in
    // the pane-form family). The fake wire answers the bare Ok, which
    // maps to "no transcript": the wait ends and the hits stay
    // silently — their handler's own law, proven on the real answer.
    ui.drain_until(&|ui| ui.cited_pending.is_none());
    assert!(
        matches!(ui.modal, Some(Modal::SearchHits { .. })),
        "a no-transcript answer keeps the hits, silently"
    );
    // The transcript-open law, driven by hand: the pending ask is set
    // exactly as the handler leaves it, so the drain sees this test's
    // event and nothing else.
    ui.cited_pending = Some(("local".into(), "s1".into(), 1));
    ui.job_tx
        .send(JobDone::Cited {
            agent: "local".into(),
            session_id: "s1".into(),
            seq: 1,
            outcome: Ok(Some(vec![SessionMessage {
                role: "user".into(),
                text: "the cited line".into(),
                ts: None,
                waiting: None,
            }])),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        matches!(ui.modal, Some(Modal::TranscriptView { .. })),
        "the transcript opens over the hits"
    );
    // The operator moved on (another hit, another host): the answer
    // must not yank them back.
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: vec![hit(1), hit(2)],
        cursor: 1,
        win: 0,
    });
    ui.job_tx
        .send(JobDone::Cited {
            agent: "local".into(),
            session_id: "s1".into(),
            seq: 1,
            outcome: Ok(Some(vec![SessionMessage {
                role: "user".into(),
                text: "late".into(),
                ts: None,
                waiting: None,
            }])),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        matches!(ui.modal, Some(Modal::SearchHits { .. })),
        "a stale citation never yanks the cursor's row"
    );
    // No transcript in the answer: the hits stay, silently.
    ui.job_tx
        .send(JobDone::Cited {
            agent: "local".into(),
            session_id: "s2".into(),
            seq: 2,
            outcome: Ok(None),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(matches!(ui.modal, Some(Modal::SearchHits { .. })));
    // A wire error speaks and restores the hits.
    ui.job_tx
        .send(JobDone::Cited {
            agent: "local".into(),
            session_id: "s2".into(),
            seq: 2,
            outcome: Err("peer silent".into()),
        })
        .unwrap();
    ui.drain_until_toast("transcript: peer silent");
    assert!(matches!(ui.modal, Some(Modal::SearchHits { .. })));
}

#[test]
fn host_tasks_open_lands_the_picker_and_drops_when_the_form_is_gone() {
    // The REAL path: the arm form's `p` press spawns, the fake wire
    // answers TaskList with two tasks, the drain opens the picker over
    // the carried form.
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(arm_form("local"));
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    let Some(Modal::SrcPicker(p)) = &ui.modal else {
        unreachable!()
    };
    assert_eq!(p.agent, "local");
    assert_eq!(p.tasks.len(), 2, "the fake's TaskList landed");
    // The form is gone (the operator submitted it away): the answer is
    // dropped — a picker is never resurrected over nothing.
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(arm_form("local"));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    ui.modal = None;
    std::thread::sleep(std::time::Duration::from_millis(150));
    ui.drain_jobs();
    assert!(ui.modal.is_none(), "a closed form gains no picker");
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("no tasks")),
        "no words for an answer that had nowhere to land"
    );
}

// === wave 913: the strip verbs address the aimed host's id =============

use super::direct_mode_tests::agent;

fn press_ctrl(c: char) -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    k.kind = KeyEventKind::Press;
    k
}

fn twins_ui() -> (
    Ui,
    std::sync::mpsc::Receiver<(String, bool, Option<String>)>,
) {
    // Two command-capable hosts sharing the NAME (`local`), distinct
    // ids — the roster the whole wave-913 family speaks against.
    let (mut ui, cap) = ui_with_engine();
    let mut twin_b = agent("local");
    twin_b.id = "twin-b".into();
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("local"), twin_b];
    }
    ui.agent_idx = 1; // the SECOND twin is aimed
    (ui, cap)
}

/// ctrl+p's prefill is the aimed twin's ID (the wave-913 keyspace): the
/// shared name would ride into the resolver's honest ambiguity refusal
/// and the pane would never start on either twin. Neutralize the
/// prefill back to `agent_name()` and this reads "local" — the defect.
#[test]
fn ctrl_p_prefills_the_aimed_twins_id_not_the_shared_name() {
    let (mut ui, _cap) = twins_ui();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    match &ui.modal {
        Some(Modal::PaneForm { agent, .. }) => {
            assert_eq!(
                agent.as_str(),
                "twin-b",
                "the prefill is the aimed twin's id, not the shared name"
            );
        }
        other => panic!("the form opened, got {other:?}"),
    }
}

/// ctrl+k's confirm: the question speaks the name (the words), the
/// action rides the id (the wire) — on twins the kill lands on the
/// aimed host, never on a first name match. Neutralize the action's
/// address back to `agent_name()` and this reads "local" — the defect.
#[test]
fn ctrl_k_confirms_a_kill_that_rides_the_aimed_twins_id() {
    let (mut ui, _cap) = twins_ui();
    ui.panes = vec![drover_core::remote_agents_shared::PaneInfo {
        target: "ra:shell.0".into(),
        pane_id: "%1".into(),
        session: "ra".into(),
        window: "shell".into(),
        command: "bash".into(),
        dead: false,
    }];
    ui.pane_idx = 0;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('k')).unwrap();
    let Some(Modal::Confirm {
        question, then_do, ..
    }) = &ui.modal
    else {
        panic!("the kill confirm opened");
    };
    assert!(
        question.contains("kill pane ra:shell.0 on local?"),
        "the words keep the name: {question}"
    );
    match then_do.as_ref() {
        Action::KillPane { agent, target } => {
            assert_eq!(agent, "twin-b", "the wire rides the aimed twin's id");
            assert_eq!(target, "ra:shell.0");
        }
        other => panic!("the kill action, got {other:?}"),
    }
}

/// Wave 914: on a UNIQUE roster the prefill speaks the NAME again —
/// the resolver takes the name to exactly this host, so the human word
/// rides the wire (the wave-913 uuid-in-field was honest but hostile
/// on the common path). The 913 twins pin above keeps the id where the
/// name is ambiguous. Neutralize aim_prefill to the id and this reads
/// "id-local" — the regression returns.
#[test]
fn ctrl_p_prefills_the_name_when_the_name_is_the_address() {
    let (mut ui, _cap) = ui_with_engine(); // roster: one `local`
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    match &ui.modal {
        Some(Modal::PaneForm { agent, .. }) => {
            assert_eq!(
                agent.as_str(),
                "local",
                "a unique name IS the address — the words return"
            );
        }
        other => panic!("the form opened, got {other:?}"),
    }
}

/// The host-row forms address the ROW (the 913/914 family's last
/// surfaces): `/` (the host's history search) and `K` (the provider
/// key) open with the aimed twin's ID — the bare NAME would collect
/// the query and the secret into forms that could never send (the
/// resolver refuses "names 2 hosts" at the submit). Neutralize the
/// open-sites back to `a.name` and both read "local" — the defect.
#[test]
fn the_host_row_forms_address_the_aimed_twins_id() {
    let (mut ui, _cap) = twins_ui();
    {
        let mut b = ui.board.blocking_write();
        for id in ["id-local", "twin-b"] {
            b.detected.insert(
                id.into(),
                vec![drover_core::models::Detected {
                    kind: drover_core::AgentKind::Opencode,
                    home: "/home/kkk".into(),
                    config_root: String::new(),
                    data_root: String::new(),
                }],
            );
        }
    }
    ui.view = View::Hosts;
    ui.tree_idx = 1; // the SECOND twin is the row
    let board = ui.board.blocking_read().clone();
    crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    match &ui.modal {
        Some(Modal::SearchForm { agent, .. }) => {
            assert_eq!(
                agent, "twin-b",
                "the search addresses the aimed twin, not the shared name"
            );
        }
        other => panic!("the search form opened, got {other:?}"),
    }
    ui.modal = None;
    crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Char('K'))).unwrap();
    match &ui.modal {
        Some(Modal::KeyForm { agent, .. }) => {
            assert_eq!(
                agent, "twin-b",
                "the key write addresses the aimed twin — the secret never lands in a doomed form"
            );
        }
        other => panic!("the key form opened, got {other:?}"),
    }
}

/// The same open-sites on a UNIQUE roster speak the clean name (the
/// aim_prefill hybrid): the name IS the address, so the words stay
/// human. Neutralize the hybrid back to the raw id and this reads
/// "id-local" — the 914 regression on the common path.
#[test]
fn the_host_row_forms_speak_the_clean_name_when_it_is_the_address() {
    let (mut ui, _cap) = ui_with_engine(); // roster: one `local`
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![agent("kkk")];
    }
    ui.view = View::Hosts;
    ui.tree_idx = 0;
    let board = ui.board.blocking_read().clone();
    crate::hosts::host_keys(&mut ui, &board, press(KeyCode::Char('/'))).unwrap();
    match &ui.modal {
        Some(Modal::SearchForm { agent, .. }) => {
            assert_eq!(
                agent, "kkk",
                "a unique name IS the address — the words stay human"
            );
        }
        other => panic!("the search form opened, got {other:?}"),
    }
}

// === wave 822: the last keys that waited on the wire ====================

/// The ctrl+p form opens INSTANTLY with shell offered — the CLI probe
/// is a worker's job now; the old code ran the probe ON the keypress
/// (a full reply bound on a silent host before the form appeared), and
/// again on every key inside the form. The worker's LANDING time is
/// the machine's (a real thread answers whenever the runner wants),
/// so the patch law lives in its own test below — this one asserts
/// only the synchronous truth: the form is built inside handle_key,
/// before any drain could carry the real probe's word (the CI red on
/// 594917a, run 52783905613: the real probe won the race on a loaded
/// runner, consumed the job slot, and the test's synthetic patch was
/// dropped by the identity check — left [0] right [0, 2]).
#[test]
fn the_pane_form_opens_instantly_with_shell_while_the_probe_flies() {
    let (mut ui, _cap) = ui_with_engine();
    ui.view = View::Screen;
    let board = ui.board.blocking_read().clone();
    let mut k = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);
    k.kind = KeyEventKind::Press;
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, k).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "ctrl+p must not park on the CLI probe"
    );
    match &ui.modal {
        Some(Modal::PaneForm { clis, job, .. }) => {
            assert_eq!(clis, &[0], "shell offered while the probe flies");
            assert!(job.is_some(), "the probe job is in flight");
        }
        other => panic!("the form opened, got {other:?}"),
    }
}

/// The probe lands: the open form's carried list patches (identity:
/// the job id + the agent word), and a foreign job or a foreign agent
/// word never patches. The in-flight state is built BY HAND — no real
/// probe thread in flight, so the drain sees exactly the events this
/// test sends (the racy predecessor let the ctrl+p worker's real
/// completion interleave; on a loaded runner it drained first and the
/// synthetic patch dropped).
#[test]
fn the_cli_list_lands_from_the_drain_and_foreign_probes_are_dropped() {
    let (mut ui, _cap) = ui_with_engine();
    ui.view = View::Screen;
    ui.modal = Some(Modal::PaneForm {
        field: 0,
        agent: TextEditor::from("local"),
        name: TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: Some(7),
    });
    ui.job_tx
        .send(JobDone::Clis {
            job: 7,
            agent: "local".into(),
            clis: vec![0, 2],
            err: None,
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::PaneForm { clis, job, .. }) => {
            assert_eq!(clis, &[0, 2], "the probe patched the carried list");
            assert!(job.is_none(), "the probe is done");
        }
        other => panic!("the form survives the patch, got {other:?}"),
    }
    // Identity: a foreign job (or a foreign agent word) never patches.
    ui.job_tx
        .send(JobDone::Clis {
            job: 107,
            agent: "local".into(),
            clis: vec![0, 1, 2, 3],
            err: None,
        })
        .unwrap();
    ui.job_tx
        .send(JobDone::Clis {
            job: 7,
            agent: "localx".into(),
            clis: vec![0, 1],
            err: None,
        })
        .unwrap();
    ui.drain_jobs();
    match &ui.modal {
        Some(Modal::PaneForm { clis, .. }) => {
            assert_eq!(clis, &[0, 2], "foreign jobs/agents are dropped");
        }
        other => panic!("still open, got {other:?}"),
    }
}

/// A failed probe keeps the shell-only snapshot and says so once —
/// the form works (shell is always offered), the words are honest.
#[test]
fn a_failed_cli_probe_keeps_shell_and_speaks_once() {
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::PaneForm {
        field: 0,
        agent: TextEditor::from("local"),
        name: TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: Some(7),
    });
    ui.job_tx
        .send(JobDone::Clis {
            job: 7,
            agent: "local".into(),
            clis: vec![0],
            err: Some("no reply within the bound".into()),
        })
        .unwrap();
    ui.drain_until_toast("clis: no reply within the bound — shell offered");
    match &ui.modal {
        Some(Modal::PaneForm { clis, job, .. }) => {
            assert_eq!(clis, &[0], "the snapshot kept");
            assert!(job.is_none(), "the probe is spent");
        }
        other => panic!("the form survives, got {other:?}"),
    }
}

/// The form's keys cycle the CARRIED list — the old code re-probed the
/// host ON EVERY KEYPRESS (a reply bound each). The carried [0, 2]
/// against the fake's wire answer discriminates: cycling to 2 is
/// possible only from the carried list.
#[test]
fn the_pane_form_keys_cycle_the_carried_list_without_wire() {
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::PaneForm {
        field: 3, // the cli picker (agent · name · cwd · cli — wave 1152)
        agent: TextEditor::from("local"),
        name: TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0, 2],
        job: None,
    });
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Char(' '))).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "a keypress in the form must not probe the host"
    );
    match &ui.modal {
        Some(Modal::PaneForm { cli_idx, .. }) => {
            assert_eq!(*cli_idx, 2, "cycled from the CARRIED list");
        }
        other => panic!("the form stays, got {other:?}"),
    }
}

// === wave 1109: the family's empty-submit refusal — the last hole ======

/// PaneForm was the LAST form whose empty contract rode the wire: a
/// cleared `on agent` row + ⏎ sent PaneStart to the relay and the
/// refusal came back as a 5-s toast over a CLOSED form (the operator's
/// rows already gone) — the live 1108 ctrl+p hunt started exactly
/// there. The family contract (model/key/send/arm/resume and both
/// searches refuse in the form) now holds for the pane form too, and
/// the pin drives the REAL round-trip (handle_key → ui.modal) — the
/// 1106 lesson: the handler edits a CLONE, the form lives only through
/// the tail's re-store, so a pin that builds its own state never saw
/// the live world.
#[test]
fn an_empty_agent_refuses_the_pane_start_in_the_form_no_wire_rides() {
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::PaneForm {
        field: 1,
        agent: TextEditor::new("", true),
        name: TextEditor::from("w1109"),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    match &ui.modal {
        Some(Modal::PaneForm {
            field, agent, name, ..
        }) => {
            assert_eq!(*field, 0, "the caret lands on the row that refused");
            assert_eq!(
                agent.as_str(),
                "",
                "the operator's edit survived the refusal (the re-store)"
            );
            assert_eq!(name.as_str(), "w1109", "the typed name survives too");
        }
        other => panic!("the form stays on an empty contract, got {other:?}"),
    }
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("on agent is empty")),
        "the refusal speaks the family's words: {:?}",
        ui.toasts
    );
    // Nothing rode the wire: the drain has no pane words to speak.
    ui.drain_jobs();
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("pane '")),
        "an empty contract never reaches the relay"
    );
    // The valid twin: a filled agent closes the form and the pane verb
    // rides — the refusal is about the EMPTY row, not about Enter.
    ui.modal = Some(Modal::PaneForm {
        field: 0,
        agent: TextEditor::from("local"),
        name: TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(ui.modal.is_none(), "a valid submit closes the form");
    ui.drain_until_toast("pane 'shell' (shell) on");
}

/// The family law, enumerated: every form that submits a contract
/// refuses an EMPTY one IN the form — the words speak and the form
/// stays; nothing rides the wire to be refused one round trip later.
/// PaneForm joined in wave 1109 (the last hole). A NEW form variant
/// joins this list or the family is not closed — its empty submit is
/// the contract, not an option.
#[test]
fn every_form_refuses_an_empty_contract_in_form() {
    let forms: Vec<(&str, Modal)> = vec![
        (
            "pane (on agent)",
            Modal::PaneForm {
                field: 1,
                agent: TextEditor::new("", true),
                name: TextEditor::new("", true),
                cwd: crate::text_editor::TextEditor::new("", true),
                cli_idx: 0,
                clis: vec![0],
                job: None,
            },
        ),
        (
            "arm (name)",
            Modal::ArmForm(ArmFormData {
                join_any: false,
                field: 0,
                name: TextEditor::new("", true),
                dst: TextEditor::new("", true),
                prompt: TextEditor::new("", true),
                verify: TextEditor::new("", true),
                verify_on: TextEditor::new("", true),
                max_iter: TextEditor::new("", true),
                wake_in: TextEditor::new("", true),
                gate: false,
                src: TextEditor::new("", true),
            }),
        ),
        (
            "send (to)",
            Modal::SendForm {
                field: 0,
                to: TextEditor::new("", true),
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
                inbox_return: None,
            },
        ),
        (
            "send (payload)",
            Modal::SendForm {
                field: 2,
                to: TextEditor::from("local"),
                topic: TextEditor::new("", true),
                payload: TextEditor::new("", true),
                inbox_return: None,
            },
        ),
        (
            "resume (prompt)",
            Modal::ResumeForm {
                agent: "local".into(),
                agent_id: "aid".into(),
                provider: "opencode".into(),
                id: "s9".into(),
                title: "fix the build".into(),
                prompt: TextEditor::new("", true),
            },
        ),
        (
            "host search (query)",
            Modal::SearchForm {
                agent: "local".into(),
                query: TextEditor::new("", true),
            },
        ),
        (
            "fleet search (query)",
            Modal::FleetSearchForm {
                query: TextEditor::new("", true),
            },
        ),
        (
            "model (value)",
            Modal::ModelForm {
                agent: "local".into(),
                kind: drover_core::AgentKind::Opencode,
                value: TextEditor::new("", true),
                path: String::new(),
            },
        ),
        (
            "key (value)",
            Modal::KeyForm {
                agent: "local".into(),
                kind: drover_core::AgentKind::Opencode,
                provider: "openrouter".into(),
                value: TextEditor::new("", true),
                path: String::new(),
            },
        ),
    ];
    for (name, modal) in forms {
        let (mut ui, _cap) = ui_with_engine();
        let board = ui.board.blocking_read().clone();
        ui.modal = Some(modal);
        handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
        assert!(
            ui.modal.is_some(),
            "{name}: an empty contract refuses IN the form — it must not close"
        );
        assert!(
            ui.toasts.iter().any(|t| t.text.contains("empty")),
            "{name}: the refusal speaks the family's words, got {:?}",
            ui.toasts
        );
    }
}

/// The model set is a wire read+write — the ⏎ used to park the console
/// up to two reply bounds before its toast. Now: the form closes at
/// once, NO words at press (the sync code toasted within the key when
/// the wire answered fast — this pin discriminates), the drain speaks
/// the verb's words.
#[test]
fn model_set_enter_returns_at_once_and_the_words_land_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::ModelForm {
        path: String::new(),
        agent: "local".into(),
        kind: drover_core::models::AgentKind::Opencode,
        value: TextEditor::new("gpt-x", true),
    });
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the model write must not park the console"
    );
    assert!(ui.modal.is_none(), "the form closes at submit");
    assert!(
        ui.toasts.is_empty(),
        "the write is in flight — no words invented at press"
    );
    // The fake engine answers → the drain speaks the verb's words.
    ui.drain_until_toast("opencode model → gpt-x");
}

/// A failed model write speaks verbatim from the drain.
#[test]
fn a_failed_model_set_speaks_verbatim_from_the_drain() {
    let (mut ui, _cap) = ui_with_engine();
    ui.job_tx
        .send(JobDone::ModelSet {
            kind: drover_core::models::AgentKind::Opencode,
            model: "gpt-x".into(),
            outcome: Err("no reply within the bound".into()),
        })
        .unwrap();
    ui.drain_until_toast("set model: no reply within the bound");
}

/// The key set speaks the MASKED key — the secret never leaves the
/// worker, it rides neither the job payload nor any surface.
#[test]
fn the_key_set_speaks_the_mask_and_never_the_secret() {
    let (mut ui, _cap) = ui_with_engine();
    ui.job_tx
        .send(JobDone::KeySet {
            kind: drover_core::models::AgentKind::Claude,
            provider: "openrouter".into(),
            masked: "sk-…abc4".into(),
            outcome: Ok(()),
        })
        .unwrap();
    ui.drain_until_toast("claude openrouter key → sk-…abc4");
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("verysecret")),
        "the secret rides no surface"
    );
    // A failed write speaks verbatim.
    ui.job_tx
        .send(JobDone::KeySet {
            kind: drover_core::models::AgentKind::Claude,
            provider: "openrouter".into(),
            masked: "sk-…abc4".into(),
            outcome: Err("no reply within the bound".into()),
        })
        .unwrap();
    ui.drain_until_toast("set key: no reply within the bound");
}

// === wave 1152: the pane starts where the work is (cwd) =================

/// A filled `in dir` rides the wire: the form's submit carries
/// `Some(path)` — the host honors it with `tmux new-window -c`. The
/// needle is the unique path (statics are shared across tests).
#[test]
fn the_cwd_rides_the_pane_start_when_filled() {
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::PaneForm {
        field: 2,
        agent: crate::text_editor::TextEditor::new("local", true),
        name: crate::text_editor::TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("/tmp/hold-1152-a", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    // The round trip first: the ask is detached — wait for its words,
    // THEN the recording is guaranteed to have happened.
    ui.drain_until_toast("pane 'shell'");
    let asks = crate::ui::direct_mode_tests::FAKE_WIRE_ASKS
        .lock()
        .unwrap()
        .clone();
    assert!(
        asks.iter()
            .any(|(a, k, v)| a == "local" && *k == "pstart" && v == "Some(\"/tmp/hold-1152-a\")"),
        "the cwd rode the wire: {asks:?}"
    );
}

/// Empty (or whitespace) `in dir` rides as `None` — the agent's default
/// start place is preserved. The unique AGENT makes the record mine
/// (the debug `None` alone is shared with every other pane-form test).
#[test]
fn an_empty_cwd_rides_none_the_default_start_holds() {
    let (mut ui, _cap) = ui_with_engine();
    {
        let mut b = ui.board.blocking_write();
        b.agents.push(crate::ui::direct_mode_tests::agent("local2"));
    }
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::PaneForm {
        field: 2,
        agent: crate::text_editor::TextEditor::new("local2", true),
        name: crate::text_editor::TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("   ", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    ui.drain_until_toast("pane 'shell'");
    let asks = crate::ui::direct_mode_tests::FAKE_WIRE_ASKS
        .lock()
        .unwrap()
        .clone();
    assert!(
        asks.iter()
            .any(|(a, k, v)| a == "local2" && *k == "pstart" && v == "None"),
        "the default start rides None: {asks:?}"
    );
}

/// The walk visits the new row: two Tabs from `on agent` land on
/// `in dir` and typing goes into it (the editor grammar, not a picker).
#[test]
fn the_form_walk_visits_the_cwd_and_types_into_it() {
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(Modal::PaneForm {
        field: 0,
        agent: crate::text_editor::TextEditor::new("local", true),
        name: crate::text_editor::TextEditor::new("", true),
        cwd: crate::text_editor::TextEditor::new("", true),
        cli_idx: 0,
        clis: vec![0],
        job: None,
    });
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap();
    let on_cwd = matches!(&ui.modal, Some(Modal::PaneForm { field: 2, .. }));
    assert!(on_cwd, "the third row is in dir");
    handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
    match &ui.modal {
        Some(Modal::PaneForm { cwd, .. }) => {
            assert_eq!(cwd.as_str(), "x", "typing lands in the cwd editor");
        }
        other => panic!("the form stays, got {other:?}"),
    }
}

// ── the host search says what it is doing (wave 1313, the 1312 sibling)
//
// While the host's BM25 answered, the `/` form sat silent — the operator
// read the silence as a lost keypress and pressed ⏎ again, re-firing the
// ask (duplicate BM25 work on a remote host). The 1312 law reaches its
// sibling: the form says it is waiting, a repeat speaks, the answer
// clears the wait wherever it lands.

fn search_form(agent: &str, query: &str) -> Modal {
    Modal::SearchForm {
        agent: agent.into(),
        query: crate::text_editor::TextEditor::new(query, true),
    }
}

#[test]
fn the_waiting_form_says_it_is_searching_and_only_for_its_own_ask() {
    let q = crate::text_editor::TextEditor::new("needle", true);
    // The outstanding ask rides the form as ONE conditional word.
    let (_, rows, editor) =
        crate::forms::search_form_rows("local", &q, Some(&("local".into(), "needle".into())));
    let text: Vec<String> = rows
        .iter()
        .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        text.iter()
            .any(|t| t.contains("searching local · the hits replace this form")),
        "the wait speaks: {text:?}"
    );
    assert_eq!(editor, 3, "the editor row moves under the waiting word");
    // A different agent's (or query's) ask is not this form's wait.
    let (_, rows, _) =
        crate::forms::search_form_rows("ra0", &q, Some(&("local".into(), "needle".into())));
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("searching"))),
        "another agent's wait is not this form's"
    );
    let (_, rows, editor) = crate::forms::search_form_rows("local", &q, None);
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("searching"))),
        "an idle form stays clean"
    );
    assert_eq!(editor, 2, "idle geometry holds");
}

#[test]
fn a_repeat_enter_speaks_instead_of_re_asking_the_host() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let needle = "dup-host-1313";
    ui.modal = Some(search_form("local", needle));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        ui.search_pending
            .as_ref()
            .map(|(a, q)| (a.as_str(), q.as_str())),
        Some(("local", needle)),
        "the ask rides the pending"
    );
    let count = || {
        FAKE_WIRE_ASKS
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, k, q)| *k == "search" && q == needle)
            .count()
    };
    let before = count();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(count(), before, "the repeat must not re-ask the host");
    let t = ui.toasts.last().expect("the repeat spoke").text.clone();
    assert!(
        t.starts_with("already searching local"),
        "the refusal names itself: {t}"
    );
    // Esc cancels the form AND the wait: a same-query re-open asks fresh.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.search_pending.is_none(), "esc clears the wait");
}

#[test]
fn the_answer_clears_the_wait_wherever_it_lands() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    let board = ui.board.blocking_read().clone();
    ui.modal = Some(search_form("local", "needle"));
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(ui.search_pending.is_some(), "the ask is pending");
    // The REAL worker's word is consumed first (the 1380 class): the
    // fake's answer — whatever it says — ends the wait it belongs to.
    // That is the family law itself, proven on the real answer.
    ui.drain_until(&|ui| ui.search_pending.is_none());
    assert!(
        ui.search_pending.is_none(),
        "the real answer ended the wait"
    );
    // The wire-ERROR law, driven by hand: the form and its ask are set
    // exactly as the handler leaves them, so the drain sees this test's
    // event and nothing else — the error clears the wait and speaks.
    ui.modal = Some(search_form("local", "needle"));
    ui.search_pending = Some(("local".into(), "needle".into()));
    ui.job_tx
        .send(JobDone::Searched {
            agent: "local".into(),
            query: "needle".into(),
            outcome: Err("the host is slow".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.search_pending.is_none(), "the error ended the wait");
    assert!(
        ui.toasts
            .last()
            .is_some_and(|t| t.text.contains("search: the host is slow")),
        "the error still speaks: {:?}",
        ui.toasts.last().map(|t| t.text.clone())
    );
    // A stale answer (the query retyped since) clears ITS wait too —
    // the ask finished, its result drops, the form survives untouched.
    ui.modal = Some(search_form("local", "needle"));
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('x'))).unwrap();
    assert_eq!(
        ui.search_pending
            .as_ref()
            .map(|(a, q)| (a.as_str(), q.as_str())),
        Some(("local", "needle")),
        "fixture honesty: the ask is pending while the query drifted"
    );
    ui.job_tx
        .send(JobDone::Searched {
            agent: "local".into(),
            query: "needle".into(),
            outcome: Ok(vec![hit(1)]),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.search_pending.is_none(),
        "the stale ask's answer ends the wait"
    );
    assert!(
        matches!(ui.modal, Some(Modal::SearchForm { .. })),
        "the retyped form survives untouched (the 747 drop law)"
    );
}

#[test]
fn a_changed_query_fires_a_fresh_ask() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.modal = Some(search_form("local", "old-q"));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    // The operator retypes the query (replace_on_type: a letter replaces
    // the prefill) and fires again — a new question, a new ask.
    ui.modal = Some(search_form("local", "old-qx"));
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        ui.search_pending
            .as_ref()
            .map(|(a, q)| (a.as_str(), q.as_str())),
        Some(("local", "old-qx")),
        "the fresh ask rides the pending"
    );
    // The asks ride detached workers: wait for the answers to come home
    // (which also clears the wait — the 1313 law) before counting.
    ui.drain_until(&|ui| ui.search_pending.is_none());
    let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
    let mine = asks
        .iter()
        .filter(|(_, k, q)| *k == "search" && (q == "old-q" || q == "old-qx"))
        .count();
    assert_eq!(mine, 2, "both questions reached the wire: {asks:?}");
}

// === the src picker's voice (wave 1314, the 1312/1313 sibling) ===========
// The arm form's src-row `p` fires a detached `task_list` ask. While it
// runs the form used to sit silent — the operator read the silence as a
// lost key and pressed `p` again, re-firing the ask. The family law: the
// form says it is fetching (a conditional row), a repeat speaks instead
// of re-asking, the answer clears the wait wherever it lands, and a
// changed dst (a different start host) is a new question.

fn src_form_1314(dst: &str, field: usize) -> ArmFormData {
    ArmFormData {
        join_any: false,
        field,
        name: TextEditor::new("wf-1314", true),
        dst: TextEditor::from(dst),
        prompt: TextEditor::new("p", true),
        verify: TextEditor::new("", true),
        verify_on: TextEditor::new("", true),
        max_iter: TextEditor::new("", true),
        wake_in: TextEditor::new("", true),
        gate: false,
        src: TextEditor::new("", true),
    }
}

#[test]
fn the_src_row_says_it_is_fetching_and_only_for_its_own_ask() {
    let roster = vec![agent("t314d")];
    // The outstanding ask rides the form as ONE conditional word.
    let (_, rows, gate) =
        crate::forms::arm_form_rows(&src_form_1314("t314d", 9), &roster, Some("t314d"));
    let text: Vec<String> = rows
        .iter()
        .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        text.iter()
            .any(|t| { t.contains("fetching tasks on t314d · the picker replaces this form") }),
        "the wait speaks: {text:?}"
    );
    let (_, _, idle_gate) = crate::forms::arm_form_rows(&src_form_1314("t314d", 9), &roster, None);
    assert_eq!(gate, idle_gate + 1, "the gate row shifts under the word");
    // A different host's ask is not this form's wait.
    let (_, rows, gate) =
        crate::forms::arm_form_rows(&src_form_1314("t314d", 9), &roster, Some("ra9"));
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("fetching"))),
        "another host's wait is not this form's"
    );
    assert_eq!(gate, idle_gate, "idle geometry holds");
    // An edited dst is another question's form: the pending host is no
    // longer the start THIS form computes, so its word is not mine.
    let foreign_dst = vec![agent("t314d"), agent("other")];
    let (_, rows, _) =
        crate::forms::arm_form_rows(&src_form_1314("other", 9), &foreign_dst, Some("t314d"));
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("fetching"))),
        "a dst that computes another start does not wear my wait"
    );
}

#[test]
fn a_repeat_p_speaks_instead_of_re_asking_the_host() {
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = vec![agent("t314a")];
    ui.modal = Some(Modal::ArmForm(src_form_1314("", 8)));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert_eq!(
        ui.src_pending.as_deref(),
        Some("t314a"),
        "the ask rides the pending"
    );
    let count = || {
        FAKE_WIRE_ASKS
            .lock()
            .unwrap()
            .iter()
            .filter(|(a, k, _)| *k == "tasks" && a == "t314a")
            .count()
    };
    let before = count();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert_eq!(count(), before, "the repeat must not re-ask the host");
    let t = ui.toasts.last().expect("the repeat spoke").text.clone();
    assert!(
        t.starts_with("already fetching tasks on t314a"),
        "the refusal names itself: {t}"
    );
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "the form stays under the refusal"
    );
    // Esc cancels the form AND the wait: a re-open asks fresh.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.src_pending.is_none(), "esc clears the wait");
}

#[test]
fn the_task_answer_clears_the_wait_wherever_it_lands() {
    // The host is the HELD one: its real TaskList never answers (the mock
    // engine holds it), so the answers below are the only ones — this was
    // a race (the CI find of 2026-01-01): the mock's real Ok could land in
    // the same drain as the injected Err and open the picker.
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = vec![agent("t314e-hold")];
    ui.modal = Some(Modal::ArmForm(src_form_1314("t314e-hold", 8)));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert!(ui.src_pending.is_some(), "the ask is pending");
    // A wire ERROR is still an answer: the wait clears, the words speak,
    // the LIVE form stays (the modal never left — wave 1316).
    ui.job_tx
        .send(JobDone::HostTasks {
            agent: "t314e-hold".into(),
            outcome: Err("the host is slow".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.src_pending.is_none(), "the error ended the wait");
    assert!(
        ui.toasts
            .last()
            .is_some_and(|t| t.text.contains("the host is slow")),
        "the error still speaks: {:?}",
        ui.toasts.last().map(|t| t.text.clone())
    );
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "the live form stays"
    );
    // A stale answer (the form went away since) clears ITS wait too —
    // the ask finished, its result drops, the surface stays what it is.
    ui.modal = Some(Modal::ArmForm(src_form_1314("t314e-hold", 8)));
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert!(ui.src_pending.is_some(), "fixture honesty: pending again");
    ui.modal = Some(Modal::Settings);
    ui.job_tx
        .send(JobDone::HostTasks {
            agent: "t314e-hold".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::TaskList {
                tasks: Vec::new(),
            }),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.src_pending.is_none(),
        "the stale ask's answer ends the wait"
    );
    assert!(
        matches!(ui.modal, Some(Modal::Settings)),
        "a closed surface is never resurrected (the 747 drop law)"
    );
}

#[test]
fn a_changed_dst_fires_a_fresh_ask() {
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = vec![agent("t314b"), agent("t314c")];
    ui.modal = Some(Modal::ArmForm(src_form_1314("t314b", 8)));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert_eq!(
        ui.src_pending.as_deref(),
        Some("t314b"),
        "the dst names the start host"
    );
    // The operator retypes the dst (another question's host) and fires
    // again — a new question, a new ask.
    ui.modal = Some(Modal::ArmForm(src_form_1314("t314c", 8)));
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert_eq!(
        ui.src_pending.as_deref(),
        Some("t314c"),
        "the fresh ask rides the pending"
    );
    // The asks ride detached workers: wait for the answers to come home
    // (which also clears the wait — the 1314 law) before counting.
    ui.drain_until(&|ui| ui.src_pending.is_none());
    let asks = FAKE_WIRE_ASKS.lock().unwrap().clone();
    let mine = asks
        .iter()
        .filter(|(a, k, _)| *k == "tasks" && (*a == "t314b" || *a == "t314c"))
        .count();
    assert_eq!(mine, 2, "both questions reached the wire: {asks:?}");
}

// === the cited-context jump's voice (wave 1315, the family's last
// === silent doors) =======================================================
// ⏎ on a hit fires a detached SessionGet for the transcript around it.
// While it ran BOTH hits doors (the per-host list and the fleet merge)
// sat silent — the operator read the silence as a lost key and a repeat
// ⏎ re-fired the ask. The family law: the view says it is fetching (a
// conditional row, its own budget row), a repeat speaks instead of
// re-asking, esc cancels the wait, the answer clears it wherever it
// lands. And the src picker's Tab ask rides the SAME wait-state as the
// form's `p` — the cross-door double-fire dies too.

#[test]
fn the_hits_view_says_it_is_fetching_and_only_for_its_own_row() {
    let hits = vec![hit(1), hit(2)];
    // The outstanding ask rides the view as ONE conditional word.
    let (_, rows) = crate::transcript::hits_rows(
        &hits,
        "local",
        Some(&("local".into(), "s1".into(), 1)),
        0,
        8,
    );
    let text: Vec<String> = rows
        .iter()
        .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        text.iter()
            .any(|t| { t.contains("fetching the transcript · the view replaces this list") }),
        "the wait speaks: {text:?}"
    );
    // Another cursor row's ask is not this view's wait; idle is clean.
    let (_, rows) = crate::transcript::hits_rows(
        &hits,
        "local",
        Some(&("local".into(), "s1".into(), 1)),
        1,
        8,
    );
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("fetching"))),
        "the wait names ITS row only"
    );
    let (_, rows) = crate::transcript::hits_rows(&hits, "local", None, 0, 8);
    assert!(
        rows.iter()
            .all(|r| !r.spans.iter().any(|s| s.content.contains("fetching"))),
        "an idle view stays clean"
    );
    // The budget speaks the same fact under both dispatches (the
    // 868/869 contract): on a ROOMY terminal the content-sized popup
    // grows by the word's row; on a SHORT one the word comes out of the
    // hit rows — the clamp binds.
    let idle =
        crate::transcript::hits_rows_budget(44, 150, 40, crate::transcript::HITS_VISIBLE, false);
    let waiting =
        crate::transcript::hits_rows_budget(44, 150, 40, crate::transcript::HITS_VISIBLE, true);
    assert_eq!(waiting, idle, "roomy: the popup grows, the hits stay");
    let idle_short =
        crate::transcript::hits_rows_budget(17, 60, 40, crate::transcript::HITS_VISIBLE, false);
    let waiting_short =
        crate::transcript::hits_rows_budget(17, 60, 40, crate::transcript::HITS_VISIBLE, true);
    assert_eq!(
        waiting_short,
        idle_short - 1,
        "short: the word's row comes out of the hits (the wrap math binds)"
    );
}

#[test]
fn a_repeat_enter_on_the_hit_speaks_instead_of_re_asking() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.board.blocking_write().agents = vec![agent("t315c")];
    ui.modal = Some(Modal::SearchHits {
        agent: "t315c".into(),
        hits: vec![hit(1)],
        cursor: 0,
        win: 0,
    });
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        ui.cited_pending
            .as_ref()
            .map(|(a, s, q)| (a.as_str(), s.as_str(), *q)),
        Some(("t315c", "s1", 1)),
        "the ask rides the pending"
    );
    let count = || {
        FAKE_WIRE_ASKS
            .lock()
            .unwrap()
            .iter()
            .filter(|(a, k, id)| *k == "get" && a == "t315c" && id == "s1")
            .count()
    };
    let before = count();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(count(), before, "the repeat must not re-ask the host");
    let t = ui.toasts.last().expect("the repeat spoke").text.clone();
    assert!(
        t.starts_with("already fetching the transcript"),
        "the refusal names itself: {t}"
    );
    assert!(
        matches!(ui.modal, Some(Modal::SearchHits { .. })),
        "the view stays under the refusal"
    );
    // Esc closes the view AND cancels the wait: a re-open asks fresh.
    handle_key(&mut ui, &board, esc()).unwrap();
    assert!(ui.cited_pending.is_none(), "esc clears the wait");
}

#[test]
fn the_cited_answer_clears_the_wait_wherever_it_lands() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: vec![hit(1)],
        cursor: 0,
        win: 0,
    });
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(ui.cited_pending.is_some(), "the ask is pending");
    // A wire ERROR is still an answer: the wait clears, the words speak,
    // the hits view stays (the 800 rule).
    ui.job_tx
        .send(JobDone::Cited {
            agent: "local".into(),
            session_id: "s1".into(),
            seq: 1,
            outcome: Err("the host is slow".into()),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(ui.cited_pending.is_none(), "the error ended the wait");
    assert!(
        ui.toasts
            .last()
            .is_some_and(|t| t.text.contains("the host is slow")),
        "the error still speaks: {:?}",
        ui.toasts.last().map(|t| t.text.clone())
    );
    assert!(matches!(ui.modal, Some(Modal::SearchHits { .. })));
    // A stale answer (the view moved on since) clears ITS wait too —
    // the ask finished, its result drops, the surface stays what it is.
    ui.modal = Some(Modal::SearchHits {
        agent: "local".into(),
        hits: vec![hit(1)],
        cursor: 0,
        win: 0,
    });
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(ui.cited_pending.is_some(), "fixture honesty: pending again");
    ui.modal = Some(Modal::Settings);
    ui.job_tx
        .send(JobDone::Cited {
            agent: "local".into(),
            session_id: "s1".into(),
            seq: 1,
            outcome: Ok(Some(Vec::new())),
        })
        .unwrap();
    ui.drain_jobs();
    assert!(
        ui.cited_pending.is_none(),
        "the stale ask's answer ends the wait"
    );
    assert!(
        matches!(ui.modal, Some(Modal::Settings)),
        "a closed surface is never resurrected (the 747 drop law)"
    );
}

#[test]
fn the_fleet_hits_door_speaks_the_same_law() {
    let (mut ui, _cap) = ui_with_engine();
    ui.record_sel(0);
    ui.board.blocking_write().agents = vec![agent("t315f")];
    ui.modal = Some(Modal::FleetHits {
        rows: vec![crate::fleet_search::FleetRow {
            agent: "t315f".into(),
            hit: hit(1),
        }],
        cursor: 0,
        notes: Vec::new(),
        win: 0,
    });
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(
        ui.cited_pending
            .as_ref()
            .map(|(a, s, q)| (a.as_str(), s.as_str(), *q)),
        Some(("t315f", "s1", 1)),
        "the fleet door rides the same pending"
    );
    // The word paints over the fleet rows too (the pure law).
    let rows = vec![crate::fleet_search::FleetRow {
        agent: "t315f".into(),
        hit: hit(1),
    }];
    let (_, lines) = crate::fleet_search::fleet_hits_rows(
        &rows,
        0,
        &[],
        8,
        Some(&("t315f".into(), "s1".into(), 1)),
    );
    let text: Vec<String> = lines
        .iter()
        .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert!(
        text.iter().any(|t| t.contains("fetching the transcript")),
        "the fleet door speaks: {text:?}"
    );
    let count = || {
        FAKE_WIRE_ASKS
            .lock()
            .unwrap()
            .iter()
            .filter(|(a, k, id)| *k == "get" && a == "t315f" && id == "s1")
            .count()
    };
    let before = count();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert_eq!(count(), before, "the fleet repeat must not re-ask");
    let t = ui
        .toasts
        .last()
        .expect("the fleet repeat spoke")
        .text
        .clone();
    assert!(
        t.starts_with("already fetching the transcript"),
        "the fleet refusal names itself: {t}"
    );
}

#[test]
fn the_picker_tab_shares_the_src_wait_with_the_form() {
    // The second host is the HELD one: its Tab ask stays on the wire for
    // the whole test, so "the repeat must not re-ask" reads a wait that is
    // really pending. (The CI find of 2026-01-01: with a mock that
    // answered at once, the answer could land before the repeat under
    // load, the wait cleared, and the repeat honestly asked again.)
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = vec![agent("t315a"), agent("t314e-hold")];
    ui.modal = Some(Modal::ArmForm(src_form_1314("t315a", 8)));
    let board = ui.board.blocking_read().clone();
    // p opens the picker on the first host; the answer lands (the drain
    // clears the wait), then Tab cycles to the second and fires ITS ask.
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    assert!(ui.src_pending.is_none(), "the first ask is finished");
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap();
    assert_eq!(
        ui.src_pending.as_deref(),
        Some("t314e-hold"),
        "the Tab ask rides the SHARED wait-state"
    );
    let count = || {
        FAKE_WIRE_ASKS
            .lock()
            .unwrap()
            .iter()
            .filter(|(a, k, _)| *k == "tasks" && a == "t314e-hold")
            .count()
    };
    let before = count();
    // g carries the picks back to the form; the form aims at the host
    // whose list is STILL on the wire — the press speaks, no re-fire.
    handle_key(&mut ui, &board, press(KeyCode::Char('g'))).unwrap();
    ui.modal = Some(Modal::ArmForm(src_form_1314("t314e-hold", 8)));
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert_eq!(count(), before, "the cross-door repeat must not re-ask");
    let t = ui
        .toasts
        .last()
        .expect("the cross-door repeat spoke")
        .text
        .clone();
    assert!(
        t.starts_with("already fetching tasks on t314e-hold"),
        "the refusal names itself: {t}"
    );
}

// === the picker lands on the form the operator is IN (wave 1316) ========
// The modal dispatch is a CLONE: the arm form's editors stay live in
// ui.modal while the wire flies. The drain used to land the picker over
// the job's CARRIED press-time snapshot — on a slow host that resurrects
// text the operator had already out-typed (press p, keep typing, the
// answer lands, g hands back the corpse), and a form submitted-then-
// reopened gets replaced by a picker built over the corpse. The drain
// now reads the CURRENT form and the landing is gated on the wait still
// being THIS ask's; submit ends the wait like Esc does.

#[test]
fn the_picker_lands_on_the_editors_the_operator_is_typing() {
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = vec![agent("t316a")];
    ui.modal = Some(Modal::ArmForm(src_form_1314("", 8)));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert!(ui.src_pending.is_some(), "the ask flies");
    // The operator keeps typing while the wire flies: the src editor
    // (field 8) takes the letters — the LIVE form drifts from the
    // press-time snapshot.
    handle_key(&mut ui, &board, press(KeyCode::Char('z'))).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Char('z'))).unwrap();
    // The answer lands: the picker carries the LIVE editors.
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    let Some(Modal::SrcPicker(p)) = &ui.modal else {
        unreachable!("the drain opened the picker")
    };
    assert_eq!(
        p.form.src.as_str(),
        "zz",
        "the picker rides the editors the operator is typing, not the press-time corpse"
    );
    assert_eq!(
        p.agent, "t316a",
        "the picker still names the host the ask went to"
    );
}

#[test]
fn a_submitted_form_ends_the_wait_for_good() {
    let (mut ui, _cap) = ui_with_engine();
    ui.board.blocking_write().agents = vec![agent("t316b")];
    // A fillable contract: the fixture's name/dst/prompt submit as-is.
    ui.modal = Some(Modal::ArmForm(src_form_1314("t316b", 8)));
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert!(ui.src_pending.is_some(), "the ask flies");
    // Submit: the workflow arms, the form closes, the wait ends.
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(ui.src_pending.is_none(), "submit clears the wait");
    assert!(ui.modal.is_none(), "the form closed at submit");
    // A FRESH form opens; the old ask's answer comes home late.
    ui.modal = Some(Modal::ArmForm(src_form_1314("t316b", 8)));
    ui.drain_jobs();
    assert!(
        matches!(ui.modal, Some(Modal::ArmForm(_))),
        "the late answer lands nowhere: the fresh form survives, got {:?}",
        ui.modal
    );
    // And the fresh form asks fresh — no inherited wait speaks.
    handle_key(&mut ui, &board, press_ctrl('p')).unwrap();
    assert!(ui.src_pending.is_some(), "the fresh ask rides the pending");
    ui.drain_until(&|ui| matches!(ui.modal, Some(Modal::SrcPicker(_))));
    assert!(
        matches!(ui.modal, Some(Modal::SrcPicker(_))),
        "the fresh ask lands its picker"
    );
}
