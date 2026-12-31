//! The console thread must never park on wire replies for BACKGROUND
//! data. Wave 21 caught it live: a host that went silent (roster entry
//! alive, host gone) made every 1 Hz peek eat its full reply timeout
//! serially, per pane — `drover-console` sat in `futex_do_wait` for
//! minutes while keys queued behind it. Guards: background reads are
//! bounded (`cmd_bg`), peek passes are paced round-robin, the manual
//! re-scan waits with a deadline and toasts instead of wedging.

use super::*;
use crate::ui::direct_mode_tests::ui_with_engine;

/// The park-law ceiling (detached_verb_tests wording): «instant» means
/// «not a multi-second park» — the freeze laws speak the 2 s–60 s wire
/// bounds red, never scheduling noise. 3 s rides above the accepted
/// 2-s `cmd_bg` residue and survives a loaded machine (the 2026-12-22
/// compile storm lied a 300-ms bound red and cost a wave to a false
/// gate).
const PARK_CEILING: std::time::Duration = std::time::Duration::from_secs(3);

/// Harness patience: these loops wait for in-process workers that
/// answer in µs when the machine is idle, but a loaded machine
/// schedules everyone late. The deadline exists so a broken worker
/// FAILS instead of hanging — and it must survive that storm (the old
/// 2 s/5 s deadlines were exactly what the storm blew red). 30 s still
/// bounds the red.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

fn silent_host() -> drover_core::AgentInfo {
    drover_core::AgentInfo {
        id: "a1".into(),
        name: "silent".into(),
        mode: drover_core::remote_agents_shared::AgentMode::Bypass,
        os: "linux".into(),
        arch: "x86_64".into(),
        hostname: "h".into(),
        tags: Vec::new(),
        platform: Default::default(),
        version: "0.3.1".into(),
        autonomous: true,
        accepts_commands: true,
        connected_at: 0,
        connections: None,
        session_id: None,
        update_available: None,
    }
}

pub(crate) fn pane_of(target: &str) -> drover_core::remote_agents_shared::PaneInfo {
    drover_core::remote_agents_shared::PaneInfo {
        target: target.into(),
        pane_id: target.into(),
        session: "ra".into(),
        window: "w".into(),
        command: "bash".into(),
        dead: false,
    }
}

/// Wave 31 lead: the kkk agent lists the console's OWN pty as a pane
/// (`e2e:bash.0` — session == the console's tmux session). Picking it
/// turns compose ⏎ into a mirror loop. `refresh_panes` must drop it.
#[test]
fn own_session_panes_are_filtered_from_the_strip() {
    let mut mirror = pane_of("e2e:bash.0");
    mirror.session = "e2e".into();
    let panes = vec![mirror, pane_of("ra:bash.0"), pane_of("ra:bash.1")];
    let kept = filter_own_panes(panes, Some("e2e"));
    assert_eq!(
        kept.iter().map(|p| p.target.as_str()).collect::<Vec<_>>(),
        vec!["ra:bash.0", "ra:bash.1"],
        "the console's own pane is not an agent surface"
    );
    // Order of the rest is preserved.
    assert_eq!(filter_own_panes(Vec::new(), Some("e2e")).len(), 0);
    // Not in tmux (own = None): no filtering at all.
    let panes = vec![pane_of("e2e:bash.0"), pane_of("ra:bash.0")];
    assert_eq!(filter_own_panes(panes, None).len(), 2);
}

/// BACKLOG #20 (found live in 724): the tick's pane-list poll must KEEP
/// the strip when the wire answers without a list (one silent probe is
/// no news, not "no panes" — the strip must not flash empty on a flaky
/// host), while the EVENT-driven refresh stays authoritative (a reset).
/// Wave 748: the poll rides the read worker, so the answer is driven
/// through the drain (deterministic, not racy).
#[test]
fn the_tick_poll_keeps_panes_when_the_wire_answers_no_list() {
    let (mut ui, _cap) = ui_with_engine();
    let mut shell = pane_of("ra:shell.0");
    shell.window = "shell".into();
    ui.apply_pane_list(vec![pane_of("ra:bash.0"), shell]);
    assert_eq!(ui.panes.len(), 2);
    // The wire answered no list (plain Ok) — the poll keeps the strip.
    ui.job_tx
        .send(JobDone::Read {
            kind: ReadKind::List,
            agent: "local".into(),
            outcome: Ok(drover_core::remote_agents_shared::CommandResult::Ok),
        })
        .unwrap();
    ui.drain_jobs();
    assert_eq!(
        ui.panes.len(),
        2,
        "a failed pane-list probe is no news, not 'no panes'"
    );
    // The event-driven refresh is a reset: stale panes must not survive
    // a boot / an authoritative switch.
    ui.refresh_panes();
    assert!(ui.panes.is_empty(), "the event-driven refresh clears");
}

/// The poll APPLIES a fresh list: panes that died outside drop, the
/// selection clamps (the 724 live repro — a killed pane hung with `✓`).
#[test]
fn a_fresh_pane_list_drops_the_dead_and_clamps_the_selection() {
    let (mut ui, _cap) = ui_with_engine();
    ui.apply_pane_list(vec![pane_of("ra:bash.0"), pane_of("ra:shell.0")]);
    ui.pane_idx = 1; // the operator sits on ra:shell.0
                     // The truth shrank (the pane was killed outside): the poll applies
                     // the fresh list and clamps the selection into it.
    ui.apply_pane_list(vec![pane_of("ra:bash.0")]);
    assert_eq!(ui.panes.len(), 1, "the killed pane dropped");
    assert_eq!(ui.pane_idx, 0, "the selection clamped to the fresh list");
}

/// Wave 703 (live find): the pane the operator just started becomes the
/// selected pane the moment it shows up — the input must aim at what you
/// started, not at the pane that happened to hold the selection before.
/// Wave 783: the verdict needs the before-state — a name that was
/// already listed AT the ask is not a started pane, and a name that
/// misses two pane lists speaks and is spent.
#[test]
fn a_started_pane_grabs_the_selection_when_it_shows_up() {
    let mut shell = pane_of("ra:shell.0");
    shell.window = "shell".into();
    let mut list = vec![pane_of("ra:bash.0"), pane_of("ra:bash.1")];
    let ask = PendingStart {
        agent: "local".into(),
        name: "shell".into(),
        was_listed: false,
        polls: 0,
    };
    // The pane is already there (fast host): first refresh selects it.
    list.push(shell);
    match pending_verdict(ask.clone(), &list) {
        PendingVerdict::AimedNew(i) => assert_eq!(i, 2, "the started pane is selected"),
        v => panic!("expected AimedNew, got {v:?}"),
    }
    // The ask rides along until the pane appears (slow host).
    let panes = vec![pane_of("ra:bash.0"), pane_of("ra:bash.1")];
    match pending_verdict(ask.clone(), &panes) {
        PendingVerdict::Still(p) => {
            assert_eq!(p.name, "shell", "the ask is kept, not dropped");
            assert_eq!(p.polls, 1, "one silent check counted");
        }
        v => panic!("expected Still, got {v:?}"),
    }
    // A duplicate name (was listed AT the ask) is NOT a started pane:
    // the verdict aims at the existing pane and the words correct the
    // acceptance toast (wave 782: the peer answers Ok and starts none).
    let dup = PendingStart {
        agent: "local".into(),
        name: "shell".into(),
        was_listed: true,
        polls: 0,
    };
    match pending_verdict(dup, &list) {
        PendingVerdict::AimedExisting(i) => {
            assert_eq!(i, 2, "the existing pane is aimed at")
        }
        v => panic!("expected AimedExisting, got {v:?}"),
    }
    // No pending ask is not a state the verdict reaches; a missing
    // pane that misses the patience budget speaks and is spent.
    match pending_verdict(
        PendingStart {
            polls: PENDING_PANE_POLLS - 1,
            ..ask
        },
        &panes,
    ) {
        PendingVerdict::Never(name) => assert_eq!(name, "shell", "the ask speaks"),
        v => panic!("expected Never, got {v:?}"),
    }
}

/// Ui wired to a fake engine. `stall = true`: it takes every request and
/// never replies, holding the oneshots alive — a silent host behind a
/// live link, exactly the wave-21 situation. `stall = false`: it answers
/// `PaneRead` instantly (a healthy host), recording the targets it saw.
#[allow(clippy::type_complexity)]
pub(crate) fn ui_on_engine(
    panes: Vec<drover_core::remote_agents_shared::PaneInfo>,
    stall: bool,
) -> (
    Ui,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(64);
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let targets: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_t = seen.clone();
    let targets_t = targets.clone();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Some(msg) = rx.blocking_recv() {
            seen_t.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if stall {
                held.push(msg); // held, never replied
                continue;
            }
            if let UiRequest::Cmd { cmd, reply, .. } = msg {
                if let drover_core::remote_agents_shared::Command::PaneRead { target, .. } = &cmd {
                    targets_t.lock().unwrap().push(target.clone());
                }
                let _ = reply.send(Ok(
                    drover_core::remote_agents_shared::CommandResult::PaneText {
                        text: "fresh".into(),
                    },
                ));
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.agents = vec![silent_host()];
    }
    // A UNIQUE store per test — a fixed temp path leaked state between
    // runs before (the "typed src lost a source" lesson).
    let store = std::env::temp_dir().join(format!("drover-freeze-{}.db", uuid::Uuid::new_v4()));
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    // The real send worker here too: the no-park guards press keys on a
    // STALLING engine — the send must leave the handler, park the
    // WORKER (not the console), and still reach this wire.
    spawn_send_worker(req.clone(), send_rx, job_tx.clone());
    let (read_tx, read_rx) = std::sync::mpsc::sync_channel::<ReadJob>(READ_QUEUE_CAP);
    spawn_read_worker(req.clone(), read_rx, job_tx.clone());
    let ui = Ui {
        own_session: None,
        board,
        store: Arc::new(Store::load(store)),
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
        strip_host: Some("a1".into()), // silent_host()'s id — the wave-912 keyspace
        view: View::Screen,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes,
        pane_idx: 0,
        pane_sel: None,
        last_pane_sel: Default::default(),
        pending_pane: None,
        fleet_search: None,
        search_pending: None,
        src_pending: None,
        cited_pending: None,
        screen: "the last screen we had".into(),
        scroll: 0,
        screen_h: 10,
        screen_w: 150,
        tree_h: 10,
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
    (ui, seen, targets)
}

#[test]
fn refresh_screen_survives_a_silent_host_within_the_bg_budget() {
    let (mut ui, seen, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
    let t0 = std::time::Instant::now();
    ui.refresh_screen();
    let took = t0.elapsed();
    // Back within the bg budget (2 s) — not the 30 s user-path bound, and
    // definitely not the 60 s engine-side wire timeout.
    assert!(
        took < std::time::Duration::from_secs(5),
        "refresh_screen parked {took:?} on a silent host"
    );
    // Honest, too: no data arrived, the screen keeps its last snapshot.
    assert_eq!(ui.screen, "the last screen we had");
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn peek_panes_paces_two_panes_per_pass_round_robin() {
    let panes: Vec<_> = (0..5).map(|i| pane_of(&format!("ra:{i}.0"))).collect();
    let (mut ui, _, targets) = ui_on_engine(panes, false);
    ui.view = View::Hosts; // in Screen the visible pane is read separately
    ui.peek_panes();
    // Wave 748: the peeks ENQUEUE — the two reads cross the wire from
    // the read worker a moment later. Wait for them (deadline, not a
    // sleep): the enqueue itself returns at once.
    let wait_for = |targets: &std::sync::Arc<std::sync::Mutex<Vec<String>>>, n: usize| {
        let deadline = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < deadline {
            if targets.lock().unwrap().len() >= n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!(
            "the reads never crossed the wire; targets={:?}",
            targets.lock().unwrap()
        );
    };
    wait_for(&targets, 2);
    assert_eq!(
        targets.lock().unwrap().as_slice(),
        ["ra:0.0".to_string(), "ra:1.0".to_string()],
        "one pass touches at most PEEK_PER_TICK panes"
    );
    ui.ticks = 3; // the round-robin base advances with the poll tick
    ui.peek_panes();
    wait_for(&targets, 4);
    assert_eq!(
        targets.lock().unwrap().as_slice(),
        ["ra:0.0", "ra:1.0", "ra:3.0", "ra:4.0"].map(std::string::ToString::to_string),
        "the next pass peeks the NEXT slice, not the same two"
    );
}

#[test]
fn rescan_selected_toasts_instead_of_waiting_forever_on_a_gone_engine() {
    let (mut ui, _, _) = ui_on_engine(Vec::new(), false);
    // Swap in a dead request channel: the engine is gone.
    let (req, rr) = mpsc::channel::<UiRequest>(1);
    drop(rr);
    ui.req = req;
    ui.view = View::Hosts;
    let t0 = std::time::Instant::now();
    // The focused host — rescan() takes the host from the caller now.
    let host = ui.agent().expect("focused host");
    rescan(&mut ui, &host);
    assert!(
        t0.elapsed() < PARK_CEILING,
        "a gone engine must fail instantly, not park the console"
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("engine is gone")),
        "says the engine is gone: {:?}",
        ui.toasts
    );
}

/// SEND-ONLY gate (wave 28 lead): `d` on a send-only peer must say so
/// INSTANTLY — no request queued (the old path parked that agent's lane
/// on a wire call that can never be answered, and the console sat out
/// its 10 s bound for nothing).
#[test]
fn rescan_selected_fails_instantly_on_a_send_only_peer() {
    let (mut ui, _, _) = ui_on_engine(Vec::new(), false);
    {
        let mut b = ui.board.blocking_write();
        let mut drover = silent_host();
        drover.id = "d1".into();
        drover.name = "drover".into();
        drover.accepts_commands = false;
        drover.autonomous = false;
        b.agents = vec![drover];
    }
    ui.agent_idx = 0;
    ui.view = View::Hosts;
    let (req, mut rx) = mpsc::channel::<UiRequest>(4);
    ui.req = req;
    let t0 = std::time::Instant::now();
    // The focused host — rescan() takes the host from the caller now.
    let host = ui.agent().expect("focused host");
    rescan(&mut ui, &host);
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the gate must answer instantly, took {:?}",
        t0.elapsed()
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("send-only") && t.text.contains("drover")),
        "names the peer honestly: {:?}",
        ui.toasts
    );
    assert!(
        rx.try_recv().is_err(),
        "no rescan request was queued for a send-only peer"
    );
}

/// A queue-filling helper: a channel with ONE slot, already occupied by
/// an unanswered request — the console's view of an engine stalled on a
/// dead peer (BACKLOG #16). The receiver is kept alive: a closed
/// channel is "engine gone", a FULL one is "engine busy".
fn full_engine_queue() -> (
    mpsc::Sender<UiRequest>,
    mpsc::Receiver<UiRequest>,
    tokio::sync::oneshot::Receiver<
        std::result::Result<drover_core::remote_agents_shared::CommandResult, String>,
    >,
) {
    let (tx, rx) = mpsc::channel::<UiRequest>(1);
    let (msg, held) = UiRequest::cmd("a1", drover_core::remote_agents_shared::Command::PaneList);
    tx.try_send(msg).unwrap();
    (tx, rx, held)
}

#[test]
fn refresh_screen_survives_a_full_request_queue() {
    // BACKLOG #16: the engine stalled on a dead-but-rostered peer and
    // stopped draining its request queue. Once full, the old
    // `blocking_send` parked the console thread FOREVER — dead screen,
    // keys queueing behind it. The bounded send drops the call at the
    // door: the screen keeps its last snapshot, the console stays live.
    let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], false);
    let (full_tx, _full_rx, _held) = full_engine_queue();
    ui.req = full_tx;
    let t0 = std::time::Instant::now();
    ui.refresh_screen();
    let took = t0.elapsed();
    assert!(
        took < PARK_CEILING,
        "refresh_screen parked {took:?} on a full queue"
    );
    // Honest, too: no data arrived, the screen keeps its last snapshot.
    assert_eq!(ui.screen, "the last screen we had");
}

#[test]
fn rescan_selected_on_a_full_queue_toasts_busy_instead_of_parking() {
    // The manual re-scan used to `blocking_send` into the stalled
    // engine's full queue — an infinite park of the same freeze class.
    // Now: instant "engine busy" toast, no scan queued behind the stall.
    let (mut ui, _, _) = ui_on_engine(Vec::new(), false);
    let (full_tx, mut full_rx, _held) = full_engine_queue();
    ui.req = full_tx;
    ui.view = View::Hosts;
    let t0 = std::time::Instant::now();
    // The focused host — rescan() takes the host from the caller now.
    let host = ui.agent().expect("focused host");
    rescan(&mut ui, &host);
    let took = t0.elapsed();
    assert!(
        took < PARK_CEILING,
        "rescan parked {took:?} on a full queue"
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("busy")),
        "says the engine is busy: {:?}",
        ui.toasts
    );
    // The re-scan itself was dropped at the door: the queue still holds
    // exactly the one pre-filled request.
    assert!(full_rx.try_recv().is_ok());
    assert!(full_rx.try_recv().is_err(), "no rescan was queued");
}

/// BACKLOG #16 + #15: a user verb (`m` model picker) against a stalled
/// engine with a FULL queue — the picker opens instantly (loading), the
/// worker's bounded send fails fast, and the error lands as a toast
/// that CLOSES the picker. No dead modal, no parked console.
#[test]
fn model_picker_verb_on_a_full_queue_toasts_and_closes_fast() {
    let (mut ui, _, _) = ui_on_engine(Vec::new(), true);
    let agent = ui.agents()[0].clone();
    let (full_tx, _full_rx, _held) = full_engine_queue();
    ui.req = full_tx;
    let t0 = std::time::Instant::now();
    model_picker_for(
        &mut ui,
        &agent,
        drover_core::models::Detected {
            kind: AgentKind::Opencode,
            home: String::new(),
            config_root: String::new(),
            data_root: String::new(),
        },
    );
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the picker must open before any wire reply, took {:?}",
        t0.elapsed()
    );
    assert!(ui.modal.is_some(), "loading picker is up");
    // The worker fails on the bounded send almost immediately; drain
    // until the error lands (it closes the picker + toasts).
    let deadline = std::time::Instant::now() + PATIENCE;
    while ui.modal.is_some() && std::time::Instant::now() < deadline {
        ui.drain_jobs();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        ui.modal.is_none(),
        "the busy error must close the picker, modal still: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("busy")),
        "says the engine is busy: {:?}",
        ui.toasts
    );
}

/// BACKLOG #15: `m` is two wire reads (current model + live list); on a
/// silent host they used to park the console for up to 60 s BEFORE the
/// picker appeared. Now the picker opens immediately and the reads park
/// a detached worker.
#[test]
fn model_picker_opens_instantly_on_a_silent_host() {
    let (mut ui, _, _) = ui_on_engine(Vec::new(), true);
    let agent = ui.agents()[0].clone();
    let t0 = std::time::Instant::now();
    model_picker_for(
        &mut ui,
        &agent,
        drover_core::models::Detected {
            kind: AgentKind::Opencode,
            home: String::new(),
            config_root: String::new(),
            data_root: String::new(),
        },
    );
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the picker must open before any wire reply, took {:?}",
        t0.elapsed()
    );
    match &ui.modal {
        Some(Modal::ModelPicker(crate::model_picker::ModelPickerState {
            job: Some(_),
            models,
            ..
        })) => assert!(models.is_empty(), "loading, not a fake list"),
        other => panic!("m must open the picker immediately, got {other:?}"),
    }
}

/// BACKLOG #15: `t` pulls the whole `TaskGet` over the wire; on a silent
/// host it used to park the console for the full 30 s reply bound before
/// the toast. Now the transcript modal opens immediately, loading.
#[test]
fn transcript_verb_opens_instantly_on_a_silent_host() {
    let (mut ui, _, _) = ui_on_engine(Vec::new(), true);
    let wf = drover_core::Workflow {
        id: "w1".into(),
        name: "w".into(),
        sources: vec![],
        join: drover_core::Join::All,
        dst_agent: "a1".into(), // the roster's silent host
        prompt: "p".into(),
        verify: None,
        max_iterations: 1,
        require_gate: false,
        state: "fired".into(),
        iterations: 1,
        fired_task: Some("t-1".into()),
        note: None,
        created_at: 0,
        state_changed_at: 0,
        wake_at: None,
        fired_task_status: None,
    };
    let t0 = std::time::Instant::now();
    open_task_transcript(&mut ui, &wf, None);
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the transcript must open before any wire reply, took {:?}",
        t0.elapsed()
    );
    match &ui.modal {
        Some(Modal::TaskTranscript {
            task: None,
            receipt: None,
            job: Some(_),
            ..
        }) => {}
        other => panic!("t must open the loading transcript, got {other:?}"),
    }
}

/// BACKLOG #15 (wave 23) → wave 745: direct-mode typing does not even
/// take the 2 s bg budget in the HANDLER anymore — the keypress returns
/// at once, the send worker parks on the reply bound off the console
/// thread, and the ack (the toast + leaving direct) speaks in the drain.
#[test]
fn direct_typing_on_a_silent_host_costs_the_bg_budget() {
    let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
    ui.direct = true;
    ui.direct_buf = "echo hi".into();
    let t0 = std::time::Instant::now();
    ui.flush_direct();
    let took = t0.elapsed();
    assert!(
        took < PARK_CEILING,
        "the keypress parked {took:?} on a silent host"
    );
    // The ack speaks late: the worker rides out the full 2 s bound on
    // this STALLING engine — the console never did.
    let deadline = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < deadline {
        ui.drain_jobs();
        if ui
            .toasts
            .iter()
            .any(|t| t.text.contains("direct:") && t.text.contains("no reply"))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("direct:") && t.text.contains("no reply")),
        "says the host is not answering: {:?}",
        ui.toasts
    );
    assert!(!ui.direct, "a dead direct target leaves direct mode");
}

/// Wave 745, the keyboard-level guard: on a host that takes requests
/// and never answers, TYPING keeps working — the burst flush, the key
/// that flushed it, and a compose ⏎ all return in milliseconds (the
/// old code parked 2 s per keypress, so a burst of keys queued seconds
/// of freezes behind them), the sends still reach the wire, and the
/// escape hatch (ctrl+t out of direct) answers instantly.
#[test]
fn a_silenced_host_never_parks_the_keyboard() {
    let (mut ui, seen, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
    let k = |code: KeyCode, mods: KeyModifiers| {
        let mut k = KeyEvent::new(code, mods);
        k.kind = KeyEventKind::Press;
        k
    };
    let board = ui.board.blocking_read().clone();
    ui.direct = true;
    // Two direct-mode keypresses: text, then the Enter that flushes it.
    let t0 = std::time::Instant::now();
    handle_key(&mut ui, &board, k(KeyCode::Char('l'), KeyModifiers::NONE)).unwrap();
    handle_key(&mut ui, &board, k(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    let typed = t0.elapsed();
    assert!(
        typed < PARK_CEILING,
        "two keypresses on a silenced host took {typed:?} — the keyboard parked"
    );
    // The sends rode the wire anyway (the worker took them; the engine
    // holds them forever — the seen counter is the proof of delivery).
    let deadline = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < deadline && seen.load(std::sync::atomic::Ordering::SeqCst) < 1
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        seen.load(std::sync::atomic::Ordering::SeqCst) >= 1,
        "the send reached the wire despite the silence"
    );
    // The escape hatch answers instantly (it is checked BEFORE any
    // send path — the operator can always leave direct mode).
    let t1 = std::time::Instant::now();
    handle_key(
        &mut ui,
        &board,
        k(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(!ui.direct, "ctrl+t still leaves direct");
    assert!(
        t1.elapsed() < PARK_CEILING,
        "the escape hatch parked: {:?}",
        t1.elapsed()
    );
    // Compose ⏎ is just as detached.
    ui.input.insert("echo hi");
    let t2 = std::time::Instant::now();
    handle_key(&mut ui, &board, k(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    assert!(
        t2.elapsed() < PARK_CEILING,
        "compose ⏎ parked on a silent host: {:?}",
        t2.elapsed()
    );
    assert!(ui.input.is_empty(), "the line left for the pane");
    // Re-entering direct is just as instant — ctrl+t's screen read is
    // a detached poll now (the old inline read parked 2 s per ctrl+t
    // on a silenced host).
    let t3 = std::time::Instant::now();
    handle_key(
        &mut ui,
        &board,
        k(KeyCode::Char('t'), KeyModifiers::CONTROL),
    )
    .unwrap();
    assert!(ui.direct, "ctrl+t re-enters direct");
    assert!(
        t3.elapsed() < PARK_CEILING,
        "ctrl+t parked on a silent host: {:?}",
        t3.elapsed()
    );
}

/// The tick's screen poll is detached (wave 745): on a HEALTHY host
/// the fresh text lands via the drain; on a SILENCED host the poll
/// neither parks the loop nor says a word — silence is no news, the
/// last honest frame stands (the poll_panes rule).
#[test]
fn the_screen_poll_rides_the_worker_and_silence_is_no_news() {
    // Healthy: the poll reaches the wire and the text lands.
    let (mut ui, _seen, targets) = ui_on_engine(vec![pane_of("ra:0.0")], false);
    let t0 = std::time::Instant::now();
    ui.poll_screen_detached();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the poll parked: {:?}",
        t0.elapsed()
    );
    let deadline = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < deadline && ui.screen != "fresh" {
        ui.drain_jobs();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(ui.screen, "fresh", "the polled text lands on the screen");
    assert!(
        targets.lock().unwrap().iter().any(|t| t == "ra:0.0"),
        "the poll reached the wire: {:?}",
        targets.lock().unwrap()
    );
    assert!(ui.toasts.is_empty(), "a poll never talks: {:?}", ui.toasts);

    // Silenced: the same poll — instant return, no toast, the screen
    // keeps its last honest frame.
    let (mut ui, _, _) = ui_on_engine(vec![pane_of("ra:0.0")], true);
    let t0 = std::time::Instant::now();
    ui.poll_screen_detached();
    assert!(
        t0.elapsed() < PARK_CEILING,
        "the poll parked on a silent host: {:?}",
        t0.elapsed()
    );
    assert!(ui.toasts.is_empty(), "silence is no news: {:?}", ui.toasts);
    assert_eq!(
        ui.screen, "the last screen we had",
        "the last honest frame stands"
    );
}
