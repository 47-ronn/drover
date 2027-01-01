//! (0.12 slice 2: this family moves verbatim from the inline block — the
//! path `crate::ui::direct_mode_tests` is unchanged, fixtures stay pub(crate).)

//! Wave 5: the agent's keyboard. Direct mode forwards EVERY key to the
//! pane (Tab completion, arrows, ctrl+c, Esc), and `?` is typeable.

use super::*;

/// Capture patience (the storm law, freeze_tests wording): the waits
/// ride in-process workers that answer in µs on an idle machine, but a
/// loaded machine schedules everyone late — the deadline exists so a
/// broken worker FAILS instead of hanging, and it must survive that
/// storm (the 2026-12-22 compile storm blew the old 2 s red). 30 s
/// still bounds the red.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// Seed a letter the way the world does — through the STORE's own arc
/// (the 963 rule's path: queue, then delivered, then the reply). The
/// id comes back for identity assertions. A small pause keeps the
/// newest-first order honest (created_at is now_ms; ties would make
/// the order unspecified).
pub(crate) fn seed_letter(
    ui: &Ui,
    to: &str,
    topic: &str,
    payload: &str,
    reply: Option<&str>,
) -> String {
    let env = ui
        .store
        .queue_envelope(to, topic, payload, "drover-kkk")
        .expect("the letter queues");
    if let Some(reply) = reply {
        ui.store
            .set_envelope_delivered(&env.id, "task-seed")
            .expect("delivered");
        ui.store
            .set_envelope_replied(&env.id, reply)
            .expect("replied");
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
    env.id
}

fn esc_key() -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn press(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn press_ctrl(c: char) -> KeyEvent {
    let mut k = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    k.kind = KeyEventKind::Press;
    k
}

pub(crate) fn agent(name: &str) -> drover_core::AgentInfo {
    drover_core::AgentInfo {
        id: format!("id-{name}"),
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

fn task(
    id: &str,
    prompt: &str,
    status: drover_core::remote_agents_shared::TaskStatus,
) -> drover_core::remote_agents_shared::AutonomousTask {
    drover_core::remote_agents_shared::AutonomousTask {
        id: id.into(),
        initiator: None,
        prompt: prompt.into(),
        status,
        result: None,
        error: None,
        created_at: 0,
        started_at: None,
        finished_at: None,
        exit_code: None,
    }
}

/// A Ui wired to a fake engine that records every `PaneSend` and answers.
/// `pub(crate)` (cfg(test) only — ships nothing) so the moved modules'
/// tests can drive their handlers on the real wiring: the src-picker
/// `p` → `task_list` round trip, dialogs' esc/inbox rebuild, confirm's
/// `do_action`.
#[test]
fn config_file_changed_tracks_mtime_once_per_change() {
    let dir = std::env::temp_dir().join(format!(
        "drover-cfg-chg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(&path, "[ui]\npoll_ms = 1000\n").unwrap();
    let mut last = None;
    // First sight initializes the tracker AND reports the change.
    assert!(config_file_changed(&dir, &mut last));
    // Unchanged file: quiet.
    assert!(!config_file_changed(&dir, &mut last));
    // Rewrite (bump the mtime explicitly — some filesystems have 1s
    // granularity): changed again.
    std::fs::write(&path, "[ui]\npoll_ms = 250\n").unwrap();
    let bumped = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
    filetime_set(&path, bumped);
    assert!(config_file_changed(&dir, &mut last), "the rewrite reports");
    assert!(
        !config_file_changed(&dir, &mut last),
        "quiet after the reload"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Set a file's mtime explicitly (mtime granularity workaround).
#[cfg(test)]
fn filetime_set(path: &std::path::Path, t: std::time::SystemTime) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(t).unwrap();
}

#[test]
fn apply_ui_config_updates_the_live_fields() {
    let (mut ui, _cap) = ui_with_engine();
    let fresh = drover_core::config::UiConfig {
        notify: "off".into(),
        scrollback: 1234,
        poll_ms: 500,
        ..Default::default()
    };
    ui.apply_ui_config(&fresh);
    assert_eq!(ui.cfg.notify, "off");
    assert_eq!(ui.cfg.poll_ms, 500);
    assert_eq!(ui.scrollback, 1234);
    assert_eq!(ui.poll_ticks, 2, "500 ms / 250 = 2 ticks");
    assert!(
        matches!(ui.notify_mode, crate::notify::NotifyMode::Off),
        "the notify mode re-derived"
    );
}

/// PaneKill targets the fake wire has seen (the kill confirm's guard
/// test reads this — the fake answers Ok, so success is otherwise
/// unobservable). Only kill-flow tests push here; filter by the
/// test's target before asserting.
pub(crate) static FAKE_WIRE_KILLS: std::sync::Mutex<Vec<String>> =
    std::sync::Mutex::new(Vec::new());

/// Wave 770: TaskCancel ids the fake wire has seen (the journal
/// stop-confirm's guard, the kill capture's sibling).
pub(crate) static FAKE_WIRE_CANCELS: std::sync::Mutex<Vec<String>> =
    std::sync::Mutex::new(Vec::new());

/// Wave 786: the search-family asks the fake wire has seen, as
/// `(host, kind, tag)` — `search` carries the query, `get` the session
/// id. The fleet fan-out's guard reads this: a hit from host X must
/// ask host X for its context, and the fleet ask must reach every
/// drivable host (the fake answers Ok, so success is otherwise
/// unobservable). Statics are shared across parallel tests — assert
/// through a per-test UNIQUE needle, never on the whole vec (the
/// kill-capture's rule).
pub(crate) static FAKE_WIRE_ASKS: std::sync::Mutex<Vec<(String, &'static str, String)>> =
    std::sync::Mutex::new(Vec::new());

/// Wave 748: opt-in pane answers for the detached-read guards. A test
/// sets them through [`FakePaneAnswers`] (Drop clears — even on a
/// failed assert) and the fake wire answers PaneList/PaneRead from
/// them; unset, the fake answers plain `Ok` as before.
pub(crate) static FAKE_WIRE_PANES: std::sync::Mutex<
    Vec<drover_core::remote_agents_shared::PaneInfo>,
> = std::sync::Mutex::new(Vec::new());
pub(crate) static FAKE_WIRE_TEXT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// RAII guard: set the fake answers for the test's duration, always
/// clear — a panicked assert must not leak its fixture into a later
/// test. The guard holds a GLOBAL fixture lock: tests run in parallel
/// and a static cleared mid-flight by another test's Drop once raced a
/// read worker's round-trip (found as a flaky kill test) — holders
/// serialize instead.
pub(crate) static FAKE_WIRE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) struct FakePaneAnswers(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
impl FakePaneAnswers {
    /// A text-only fixture: pane lists keep the "no list" default.
    pub(crate) fn text_only(text: &str) -> Self {
        let guard = Self(FAKE_WIRE_LOCK.lock().unwrap());
        *FAKE_WIRE_TEXT.lock().unwrap() = Some(text.to_string());
        guard
    }
    pub(crate) fn panes(panes: Vec<drover_core::remote_agents_shared::PaneInfo>) -> Self {
        let guard = Self(FAKE_WIRE_LOCK.lock().unwrap());
        *FAKE_WIRE_PANES.lock().unwrap() = panes;
        guard
    }
    /// Chain AFTER `panes` — one guard per test (a second take would
    /// deadlock on the non-reentrant fixture lock).
    pub(crate) fn with_text(self, text: &str) -> Self {
        *FAKE_WIRE_TEXT.lock().unwrap() = Some(text.to_string());
        self
    }
}
impl Drop for FakePaneAnswers {
    fn drop(&mut self) {
        FAKE_WIRE_PANES.lock().unwrap().clear();
        *FAKE_WIRE_TEXT.lock().unwrap() = None;
    }
}

pub(crate) fn ui_with_engine() -> (
    Ui,
    std::sync::mpsc::Receiver<(String, bool, Option<String>)>,
) {
    let (wake, _wr) = mpsc::channel::<()>(1);
    let (req, mut rx) = mpsc::channel::<UiRequest>(16);
    let (cap_tx, cap_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Some(msg) = rx.blocking_recv() {
            match msg {
                UiRequest::Diag { reply, .. } => {
                    // The `D` probe rides the same channel: answer with a
                    // tiny honest report so the chord stays the only
                    // variable under test.
                    let _ = reply.send(Ok("wire answered in 1 ms\n\nup 0 min".into()));
                }
                UiRequest::Cmd {
                    agent, cmd, reply, ..
                } => {
                    // P3 #10: the arm form's src picker lists the dst
                    // host's live tasks — answer with two fake ones.
                    // (matches! binds nothing, so `cmd` stays usable below.)
                    let is_task_list =
                        matches!(cmd, drover_core::remote_agents_shared::Command::TaskList);
                    // The HELD host (detached_verb_tests' answer-race pin,
                    // 2026-01-01): its TaskList never answers while the test
                    // lives. A test that injects its own JobDone for the
                    // pending ask must not race this thread's real Ok —
                    // under CI load the two answers landed in one drain,
                    // the Ok opened the picker and the Err's "the form
                    // stays" read a SrcPicker.
                    if agent == "t314e-hold" && is_task_list {
                        std::thread::sleep(std::time::Duration::from_secs(120));
                    }
                    // Wave 748: opt-in pane answers for the
                    // detached-read guards. Empty statics keep the old
                    // plain-Ok default (a PaneList answer of `Ok` =
                    // "the wire answered no list"). Computed BEFORE the
                    // PaneSend destructure below moves `cmd`.
                    let answer = if is_task_list {
                        Ok(drover_core::remote_agents_shared::CommandResult::TaskList {
                            tasks: vec![
                                task(
                                    "t-1",
                                    "build backend",
                                    drover_core::remote_agents_shared::TaskStatus::Running,
                                ),
                                task(
                                    "t-2",
                                    "audit deps",
                                    drover_core::remote_agents_shared::TaskStatus::Done,
                                ),
                            ],
                        })
                    } else {
                        match &cmd {
                                drover_core::remote_agents_shared::Command::PaneList => {
                                    let fake = FAKE_WIRE_PANES.lock().unwrap().clone();
                                    if fake.is_empty() {
                                        Ok(drover_core::remote_agents_shared::CommandResult::Ok)
                                    } else {
                                        Ok(drover_core::remote_agents_shared::CommandResult::PaneList { panes: fake })
                                    }
                                }
                                drover_core::remote_agents_shared::Command::PaneRead { .. } => {
                                    match FAKE_WIRE_TEXT.lock().unwrap().clone() {
                                        Some(text) => Ok(
                                            drover_core::remote_agents_shared::CommandResult::PaneText { text },
                                        ),
                                        None => Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                                    }
                                }
                                // An Exec answers IN ITS SHAPE (wave 1414):
                                // the fresh-host mkdir rides ahead of the
                                // config writes and reads a bare `Ok` as a
                                // protocol lie — the honest default is an
                                // exited-clean Exec with no output.
                                drover_core::remote_agents_shared::Command::Exec { .. } => {
                                    Ok(drover_core::remote_agents_shared::CommandResult::Exec {
                                        stdout: String::new(),
                                        stderr: String::new(),
                                        exit_code: 0,
                                        duration_ms: None,
                                        timed_out: None,
                                    })
                                }
                                _ => Ok(drover_core::remote_agents_shared::CommandResult::Ok),
                            }
                    };
                    // The kill confirm's wire proof (wave 724): a
                    // PaneKill the fake receives is parked here for the
                    // test to read (the fake itself answers Ok). Borrow
                    // FIRST — the PaneSend destructure below moves cmd.
                    if let drover_core::remote_agents_shared::Command::PaneKill { target } = &cmd {
                        FAKE_WIRE_KILLS.lock().unwrap().push(target.clone());
                    }
                    if let drover_core::remote_agents_shared::Command::PaneStart { cwd, .. } = &cmd
                    {
                        // Wave 1152: WHERE the pane was asked to start —
                        // the debug form (`Some("…")` / `None`) keeps the
                        // empty-cwd case assertable by a unique agent
                        // needle (statics are shared across tests).
                        FAKE_WIRE_ASKS.lock().unwrap().push((
                            agent.clone(),
                            "pstart",
                            format!("{cwd:?}"),
                        ));
                    }
                    if let drover_core::remote_agents_shared::Command::TaskCancel { id } = &cmd {
                        FAKE_WIRE_CANCELS.lock().unwrap().push(id.clone());
                    }
                    if let drover_core::remote_agents_shared::Command::SessionSearch {
                        query, ..
                    } = &cmd
                    {
                        FAKE_WIRE_ASKS.lock().unwrap().push((
                            agent.clone(),
                            "search",
                            query.clone(),
                        ));
                    }
                    if let drover_core::remote_agents_shared::Command::SessionGet { id, .. } = &cmd
                    {
                        FAKE_WIRE_ASKS
                            .lock()
                            .unwrap()
                            .push((agent.clone(), "get", id.clone()));
                    }
                    // The wave-1314 src-ask guard: WHERE each task_list
                    // went (the repeat-`p` pin counts a per-test host).
                    if let drover_core::remote_agents_shared::Command::TaskList = &cmd {
                        FAKE_WIRE_ASKS.lock().unwrap().push((
                            agent.clone(),
                            "tasks",
                            String::new(),
                        ));
                    }
                    // The wave-912 address pins: WHERE each pane verb
                    // went (the id the spine addressed it with).
                    if let drover_core::remote_agents_shared::Command::PaneList = &cmd {
                        FAKE_WIRE_ASKS
                            .lock()
                            .unwrap()
                            .push((agent.clone(), "pl", String::new()));
                    }
                    if let drover_core::remote_agents_shared::Command::PaneRead { target, .. } =
                        &cmd
                    {
                        FAKE_WIRE_ASKS.lock().unwrap().push((
                            agent.clone(),
                            "pread",
                            target.clone(),
                        ));
                    }
                    if let drover_core::remote_agents_shared::Command::PaneSend { text, .. } = &cmd
                    {
                        FAKE_WIRE_ASKS
                            .lock()
                            .unwrap()
                            .push((agent.clone(), "psend", text.clone()));
                    }
                    if let drover_core::remote_agents_shared::Command::PaneSend {
                        text,
                        enter,
                        keys,
                        ..
                    } = cmd
                    {
                        let _ = cap_tx.send((text, enter, keys));
                    }
                    let _ = reply.send(answer);
                }
                UiRequest::Rescan { reply, .. } => {
                    let _ = reply.send(Ok("scanned · 1 clis · 2 dialogs · 2 live".into()));
                }
            }
        }
    });
    let board = drover_core::board::shared();
    {
        let mut b = board.blocking_write();
        b.agents = vec![agent("local")];
    }
    // A UNIQUE store per test: a fixed temp path leaked workflows between
    // test runs (and between tests), so `store.list().first()` could
    // return another run's row — the "typed src lost a source" failure
    // was exactly that, not a parser bug.
    let store = std::env::temp_dir().join(format!("drover-direct-{}.db", uuid::Uuid::new_v4()));
    let (job_tx, jobs) = std::sync::mpsc::channel::<JobDone>();
    let (send_tx, send_rx) = std::sync::mpsc::sync_channel::<SendJob>(SEND_QUEUE_CAP);
    // The REAL send worker: enqueued pane verbs reach this fake wire,
    // so the capture-based guards (direct typing, kill confirm) drive
    // the same FIFO path production does.
    spawn_send_worker(req.clone(), send_rx, job_tx.clone());
    // The REAL read worker (wave 748): switch fills and tick reads ride
    // the same FIFO path production does.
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
        strip_host: Some("id-local".into()), // the wave-912 keyspace: the fixture roster is agent("local")
        view: View::Screen,
        agent_idx: 0,
        sel_id: String::new(),
        sel_name: String::new(),
        roster_seen: false,
        panes: vec![drover_core::remote_agents_shared::PaneInfo {
            target: "ra:test.0".into(),
            pane_id: "%1".into(),
            session: "ra".into(),
            window: "test".into(),
            command: "bash".into(),
            dead: false,
        }],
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
        screen_h: 10,
        tree_h: 10,
        screen_w: 150,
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
    (ui, cap_rx)
}

#[test]
fn ctrl_t_toggles_direct_mode() {
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
    assert!(ui.direct, "ctrl+t enters direct mode when a pane exists");
    handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
    assert!(!ui.direct, "ctrl+t again returns to compose");
}

#[test]
fn direct_mode_forwards_text_then_tab_to_the_pane() {
    // Typing is coalesced; a special key flushes the text first, then
    // sends the key — exactly what a terminal does (bash sees "ls " then
    // Tab and completes in place).
    let (mut ui, cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
    for ch in ['l', 's', ' '] {
        handle_key(&mut ui, &board, press(KeyCode::Char(ch))).unwrap();
    }
    assert!(
        ui.input.as_str().is_empty(),
        "direct mode never touches the compose line"
    );
    handle_key(&mut ui, &board, press(KeyCode::Tab)).unwrap();
    let first = cap.recv_timeout(PATIENCE).unwrap();
    assert_eq!(first, ("ls ".to_string(), false, None), "text first");
    let second = cap.recv_timeout(PATIENCE).unwrap();
    assert_eq!(
        second,
        (String::new(), false, Some("Tab".into())),
        "then Tab"
    );
}

#[test]
fn direct_mode_sends_enter_escape_and_ctrl_c_as_keys() {
    let (mut ui, cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
    // ctrl+c must go to the pane (interrupt the agent), not quit drover.
    handle_key(&mut ui, &board, press_ctrl('c')).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Esc)).unwrap();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    let mut keys: Vec<String> = Vec::new();
    while let Ok((_, _, k)) = cap.recv_timeout(std::time::Duration::from_millis(300)) {
        if let Some(k) = k {
            keys.push(k);
        }
    }
    assert_eq!(keys, vec!["C-c", "Escape", "Enter"]);
    assert!(ui.direct, "still in direct mode (ctrl+c is not a quit)");
}

#[test]
fn question_mark_is_typeable_in_the_screen_view() {
    // Wave 2's live find: `?` opened help, so `Continue?` could never be
    // typed into a pane. Screen = the agent's keyboard.
    let (mut ui, _cap) = ui_with_engine();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('?'))).unwrap();
    assert!(
        ui.modal.is_none(),
        "`?` must not open help in the screen view"
    );
    assert_eq!(ui.input.as_str(), "?", "`?` goes to the compose line");
}

#[test]
fn question_mark_still_opens_help_in_the_list_views() {
    let (mut ui, _cap) = ui_with_engine();
    ui.view = View::Workflows;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Char('?'))).unwrap();
    assert!(matches!(ui.modal, Some(Modal::Info { .. })));
}

#[test]
fn direct_mode_requires_a_pane() {
    let (mut ui, _cap) = ui_with_engine();
    ui.panes.clear();
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
    assert!(!ui.direct, "no pane → stays in compose mode");
    assert!(ui.toasts.iter().any(|t| t.text.contains("no pane")));
}

/// Wave 839 live find: compose ⏎ with text and NO pane returned
/// silently — the footer advertises `⏎ send`, and a silent no-op is
/// the 838 class (an advertised verb that swallows). The refusal
/// speaks and KEEPS the draft: start a pane and the same ⏎ sends it.
#[test]
fn compose_send_without_a_pane_speaks_and_keeps_the_draft() {
    let (mut ui, cap) = ui_with_engine();
    ui.panes.clear();
    ui.view = View::Screen;
    ui.input.insert("hi there");
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no pane to type into — ctrl+p starts one")),
        "the refusal speaks: {:?}",
        ui.toasts
    );
    assert_eq!(
        ui.input.as_str(),
        "hi there",
        "the draft stays — start a pane and the same ⏎ sends it"
    );
    assert!(
        cap.try_recv().is_err(),
        "nothing went out on the wire: {:?}",
        ui.toasts
    );
    // An EMPTY line has nothing to send — the no-op stays silent (an
    // idle ⏎ must not toast on every press).
    ui.toasts.clear();
    ui.input.clear();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        ui.toasts.is_empty(),
        "an empty ⏎ stays silent: {:?}",
        ui.toasts
    );
}

/// Wave 839: on a send-only host the no-pane refusal never advises
/// `ctrl+p starts one` — ctrl+p refuses there (the pane can never
/// exist). Both no-pane doors (compose ⏎ and ctrl+t direct) speak the
/// ctrl+p guard's own words instead, and both keep the compose draft.
#[test]
fn the_no_pane_refusal_on_a_send_only_host_never_advises_ctrl_p() {
    let (mut ui, cap) = ui_with_engine();
    let mut so = agent("drover");
    so.autonomous = false;
    so.accepts_commands = false;
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![so];
    }
    ui.panes.clear();
    ui.view = View::Screen;
    ui.input.insert("hi there");
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press(KeyCode::Enter)).unwrap();
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("drover is send-only — pick a host that runs things")),
        "the refusal names the send-only host: {:?}",
        ui.toasts
    );
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("ctrl+p starts one")),
        "no dead advice: ctrl+p refuses on this host: {:?}",
        ui.toasts
    );
    assert_eq!(ui.input.as_str(), "hi there", "the draft stays");
    assert!(cap.try_recv().is_err(), "nothing went out on the wire");

    // The direct door says the same: the mode does not open and the
    // words are the send-only ones, not "ctrl+p starts one".
    ui.toasts.clear();
    handle_key(&mut ui, &board, press_ctrl('t')).unwrap();
    assert!(!ui.direct, "no pane → stays in compose mode");
    assert!(
        ui.toasts.iter().any(|t| t.text.contains("send-only")),
        "direct names the send-only host: {:?}",
        ui.toasts
    );
    assert!(
        !ui.toasts
            .iter()
            .any(|t| t.text.contains("ctrl+p starts one")),
        "no dead advice from the direct door: {:?}",
        ui.toasts
    );
}

/// Wave 841: `ctrl+k` without a pane aimed swallowed silently — the
/// footer advertises `ctrl+k kill`, and an advertised verb has only
/// two honest states: action or words (the 839 rule). The refusal
/// forks by capability: a capable host names the key that acts, a
/// send-only host never advises the ctrl+p that would refuse back.
#[test]
fn ctrl_k_without_a_pane_speaks_the_situations_words() {
    let (mut ui, cap) = ui_with_engine();
    ui.panes.clear();
    ui.view = View::Screen;
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('k')).unwrap();
    assert!(
        ui.modal.is_none(),
        "no pane — no kill question: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts
            .iter()
            .any(|t| t.text.contains("no pane to kill — ctrl+p starts one")),
        "the refusal names the key that acts: {:?}",
        ui.toasts
    );
    assert!(
        cap.try_recv().is_err(),
        "nothing went out on the wire: {:?}",
        ui.toasts
    );

    // The send-only host: the pane can never exist — the words are the
    // ctrl+p guard's, never advice pointing at a pane it cannot have.
    ui.toasts.clear();
    let mut so = agent("drover");
    so.autonomous = false;
    so.accepts_commands = false;
    {
        let mut b = ui.board.blocking_write();
        b.agents = vec![so];
    }
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, press_ctrl('k')).unwrap();
    assert!(
        ui.modal.is_none(),
        "a refusal never opens the question: {:?}",
        ui.modal
    );
    assert!(
        ui.toasts.iter().any(|t| t
            .text
            .contains("drover is send-only — pick a host that runs things")),
        "the refusal names the send-only host: {:?}",
        ui.toasts
    );
    assert!(
        !ui.toasts.iter().any(|t| t.text.contains("no pane to kill")),
        "no advice that points at a pane this host can never have: {:?}",
        ui.toasts
    );
}

#[test]
fn esc_still_closes_modals_with_direct_mode_off() {
    // Regression pin for §5: the Esc contract must survive new routing.
    let (mut ui, _cap) = ui_with_engine();
    ui.modal = Some(Modal::Info {
        title: "h".into(),
        body: "b".into(),
        scroll: 0,
        filter: None,
        applied: String::new(),
    });
    let board = ui.board.blocking_read().clone();
    handle_key(&mut ui, &board, esc_key()).unwrap();
    assert!(ui.modal.is_none());
}
